//! Cleanup: merged clones and worktrees, and leftovers, then removing them.

use crate::app::{App, Effect};
use crate::fmt::{self, pad, trunc, width};
use crate::jobs::Finish;
use crate::keys::{Ask, Binding, Hint, Key::Any, bind, find, hint, hit};
use crate::layout::{button, buttons, inner_width, modal_block, modal_width, open_modal, tall_modal_rect};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, cut};
use crate::ui::Drawn;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

#[derive(Debug, Clone, Default)]
pub struct GcView {
    pub result: Option<Cleanup>,
    pub applied: bool,
    pub running: bool,
    pub error: Option<String>,
    /// The close button has focus (else remove, when there is work).
    pub focus_close: bool,
    /// How far the PR check is, while the scan runs.
    pub progress: Option<clove_core::prune::CheckProgress>,
    /// When the scan started (app clock), for the elapsed time.
    pub started_ms: u64,
}

/// Something cleanup can remove: a leftover, or a provably merged clone or worktree.
pub fn cleanup_has_work(c: &Cleanup) -> bool {
    !c.leftovers.is_empty()
        || c.checks.iter().any(|m| m.verdict == clove_core::Verdict::Prune)
        || c.worktrees
            .iter()
            .any(|m| m.verdict == clove_core::Verdict::Prune)
}

/// Clones something holds, still there: cleanup can only force them.
fn still_busy(c: &Cleanup) -> Vec<&clove_core::BusyClone> {
    c.busy.iter().filter(|b| !c.removed.contains(&b.clone)).collect()
}

