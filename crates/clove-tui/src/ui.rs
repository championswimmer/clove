//! Drawing. A frame is laid out first ([`layout`]: the split panes and the
//! diff view settle their geometry), then drawn from a shared [`App`] into a
//! [`Drawn`]: the clickable regions, tooltips and sizes input acts on next.

use crate::app::App;
use crate::fmt::{self, pad, plural, trunc, trunc_left, width};
use crate::keys::Hint;
use crate::layout::{Cells, Cols, columns, empty_state, key_hit, kv, line_width, panel, put, row, scrollbar};
use crate::modals::{
    adopt, close, doctor, fork, gc, help, job, log, new, procs, remove, rename, resolve, rewind, sessions,
    settings, stats, trash,
};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, Tip, Tooltip, cut, cut_left};
use clove_core::{CloneInfo, OtherWorktree, StatusPart};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

/// What a frame leaves for input to act on: where the clickable things and
/// tooltips are, and the sizes paging works with.
#[derive(Debug)]
pub struct Drawn {
    pub hits: Vec<(Rect, Hit)>,
    pub tips: Vec<(Rect, Tip)>,
    /// Panel rects, for the hover border.
    pub panels: Vec<Rect>,
    /// The pointer shape for what is under the mouse.
    pub pointer: Pointer,
    /// Rows the clone list showed (page up/down).
    pub list_height: usize,
    /// Lines the settings view showed (page up/down).
    pub settings_height: usize,
    /// Lines the progress view's output showed (page up/down).
    pub log_height: usize,
    /// Scroll positions as drawn, kept in view of what they scroll.
    pub scrolled: Scrolled,
}

impl Default for Drawn {
    fn default() -> Self {
        Self {
            hits: vec![],
            tips: vec![],
            panels: vec![],
            pointer: Pointer::Default,
            list_height: 10,
            settings_height: 10,
            log_height: 10,
            scrolled: Scrolled::default(),
        }
    }
}

impl Drawn {
    /// A frame to draw after `prev`: sizes and the pointer carry over until
    /// something draws them again.
    fn after(prev: &Drawn) -> Self {
        Self {
            pointer: prev.pointer,
            list_height: prev.list_height,
            settings_height: prev.settings_height,
            log_height: prev.log_height,
            ..Default::default()
        }
    }
}

/// Scroll offsets a frame clamped or moved to keep a row in view.
#[derive(Debug, Default)]
pub struct Scrolled {
    pub list: Option<Smooth>,
    pub worktrees: Option<Smooth>,
    /// The open modal's (settings, doctor, log, timings).
    pub modal: Option<Smooth>,
    pub job: Option<(u64, Smooth)>,
}

/// Where the main screen's parts go, worked out before drawing.
pub struct Screen {
    pub header: Rect,
    pub footer: Rect,
    pub sidebar: Option<Rect>,
    /// The clone list, with the worktrees panel under it when there is one.
    pub list: Rect,
    pub clones: Rect,
    pub worktrees: Option<Rect>,
    pub detail: Option<Rect>,
    /// Right of the sidebar, for the toasts.
    pub main: Rect,
    pub dividers: Vec<(Rect, Hit)>,
    pub job: Option<job::JobLayout>,
    pub diff: Option<crate::diffview::DiffLayout>,
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let screen = layout(app, f.area());
    let mut out = Drawn::after(&app.drawn);
    render(f, app, screen.as_ref(), &mut out);
    app.end_frame(out);
}

pub fn fits(area: Rect) -> bool {
    area.width >= 60 && area.height >= 14
}

/// Lays out the frame: the split panes record where their dividers went (drags
/// work against that), and the diff view builds its rows for its width. None
/// when the terminal is too small for more than a notice.
pub fn layout(app: &mut App, area: Rect) -> Option<Screen> {
    use crate::panes::{DETAIL, SIDEBAR, SIDEBAR_WIDTH, STACK_DETAIL, SplitId, WORKTREES};
    if !fits(area) {
        return None;
    }
    let [header, body, footer] =
        Layout::vertical([Constraint::Length(4), Constraint::Min(5), Constraint::Length(1)]).areas(area);
    // Wide terminals get a sidebar with every repo and the global tools;
    // narrow ones keep the repo tabs in the header.
    let sidebar = area.width >= SIDEBAR_MIN_WIDTH;
    // Where the detail goes depends on default widths, so resizing a panel
    // never flips it between the side and the bottom.
    let main_w = body.width.saturating_sub(if sidebar { SIDEBAR_WIDTH } else { 0 });
    let right = main_w >= 110;
    let stacked = !right && body.height >= 26;
    let split = &mut app.panes.body;
    split.show(SIDEBAR, sidebar);
    split.show(DETAIL, right);
    let rects = split.layout(body);
    let mut dividers: Vec<(Rect, Hit)> = split
        .dividers()
        .iter()
        .map(|&(p, r)| (r, Hit::Divider(SplitId::Body, p)))
        .collect();
    let main = rects[1];
    let (list, detail) = if right {
        (main, Some(rects[DETAIL]))
    } else if stacked {
        let r = app.panes.stack.layout(main);
        dividers.extend(
            app.panes
                .stack
                .dividers()
                .iter()
                .map(|&(p, r)| (r, Hit::Divider(SplitId::Stack, p))),
        );
        (r[0], Some(r[STACK_DETAIL]))
    } else {
        (main, None)
    };
    // Plain git worktrees get their own panel under the clones when there
    // is room for both; on short terminals they stay in the clone list.
    let (clones, worktrees) = if !app.visible_worktrees().is_empty() && list.height >= 14 {
        let s = &mut app.panes.worktrees;
        let r = s.layout(list);
        dividers.extend(
            s.dividers()
                .iter()
                .map(|&(p, r)| (r, Hit::Divider(SplitId::Worktrees, p))),
        );
        (r[0], Some(r[WORKTREES]))
    } else {
        (list, None)
    };
    Some(Screen {
        header,
        footer,
        sidebar: sidebar.then_some(rects[SIDEBAR]),
        list,
        clones,
        worktrees,
        detail,
        main: if sidebar {
            Rect::new(main.x, body.y, body.right() - main.x, body.height)
        } else {
            body
        },
        dividers,
        job: job::layout(app, area),
        diff: crate::diffview::layout(app, area),
    })
}

/// Draws the frame laid out in `screen` into `f`, and what input needs of it into `out`.
pub fn render(f: &mut Frame, app: &App, screen: Option<&Screen>, out: &mut Drawn) {
    fmt::take_cuts();
    let area = f.area();
    let Some(s) = screen else {
        let msg = Paragraph::new(vec![
            Line::from(crate::theme::wordmark()),
            Line::from(Span::styled(
                format!("needs 60×14, have {}×{}", area.width, area.height),
                muted(),
            )),
        ])
        .centered();
        let y = area.height.saturating_sub(2) / 2;
        f.render_widget(msg, Rect::new(area.x, area.y + y, area.width, 2.min(area.height)));
        return;
    };
    draw_header(f, app, out, s.header, s.sidebar.is_none());
    draw_body(f, app, out, s);
    draw_footer(f, app, out, s.footer);
    draw_modal(f, app, out, area, s);
    draw_toasts(f, app, out, s.main);
    tip_cuts(f, out);
    draw_hover(f, app, out);
    draw_tooltip(f, app, out);
}

/// Gives every text cut this frame (see `fmt::take_cuts`) a tooltip with its
/// full text where it shows on screen, unless a tip is already there or the
/// spot is behind an open modal. Ambiguous cuts (same shown text, different
/// full texts) are skipped.
fn tip_cuts(f: &mut Frame, out: &mut Drawn) {
    let mut cuts: Vec<(String, String)> = fmt::take_cuts();
    cuts.sort();
    cuts.dedup();
    let buf = f.buffer_mut();
    let area = buf.area;
    for (i, (shown, full)) in cuts.iter().enumerate() {
        let ambiguous = cuts
            .iter()
            .enumerate()
            .any(|(j, (s, fl))| j != i && s == shown && fl != full);
        if ambiguous {
            continue;
        }
        let want: Vec<String> = shown.chars().map(String::from).collect();
        let w = width(shown) as u16;
        for y in area.top()..area.bottom() {
            // Cells left to right, skipping the blank halves of wide chars.
            let row: Vec<(u16, &str)> = (area.left()..area.right())
                .filter_map(|x| buf.cell((x, y)).map(|c| (x, c.symbol())))
                .filter(|(_, s)| !s.is_empty())
                .collect();
            if row.len() < want.len() {
                continue;
            }
            for start in 0..=row.len() - want.len() {
                if !want.iter().zip(&row[start..]).all(|(a, (_, b))| a == b) {
                    continue;
                }
                let r = Rect::new(row[start].0, y, w, 1);
                let at = Position::new(r.x, r.y);
                let covered = out.tips.iter().any(|(t, _)| t.contains(at));
                let behind_modal = out
                    .hits
                    .iter()
                    .rev()
                    .find(|(h, _)| h.contains(at))
                    .is_some_and(|(_, h)| matches!(h, Hit::Dismiss));
                if !covered && !behind_modal {
                    out.tips.push((r, Tip::new(full.clone())));
                }
            }
        }
    }
}

/// The tooltip of whatever the mouse rests on, once it has rested long enough.
/// Drawn last, over everything.
fn draw_tooltip(f: &mut Frame, app: &App, out: &Drawn) {
    let Some(at) = app.mouse.hover else { return };
    if app.mouse.tip_hidden || app.now_ms.saturating_sub(app.mouse.hover_ms) < crate::tooltip::DELAY_MS {
        return;
    }
    let Some((_, tip)) = out.tips.iter().rev().find(|(r, _)| r.contains(at)) else {
        return;
    };
    let t = Tooltip::new(tip);
    let r = t.area(at, f.area());
    f.render_widget(t, r);
}

/// Drops the tooltips under `r`: something was drawn over them.
pub(crate) fn occlude(out: &mut Drawn, r: Rect) {
    out.tips.retain(|(t, _)| !t.intersects(r));
}

/// Registers a tooltip for `r` when there is one.
pub(crate) fn tip(out: &mut Drawn, r: Rect, t: Option<Tip>) {
    if let Some(t) = t
        && !r.is_empty()
    {
        out.tips.push((r, t));
    }
}

/// Highlights whatever a click would act on under the mouse (bold, green text),
/// so it's clear the UI takes the mouse. The runtime also turns the pointer
/// into a hand, or a resize arrow over a divider (hovered or dragged).
fn draw_hover(f: &mut Frame, app: &App, out: &mut Drawn) {
    hover_panel(f, app, out);
    let hit = app.mouse.hover.and_then(|p| {
        out.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(p))
            .filter(|(_, h)| h.clickable())
            .map(|(r, h)| (*r, *h))
    });
    let divider = match (app.mouse.dragging, hit) {
        (Some(id), _) => {
            let s = app.panes.get(id);
            s.dragging().and_then(|p| s.divider(p)).map(|r| (r, id))
        }
        (None, Some((r, Hit::Divider(id, _)))) => Some((r, id)),
        _ => None,
    };
    if let Some((r, id)) = divider {
        crate::split::paint_divider(f.buffer_mut(), r, BOTTLE);
        out.pointer = match app.panes.get(id).dir() {
            ratatui::layout::Direction::Horizontal => Pointer::ColResize,
            ratatui::layout::Direction::Vertical => Pointer::RowResize,
        };
        return;
    }
    out.pointer = if hit.is_some() {
        Pointer::Hand
    } else {
        Pointer::Default
    };
    let Some((r, _)) = hit else { return };
    let buf = f.buffer_mut();
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.modifier.insert(Modifier::BOLD);
                // On a filled cell (the selected row) green text would vanish.
                if c.bg == ratatui::style::Color::Reset {
                    c.fg = SAGE;
                }
            }
        }
    }
}

