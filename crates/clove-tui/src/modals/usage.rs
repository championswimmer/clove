//! Where the repo's disk goes, shared blocks counted once (`clove du`), and
//! what a clone or the golden image holds by kind and folder (`--inside`).

use crate::app::{App, Effect};
use crate::fmt::{self, pad, width};
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{inner_width, modal_block, modal_width, open_modal, scrollbar, tall_modal_rect};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, cut};
use crate::ui::Drawn;
use crate::worker::guarded;
use clove_core::usage::{Inside, RepoUsage, Split, UsageItem, UsageKind};
use clove_core::{Clove, util::human_bytes};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode::*, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

/// How often the open view asks again. Cheap: the core reuses its answer for
/// a minute and measures again in the background.
pub const USAGE_OPEN_MS: u64 = 5000;

#[derive(Debug, Clone, Default)]
pub struct UsageView {
    /// None until the first answer.
    pub usage: Option<Result<Box<RepoUsage>, String>>,
    /// The selected item.
    pub cursor: usize,
    pub scroll: Smooth,
    pub loading: bool,
    pub asked_ms: Option<u64>,
    /// Looking inside an item (Enter on a clone or the golden image).
    pub inside: Option<InsideView>,
}

#[derive(Debug, Clone)]
pub struct InsideView {
    /// What `disk_usage_inside` takes: a clone's name, or "golden".
    pub what: String,
    /// The row's name, for the title.
    pub label: String,
    pub result: Option<Result<Box<Inside>, String>>,
    pub scroll: Smooth,
}

impl UsageView {
    pub fn busy(&self) -> bool {
        self.loading && self.usage.is_none() || self.inside.as_ref().is_some_and(|i| i.result.is_none())
    }

    fn items(&self) -> &[UsageItem] {
        match &self.usage {
            Some(Ok(u)) => &u.items,
            _ => &[],
        }
    }
}

