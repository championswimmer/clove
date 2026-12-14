//! Removed clones that can come back (`clove trash`): restore one, delete
//! one for good, or empty the trash.

use crate::app::{App, Effect};
use crate::fmt::{self, pad, width};
use crate::jobs::Finish;
use crate::keys::{Ask, Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{inner_width, modal_block, modal_width, open_modal, scrollbar, tall_modal_rect};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, cut};
use crate::ui::Drawn;
use clove_core::TrashItem;
use clove_core::util::human_bytes;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode::*, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

#[derive(Debug, Clone, Default)]
pub struct TrashView {
    pub cursor: usize,
    pub scroll: Smooth,
    /// Asking before deleting for good: these entries, or (None) all of them.
    pub confirm: Option<Option<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrashKey {
    Close,
    Move(isize),
    Restore,
    Delete,
    Empty,
}

pub const KEYS: &[Binding<TrashKey>] = &[
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "move", TrashKey::Move(1)),
    bind(&[Any(Up), Any(Char('k'))], "↑", "move", TrashKey::Move(-1)),
    bind(&[Any(Char('r')), Any(Enter)], "r", "restore", TrashKey::Restore),
    bind(&[Any(Char('d')), Any(Delete)], "d", "delete", TrashKey::Delete),
    bind(&[Any(Char('E'))], "E", "empty", TrashKey::Empty),
    bind(
        &[Any(Esc), Any(Char('q')), Any(Char('T'))],
        "esc",
        "close",
        TrashKey::Close,
    ),
];

/// While asking: y deletes, anything in [`crate::keys::ASK`]'s no cancels.
pub const CONFIRM: &[Binding<Ask>] = &[
    bind(&[Any(Char('y'))], "y", "delete for good", Ask::Yes),
    bind(
        &[Any(Esc), Any(Char('n')), Any(Char('q'))],
        "esc",
        "keep",
        Ask::No,
    ),
];

pub fn hints(app: &App, v: &TrashView) -> Vec<Hint> {
    if v.confirm.is_some() {
        return vec![hint(CONFIRM, Ask::Yes), hint(CONFIRM, Ask::No)];
    }
    let mut h = vec![];
    if !trash(app).is_empty() {
        h.extend([
            hint(KEYS, TrashKey::Move(1)),
            hint(KEYS, TrashKey::Restore),
            hint(KEYS, TrashKey::Delete),
            hint(KEYS, TrashKey::Empty),
        ]);
    }
    h.push(hint(KEYS, TrashKey::Close));
    h
}

fn trash(app: &App) -> Vec<TrashItem> {
    app.current().map(|d| d.trash.clone()).unwrap_or_default()
}

impl App {
    pub(crate) fn open_trash(&mut self) {
        if self.current().is_some() {
            self.modal = Some(Modal::Trash(TrashView::default()));
        }
    }

    pub(crate) fn trash_key(&mut self, mut v: TrashView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let items = trash(self);
        if let Some(target) = v.confirm.take() {
            if find(CONFIRM, k) == Some(Ask::Yes) {
                let ids = target.into_iter().collect();
                let fx = self.spawn(Task::PurgeTrash { ids }, After::Nothing);
                return (Some(Modal::Trash(v)), fx);
            }
            return (Some(Modal::Trash(v)), vec![]);
        }
        let current = items.get(v.cursor.min(items.len().saturating_sub(1)));
        match find(KEYS, k) {
            Some(TrashKey::Close) => return (None, vec![]),
            Some(TrashKey::Move(d)) => {
                v.cursor = v
                    .cursor
                    .saturating_add_signed(d)
                    .min(items.len().saturating_sub(1));
            }
            Some(TrashKey::Restore) => {
                if let Some(it) = current {
                    let query = it.entry.id.clone();
                    return (None, self.spawn(Task::Restore { query }, After::Nothing));
                }
            }
            Some(TrashKey::Delete) => {
                if let Some(it) = current {
                    v.confirm = Some(Some(it.entry.id.clone()));
                }
            }
            Some(TrashKey::Empty) if !items.is_empty() => v.confirm = Some(None),
            _ => {}
        }
        (Some(Modal::Trash(v)), vec![])
    }
}