/// Lights up the border of the panel under the mouse (SAGE, softer than the
/// BOTTLE of focused modals). Only plain border cells change, not titles.
fn hover_panel(f: &mut Frame, app: &App, out: &Drawn) {
    if app.modal.is_some() || app.mouse.dragging.is_some() {
        return;
    }
    let Some(p) = app.mouse.hover else { return };
    let Some(r) = out.panels.iter().rev().find(|r| r.contains(p)).copied() else {
        return;
    };
    let buf = f.buffer_mut();
    let edge = |x: u16, y: u16| x == r.left() || x + 1 == r.right() || y == r.top() || y + 1 == r.bottom();
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if !edge(x, y) {
                continue;
            }
            if let Some(c) = buf.cell_mut((x, y))
                && c.fg == LINE
                && "─│╭╮╰╯".contains(c.symbol())
            {
                c.fg = SAGE;
            }
        }
    }
}

// ---- header ------------------------------------------------------------

fn draw_header(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, tabs: bool) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border())
        .title(Line::from(
            [
                vec![Span::raw(" ")],
                crate::theme::wordmark(),
                vec![Span::raw(" ")],
            ]
            .concat(),
        ));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    if tabs {
        draw_tabs(
            f,
            app,
            out,
            Rect::new(area.x + 12, area.y, area.width.saturating_sub(14), 1),
        );
    }

    let Some(repo) = app.repo() else {
        put(
            f,
            row(inner, 0),
            Line::from(Span::styled("no repository", muted())),
        );
        return;
    };
    let data = app.current();

    // Row 1: repo and clone counts.
    let right = match &data {
        Some(d) => {
            let busy = app.running().filter(|j| j.repo == repo.root).count();
            let mut s = format!(
                "{} clone{} · {} mounted",
                d.status.clones,
                plural(d.status.clones),
                d.status.mounted
            );
            if busy > 0 {
                s = format!("{busy} running · {s}");
            }
            s
        }
        None => String::new(),
    };
    let rw = width(&right) as u16;
    let left_w = inner.width.saturating_sub(rw + 2) as usize;
    let root = fmt::tilde(&repo.root);
    let (name, name_tip) = cut(&repo.name, left_w);
    let (path, path_tip) = cut_left(&root, left_w.saturating_sub(width(&name) + 2));
    let mut tips = SpanTips::default();
    tips.add(0, 0, name_tip);
    tips.add(0, 2, path_tip);
    let line = Line::from(vec![
        Span::styled(name, bold()),
        Span::raw("  "),
        Span::styled(path, muted()),
    ]);
    tips.place(std::slice::from_ref(&line), row(inner, 0), 0, &mut out.tips);
    put(f, row(inner, 0), line);
    if rw > 0 && inner.width > rw {
        put(
            f,
            Rect::new(inner.right() - rw, inner.y, rw, 1),
            Line::from(Span::styled(right, muted())),
        );
    }

    // Row 2: the golden image.
    let (line, tips) = golden_line(app, data, inner.width as usize);
    tips.place(std::slice::from_ref(&line), row(inner, 1), 0, &mut out.tips);
    put(f, row(inner, 1), line);
}

/// The header's golden-image line, with tooltips for its terse parts.
fn golden_line<'a>(app: &App, data: Option<&RepoData>, w: usize) -> (Line<'a>, SpanTips) {
    let mut tips = SpanTips::default();
    let label = Span::styled("golden  ", muted());
    if let Some(j) = app.golden_job() {
        let step = j
            .current_step()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "starting".into());
        let verb = if matches!(j.task, Task::Init) {
            "building"
        } else {
            "refreshing"
        };
        let (step, step_tip) = cut(&step, w.saturating_sub(45).max(8));
        tips.add(0, 2, step_tip.map(|t| t.note("l to watch")));
        let line = Line::from(vec![
            label,
            Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
            Span::styled(format!("{verb} · {step}"), bold()),
            Span::styled(
                format!(" · {} · l to watch", fmt::secs(j.elapsed_ms(app.now_ms) as f64)),
                muted(),
            ),
        ]);
        return (line, tips);
    }
    if let Some(p) = app.background_build() {
        let verb = if data.is_some_and(|d| d.status.golden.is_none()) {
            "building"
        } else {
            "refreshing"
        };
        let (step, _) = cut(&build_step(p), w.saturating_sub(60).max(8));
        let elapsed = p
            .step_since
            .or(p.since)
            .map(|at| clove_core::util::human_age(app.now_unix.saturating_sub(at)));
        let tail = match (p.cancelling, elapsed) {
            (true, _) => " · cancelling…".to_string(),
            (false, Some(e)) => format!(" · {e} · l to watch · x cancels"),
            (false, None) => " · l to watch · x cancels".to_string(),
        };
        tips.add(
            0,
            2,
            Some(
                Tip::new(format!("{}.", p.describe()))
                    .note("clones keep coming from the current image; a cancel leaves it as it is"),
            ),
        );
        let line = Line::from(vec![
            label,
            Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
            Span::styled(format!("{verb} in the background · {step}"), bold()),
            Span::styled(tail, muted()),
        ]);
        return (line, tips);
    }
    if let Some(e) = app.current_error() {
        let (shown, t) = cut(&format!("✗ {e}"), w.saturating_sub(8));
        tips.add(0, 1, t);
        return (Line::from(vec![label, Span::styled(shown, fg(RED))]), tips);
    }
    let Some(d) = data else {
        let line = Line::from(vec![
            label,
            Span::styled(format!("{} loading", spinner(app.now_ms)), muted()),
        ]);
        return (line, tips);
    };
    let Some(g) = &d.status.golden else {
        let line = Line::from(vec![
            label,
            Span::styled("○ not built yet", fg(AMBER)),
            Span::styled(" · press ", muted()),
            Span::styled("i", key()),
            Span::styled(" to build it", muted()),
        ]);
        tips.add(
            0,
            1,
            Some(Tip::new(
                "No golden image: the checkout with deps warmed that every clone copies.",
            )),
        );
        return (line, tips);
    };
    let sep = || Span::styled(" · ", muted());
    let mut spans = vec![
        label,
        Span::styled("● ", fg(SAGE)),
        Span::styled(format!("gen {}", g.meta.generation), bold()),
        sep(),
        Span::styled(fmt::short_commit(&g.meta.commit), fg(PLUM)),
        sep(),
        Span::raw(format!("{} old", fmt::age(g.age_secs))),
        sep(),
    ];
    tips.add(
        0,
        2,
        Some(Tip::new(format!(
            "Golden image generation {}: new clones copy it.",
            g.meta.generation
        ))),
    );
    tips.add(
        0,
        4,
        Some(Tip::new(g.meta.commit.clone()).note(format!("the {} commit it was built from", g.meta.base))),
    );
    // Long form when it fits, else drop the base name.
    let long = w >= 70 + g.meta.base.len();
    let base = if long {
        format!(" {}", g.meta.base)
    } else {
        String::new()
    };
    let behind_tip = match g.behind {
        Some(0) => Tip::new(format!("Up to date with {}.", g.meta.base)),
        Some(n) => Tip::new(format!(
            "{} has {n} commit{} the golden image lacks.",
            g.meta.base,
            plural(n)
        ))
        .note("r refreshes it"),
        None => Tip::new(format!("Unknown: {} could not be compared.", g.meta.base)),
    };
    tips.add(0, spans.len(), Some(behind_tip));
    match g.behind {
        Some(0) if long => spans.push(Span::styled(format!("✓ up to date with{base}"), fg(SAGE))),
        Some(0) => spans.push(Span::styled("✓ current", fg(SAGE))),
        Some(n) => spans.push(Span::styled(format!("↓{n} behind{base}"), fg(AMBER))),
        None => spans.push(Span::styled("? behind", muted())),
    }
    spans.push(sep());
    tips.add(
        0,
        spans.len(),
        Some(Tip::new(
            "Size of the golden image on disk; clones share its blocks.",
        )),
    );
    spans.push(Span::raw(fmt::bytes(g.image_bytes)));
    if g.meta.dirty {
        spans.push(sep());
        tips.add(
            0,
            spans.len(),
            Some(Tip::new(
                "Warm steps left tracked files modified; clones inherit the changes.",
            )),
        );
        spans.push(Span::styled("dirty warm", fg(AMBER)));
    }
    if !g.meta.failed_steps.is_empty() {
        spans.push(sep());
        tips.add(
            0,
            spans.len(),
            Some(Tip::new(format!(
                "Built without {}: their warm failed. Clones lack their dependencies; see clove doctor.",
                g.meta.failed_steps.join(", ")
            ))),
        );
        spans.push(Span::styled(
            format!("{} warm failed", g.meta.failed_steps.len()),
            fg(AMBER),
        ));
    }
    (Line::from(spans), tips)
}

/// Where another process's golden build is: `at/of · step`.
fn build_step(p: &clove_core::RefreshProgress) -> String {
    let step = p.step.as_deref().unwrap_or("starting");
    match p.position() {
        Some((at, of)) => format!("{at}/{of} · {step}"),
        None => step.to_string(),
    }
}

fn draw_tabs(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) {
    if app.repos.len() < 2 || area.width < 8 {
        return;
    }
    let labels: Vec<String> = app
        .repos
        .iter()
        .map(|r| format!(" {} ", trunc(&r.name, 18)))
        .collect();
    let total: usize = labels.iter().map(|l| width(l) + 1).sum::<usize>() + 1;
    if total as u16 <= area.width {
        let mut x = area.right() - total as u16;
        put(
            f,
            Rect::new(x, area.y, 1, 1),
            Line::from(Span::styled(" ", border())),
        );
        x += 1;
        for (i, l) in labels.iter().enumerate() {
            let w = width(l) as u16;
            let style = if i == app.repo_idx { selected() } else { muted() };
            let r = Rect::new(x, area.y, w, 1);
            put(f, r, Line::from(Span::styled(l.clone(), style)));
            out.hits.push((r, Hit::Repo(i)));
            let name = &app.repos[i].name;
            let t = (width(name) > 18).then(|| Tip::new(name.clone()));
            tip(out, r, t);
            put(f, Rect::new(x + w, area.y, 1, 1), Line::from(" "));
            x += w + 1;
        }
    } else {
        // Too many to show: ‹ current n/m ›
        let cur = &labels[app.repo_idx];
        let s = format!(" ‹{cur}{}/{}› ", app.repo_idx + 1, app.repos.len());
        let w = width(&s) as u16;
        if w <= area.width {
            let r = Rect::new(area.right() - w, area.y, w, 1);
            put(f, r, Line::from(Span::styled(s, fg(BOTTLE))));
            out.hits.push((r, Hit::Key(KeyCode::Tab, KeyModifiers::NONE)));
        }
    }
}