/// "busy: Ghostty · zsh 12": who holds it, short.
fn busy_note(b: &clove_core::BusyClone) -> String {
    match b.holders.as_slice() {
        [] => "busy".into(),
        hs => format!(
            "busy: {}",
            hs.iter()
                .map(clove_core::Holder::short)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

impl App {
    pub(crate) fn gc_key(&mut self, mut g: GcView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let can_apply = !g.running && !g.applied && g.result.as_ref().is_some_and(cleanup_has_work);
        let busy: Vec<String> = match &g.result {
            Some(c) if !g.running => still_busy(c).iter().map(|b| b.clone.clone()).collect(),
            _ => vec![],
        };
        match find(KEYS, k) {
            Some(Ask::No) => (None, vec![]),
            Some(Ask::Force) if !busy.is_empty() => {
                let fx = busy
                    .into_iter()
                    .flat_map(|name| self.spawn(Task::ForceRemove { name }, After::Nothing))
                    .collect();
                (None, fx)
            }
            Some(Ask::Swap) if can_apply => {
                g.focus_close = !g.focus_close;
                (Some(Modal::Gc(g)), vec![])
            }
            Some(Ask::Press) if !can_apply || g.focus_close => (None, vec![]),
            Some(Ask::Press | Ask::Yes) if can_apply => {
                g.running = true;
                self.modal = Some(Modal::Gc(g));
                let e = self.spawn(Task::Gc { apply: true }, After::Nothing);
                (None, e)
            }
            _ => (Some(Modal::Gc(g)), vec![]),
        }
    }

    /// `g`: scans for what cleanup could remove, then shows it.
    pub(crate) fn open_gc(&mut self) -> Vec<Effect> {
        if self.repo().is_none() {
            return vec![];
        }
        self.modal = Some(Modal::Gc(GcView {
            running: true,
            started_ms: self.now_ms,
            ..Default::default()
        }));
        self.spawn(Task::Gc { apply: false }, After::Nothing)
    }

    pub(crate) fn cleanup_failed(&mut self, msg: &str) {
        if let Some(Modal::Gc(g)) = &mut self.modal {
            g.running = false;
            g.error = Some(msg.to_string());
        }
    }

    /// A scan (or, `applied`, a cleanup) finished: the view shows what it found.
    pub(crate) fn cleaned(&mut self, applied: bool, cleanup: Cleanup, fin: &mut Finish) -> String {
        if applied {
            let wt = cleanup.removed_worktrees.len();
            let n = cleanup.removed.len() + wt + cleanup.leftovers.len();
            let text = match (cleanup.removed.len(), wt, cleanup.leftovers.len()) {
                (0, 0, 0) => "nothing to clean".to_string(),
                (c, 0, 0) => format!("removed {c} merged clone{}", if c == 1 { "" } else { "s" }),
                (0, w, 0) => format!("removed {w} merged worktree{}", if w == 1 { "" } else { "s" }),
                _ => format!("cleaned {n} item{}", if n == 1 { "" } else { "s" }),
            };
            match self.repo().cloned() {
                Some(repo) if self.trash_on() && !cleanup.removed.is_empty() => {
                    fin.undo = Some((
                        format!("{text}; they are in the trash"),
                        Undo {
                            root: repo.root,
                            repo: repo.name,
                            names: cleanup.removed.clone(),
                        },
                    ));
                }
                _ => fin.toast(ToastKind::Ok, text),
            }
        }
        if let Some(Modal::Gc(g)) = &mut self.modal {
            g.running = false;
            g.applied = applied;
            g.result = Some(cleanup);
        }
        String::new()
    }
}

// ---- drawing -----------------------------------------------------------

pub const KEYS: &[Binding<Ask>] = &[
    bind(&[Any(Enter), Any(Char(' '))], "⏎", "remove", Ask::Press),
    bind(
        &[Any(Right), Any(Left), Any(Up), Any(Down), Any(Tab), Any(BackTab)],
        "←→",
        "move",
        Ask::Swap,
    ),
    bind(
        &[Any(Esc), Any(Char('q')), Any(Char('g'))],
        "esc",
        "close",
        Ask::No,
    ),
    bind(&[Any(Char('a'))], "a", "remove", Ask::Yes),
    bind(&[Any(Char('f'))], "f", "force remove busy", Ask::Force),
];

pub fn hints(g: &GcView) -> Vec<Hint> {
    let mut v = vec![];
    if !g.running && g.result.as_ref().is_some_and(|c| !still_busy(c).is_empty()) {
        v.push(hint(KEYS, Ask::Force));
    }
    if !g.running && !g.applied && g.result.as_ref().is_some_and(cleanup_has_work) {
        v.push(hint(KEYS, Ask::Swap));
        let press = hint(KEYS, Ask::Press);
        v.push(if g.focus_close {
            press.label("close")
        } else {
            press
        });
    }
    v.push(hint(KEYS, Ask::No));
    v
}

/// The view's width, when the terminal has room.
const W: u16 = 76;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, g: &GcView) {
    use clove_core::Verdict;
    let w = modal_width(area, W);
    let iw = inner_width(w);
    let mut btns = None;
    let mut lines = vec![];
    let mut tips = SpanTips::default();
    let section = |s: &str| {
        Line::from(Span::styled(
            s.to_uppercase(),
            muted().add_modifier(Modifier::BOLD),
        ))
    };
    match (&g.result, &g.error) {
        (_, Some(e)) => {
            for l in fmt::wrap(&format!("✗ {e}"), iw) {
                lines.push(Line::from(Span::styled(l, fg(RED))));
            }
        }
        (None, None) => {
            let what = g
                .progress
                .as_ref()
                .map_or_else(|| "looking at clones".to_string(), |p| p.describe());
            let secs = app.now_ms.saturating_sub(g.started_ms) / 1000;
            let took = if secs >= 1 {
                format!("  {secs}s")
            } else {
                String::new()
            };
            lines.push(Line::from(vec![
                Span::styled(format!("{} {what}", spinner(app.now_ms)), muted()),
                Span::styled(took, muted()),
            ]));
        }
        (Some(c), None) => {
            if let Some(warn) = &c.warning {
                for l in fmt::wrap(&format!("! {warn}"), iw) {
                    lines.push(Line::from(Span::styled(l, fg(AMBER))));
                }
                lines.push(Line::from(""));
            }
            let shown: Vec<_> = c.checks.iter().filter(|m| m.verdict != Verdict::Keep).collect();
            let kept = c.checks.len() - shown.len();
            lines.push(section("merged clones"));
            if shown.is_empty() {
                lines.push(Line::from(Span::styled("  none", muted())));
            }
            let nw = shown.iter().map(|m| width(&m.clone)).max().unwrap_or(4).min(24);
            for m in &shown {
                let gone = c.removed.contains(&m.clone);
                let (icon, st) = match m.verdict {
                    _ if gone => ("✓ ", fg(SAGE)),
                    Verdict::Prune => ("✓ ", fg(SAGE)),
                    _ => ("! ", fg(AMBER)),
                };
                let size = fmt::bytes(m.own_bytes);
                let busy = c.busy.iter().find(|b| b.clone == m.clone).filter(|_| !gone);
                let (icon, st) = if busy.is_some() {
                    ("! ", fg(AMBER))
                } else {
                    (icon, st)
                };
                let why = match busy {
                    _ if gone => "removed".to_string(),
                    Some(b) => busy_note(b),
                    None => m.reason.clone(),
                };
                let room = iw.saturating_sub(nw + 4 + width(&size));
                let (name, name_tip) = cut(&m.clone, nw);
                let (why, why_tip) = cut(&why, room);
                tips.add(lines.len(), 1, name_tip);
                tips.add(lines.len(), 3, why_tip);
                lines.push(Line::from(vec![
                    Span::styled(icon, st),
                    Span::styled(pad(&name, nw), bold()),
                    Span::raw("  "),
                    Span::styled(pad(&why, room), st),
                    Span::styled(size, muted()),
                ]));
                if let Some(b) = busy {
                    for l in fmt::wrap(&b.reason, iw.saturating_sub(2)) {
                        lines.push(Line::from(Span::styled(format!("  {l}"), muted())));
                    }
                }
            }
            for k in c.kept.iter().filter(|k| {
                !c.busy
                    .iter()
                    .any(|b| k.starts_with(&format!("kept {}:", b.clone)))
            }) {
                for l in fmt::wrap(&format!("! {k}"), iw) {
                    lines.push(Line::from(Span::styled(l, fg(AMBER))));
                }
            }
            if kept > 0 {
                lines.push(Line::from(Span::styled(
                    format!(
                        "  {kept} other clone{} kept: open PR, no PR, or not merged",
                        if kept == 1 { "" } else { "s" }
                    ),
                    muted(),
                )));
            }
            let wt_shown: Vec<_> = c
                .worktrees
                .iter()
                .filter(|m| m.verdict != Verdict::Keep)
                .collect();
            let wt_kept = c.worktrees.len() - wt_shown.len();
            if !c.worktrees.is_empty() {
                lines.push(Line::from(""));
                lines.push(section("merged git worktrees"));
                if wt_shown.is_empty() {
                    lines.push(Line::from(Span::styled("  none", muted())));
                }
                let nw = wt_shown.iter().map(|m| width(&m.name)).max().unwrap_or(4).min(24);
                for m in &wt_shown {
                    let gone = c.removed_worktrees.contains(&m.path);
                    let (icon, st) = match m.verdict {
                        _ if gone => ("✓ ", fg(SAGE)),
                        Verdict::Prune => ("✓ ", fg(SAGE)),
                        _ => ("! ", fg(AMBER)),
                    };
                    let why = if gone {
                        "removed".to_string()
                    } else {
                        m.reason.clone()
                    };
                    let room = iw.saturating_sub(nw + 4);
                    lines.push(Line::from(vec![
                        Span::styled(icon, st),
                        Span::styled(pad(&trunc(&m.name, nw), nw), Style::new()),
                        Span::raw("  "),
                        Span::styled(trunc(&why, room), st),
                    ]));
                }
                if wt_kept > 0 {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "  {wt_kept} other worktree{} kept: no PR, open, or detached",
                            if wt_kept == 1 { "" } else { "s" }
                        ),
                        muted(),
                    )));
                }
            }
            lines.push(Line::from(""));
            lines.push(section("leftovers"));
            let waiting: Vec<_> = c
                .busy
                .iter()
                .filter(|b| {
                    b.pending
                        && !c
                            .checks
                            .iter()
                            .any(|m| m.clone == b.clone && m.verdict != Verdict::Keep)
                })
                .collect();
            if c.leftovers.is_empty() && waiting.is_empty() {
                lines.push(Line::from(Span::styled("  none", muted())));
            }
            for b in &waiting {
                let (s, t) = cut(
                    &format!("remove {} once nothing uses it · {}", b.clone, busy_note(b)),
                    iw.saturating_sub(2),
                );
                tips.add(lines.len(), 1, t);
                lines.push(Line::from(vec![Span::styled("! ", fg(AMBER)), Span::raw(s)]));
                for l in fmt::wrap(&b.reason, iw.saturating_sub(2)) {
                    lines.push(Line::from(Span::styled(format!("  {l}"), muted())));
                }
            }
            for act in &c.leftovers {
                let (icon, st) = if g.applied {
                    ("✓ ", fg(SAGE))
                } else {
                    ("· ", muted())
                };
                let (act, t) = cut(act, iw.saturating_sub(2));
                tips.add(lines.len(), 1, t);
                lines.push(Line::from(vec![Span::styled(icon, st), Span::raw(act)]));
            }
            if let Some(d) = app.current()
                && !d.history.is_empty()
            {
                lines.push(Line::from(""));
                lines.push(section("recently removed · L for all"));
                for e in d.history.iter().take(5) {
                    let (s, t) = cut(&e.summary(app.now_unix), iw.saturating_sub(2));
                    tips.add(lines.len(), 1, t);
                    lines.push(Line::from(vec![
                        Span::styled("− ", muted()),
                        Span::styled(s, muted()),
                    ]));
                }
            }
            lines.push(Line::from(""));
            if !g.running && !still_busy(c).is_empty() {
                lines.push(Line::from(Span::styled(
                    "f force removes the busy ones: a shell inside is left in a deleted folder",
                    muted(),
                )));
            }
            if g.running {
                lines.push(Line::from(Span::styled(
                    format!("{} cleaning", spinner(app.now_ms)),
                    fg(BOTTLE),
                )));
            } else if g.applied {
                lines.push(Line::from(Span::styled("done", fg(SAGE))));
            } else if cleanup_has_work(c) {
                lines.push(Line::from(Span::styled(
                    "removes the ✓ ones (and their branches) and the leftovers",
                    muted(),
                )));
                lines.push(Line::from(""));
                let b1 = button("remove", !g.focus_close, true);
                let b2 = button("close", g.focus_close, false);
                btns = Some(buttons(
                    &mut lines,
                    iw,
                    vec![(b1, hit(KEYS, Ask::Yes)), (b2, hit(KEYS, Ask::No))],
                ));
            } else {
                lines.push(Line::from(Span::styled("✓ nothing to clean", fg(SAGE))));
            }
        }
    }
    let rect = tall_modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("cleanup", title())]);
    let inner = block.inner(rect);
    tips.place(&lines, inner, 0, &mut out.tips);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    if let Some(b) = btns {
        b.place(inner, &mut out.hits);
    }
}