/// What Enter looks inside: a clone by name, or the golden image.
fn inside_target(i: &UsageItem) -> Option<String> {
    match i.kind {
        UsageKind::Golden => Some("golden".into()),
        UsageKind::Clone => Some(i.name.clone()),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageKey {
    Close,
    Move(isize),
    Inside,
}

pub const KEYS: &[Binding<UsageKey>] = &[
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "move", UsageKey::Move(1)),
    bind(&[Any(Up), Any(Char('k'))], "↑", "move", UsageKey::Move(-1)),
    bind(
        &[Any(PageDown), Any(Char(' '))],
        "pgdn",
        "page",
        UsageKey::Move(10),
    ),
    bind(&[Any(PageUp)], "pgup", "page", UsageKey::Move(-10)),
    bind(&[Any(Enter), Any(Right)], "⏎", "look inside", UsageKey::Inside),
    bind(
        &[Any(Esc), Any(Char('q')), Any(Char('B'))],
        "esc",
        "close",
        UsageKey::Close,
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsideKey {
    Back,
    Close,
    Scroll(isize),
}

pub const INSIDE: &[Binding<InsideKey>] = &[
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "scroll", InsideKey::Scroll(1)),
    bind(&[Any(Up), Any(Char('k'))], "↑", "scroll", InsideKey::Scroll(-1)),
    bind(
        &[Any(PageDown), Any(Char(' '))],
        "pgdn",
        "page",
        InsideKey::Scroll(10),
    ),
    bind(&[Any(PageUp)], "pgup", "page", InsideKey::Scroll(-10)),
    bind(
        &[Any(Esc), Any(Left), Any(Backspace), Any(Enter)],
        "esc",
        "back",
        InsideKey::Back,
    ),
    bind(&[Any(Char('q')), Any(Char('B'))], "q", "close", InsideKey::Close),
];

pub fn hints(v: &UsageView) -> Vec<Hint> {
    if v.inside.is_some() {
        return vec![
            hint(INSIDE, InsideKey::Scroll(1)),
            hint(INSIDE, InsideKey::Back),
            hint(INSIDE, InsideKey::Close),
        ];
    }
    let mut h = vec![];
    if !v.items().is_empty() {
        h.push(hint(KEYS, UsageKey::Move(1)));
    }
    if v.items().get(v.cursor).and_then(inside_target).is_some() {
        h.push(hint(KEYS, UsageKey::Inside));
    }
    h.push(hint(KEYS, UsageKey::Close));
    h
}

impl App {
    /// `B`: where the current repo's disk goes.
    pub(crate) fn open_usage(&mut self) -> Vec<Effect> {
        let Some(root) = self.root() else { return vec![] };
        if self.current().is_none() {
            return vec![];
        }
        self.modal = Some(Modal::Usage(Box::default()));
        vec![Effect::LoadUsage { root }]
    }

    /// Time to ask again while the view shows.
    pub fn needs_usage(&self) -> bool {
        matches!(&self.modal, Some(Modal::Usage(v))
            if !v.loading && v.asked_ms.is_none_or(|t| self.now_ms.saturating_sub(t) >= USAGE_OPEN_MS))
    }

    /// Marks the view as loading; false when it closed (nothing to load for).
    pub(crate) fn usage_asked(&mut self) -> bool {
        let now = self.now_ms;
        match &mut self.modal {
            Some(Modal::Usage(v)) if !v.loading => {
                v.loading = true;
                v.asked_ms = Some(now);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn usage_key(&mut self, mut v: Box<UsageView>, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        if let Some(inside) = &mut v.inside {
            match find(INSIDE, k) {
                Some(InsideKey::Close) => return (None, vec![]),
                Some(InsideKey::Back) => v.inside = None,
                Some(InsideKey::Scroll(n)) => {
                    inside.scroll.set(inside.scroll.target().saturating_add_signed(n))
                }
                None => {}
            }
            return (Some(Modal::Usage(v)), vec![]);
        }
        let n = v.items().len();
        match find(KEYS, k) {
            Some(UsageKey::Close) => return (None, vec![]),
            Some(UsageKey::Move(d)) => v.cursor = v.cursor.saturating_add_signed(d).min(n.saturating_sub(1)),
            Some(UsageKey::Inside) => {
                if let (Some(item), Some(root)) = (v.items().get(v.cursor), self.root())
                    && let Some(what) = inside_target(item)
                {
                    v.inside = Some(InsideView {
                        what: what.clone(),
                        label: item.name.clone(),
                        result: None,
                        scroll: Smooth::default(),
                    });
                    return (
                        Some(Modal::Usage(v)),
                        vec![Effect::LoadUsageInside { root, what }],
                    );
                }
            }
            None => {}
        }
        (Some(Modal::Usage(v)), vec![])
    }

    pub(crate) fn usage_wheel(&mut self, d: isize) {
        if let Some(Modal::Usage(v)) = &mut self.modal {
            if let Some(i) = &mut v.inside {
                let t = i.scroll.target() as isize + d * 2;
                i.scroll.set(t.max(0) as usize);
            } else {
                let n = v.items().len();
                v.cursor = v.cursor.saturating_add_signed(d).min(n.saturating_sub(1));
            }
        }
    }

    pub(crate) fn on_usage(&mut self, root: PathBuf, result: Result<Box<RepoUsage>, String>) {
        let here = self.root().is_some_and(|r| r == root);
        if let Some(Modal::Usage(v)) = &mut self.modal
            && here
        {
            v.loading = false;
            // A failed refresh keeps the last answer.
            if result.is_ok() || !matches!(v.usage, Some(Ok(_))) {
                v.usage = Some(result);
            }
            let n = v.items().len();
            v.cursor = v.cursor.min(n.saturating_sub(1));
        }
    }

    pub(crate) fn on_usage_inside(
        &mut self,
        root: PathBuf,
        what: String,
        result: Result<Box<Inside>, String>,
    ) {
        let here = self.root().is_some_and(|r| r == root);
        if let Some(Modal::Usage(v)) = &mut self.modal
            && let Some(i) = &mut v.inside
            && i.what == what
            && here
        {
            i.result = Some(result);
        }
    }
}

// ---- background work ---------------------------------------------------

/// The repo's usage: the last saved answer at once when there is one (the
/// TUI serves saved memos), else measured here, about a second.
pub fn load_usage(tx: Sender<Msg>, root: PathBuf) {
    std::thread::spawn(move || {
        let result = guarded(|| {
            let c = Clove::open(&root).map_err(|e| format!("{e:#}"))?;
            Ok(Box::new(c.disk_usage()))
        });
        let _ = tx.send(Msg::Usage { root, result });
    });
}

/// What a clone or the golden image holds: walks its files, seconds on a big one.
pub fn load_inside(tx: Sender<Msg>, root: PathBuf, what: String) {
    std::thread::spawn(move || {
        let result = guarded(|| {
            let c = Clove::open(&root).map_err(|e| format!("{e:#}"))?;
            c.disk_usage_inside(&what)
                .map(Box::new)
                .map_err(|e| format!("{e:#}"))
        });
        let _ = tx.send(Msg::UsageInside { root, what, result });
    });
}

// ---- drawing -----------------------------------------------------------

const W: u16 = 100;
const BAR: usize = 20;

/// A bar of `part` over `whole` on a dotted track, as `clove du` draws it.
fn bar(part: u64, whole: u64, w: usize) -> Vec<Span<'static>> {
    let frac = if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    };
    let filled = fmt::bar(frac, w);
    let rest = w.saturating_sub(width(&filled));
    vec![
        Span::styled(filled, fg(BOTTLE)),
        Span::styled("·".repeat(rest), fg(LINE)),
    ]
}

/// 182000 → "182,000".
fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn kind_label(k: UsageKind) -> &'static str {
    match k {
        UsageKind::Golden => "golden",
        UsageKind::Clone => "clone",
        UsageKind::Spare => "spare",
        UsageKind::Trash => "trash",
        UsageKind::Shared => "shared",
        UsageKind::OldGolden => "old gold",
        UsageKind::Leftover => "leftover",
        UsageKind::Slack => "slack",
        UsageKind::State => "state",
        UsageKind::Logs => "logs",
    }
}

fn wrapped(lines: &mut Vec<Line<'static>>, text: &str, iw: usize, style: ratatui::style::Style) {
    for l in fmt::wrap(text, iw) {
        lines.push(Line::from(Span::styled(l, style)));
    }
}

fn loading(lines: &mut Vec<Line<'static>>, app: &App, what: &str) {
    lines.push(Line::from(vec![
        Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
        Span::styled(what.to_string(), muted()),
    ]));
}

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, v: &UsageView) {
    let w = modal_width(area, W);
    let iw = inner_width(w);
    let mut tips = SpanTips::default();
    let (title_text, lines, row) = match &v.inside {
        Some(i) => (
            format!("disk usage · {}", i.label),
            inside_lines(app, i, iw),
            None,
        ),
        None => {
            let (lines, row) = usage_lines(app, v, iw, &mut tips);
            ("disk usage · clove du".to_string(), lines, row)
        }
    };
    let rect = tall_modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let (head, _) = cut(&title_text, crate::layout::title_room(w, ""));
    let block = modal_block(vec![Span::styled(head, title())]);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let view = inner.height as usize;
    let len = lines.len();
    let mut scroll = match &v.inside {
        Some(i) => i.scroll,
        None => v.scroll,
    };
    if v.inside.is_none() && v.cursor == 0 {
        scroll.set(0);
    } else if let Some(row) = row {
        scroll.follow(row, view, len);
    }
    scroll.clamp(view, len);
    let off = scroll.offset().min(len.saturating_sub(view));
    out.scrolled.modal = Some(scroll);
    tips.place(&lines, inner, off, &mut out.tips);
    let visible: Vec<Line> = lines.into_iter().skip(off).take(view).collect();
    f.render_widget(Paragraph::new(visible), inner);
    out.hits.push((rect, Hit::ScrollRemovals));
    scrollbar(
        f,
        Rect::new(rect.right() - 1, inner.y, 1, inner.height),
        off,
        view,
        len,
    );
}

/// The repo's items, and the line the cursor is on.
fn usage_lines(
    app: &App,
    v: &UsageView,
    iw: usize,
    tips: &mut SpanTips,
) -> (Vec<Line<'static>>, Option<usize>) {
    let mut lines: Vec<Line<'static>> = vec![];
    let u = match &v.usage {
        None => {
            loading(&mut lines, app, "measuring the images");
            return (lines, None);
        }
        Some(Err(e)) => {
            wrapped(&mut lines, e, iw, fg(RED));
            return (lines, None);
        }
        Some(Ok(u)) => u,
    };
    let mut head = vec![
        Span::styled(u.repo.clone(), bold()),
        Span::raw("  "),
        Span::styled(human_bytes(u.total_bytes), bold()),
        Span::raw(" on disk"),
    ];
    let ago = app.now_unix.saturating_sub(u.measured_at);
    head.push(Span::styled(
        format!("  ·  measured {}", clove_core::history::ago(ago)),
        muted(),
    ));
    if v.loading {
        head.push(Span::styled(format!(" {}", spinner(app.now_ms)), fg(BOTTLE)));
    }
    lines.push(Line::from(head));
    if u.naive_bytes > u.total_bytes {
        lines.push(Line::from(Span::styled(
            format!(
                "files add up to {}: {} shared, counted once",
                human_bytes(u.naive_bytes),
                human_bytes(u.naive_bytes - u.total_bytes)
            ),
            muted(),
        )));
    }
    lines.push(Line::default());
    if u.items.is_empty() {
        lines.push(Line::from(Span::styled(
            "no golden image yet: i builds it",
            muted(),
        )));
        return (lines, None);
    }
    // mark, name, kind, on disk, bar, shared with golden, freed
    // Narrower than inside, so names like "golden image (gen-12)" fit.
    const LBAR: usize = 16;
    const KIND: usize = 9;
    const SIZE: usize = 9;
    const SHARED: usize = 15;
    // The freed column's widest text: "527M by a refresh".
    let fixed = 2 + KIND + SIZE + LBAR + 2 + SHARED + 17;
    let longest = u
        .items
        .iter()
        .flat_map(|i| std::iter::once(width(&i.name)).chain(i.checkpoints.iter().map(|c| width(&c.id) + 13)))
        .max()
        .unwrap_or(4);
    let nw = (longest + 2).min(iw.saturating_sub(fixed)).max(10);
    lines.push(Line::from(Span::styled(
        format!(
            "  {}{}{:>w$}  {}{}{}",
            pad("", nw),
            pad("KIND", KIND),
            "ON DISK",
            " ".repeat(LBAR + 2),
            pad("SHARES GOLDEN", SHARED),
            "FREED IF REMOVED",
            w = SIZE - 2,
        ),
        muted(),
    )));
    let known = u.split != Split::Unknown;
    let cursor = v.cursor.min(u.items.len().saturating_sub(1));
    let mut row = None;
    for (idx, i) in u.items.iter().enumerate() {
        let on = idx == cursor;
        if on {
            row = Some(lines.len());
        }
        let (name, t) = cut(&i.name, nw - 2);
        tips.add(lines.len(), 1, t);
        let freed = match i.freed_bytes {
            Some(b) if known && i.kind == UsageKind::Golden => {
                Span::styled(format!("{} by a refresh", human_bytes(b)), muted())
            }
            Some(b) if known => Span::styled(human_bytes(b), fg(SAGE)),
            _ => Span::styled("-", muted()),
        };
        let shared = if i.shared_with_golden > 0 {
            human_bytes(i.shared_with_golden)
        } else {
            String::new()
        };
        let mut l = vec![
            Span::styled(if on { "▸ " } else { "  " }, key()),
            Span::styled(pad(&name, nw - 2), if on { selected() } else { bold() }),
            Span::raw("  "),
            Span::styled(pad(kind_label(i.kind), KIND), muted()),
            Span::styled(format!("{:>w$}  ", human_bytes(i.bytes), w = SIZE - 2), bold()),
        ];
        l.extend(bar(i.bytes, u.total_bytes, LBAR));
        l.push(Span::raw("  "));
        l.push(Span::raw(pad(&shared, SHARED)));
        l.push(freed);
        lines.push(Line::from(l));
        for c in &i.checkpoints {
            let (cp, _) = cut(&format!("checkpoint {}", c.id), nw - 4);
            lines.push(Line::from(vec![
                Span::raw("    "),
                Span::styled(pad(&cp, nw - 4), muted()),
                Span::raw(" ".repeat(2 + KIND + SIZE + LBAR + 2 + SHARED)),
                Span::styled(human_bytes(c.own_bytes), fg(SAGE)),
            ]));
        }
    }
    lines.push(Line::default());
    if u.split == Split::Exact {
        wrapped(&mut lines, &format!("measured from {}", u.method), iw, muted());
    } else {
        wrapped(&mut lines, &format!("! {}", u.method), iw, fg(AMBER));
    }
    if u.item(UsageKind::Clone).is_some() {
        wrapped(
            &mut lines,
            "d moves a clone to the trash: its bytes come back once the entry goes (T)",
            iw,
            muted(),
        );
    }
    (lines, row)
}

fn inside_lines(app: &App, i: &InsideView, iw: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = vec![];
    let v = match &i.result {
        None => {
            loading(&mut lines, app, &format!("reading {}'s files", i.label));
            return lines;
        }
        Some(Err(e)) => {
            wrapped(&mut lines, e, iw, fg(RED));
            return lines;
        }
        Some(Ok(v)) => v,
    };
    let mut head = vec![
        Span::styled(human_bytes(v.bytes), bold()),
        Span::raw(format!(" in {} files", count(v.files))),
    ];
    if let Some(used) = v.volume_used {
        head.push(Span::styled(
            format!("  (its volume uses {})", human_bytes(used)),
            muted(),
        ));
    }
    lines.push(Line::from(head));
    let (path, _) = cut(&fmt::tilde(&v.path), iw);
    lines.push(Line::from(Span::styled(path, muted())));
    if let Some(n) = &v.note {
        wrapped(&mut lines, n, iw, muted());
    }
    let table =
        |lines: &mut Vec<Line<'static>>, head: &str, rows: &[clove_core::InsideEntry], files: bool| {
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(head.to_string(), muted())));
            let nw = rows
                .iter()
                .map(|e| width(&e.name))
                .max()
                .unwrap_or(4)
                .min(iw.saturating_sub(BAR + 20))
                .max(4);
            for e in rows {
                let (name, _) = cut(&e.name, nw);
                let mut l = vec![
                    Span::raw(pad(&name, nw)),
                    Span::styled(format!("{:>8}  ", human_bytes(e.bytes)), bold()),
                ];
                l.extend(bar(e.bytes, v.bytes, BAR));
                if files {
                    l.push(Span::styled(format!("{:>10} files", count(e.files)), muted()));
                }
                lines.push(Line::from(l));
            }
        };
    table(&mut lines, "BY KIND", &v.kinds, false);
    const TOP: usize = 15;
    table(
        &mut lines,
        "BY FOLDER",
        &v.entries[..v.entries.len().min(TOP)],
        true,
    );
    if v.entries.len() > TOP {
        let rest: u64 = v.entries.iter().skip(TOP).map(|e| e.bytes).sum();
        lines.push(Line::from(Span::styled(
            format!("{} more, {}", v.entries.len() - TOP, human_bytes(rest)),
            muted(),
        )));
    }
    lines
}