// ---- sidebar -----------------------------------------------------------

pub const SIDEBAR_MIN_WIDTH: u16 = 100;

/// Every repo with its clone count and golden state, then the global tools.
fn draw_sidebar(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) {
    let block = panel(vec![Span::styled("repos", title())], false);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    if inner.height < 4 {
        return;
    }
    let tools: Vec<(char, &str, Line)> = {
        let prunable = app.current().map_or(0, |d| d.summary.prunable);
        let svc = match app.service {
            Some(true) => Span::styled("● on", fg(SAGE)),
            Some(false) => Span::styled("○ off", muted()),
            None => Span::styled("", muted()),
        };
        let tips = app.setup_report().map_or(0, |r| r.suggestions.len());
        let mut v = vec![
            ('s', "settings", Line::from("")),
            (
                'g',
                "cleanup",
                Line::from(if prunable > 0 {
                    Span::styled(format!("{prunable} merged"), fg(SAGE))
                } else {
                    Span::raw("")
                }),
            ),
            ('D', "doctor", Line::from("")),
            ('S', "service", Line::from(svc)),
        ];
        // Only when there is something to see, so the sidebar stays short.
        if tips > 0 {
            v.insert(
                3,
                (
                    'I',
                    "setup",
                    Line::from(Span::styled(
                        format!("{tips} suggestion{}", plural(tips)),
                        fg(AMBER),
                    )),
                ),
            );
        }
        v
    };
    let tools_h = tools.len() as u16 + 1;
    // One row under the repos for "+ add repo".
    let list_h = inner.height.saturating_sub(tools_h + 1);
    let w = inner.width as usize;
    let repos = &app.repos;
    // A heading where each repo group starts; ungrouped repos come first, bare.
    let mut lines: Vec<Result<usize, &str>> = vec![];
    for (i, r) in repos.iter().enumerate() {
        if let Some(g) = &r.group
            && (i == 0 || repos[i - 1].group.as_ref() != Some(g))
        {
            lines.push(Err(g));
        }
        lines.push(Ok(i));
    }
    for (y, line) in lines.iter().enumerate().take(list_h as usize) {
        let rr = row(inner, y as u16);
        let i = match line {
            Ok(i) => *i,
            Err(g) => {
                let n = repos.iter().filter(|r| r.group.as_deref() == Some(*g)).count();
                let (name, name_tip) = cut(g, w.saturating_sub(n.to_string().len() + 2));
                tip(
                    out,
                    Rect::new(rr.x, rr.y, width(&name) as u16, 1).intersection(rr),
                    name_tip,
                );
                put(
                    f,
                    rr,
                    Line::from(vec![
                        Span::styled(name, title()),
                        Span::raw(" "),
                        Span::styled(n.to_string(), muted()),
                    ]),
                );
                continue;
            }
        };
        let r = &repos[i];
        let current = i == app.repo_idx;
        let busy = app.running().any(|j| j.repo == r.root);
        let (state, state_style) = match &r.summary {
            _ if busy => (spinner(app.now_ms).to_string(), fg(BOTTLE)),
            None => (String::new(), muted()),
            Some(s) if s.generation.is_none() && s.refreshing => {
                (spinner(app.now_ms).to_string(), fg(BOTTLE))
            }
            Some(s) if s.generation.is_none() => ("set up".into(), fg(AMBER)),
            Some(s) if s.refreshing => (format!("{} {}", spinner(app.now_ms), s.clones), fg(BOTTLE)),
            Some(s) if s.stale => (format!("{} ●", s.clones), fg(AMBER)),
            Some(s) => (format!("{} ●", s.clones), fg(SAGE)),
        };
        let state_tip = match &r.summary {
            _ if busy => Some(Tip::new("An operation is running in this repo.")),
            None => None,
            Some(s) if s.generation.is_none() && s.refreshing => {
                Some(Tip::new("No golden image yet: one is building."))
            }
            Some(s) if s.generation.is_none() => Some(Tip::new("No golden image yet: i builds it.")),
            Some(s) => {
                let clones = format!("{} clone{}", s.clones, plural(s.clones));
                Some(Tip::new(if s.refreshing {
                    format!("{clones} · golden image refreshing")
                } else if s.stale {
                    format!("{clones} · golden image stale: r refreshes it")
                } else {
                    format!("{clones} · golden image fresh")
                }))
            }
        };
        let sw = width(&state);
        let name_w = w.saturating_sub(sw + 3);
        let (name, name_tip) = cut(&r.name, name_w);
        let name_tip = name_tip.map(|t| t.note(fmt::tilde(&r.root)));
        tip(
            out,
            Rect::new(rr.x + 2, rr.y, width(&name) as u16, 1).intersection(rr),
            name_tip,
        );
        tip(
            out,
            Rect::new(rr.x + 3 + name_w as u16, rr.y, sw as u16, 1).intersection(rr),
            state_tip,
        );
        let mut spans = vec![
            Span::styled(if current { "▌" } else { " " }, fg(BOTTLE)),
            Span::raw(" "),
            Span::styled(pad(&name, name_w), if current { bold() } else { Style::new() }),
            Span::raw(" "),
        ];
        // The count stays plain; only the dot carries the state colour.
        match state.rsplit_once(' ') {
            Some((n, dot)) if dot == "●" => {
                spans.push(Span::styled(format!("{n} "), muted()));
                spans.push(Span::styled(dot.to_string(), state_style));
            }
            _ => spans.push(Span::styled(state, state_style)),
        }
        put(f, rr, Line::from(spans));
        if current {
            f.buffer_mut()
                .set_style(rr, Style::new().add_modifier(Modifier::BOLD));
        }
        out.hits.push((rr, Hit::Repo(i)));
    }
    if lines.len() > list_h as usize {
        let hidden = lines[list_h.saturating_sub(1) as usize..]
            .iter()
            .filter(|l| l.is_ok())
            .count();
        put(
            f,
            row(inner, list_h.saturating_sub(1)),
            Line::from(Span::styled(format!("  +{hidden} more · tab"), muted())),
        );
    }
    let add = row(inner, (lines.len() as u16).min(list_h));
    put(
        f,
        add,
        Line::from(vec![Span::styled("+ ", key()), Span::styled("add repo", muted())]),
    );
    out.hits.push((add, key_hit('A')));
    let top = inner.y + inner.height - tools.len() as u16;
    put(
        f,
        Rect::new(inner.x, top - 1, inner.width, 1),
        Line::from(Span::styled("─".repeat(w), border())),
    );
    for (i, (k, label, right)) in tools.into_iter().enumerate() {
        let r = Rect::new(inner.x, top + i as u16, inner.width, 1);
        put(
            f,
            r,
            Line::from(vec![
                Span::styled(format!("{k} "), key()),
                Span::styled(label.to_string(), muted()),
            ]),
        );
        let rw = line_width(&right) as u16;
        if rw > 0 && rw < inner.width {
            let rr = Rect::new(inner.right() - rw, r.y, rw, 1);
            put(f, rr, right);
            let t = match (k, app.service) {
                ('g', _) => Some(Tip::new("Clones whose PR is merged: cleanup removes them.")),
                ('I', _) => Some(Tip::new(
                    "Installs, builds or codegen agents ran by hand in 2 clones or more: steps the golden image could run.",
                )),
                ('S', Some(true)) => Some(Tip::new(
                    "Background service on: refreshes stale images when you pull, remounts clones at login.",
                )),
                ('S', Some(false)) => {
                    Some(Tip::new("Background service off.").note("s, then S, turns it on"))
                }
                _ => None,
            };
            tip(out, rr, t);
        }
        // The service row opens settings, where S toggles it with context.
        let k = if k == 'S' { 's' } else { k };
        out.hits.push((r, key_hit(k)));
    }
}

// ---- body --------------------------------------------------------------

/// Sidebar | clone list | detail, where [`layout`] put them.
fn draw_body(f: &mut Frame, app: &App, out: &mut Drawn, s: &Screen) {
    if let Some(r) = s.sidebar {
        draw_sidebar(f, app, out, r);
    }
    match s.worktrees {
        Some(w) => {
            draw_list(f, app, out, s.clones, false);
            draw_worktrees(f, app, out, w);
        }
        None => draw_list(f, app, out, s.clones, true),
    }
    if let Some(d) = s.detail {
        draw_detail(f, app, out, d);
        out.panels.push(d);
    }
    if let Some(r) = s.sidebar {
        out.panels.push(r);
    }
    out.hits.extend(s.dividers.iter().copied());
}