pub(crate) fn restored(d: clove_core::Restored, fin: &mut Finish) -> String {
    let mut s = format!("restored {}", d.clone.name);
    if d.clone.name != d.from {
        s.push_str(&format!(" (was {})", d.from));
    }
    if d.branch_created
        && let Some(b) = &d.clone.branch
    {
        s.push_str(&format!(", branch {b} recreated"));
    }
    match &d.note {
        // The core already warned with it.
        Some(_) => s,
        None => fin.ok(s),
    }
}

pub(crate) fn purged(items: Vec<TrashItem>, fin: &mut Finish) -> String {
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    fin.ok(match items.as_slice() {
        [] => "the trash was already empty".into(),
        [one] => format!("deleted {} for good ({})", one.entry.name, human_bytes(bytes)),
        many => format!("deleted {} clones for good ({})", many.len(), human_bytes(bytes)),
    })
}

// ---- drawing -----------------------------------------------------------

const W: u16 = 96;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, v: &TrashView) {
    let w = modal_width(area, W);
    let iw = inner_width(w);
    let items = trash(app);
    let keep = app.current().map_or(0, |d| d.config.trash.keep_secs);
    let mut lines: Vec<Line> = vec![];
    let mut tips = SpanTips::default();
    let held: u64 = items.iter().map(|i| i.bytes).sum();
    let head = match keep {
        0 => "off: removals delete at once (trash.keep = 0)".to_string(),
        s => format!(
            "{} held · kept {} after removal, or less when the disk runs low (trash.min_free)",
            human_bytes(held),
            clove_core::util::human_age(s)
        ),
    };
    lines.push(Line::from(Span::styled(head, muted())));
    lines.push(Line::from(""));
    if items.is_empty() {
        for line in fmt::wrap(
            "the trash is empty. Removed clones land here, uncommitted and ignored files included, and r brings one back.",
            iw,
        ) {
            lines.push(Line::from(Span::styled(line, muted())));
        }
    }
    let cursor = v.cursor.min(items.len().saturating_sub(1));
    let nw = items
        .iter()
        .map(|i| width(&i.entry.name))
        .max()
        .unwrap_or(4)
        .clamp(4, 28);
    let first_row = lines.len();
    for (i, it) in items.iter().enumerate() {
        let e = &it.entry;
        let on = i == cursor;
        let when = clove_core::history::ago(app.now_unix.saturating_sub(e.at));
        let (name, t) = cut(&e.name, nw);
        tips.add(lines.len(), 1, t);
        let cps = match it.checkpoints {
            0 => String::new(),
            1 => "  1 checkpoint".into(),
            n => format!("  {n} checkpoints"),
        };
        let rest = iw.saturating_sub(2 + nw + 10 + 9 + 14 + 2 + width(&cps));
        let (branch, bt) = cut(e.branch.as_deref().unwrap_or("detached"), rest);
        tips.add(lines.len(), 6, bt);
        let mark = if on { "▸ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(mark, key()),
            Span::styled(pad(&name, nw), if on { selected() } else { bold() }),
            Span::styled(pad(&format!(" {}", human_bytes(it.bytes)), 10), fg(SAGE)),
            Span::styled(pad(&when, 9), muted()),
            Span::styled(pad(e.by.label(), 14), muted()),
            Span::raw("  "),
            Span::styled(branch, fg(PLUM)),
            Span::styled(cps, muted()),
        ]));
    }
    if let Some(target) = &v.confirm {
        lines.push(Line::from(""));
        let what = match target {
            Some(id) => items
                .iter()
                .find(|i| &i.entry.id == id)
                .map_or(id.clone(), |i| i.entry.name.clone()),
            None => format!("all {} removed clones", items.len()),
        };
        lines.push(Line::from(vec![
            Span::styled(format!("delete {what} for good? "), fg(AMBER)),
            Span::styled("y", key()),
            Span::styled(" yes  ", muted()),
            Span::styled("esc", key()),
            Span::styled(" keep", muted()),
        ]));
    }
    let rect = tall_modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("trash · clove trash", title())]);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let view = inner.height as usize;
    let len = lines.len();
    let mut scroll = v.scroll;
    let row = first_row + cursor;
    if row < scroll.target() {
        scroll.set(if cursor == 0 { 0 } else { row });
    } else if row >= scroll.target() + view {
        scroll.set(row + 1 - view);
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