/// The clone list. With `inline_wts`, plain worktrees follow the clones under
/// a heading; otherwise `draw_worktrees` shows them in their own panel.
fn draw_list(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, inline_wts: bool) {
    let total = app.current().map(|d| d.clones.len()).unwrap_or(0);
    let total_wt = if inline_wts {
        app.current().map(|d| d.worktrees.len()).unwrap_or(0)
    } else {
        0
    };
    let vis_len = app.visible().len();
    let mut t = vec![Span::styled("clones", title())];
    if app.current().is_some() {
        let count = if app.list.filter.is_empty() {
            format!(" {total}")
        } else {
            format!(" {vis_len}/{total}")
        };
        t.push(Span::styled(count, muted()));
        if total_wt > 0 {
            t.push(Span::styled(
                format!(" · {total_wt} git worktree{}", plural(total_wt)),
                muted(),
            ));
        }
    }
    if !app.list.marks.is_empty() {
        t.push(Span::styled(
            format!(" · {} marked", app.list.marks.len()),
            fg(AMBER),
        ));
    }
    if app.list.filtering || !app.list.filter.is_empty() {
        t.push(Span::styled("  /", key()));
        t.push(Span::styled(app.list.filter.clone(), bold()));
        if app.list.filtering {
            t.push(Span::styled("▏", fg(BOTTLE)));
        }
    }
    let block = panel(t, false);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    out.panels.push(area);
    out.hits.push((inner, Hit::ScrollList));

    if app.repo().is_none() {
        let mut lines = vec![
            Line::from(Span::styled("◆", fg(BOTTLE))),
            Line::from(Span::styled("no repos yet", bold())),
            Line::from(""),
            Line::from(vec![
                Span::styled("A", key()),
                Span::styled(
                    " adds one: pick a git repo, see what clove will do, build it",
                    muted(),
                ),
            ]),
        ];
        if let Some(n) = &app.notice {
            for l in fmt::wrap(n, inner.width.saturating_sub(4) as usize) {
                lines.push(Line::from(Span::styled(l, muted())));
            }
        }
        empty_state(f, inner, lines);
        return;
    }
    if let (Some(e), None) = (app.current_error(), app.current()) {
        let mut lines = vec![Line::from(Span::styled("✗ could not read this repo", fg(RED)))];
        for l in fmt::wrap(e, inner.width.saturating_sub(4) as usize) {
            lines.push(Line::from(Span::styled(l, muted())));
        }
        empty_state(f, inner, lines);
        return;
    }
    let Some(data) = app.current() else {
        empty_state(
            f,
            inner,
            vec![Line::from(Span::styled(
                format!("{} loading", spinner(app.now_ms)),
                muted(),
            ))],
        );
        return;
    };
    if data.status.golden.is_none() && total == 0 {
        let mut lines = vec![
            Line::from(Span::styled("◆", fg(BOTTLE))),
            Line::from(Span::styled(
                format!("{} has no golden image yet", data.status.name),
                bold(),
            )),
            Line::from(""),
        ];
        if app.golden_job().is_some() {
            lines.push(Line::from(vec![
                Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
                Span::styled("building it now · ", muted()),
                Span::styled("l", key()),
                Span::styled(" to watch", muted()),
            ]));
        } else if let Some(p) = app.background_build() {
            let who = match (p.command.is_empty(), p.pid) {
                (true, _) => "another clove".to_string(),
                (false, 0) => format!("`{}`", p.command),
                (false, pid) => format!("`{}` (pid {pid})", p.command),
            };
            lines.push(Line::from(vec![
                Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
                Span::styled("building it in the background · ", muted()),
                Span::raw(build_step(p)),
            ]));
            lines.push(Line::from(Span::styled(format!("started by {who}"), muted())));
        } else {
            lines.push(Line::from(vec![
                Span::styled("press ", muted()),
                Span::styled("i", key()),
                Span::styled(" to build it: a checkout of ", muted()),
                Span::raw(data.status.base.clone()),
                Span::styled(" with deps warmed", muted()),
            ]));
            lines.push(Line::from(Span::styled(
                "slow once, then every new clone takes about a second",
                muted(),
            )));
        }
        empty_state(f, inner, lines);
        return;
    }
    if total == 0 && total_wt == 0 {
        empty_state(
            f,
            inner,
            vec![
                Line::from(Span::styled("◆", fg(BOTTLE))),
                Line::from(Span::styled("no clones yet", bold())),
                Line::from(""),
                Line::from(vec![
                    Span::styled("n", key()),
                    Span::styled(" makes one in about a second, deps and dev env included", muted()),
                ]),
            ],
        );
        return;
    }
    let clones = app.visible();
    let all_wts = app.visible_worktrees();
    let tree = tree_marks(app);
    // Columns line up across both panels.
    let cols = list_columns(&clones, &all_wts, &tree, inner.width as usize);
    let wts = if inline_wts { all_wts } else { vec![] };
    if !inline_wts && clones.is_empty() {
        let msg = if app.list.filter.is_empty() {
            vec![
                Span::styled("no clones yet · ", muted()),
                Span::styled("n", key()),
                Span::styled(" makes one · ", muted()),
                Span::styled("c", key()),
                Span::styled(" turns a worktree below into one", muted()),
            ]
        } else {
            vec![
                Span::styled("no clone matches ", muted()),
                Span::styled(format!("/{}", app.list.filter), bold()),
            ]
        };
        empty_state(f, inner, vec![Line::from(msg)]);
        return;
    }
    if clones.is_empty() && wts.is_empty() {
        empty_state(
            f,
            inner,
            vec![Line::from(vec![
                Span::styled("no clone matches ", muted()),
                Span::styled(format!("/{}", app.list.filter), bold()),
            ])],
        );
        return;
    }
    draw_table(f, app, out, area, inner, &clones, &wts, &tree, cols);
}

/// Per listed clone, the heading before it when it starts a group's section:
/// (group, colour, clones listed in it). Empty when no clone has a group.
/// A fork lists under its parent, so a section follows its roots' groups.
#[allow(clippy::type_complexity)]
fn group_heads(app: &App) -> Vec<Option<(Option<String>, Color, usize)>> {
    let Some(d) = app.current() else { return vec![] };
    if d.clones.iter().all(|c| c.group.is_none()) {
        return vec![];
    }
    let rows = app.tree();
    let mut sect: Vec<Option<String>> = vec![];
    let mut cur = None;
    for r in &rows {
        if r.depth == 0 {
            cur = r.clone.group.clone();
        }
        sect.push(cur.clone());
    }
    let mut out = vec![];
    for (i, s) in sect.iter().enumerate() {
        if i > 0 && sect[i - 1] == *s {
            out.push(None);
            continue;
        }
        let n = sect[i..].iter().take_while(|x| *x == s).count();
        let color = match s {
            Some(g) => group_color(d.group_colors.get(g).map(String::as_str), g),
            None => MUTED,
        };
        out.push(Some((s.clone(), color, n)));
    }
    out
}

/// A group's colour for the terminal: the picked one, else the derived one.
pub fn group_color(picked: Option<&str>, name: &str) -> Color {
    let (r, g, b) = clove_core::groups::rgb(picked.unwrap_or(clove_core::groups::default_color(name)));
    Color::Rgb(r, g, b)
}

/// Where a clone sits in the fork tree: connectors before its name, and
/// `+N forks` after a folded parent's.
struct TreeMark {
    gutter: String,
    note: Option<String>,
}

impl TreeMark {
    fn note_text(&self) -> String {
        self.note.as_ref().map(|n| format!(" {n}")).unwrap_or_default()
    }
}

/// One per listed clone, or none when no clone here has a fork: the list
/// then looks as it always did.
fn tree_marks(app: &App) -> Vec<TreeMark> {
    if !app.has_forks() {
        return vec![];
    }
    // A fork filed apart from its top clone lists under it, so it says where it's filed.
    let mut top: Option<String> = None;
    app.tree()
        .iter()
        .map(|r| {
            if r.depth == 0 {
                top = r.clone.group.clone();
            }
            let apart = (r.depth > 0 && r.clone.group != top)
                .then(|| match &r.clone.group {
                    Some(g) => format!("in {g}"),
                    None => "no group".into(),
                })
                .filter(|_| top.is_some() || r.clone.group.is_some());
            let note = match (crate::lineage::folded_note(r), apart) {
                (Some(a), Some(b)) => Some(format!("{a} · {b}")),
                (a, b) => a.or(b),
            };
            TreeMark {
                gutter: r.gutter(),
                note,
            }
        })
        .collect()
}

/// Columns that line up across the clones and worktrees panels.
fn list_columns(clones: &[&CloneInfo], wts: &[&OtherWorktree], tree: &[TreeMark], w: usize) -> Cols {
    let extra = |i: usize| {
        tree.get(i)
            .map_or(0, |m| width(&m.gutter) + width(&m.note_text()))
    };
    let names = clones
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), extra(i)))
        .chain(wts.iter().map(|w| (w.name.as_str(), 0)));
    let branches = clones
        .iter()
        .map(|c| c.branch.as_deref())
        .chain(wts.iter().map(|w| w.branch.as_deref()));
    columns(names, branches, w)
}

/// A clone's name cell in the tree: (gutter, name, note) cut to `w` columns
/// together; the note goes first when they don't fit.
fn tree_name(m: &TreeMark, name: &str, w: usize) -> (String, String, String) {
    let gw = width(&m.gutter);
    let mut note = m.note_text();
    if gw + width(name) + width(&note) > w && gw + 4 + width(&note) > w {
        note.clear();
    }
    let room = w.saturating_sub(gw + width(&note));
    (m.gutter.clone(), trunc(name, room), note)
}

/// Plain git worktrees in their own panel under the clones. Selection runs on
/// from the last clone, so the same keys act on both.
fn draw_worktrees(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) {
    let clones = app.visible();
    let wts = app.visible_worktrees();
    let tree = tree_marks(app);
    let total = app.current().map(|d| d.worktrees.len()).unwrap_or(0);
    let count = if app.list.filter.is_empty() {
        format!(" {total}")
    } else {
        format!(" {}/{total}", wts.len())
    };
    let block = panel(
        vec![
            Span::styled("git worktrees", title()),
            Span::styled(count, muted()),
            Span::styled(" · not clones, ", muted()),
            Span::styled("c", key()),
            Span::styled(" makes one a clone", muted()),
        ],
        false,
    );
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    out.panels.push(area);
    out.hits.push((inner, Hit::ScrollList));
    let cols = list_columns(&clones, &wts, &tree, inner.width as usize);
    let mut head = format!(
        "  {}  {}  {}",
        pad("NAME", cols.name),
        pad("BRANCH", cols.branch),
        pad("STATE", cols.changes)
    );
    if cols.path > 0 {
        head.push_str(&" ".repeat(cols.age + cols.size + 4));
        head.push_str("  PATH");
    }
    put(
        f,
        row(inner, 0),
        Line::from(Span::styled(head, muted().add_modifier(Modifier::BOLD))),
    );
    let h = inner.height.saturating_sub(1) as usize;
    let n = clones.len();
    let len = wts.len();
    let mut scroll = app.list.wt_scroll;
    if let Some(sel) = app.list.selected.checked_sub(n).filter(|s| *s < len) {
        scroll.follow(sel, h, len);
    }
    scroll.clamp(h, len);
    let off = scroll.offset().min(len.saturating_sub(h));
    out.scrolled.worktrees = Some(scroll);
    for (i, w) in wts.iter().enumerate().skip(off).take(h) {
        let r = row(inner, 1 + (i - off) as u16);
        put(f, r, worktree_row(app, w, &cols));
        worktree_tips(out, w, &cols, r);
        if app.marked(&Mark::Worktree(w.path.clone())) {
            mark_gutter(f, r);
        }
        if n + i == app.list.selected {
            f.buffer_mut().set_style(r, selected());
        }
        out.hits.push((r, Hit::Row(n + i)));
    }
    let track = Rect::new(area.right() - 1, inner.y + 1, 1, h as u16);
    scrollbar(f, track, off, h, len);
}

/// One line of the list: a clone, the worktrees' heading (with a blank line
/// before it), or a plain worktree.
enum ListLine<'a> {
    Clone(usize, &'a CloneInfo),
    /// A group's heading: its name, colour and clone count; None for the ungrouped.
    Group(Option<String>, Color, usize),
    Gap,
    Heading,
    Worktree(usize, &'a OtherWorktree),
}

#[allow(clippy::too_many_arguments)]
fn draw_table(
    f: &mut Frame,
    app: &App,
    out: &mut Drawn,
    area: Rect,
    inner: Rect,
    clones: &[&CloneInfo],
    wts: &[&OtherWorktree],
    tree: &[TreeMark],
    cols: Cols,
) {
    let gap = "  ";
    let mut head = format!(
        "  {}{gap}{}{gap}{}{gap}{:>age$}{gap}{:>size$}",
        pad("NAME", cols.name),
        pad("BRANCH", cols.branch),
        pad("CHANGES", cols.changes),
        "AGE",
        "SIZE",
        age = cols.age,
        size = cols.size
    );
    if cols.path > 0 {
        head.push_str(gap);
        head.push_str("PATH");
    }
    put(
        f,
        row(inner, 0),
        Line::from(Span::styled(head, muted().add_modifier(Modifier::BOLD))),
    );

    let heads = group_heads(app);
    let mut lines: Vec<ListLine> = vec![];
    for (i, c) in clones.iter().enumerate() {
        if let Some(Some((g, color, n))) = heads.get(i) {
            lines.push(ListLine::Group(g.clone(), *color, *n));
        }
        lines.push(ListLine::Clone(i, c));
    }
    if !wts.is_empty() {
        if !clones.is_empty() {
            lines.push(ListLine::Gap);
        }
        lines.push(ListLine::Heading);
        let n = clones.len();
        lines.extend(wts.iter().enumerate().map(|(i, w)| ListLine::Worktree(n + i, w)));
    }
    let h = inner.height.saturating_sub(1) as usize;
    let len = lines.len();
    out.list_height = h;
    // The selection counts rows; the worktrees sit below a heading.
    let sel_line = lines
        .iter()
        .position(
            |l| matches!(l, ListLine::Clone(i, _) | ListLine::Worktree(i, _) if *i == app.list.selected),
        )
        .unwrap_or(0);
    // Keep the heading in view above the first worktree.
    let first_wt = clones.len() == app.list.selected && sel_line > 0;
    let mut scroll = app.list.scroll;
    scroll.follow(if first_wt { sel_line - 1 } else { sel_line }, h, len);
    scroll.follow(sel_line, h, len);
    scroll.clamp(h, len);
    let off = scroll.offset().min(len.saturating_sub(h));
    out.scrolled.list = Some(scroll);

    for (li, l) in lines.iter().enumerate().skip(off).take(h) {
        let r = row(inner, 1 + (li - off) as u16);
        let vi = match l {
            ListLine::Gap => continue,
            ListLine::Group(g, color, n) => {
                let (mark, name) = match g {
                    Some(g) => ("■ ", Span::styled(g.clone(), bold())),
                    None => ("□ ", Span::styled("no group", muted())),
                };
                put(
                    f,
                    r,
                    Line::from(vec![
                        Span::styled(mark, fg(*color)),
                        name,
                        Span::styled(format!("  {n}"), muted()),
                    ]),
                );
                continue;
            }
            ListLine::Heading => {
                put(
                    f,
                    r,
                    Line::from(vec![
                        Span::styled("  OTHER GIT WORKTREES", muted().add_modifier(Modifier::BOLD)),
                        Span::styled(
                            trunc(
                                "  not clones · c makes one a clone",
                                r.width.saturating_sub(22) as usize,
                            ),
                            muted(),
                        ),
                    ]),
                );
                continue;
            }
            ListLine::Clone(vi, c) => {
                let m = tree.get(*vi);
                put(f, r, clone_row(app, c, &cols, m));
                row_tips(app, out, c, &cols, r, m);
                if app.marked(&Mark::Clone(c.name.clone())) {
                    mark_gutter(f, r);
                }
                *vi
            }
            ListLine::Worktree(vi, w) => {
                put(f, r, worktree_row(app, w, &cols));
                worktree_tips(out, w, &cols, r);
                if app.marked(&Mark::Worktree(w.path.clone())) {
                    mark_gutter(f, r);
                }
                *vi
            }
        };
        if vi == app.list.selected {
            f.buffer_mut().set_style(r, selected());
        }
        out.hits.push((r, Hit::Row(vi)));
    }
    let track = Rect::new(area.right() - 1, inner.y + 1, 1, h as u16);
    scrollbar(f, track, off, h, len);
}

/// A row marked for removal: a check in the padding left of it.
fn mark_gutter(f: &mut Frame, r: Rect) {
    if r.x > 0 {
        f.buffer_mut()
            .set_string(r.x - 1, r.y, "✓", fg(AMBER).add_modifier(Modifier::BOLD));
    }
}

fn clone_row<'a>(app: &App, c: &CloneInfo, cols: &Cols, tree: Option<&TreeMark>) -> Line<'a> {
    let gap = || Span::raw("  ");
    let busy = app.busy(&c.name);
    let dot = match (busy, c.mounted) {
        (Some(_), _) => Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
        (None, true) if !c.failed_steps.is_empty() => Span::styled(in_use_dot(app, c), fg(AMBER)),
        (None, true) => Span::styled(in_use_dot(app, c), fg(SAGE)),
        (None, false) => Span::styled("○ ", muted()),
    };
    let name_style = if c.mounted { bold() } else { muted() };
    let branch = branch_cell(c.branch.as_deref(), c.head.as_deref(), cols.branch);
    let mut spans = vec![dot];
    match tree {
        None => spans.push(Span::styled(pad(&c.name, cols.name), name_style)),
        Some(m) => {
            let (gutter, name, note) = tree_name(m, &c.name, cols.name);
            let used = width(&gutter) + width(&name) + width(&note);
            spans.extend([
                Span::styled(gutter, border()),
                Span::styled(name, name_style),
                Span::styled(note, muted()),
                Span::raw(" ".repeat(cols.name.saturating_sub(used))),
            ]);
        }
    }
    spans.extend([gap(), branch, gap()]);
    spans.extend(changes(app, c, cols.changes));
    let age = fmt::age(app.now_unix.saturating_sub(c.created_at));
    spans.push(gap());
    spans.push(Span::styled(format!("{age:>w$}", w = cols.age), muted()));
    spans.push(gap());
    spans.push(Span::raw(format!(
        "{:>w$}",
        fmt::own_bytes(c.own_bytes),
        w = cols.size
    )));
    if cols.path > 0 {
        spans.push(gap());
        spans.push(Span::styled(trunc_left(&fmt::tilde(&c.path), cols.path), muted()));
    }
    Line::from(spans)
}

/// The BRANCH cell, padded to `w`: the branch, else the detached head.
fn branch_cell<'a>(branch: Option<&str>, head: Option<&str>, w: usize) -> Span<'a> {
    match (branch, head) {
        (Some(b), _) => Span::styled(pad(b, w), fg(PLUM)),
        (None, Some(h)) => Span::styled(pad(&format!("detached @{}", &h[..h.len().min(7)]), w), muted()),
        (None, None) => Span::styled(pad("detached", w), muted()),
    }
}

/// A mounted clone's dot: ◉ while processes use it.
fn in_use_dot(app: &App, c: &CloneInfo) -> &'static str {
    if app.busy_procs(&c.name).is_some_and(|p| !p.is_empty()) {
        "◉ "
    } else {
        "● "
    }
}

/// Tooltips over a clone row's cells: the full text of cut ones, and what
/// the dot and the CHANGES badges mean.
fn row_tips(app: &App, out: &mut Drawn, c: &CloneInfo, cols: &Cols, r: Rect, tree: Option<&TreeMark>) {
    let Cells {
        dot,
        name,
        branch,
        changes,
        size,
        path,
    } = cols.cells(r);

    let dot_tip = match (app.busy(&c.name), c.mounted) {
        (Some(j), _) => Tip::new(format!("{}…", j.verb())),
        (None, true) if !c.failed_steps.is_empty() => {
            Tip::new(format!("Mounted; setup {} failed.", c.failed_steps.join(", ")))
        }
        (None, true) => match app.busy_procs(&c.name).map_or(0, |p| p.len()) {
            0 => Tip::new("Mounted."),
            n => Tip::new(format!(
                "Mounted, in use by {n} process{}.",
                if n == 1 { "" } else { "es" }
            ))
            .note("p lists them"),
        },
        (None, false) => Tip::new("Not mounted: m mounts it."),
    };
    tip(out, dot, Some(dot_tip));
    match tree {
        None => tip(out, name, cut(&c.name, cols.name).1),
        Some(m) => {
            let (gutter, shown, note) = tree_name(m, &c.name, cols.name);
            let gw = width(&gutter) as u16;
            let at = Rect::new(name.x + gw, name.y, width(&shown) as u16, 1).intersection(name);
            let t = if !note.is_empty() {
                Some(Tip::new(format!("{}{note}", c.name)).note("→ unfolds them"))
            } else {
                (shown != c.name).then(|| Tip::new(c.name.clone()))
            };
            tip(out, at, t);
        }
    }
    if let Some(b) = &c.branch {
        tip(out, branch, cut(b, cols.branch).1);
    }
    let base = app.current().map(|d| d.status.base.clone()).unwrap_or_default();
    tip(out, changes, changes_tip(app, c, &base));
    tip(
        out,
        size,
        Some(
            Tip::new(match c.own_bytes {
                Some(b) => format!("{} of its own: what removing it frees.", fmt::bytes(b)),
                None => "What it holds of its own is being measured.".into(),
            })
            .note(format!(
                "the rest of its {} is shared with the golden image",
                fmt::bytes(c.image_bytes)
            )),
        ),
    );
    if cols.path > 0 {
        tip(out, path, cut_left(&fmt::tilde(&c.path), cols.path).1);
    }
}

/// What each part of the CHANGES cell says, one per line.
fn changes_tip(app: &App, c: &CloneInfo, base: &str) -> Option<Tip> {
    let mut out: Vec<String> = vec![];
    let pr = app.pr_of(&c.name);
    if let Some(pr) = pr
        && pr.state == clove_core::PrState::Merged
    {
        out.push(format!("merged: PR #{} is merged; g cleans it up", pr.number));
    }
    if app.busy(&c.name).is_some() {
        // The cell says what runs; nothing to add.
    } else if let Some(issue) = &c.issue {
        out.push(format!("{issue}: g finishes removing it"));
    } else if let Some(op) = c.operation {
        out.push(format!(
            "{}: stopped on conflicts; R resolves them with the resolver, or fix and git add them, then U continues, X aborts",
            op.word()
        ));
    } else if c.removing_when_free {
        out.push("removing when free: something still uses it; it goes once nothing does".into());
    } else if !c.mounted {
        out.push("unmounted: m mounts it".into());
    } else {
        match c.dirty {
            Some(true) => out.push("dirty: uncommitted changes".into()),
            Some(false) => out.push("clean: no uncommitted changes".into()),
            None => {}
        }
        if let Some(a) = c.ahead.filter(|a| *a > 0) {
            out.push(format!("↑{a}: commit{} not on {base}", plural(a)));
        }
        if let Some(b) = c.behind.filter(|b| *b > 0) {
            out.push(format!("↓{b}: commit{} on {base} it lacks", plural(b)));
        }
    }
    if let Some(pr) = pr
        && pr.state == clove_core::PrState::Open
    {
        match &pr.attention {
            Some(a) => out.push(format!("#{}!: PR needs attention: {}", pr.number, a.summary)),
            None => out.push(format!("#{}: open PR", pr.number)),
        }
    }
    if out.is_empty() {
        return None;
    }
    let mut t = Tip::new(out.join("\n"));
    if let Some(pr) = pr {
        t = t.note(pr.title.clone());
    }
    Some(t)
}

/// Tooltips over a plain worktree's row: what it is, and the full text of cut cells.
fn worktree_tips(out: &mut Drawn, w: &OtherWorktree, cols: &Cols, r: Rect) {
    let Cells {
        dot,
        name,
        branch,
        changes: state,
        path,
        ..
    } = cols.cells(r);
    let mut what = Tip::new("A plain git worktree, not a clone: c makes it one.");
    if let Some(b) = &w.blocker {
        what = what.note(b.clone());
    }
    tip(out, dot, Some(what));
    tip(out, name, cut(&w.name, cols.name).1);
    if let Some(b) = &w.branch {
        tip(out, branch, cut(b, cols.branch).1);
    }
    let mut lines: Vec<String> = vec![];
    if let Some(pr) = &w.pr {
        lines.push(format!(
            "PR #{} {}",
            pr.number,
            format!("{:?}", pr.state).to_lowercase()
        ));
    }
    if w.missing {
        lines.push("missing: its folder is gone; git worktree prune forgets it".into());
    }
    if w.locked {
        lines.push(match &w.lock_reason {
            Some(why) => format!("locked: {why}"),
            None => "locked".into(),
        });
    }
    match w.dirty {
        Some(true) => lines.push("dirty: uncommitted changes".into()),
        Some(false) if !w.missing => lines.push("clean: no uncommitted changes".into()),
        _ => {}
    }
    if let Some(n) = w.detached_commits.filter(|n| *n > 0) {
        lines.push(format!("{n} commit(s) on no branch: removing it would lose them"));
    }
    if !lines.is_empty() {
        tip(out, state, Some(Tip::new(lines.join("\n"))));
    }
    if cols.path > 0 {
        tip(out, path, cut_left(&fmt::tilde(&w.path), cols.path).1);
    }
}

/// A plain git worktree: no size or age (clove didn't make it), dimmer than clones.
fn worktree_row<'a>(app: &App, w: &OtherWorktree, cols: &Cols) -> Line<'a> {
    let gap = || Span::raw("  ");
    let busy = app.busy_worktree(&w.path);
    let dot = match busy {
        Some(_) => Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
        None => Span::styled("◇ ", muted()),
    };
    let branch = branch_cell(w.branch.as_deref(), w.head.as_deref(), cols.branch);
    let mut parts: Vec<(String, Style)> = vec![];
    if let Some(j) = busy {
        parts.push((format!("{}…", j.verb()), fg(BOTTLE)));
    } else {
        if w.missing {
            parts.push(("missing".into(), fg(AMBER)));
        }
        if w.locked {
            parts.push(("locked".into(), muted()));
        }
        if w.dirty == Some(true) {
            parts.push(("dirty".into(), fg(AMBER)));
        }
        if w.detached_commits.is_some_and(|n| n > 0) {
            parts.push(("orphans".into(), fg(AMBER)));
        }
        match w.pr.as_ref().map(|p| (&p.state, p.number)) {
            Some((clove_core::PrState::Merged, _)) => parts.insert(0, ("merged".into(), fg(SAGE))),
            Some((clove_core::PrState::Open, n)) => parts.push((format!("#{n}"), muted())),
            _ => {}
        }
        if parts.is_empty() {
            let s = if w.dirty.is_some() { "clean" } else { "·" };
            parts.push((s.into(), muted()));
        }
    }
    let mut spans = vec![
        dot,
        Span::styled(pad(&w.name, cols.name), Style::new()),
        gap(),
        branch,
        gap(),
    ];
    spans.extend(cell_parts(parts, cols.changes));
    spans.push(gap());
    spans.push(Span::raw(" ".repeat(cols.age)));
    spans.push(gap());
    spans.push(Span::raw(" ".repeat(cols.size)));
    if cols.path > 0 {
        spans.push(gap());
        spans.push(Span::styled(trunc_left(&fmt::tilde(&w.path), cols.path), muted()));
    }
    Line::from(spans)
}

/// Joins styled words into a cell `w` wide, cutting what doesn't fit.
fn cell_parts<'a>(parts: Vec<(String, Style)>, w: usize) -> Vec<Span<'a>> {
    let mut out = vec![];
    let mut used = 0;
    for (i, (s, st)) in parts.into_iter().enumerate() {
        let s = if i > 0 { format!(" {s}") } else { s };
        let room = w.saturating_sub(used);
        if room == 0 {
            break;
        }
        let s = trunc(&s, room);
        used += width(&s);
        out.push(Span::styled(s, st));
    }
    out.push(Span::raw(" ".repeat(w.saturating_sub(used))));
    out
}

/// The CHANGES cell, padded to `w`.
fn changes<'a>(app: &App, c: &CloneInfo, w: usize) -> Vec<Span<'a>> {
    let mut parts: Vec<(String, Style)> = vec![];
    if let Some(j) = app.busy(&c.name) {
        parts.push((format!("{}…", j.verb()), fg(BOTTLE)));
    } else {
        for p in c.state() {
            let style = match p {
                StatusPart::Issue(_) | StatusPart::Conflicts(_) | StatusPart::Dirty => fg(AMBER),
                StatusPart::Ahead(_) => fg(SAGE),
                _ => muted(),
            };
            parts.push((p.to_string(), style));
        }
    }
    // The last PR check: a merged clone says so first, an open PR goes last
    // unless it needs attention.
    if let Some(pr) = app.pr_of(&c.name) {
        match pr.state {
            clove_core::PrState::Merged => parts.insert(0, ("merged".into(), fg(SAGE))),
            // Needs attention: the number leads, red with a bang, so a narrow cell keeps it.
            clove_core::PrState::Open if pr.attention.is_some() => parts.insert(
                0,
                (format!("#{}!", pr.number), fg(RED).add_modifier(Modifier::BOLD)),
            ),
            clove_core::PrState::Open => parts.push((format!("#{}", pr.number), muted())),
            clove_core::PrState::Closed => {}
        }
    }
    cell_parts(parts, w)
}

/// Appends a TIMINGS header and one bar per step, scaled to the slowest; the
/// slowest bar takes the accent. Returns the step-name column width.
pub(crate) fn timing_lines(
    lines: &mut Vec<Line>,
    tips: &mut SpanTips,
    timings: &[clove_core::Timing],
    w: usize,
) -> usize {
    let total: f64 = timings.iter().map(|t| t.ms).sum();
    let head = "TIMINGS";
    let tot = fmt::secs(total);
    lines.push(Line::from(vec![
        Span::styled(head, muted().add_modifier(Modifier::BOLD)),
        Span::raw(" ".repeat(w.saturating_sub(head.len() + width(&tot)))),
        Span::styled(tot, bold()),
    ]));
    let max = timings.iter().map(|t| t.ms).fold(0.0, f64::max);
    let nw = timings
        .iter()
        .map(|t| width(&t.step))
        .max()
        .unwrap_or(4)
        .clamp(4, 16);
    let vw = 6;
    let bw = w.saturating_sub(nw + vw + 2);
    for t in timings {
        let frac = if max > 0.0 { t.ms / max } else { 0.0 };
        let b = fmt::bar(frac, bw);
        let style = if t.ms == max && timings.len() > 1 {
            fg(BOTTLE)
        } else {
            fg(SAGE)
        };
        let (name, name_tip) = cut(&t.step, nw);
        tips.add(lines.len(), 0, name_tip);
        lines.push(Line::from(vec![
            Span::styled(pad(&name, nw), muted()),
            Span::raw(" "),
            Span::styled(pad(&b, bw), style),
            Span::raw(" "),
            Span::raw(format!("{:>vw$}", fmt::secs(t.ms))),
        ]));
    }
    nw
}

/// With nothing selected, the detail pane describes the golden image.
fn draw_golden_detail(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) -> bool {
    let Some(d) = app.current() else {
        return false;
    };
    let Some(g) = d.status.golden.clone() else {
        return false;
    };
    let block = panel(
        vec![Span::styled(format!("golden gen {}", g.meta.generation), title())],
        false,
    );
    let inner = block.inner(area).inner(Margin::new(2, 1));
    f.render_widget(block, area);
    let w = inner.width as usize;
    let vw = w.saturating_sub(8);
    let mut tips = SpanTips::default();
    let (base, base_tip) = cut(&g.meta.base, vw);
    tips.add(0, 1, base_tip);
    tips.add(1, 1, Some(Tip::new(g.meta.commit.clone())));
    let mut lines = vec![
        kv("base", vec![Span::styled(base, fg(PLUM))]),
        kv(
            "commit",
            vec![Span::styled(fmt::short_commit(&g.meta.commit), muted())],
        ),
        kv(
            "built",
            vec![
                Span::raw(format!("{} ago", fmt::age(g.age_secs))),
                Span::styled(" · ", muted()),
                Span::raw(fmt::bytes(g.image_bytes)),
            ],
        ),
    ];
    if !g.meta.steps.is_empty() {
        let (warm, warm_tip) = cut(&g.meta.steps.join(", "), vw);
        tips.add(lines.len(), 1, warm_tip);
        lines.push(kv("warm", vec![Span::raw(warm)]));
    }
    if !g.meta.timings.is_empty() {
        lines.push(Line::from(""));
        timing_lines(&mut lines, &mut tips, &g.meta.timings, w);
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("n", key()),
        Span::styled(" clones it in about a second", muted()),
    ]));
    tips.place(&lines, inner, 0, &mut out.tips);
    f.render_widget(Paragraph::new(lines), inner);
    true
}

fn draw_worktree_detail(f: &mut Frame, app: &App, area: Rect, w: &OtherWorktree) {
    let block = panel(
        vec![
            Span::styled(w.name.clone(), title()),
            Span::styled(" · git worktree", muted()),
        ],
        false,
    );
    let inner = block.inner(area).inner(Margin::new(2, 1));
    f.render_widget(block, area);
    let iw = inner.width as usize;
    let vw = iw.saturating_sub(8);
    let sep = || Span::styled(" · ", muted());
    let mut lines = vec![];
    lines.push(kv(
        "branch",
        match &w.branch {
            Some(b) => vec![Span::styled(trunc(b, vw), fg(PLUM))],
            None => vec![Span::styled("detached", muted())],
        },
    ));
    if let Some(h) = &w.head {
        lines.push(kv("head", vec![Span::styled(fmt::short_commit(h), muted())]));
    }
    let mut status = if let Some(j) = app.busy_worktree(&w.path) {
        vec![Span::styled(
            format!("{} {}", spinner(app.now_ms), j.verb()),
            fg(BOTTLE),
        )]
    } else if w.missing {
        vec![Span::styled("folder is gone", fg(AMBER))]
    } else {
        match w.dirty {
            Some(true) => vec![Span::styled("dirty", fg(AMBER))],
            Some(false) => vec![Span::styled("clean", muted())],
            None => vec![Span::styled("·", muted())],
        }
    };
    if w.locked {
        status.extend([sep(), Span::styled("locked", muted())]);
    }
    if let Some(n) = w.detached_commits.filter(|n| *n > 0) {
        status.extend([
            sep(),
            Span::styled(format!("{n} commits on no branch"), fg(AMBER)),
        ]);
    }
    lines.push(kv("status", status));
    if let Some(r) = &w.lock_reason {
        lines.push(kv("lock", vec![Span::styled(trunc(r, vw), muted())]));
    }
    if let Some(p) = &w.pr {
        let (word, st) = match p.state {
            clove_core::PrState::Merged => ("merged", fg(SAGE)),
            clove_core::PrState::Open => ("open", Style::new()),
            clove_core::PrState::Closed => ("closed", muted()),
        };
        lines.push(kv("pr", vec![Span::styled(format!("#{} {word}", p.number), st)]));
    }
    lines.push(kv("path", vec![Span::raw(trunc_left(&fmt::tilde(&w.path), vw))]));
    lines.push(Line::from(""));
    for l in fmt::wrap(
        "a plain git worktree clove didn't make: no image, no warm deps",
        iw,
    ) {
        lines.push(Line::from(Span::styled(l, muted())));
    }
    lines.push(Line::from(vec![
        Span::styled("c", key()),
        Span::styled(" makes it a clone on its branch · ", muted()),
        Span::styled("d", key()),
        Span::styled(" removes it", muted()),
    ]));
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_detail(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) {
    if let Some(w) = app.selected_worktree() {
        draw_worktree_detail(f, app, area, w);
        return;
    }
    let Some(c) = app.selected_clone() else {
        if draw_golden_detail(f, app, out, area) {
            return;
        }
        let block = panel(vec![Span::styled("details", title())], false);
        let inner = block.inner(area);
        f.render_widget(block, area);
        empty_state(
            f,
            inner,
            vec![Line::from(Span::styled("select a clone", muted()))],
        );
        return;
    };
    // The title sits between the corners and its padding.
    let (name, name_tip) = cut(&c.name, area.width.saturating_sub(6) as usize);
    tip(
        out,
        Rect::new(area.x + 2, area.y, width(&name) as u16, 1).intersection(area),
        name_tip,
    );
    let block = panel(vec![Span::styled(name, title())], false);
    let inner = block.inner(area).inner(Margin::new(2, 1));
    f.render_widget(block, area);
    let w = inner.width as usize;
    let vw = w.saturating_sub(8);
    let sep = || Span::styled(" · ", muted());

    let mut lines = vec![];
    let mut tips = SpanTips::default();
    let mut branch = match &c.branch {
        Some(b) => {
            let (shown, t) = cut(b, vw);
            tips.add(0, 1, t);
            vec![Span::styled(shown, fg(PLUM))]
        }
        None => vec![Span::styled("detached", muted())],
    };
    if c.mounted {
        if let Some(a) = c.ahead.filter(|a| *a > 0) {
            branch.push(Span::styled(format!("  ↑{a}"), fg(SAGE)));
        }
        if let Some(b) = c.behind.filter(|b| *b > 0) {
            branch.push(Span::styled(format!("  ↓{b}"), muted()));
        }
    }
    lines.push(kv("branch", branch));
    if let Some(h) = &c.head {
        tips.add(lines.len(), 1, Some(Tip::new(h.clone())));
        lines.push(kv("head", vec![Span::styled(fmt::short_commit(h), muted())]));
    }
    if let Some(pr) = app
        .pr_of(&c.name)
        .filter(|p| p.state == clove_core::PrState::Open)
    {
        let num = format!("#{}", pr.number);
        let line = match &pr.attention {
            Some(a) => {
                let (shown, t) = cut(&a.summary, vw.saturating_sub(num.len() + 3));
                tips.add(lines.len(), 3, t);
                vec![
                    Span::styled(num, fg(RED).add_modifier(Modifier::BOLD)),
                    sep(),
                    Span::styled(shown, fg(RED)),
                ]
            }
            None => {
                let (shown, t) = cut(&pr.title, vw.saturating_sub(num.len() + 3));
                tips.add(lines.len(), 3, t);
                vec![Span::raw(num), sep(), Span::styled(shown, muted())]
            }
        };
        lines.push(kv("pr", line));
    }
    let mut status = if let Some(j) = app.busy(&c.name) {
        vec![Span::styled(
            format!("{} {}", spinner(app.now_ms), j.verb()),
            fg(BOTTLE),
        )]
    } else if c.mounted {
        let mut s = vec![Span::styled("● mounted", fg(SAGE))];
        match c.dirty {
            Some(true) => s.extend([sep(), Span::styled("dirty", fg(AMBER))]),
            Some(false) => s.extend([sep(), Span::styled("clean", muted())]),
            None => {}
        }
        s
    } else {
        vec![Span::styled("○ unmounted", muted())]
    };
    status.extend([sep(), Span::raw(fmt::own_bytes(c.own_bytes))]);
    lines.push(kv("status", status));
    let created = fmt::age(app.now_unix.saturating_sub(c.created_at));
    let mut golden = vec![
        Span::raw(format!("gen {}", c.golden_generation)),
        sep(),
        Span::styled(format!("{created} old"), muted()),
    ];
    if let Some(g) = app.current().and_then(|d| d.status.golden.as_ref())
        && g.meta.generation > c.golden_generation
    {
        golden.push(sep());
        tips.add(
            lines.len(),
            golden.len() + 1,
            Some(Tip::new(format!(
                "Made from golden gen {}; new clones start from gen {}.",
                c.golden_generation, g.meta.generation
            ))),
        );
        golden.push(Span::styled(
            format!("golden now {}", g.meta.generation),
            fg(AMBER),
        ));
    }
    lines.push(kv("from", golden));
    if let Some(o) = c.port_offset {
        tips.add(
            lines.len(),
            1,
            Some(Tip::new(format!(
                "CLOVE_PORT_OFFSET={o}: add it to your dev servers' ports so clones don't clash. `clove env {}` prints every CLOVE_ variable.",
                c.name
            ))),
        );
        lines.push(kv(
            "ports",
            vec![
                Span::raw(format!("+{o}")),
                sep(),
                Span::styled("CLOVE_PORT_OFFSET", muted()),
            ],
        ));
    }
    if let Some(id) = &c.id {
        tips.add(
            lines.len(),
            1,
            Some(Tip::new(format!(
                "CLOVE_ID={id}: unlike the name it survives renames and the trash, so name containers after it (docker compose -p clove-$CLOVE_ID)."
            ))),
        );
        lines.push(kv(
            "id",
            vec![Span::raw(id.clone()), sep(), Span::styled("CLOVE_ID", muted())],
        ));
    }
    if let Some(g) = &c.group {
        let color = group_color(
            app.current()
                .and_then(|d| d.group_colors.get(g))
                .map(String::as_str),
            g,
        );
        lines.push(kv(
            "group",
            vec![
                Span::styled("■ ", fg(color)),
                Span::raw(g.clone()),
                sep(),
                Span::styled("G moves it", muted()),
            ],
        ));
    }
    // Lineage and checkpoints, only when there are some.
    if let Some(p) = &c.forked_from {
        let (p, t) = cut(p, vw.saturating_sub(5));
        tips.add(lines.len(), 2, t);
        lines.push(kv("forked", vec![Span::styled("from ", muted()), Span::raw(p)]));
    }
    let forks = app.forks_of(&c.name).len();
    if forks > 0 {
        lines.push(kv(
            "forks",
            vec![Span::raw(format!("{forks} fork{}", plural(forks)))],
        ));
    }
    if c.checkpoints > 0 {
        let n = c.checkpoints;
        lines.push(kv(
            "saved",
            vec![
                Span::raw(format!("{n} checkpoint{}", plural(n))),
                sep(),
                Span::styled("b", key()),
                Span::styled(" rewinds", muted()),
            ],
        ));
    }
    let mut procs_key: Option<(usize, usize)> = None;
    if c.mounted
        && let Some(procs) = app.busy_procs(&c.name)
    {
        let helpers = app.procs_of(&c.name).map_or(0, |p| p.len()) - procs.len();
        let mut used = if procs.is_empty() {
            let mut v = vec![Span::styled("none", muted())];
            if helpers > 0 {
                v.extend([
                    sep(),
                    Span::styled(format!("{helpers} helper{}", plural(helpers)), muted()),
                ]);
            }
            v
        } else {
            // Program names, the first app, and the key that lists them.
            let mut names: Vec<&str> = vec![];
            for p in &procs {
                if !names.contains(&p.label.as_str()) {
                    names.push(&p.label);
                }
            }
            let app_name = procs.iter().find_map(|p| p.app.as_deref());
            let mut text = names.join(", ");
            if let Some(a) = app_name {
                text = format!("{text} in {a}");
            }
            let (shown, t) = cut(&text, vw.saturating_sub(10));
            tips.add(lines.len(), 1, t);
            let style = if c.removing_when_free {
                fg(AMBER)
            } else {
                Style::new()
            };
            vec![Span::styled(shown, style)]
        };
        // "p lists" (or stops), clickable, whenever there is anything to list.
        if procs.len() + helpers > 0 {
            used.push(sep());
            procs_key = Some((lines.len(), used.len() + 1));
            used.push(Span::styled("p", key()));
            let verb = if c.removing_when_free && !procs.is_empty() {
                " stops"
            } else {
                " lists"
            };
            used.push(Span::styled(verb, muted()));
        }
        // A removal waiting for them to exit says so in the label.
        let label = if c.removing_when_free && !procs.is_empty() {
            "held by"
        } else {
            "procs"
        };
        lines.push(kv(label, used));
    }
    // Agent sessions: what the clone is for, how many, and "J lists".
    let mut sessions_key: Option<(usize, usize)> = None;
    if let Some(list) = app.sessions_of(&c.name).filter(|l| !l.is_empty()) {
        let n = list.len();
        let mut v = vec![];
        if let Some(best) = clove_core::sessions::best_title(list) {
            let glyph = clove_core::sessions::source(&best.session.source).map_or("·", |s| s.glyph());
            // Room left after the glyph, " · ● N · J lists".
            let live = if list.iter().any(|l| l.session.live.is_some()) {
                2
            } else {
                0
            };
            let (shown, t) = cut(
                &best.session.title,
                vw.saturating_sub(15 + live + n.to_string().len()),
            );
            tips.add(lines.len(), 1, t);
            v.push(Span::styled(format!("{glyph} {shown}"), fg(PLUM)));
            v.push(sep());
        }
        if list.iter().any(|l| l.session.live.is_some()) {
            v.push(Span::styled("● ", fg(SAGE)));
        }
        v.push(Span::styled(format!("{n}"), muted()));
        v.push(sep());
        sessions_key = Some((lines.len(), v.len() + 1));
        v.push(Span::styled("J", key()));
        v.push(Span::styled(" lists", muted()));
        lines.push(kv("agents", v));
    }
    // A clone made with `new --path` sits where the tool that made it chose.
    let note = if c.placed { " (--path)" } else { "" };
    let (path, path_tip) = cut_left(&fmt::tilde(&c.path), vw.saturating_sub(note.len()));
    tips.add(lines.len(), 1, path_tip);
    lines.push(kv("path", vec![Span::raw(path), Span::styled(note, muted())]));

    if !c.timings.is_empty() || !c.failed_steps.is_empty() {
        lines.push(Line::from(""));
        let nw = timing_lines(&mut lines, &mut tips, &c.timings, w);
        for s in &c.failed_steps {
            let (step, step_tip) = cut(&format!("setup {s}"), nw);
            tips.add(lines.len(), 1, step_tip);
            lines.push(Line::from(vec![
                Span::styled("✗ ", fg(RED)),
                Span::styled(pad(&step, nw), fg(RED)),
                Span::styled(" failed", fg(RED)),
            ]));
            if let Some(d) = app.current() {
                let log = d.status.state.join("logs").join(format!("{}-{s}.log", c.name));
                let (shown, t) = cut_left(&fmt::tilde(&log), w.saturating_sub(2));
                tips.add(lines.len(), 1, t);
                lines.push(Line::from(vec![Span::raw("  "), Span::styled(shown, muted())]));
            }
        }
    }
    tips.place(&lines, inner, 0, &mut out.tips);
    // "p lists" and "J lists" are buttons: their key and verb spans.
    for (at, c) in [(procs_key, 'p'), (sessions_key, 'J')] {
        if let Some((li, si)) = at
            && let Some(line) = lines.get(li)
            && si + 1 < line.spans.len()
            && li < inner.height as usize
        {
            let x: usize = line.spans[..si].iter().map(|s| width(&s.content)).sum();
            let w = width(&line.spans[si].content) + width(&line.spans[si + 1].content);
            let r = Rect::new(inner.x + x as u16, inner.y + li as u16, w as u16, 1).intersection(inner);
            if !r.is_empty() {
                out.hits.push((r, key_hit(c)));
            }
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

// ---- footer ------------------------------------------------------------

/// The footer hints of the view showing now.
pub(crate) fn hints(app: &App) -> Vec<Hint> {
    match &app.modal {
        Some(Modal::New(_)) => new::hints(),
        Some(Modal::ResolveOffer(_)) => resolve::hints(),
        Some(Modal::AutostashOffer(_)) => crate::modals::autostash::hints(),
        Some(Modal::Fork(_)) => fork::hints(),
        Some(Modal::Rewind(v)) => rewind::hints(v),
        Some(Modal::Procs(v)) => procs::hints(v),
        Some(Modal::Sessions(_)) => sessions::hints(),
        Some(Modal::Adopt(a)) => adopt::hints(a),
        Some(Modal::Rename(f)) => rename::hints(f),
        Some(Modal::Close(f)) => close::hints(f),
        Some(Modal::Deinit(v)) => crate::modals::deinit::hints(v),
        Some(Modal::Remove(f)) => remove::hints(f),
        Some(Modal::Job(id)) => job::hints(app.job(*id)),
        Some(Modal::Background) => crate::modals::background::hints(),
        Some(Modal::Gc(g)) => gc::hints(g),
        Some(Modal::Diff(_)) => crate::diffview::hints(app.diff_prefs),
        Some(Modal::Doctor(_)) => doctor::hints(),
        Some(Modal::Machines(_)) => crate::modals::machines::hints(),
        Some(Modal::Feedback(_)) => crate::modals::feedback::hints(),
        Some(Modal::Group(p)) => crate::modals::group::hints(p),
        Some(Modal::Suggest(v)) => crate::modals::suggest::hints(v),
        Some(Modal::Removals(_)) => log::hints(app),
        Some(Modal::Trash(v)) => trash::hints(app, v),
        Some(Modal::Stats(_)) => stats::hints(),
        Some(Modal::Usage(v)) => crate::modals::usage::hints(v),
        Some(Modal::Schedule(_)) => crate::modals::schedule::hints(),
        Some(Modal::Settings(sv)) => settings::hints(app, sv),
        Some(Modal::Help) => help::hints(),
        Some(Modal::AddRepo(v)) => crate::add_repo::hints(v),
        None => crate::list::hints(app),
    }
}

fn draw_footer(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) {
    // Right: what is running.
    let running: Vec<&Job> = app.running().collect();
    let status = match running.as_slice() {
        [] if app.poll.loading && app.current().is_none() => {
            Line::from(Span::styled(format!("{} loading ", spinner(app.now_ms)), muted()))
        }
        [] => upgrade_badge(app),
        _ if app.quitting => Line::from(vec![
            Span::styled(
                format!("{} finishing before quit · ", spinner(app.now_ms)),
                fg(AMBER),
            ),
            Span::styled("q", key()),
            Span::styled(" now ", muted()),
        ]),
        [j, rest @ ..] => {
            let mut s = vec![
                Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
                Span::raw(j.title()),
            ];
            if let Some(step) = j.current_step() {
                s.push(Span::styled(format!(" · {}", step.name), muted()));
            }
            if !rest.is_empty() {
                s.push(Span::styled(format!(" +{}", rest.len()), muted()));
            }
            s.push(Span::raw(" "));
            Line::from(s)
        }
    };
    let full = line_width(&status) as u16;
    let sw = full.min(area.width / 2);
    if sw > 0 {
        let r = Rect::new(area.right() - sw, area.y, sw, 1);
        put(f, r, status.clone());
        let badge = running.is_empty() && (app.upgraded_to.is_some() || app.upgrade_available().is_some());
        let t = if badge {
            out.hits
                .push((r, Hit::Key(KeyCode::Char('K'), KeyModifiers::NONE)));
            Some(match &app.upgraded_to {
                Some(v) => Tip::new(format!("clove {v} is installed; this TUI still runs the old one")),
                None => Tip::new("upgrade clove with Homebrew, then restart the service").note("K upgrades"),
            })
        } else if running.is_empty() {
            None
        } else {
            let jobs: Vec<String> = running
                .iter()
                .map(|j| match j.current_step() {
                    Some(s) => format!("{} · {}", j.title(), s.name),
                    None => j.title(),
                })
                .collect();
            Some(Tip::new(jobs.join("\n")).note("l watches the last one"))
        };
        tip(out, r, t);
    }

    let mut list = hints(app);
    let tail: Vec<Hint> = if app.modal.is_none() && !app.list.filtering {
        crate::list::tail()
    } else {
        vec![]
    };
    let avail = area.width.saturating_sub(sw + 1) as usize;
    let hw = |h: &Hint| width(h.key) + 1 + width(h.label) + 2;
    let tail_w: usize = tail.iter().map(hw).sum();
    let mut used = 1 + tail_w;
    let mut keep = 0;
    for h in &list {
        if used + hw(h) > avail {
            break;
        }
        used += hw(h);
        keep += 1;
    }
    list.truncate(keep);
    list.extend(tail);
    let mut x = area.x + 1;
    for h in list {
        let w = (width(h.key) + 1 + width(h.label)) as u16;
        if x + w > area.right() {
            break;
        }
        let r = Rect::new(x, area.y, w, 1);
        put(
            f,
            r,
            Line::from(vec![
                Span::styled(h.key, key()),
                Span::raw(" "),
                Span::styled(h.label, muted()),
            ]),
        );
        out.hits.push((r, Hit::Key(h.code, h.mods)));
        tip(out, r, h.tip.map(Tip::new));
        x += w + 2;
    }
}

/// Right of the footer when nothing runs: a newer clove, or one installed
/// that this process isn't running yet.
fn upgrade_badge(app: &App) -> Line<'static> {
    if let Some(v) = &app.upgraded_to {
        return Line::from(Span::styled(
            format!("clove {v} installed · restart to use it "),
            fg(AMBER),
        ));
    }
    match app.upgrade_available() {
        Some(v) => Line::from(vec![
            Span::styled(format!("↑ clove {v} "), fg(BOTTLE)),
            Span::styled("K", key()),
            Span::styled(" upgrade ", muted()),
        ]),
        None => Line::from(""),
    }
}

// ---- toasts ------------------------------------------------------------

/// Bottom-right corner of the body, newest at the bottom, older ones stacked
/// above it.
fn draw_toasts(f: &mut Frame, app: &App, out: &mut Drawn, body: Rect) {
    let mut bottom = body.bottom().saturating_sub(1);
    let maxw = 60.min(body.width.saturating_sub(4)) as usize;
    let toasts: Vec<&Toast> = app.toasts.iter().rev().collect();
    let n = toasts.len();
    for (ri, t) in toasts.into_iter().enumerate() {
        let (icon, color) = match t.kind {
            ToastKind::Ok => ("✓", SAGE),
            ToastKind::Info => ("◆", BOTTLE),
            ToastKind::Warn => ("!", AMBER),
            ToastKind::Err => ("✗", RED),
        };
        let text = match &t.undo {
            Some(_) => format!("{} · z undo", t.text),
            None => t.text.clone(),
        };
        let all = fmt::wrap(&text, maxw.saturating_sub(6));
        let cut_off = all.len() > 3 || all.iter().any(|l| l.ends_with('…'));
        let lines: Vec<String> = all.into_iter().take(3).collect();
        let tw = lines.iter().map(|l| width(l)).max().unwrap_or(0) + 6;
        let h = lines.len() as u16 + 2;
        if bottom < body.y + h {
            break;
        }
        let r = Rect::new(body.right() - tw as u16 - 2, bottom - h, tw as u16, h);
        f.render_widget(Clear, r);
        occlude(out, r);
        tip(
            out,
            r,
            cut_off.then(|| Tip::new(t.text.clone()).note("click dismisses")),
        );
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(fg(color));
        let inner = block.inner(r).inner(Margin::new(1, 0));
        f.render_widget(block, r);
        let content: Vec<Line> = lines
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                Line::from(vec![
                    Span::styled(
                        if i == 0 { format!("{icon} ") } else { "  ".into() },
                        fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(l),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(content), inner);
        out.hits.push((r, Hit::Toast(n - 1 - ri)));
        bottom -= h;
    }
}

// ---- modals ------------------------------------------------------------

fn draw_modal(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, s: &Screen) {
    let Some(modal) = &app.modal else {
        return;
    };
    // Centered modals cover everything but the footer.
    if !matches!(modal, Modal::New(_)) {
        occlude(
            out,
            Rect::new(area.x, area.y, area.width, area.height.saturating_sub(1)),
        );
    }
    match modal {
        Modal::New(form) => new::draw(f, app, out, s.list, form),
        Modal::Help => help::draw(f, out, area),
        Modal::Remove(r) => remove::draw(f, out, area, r),
        Modal::Adopt(a) => adopt::draw(f, out, area, a),
        Modal::Rewind(v) => rewind::draw(f, app, out, area, v),
        Modal::Procs(v) => procs::draw(f, app, out, area, v),
        Modal::Sessions(v) => sessions::draw(f, app, out, area, v),
        Modal::Fork(form) => fork::draw(f, app, out, area, form),
        Modal::Rename(r) => rename::draw(f, app, out, area, r),
        Modal::Close(r) => close::draw(f, app, out, area, r),
        Modal::Deinit(v) => crate::modals::deinit::draw(f, app, out, area, v),
        Modal::ResolveOffer(o) => resolve::draw(f, out, area, o),
        Modal::AutostashOffer(o) => crate::modals::autostash::draw(f, out, area, o),
        Modal::Gc(g) => gc::draw(f, app, out, area, g),
        Modal::Doctor(d) => doctor::draw(f, app, out, area, d),
        Modal::Machines(v) => crate::modals::machines::draw(f, out, area, v),
        Modal::Feedback(v) => crate::modals::feedback::draw(f, app, out, area, v),
        Modal::Group(p) => crate::modals::group::draw(f, out, area, p),
        Modal::Suggest(v) => crate::modals::suggest::draw(f, app, out, area, v),
        Modal::Removals(v) => log::draw(f, app, out, area, v),
        Modal::Trash(v) => trash::draw(f, app, out, area, v),
        Modal::Stats(v) => stats::draw(f, app, out, area, v),
        Modal::Usage(v) => crate::modals::usage::draw(f, app, out, area, v),
        Modal::Schedule(v) => crate::modals::schedule::draw(f, app, out, area, v),
        Modal::Settings(v) => settings::draw(f, app, out, area, v),
        Modal::Diff(v) => crate::diffview::draw(f, app, out, area, v, s.diff.as_ref()),
        Modal::Job(id) => job::draw(f, app, out, *id, s.job.as_ref()),
        Modal::Background => crate::modals::background::draw(f, app, out, area),
        Modal::AddRepo(v) => crate::add_repo::draw(f, app, out, area, v),
    }
}
