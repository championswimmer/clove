//! A refresh another process runs (the service, a terminal): its steps as
//! the build records them, and the tail of its log, polled while it runs.

use crate::app::{App, Effect};
use crate::fmt;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{centered, empty_state, open_modal, panel};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, cut};
use crate::ui::Drawn;
use crate::worker::guarded;
use clove_core::{RefreshProgress, RefreshRun, RefreshStepState};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

/// How often a running background refresh is read again.
pub const POLL_MS: u64 = 1000;
/// Log lines kept for the view.
const LOG_LINES: usize = 200;

/// Reads the running build of `root`, its log tail, and how the last one
/// ended once none runs.
pub fn load(tx: Sender<Msg>, root: PathBuf) {
    std::thread::spawn(move || {
        let result = guarded(|| {
            let c = clove_core::Clove::open(&root).map_err(|e| format!("{e:#}"))?;
            let progress = c.refresh_progress();
            let ended = if progress.is_none() {
                c.last_refresh()
            } else {
                None
            };
            Ok::<_, String>((progress, c.refresh_log(LOG_LINES), ended))
        });
        if let Ok((progress, log, ended)) = result {
            let _ = tx.send(Msg::Refresh {
                root,
                progress,
                log,
                ended,
            });
        }
    });
}

impl App {
    pub(crate) fn needs_refresh_poll(&self) -> bool {
        self.background_build().is_some()
            && !self.poll.refresh_loading
            && self
                .poll
                .refresh_ms
                .is_none_or(|t| self.now_ms.saturating_sub(t) >= POLL_MS)
    }

    pub(crate) fn on_refresh(
        &mut self,
        root: PathBuf,
        progress: Option<RefreshProgress>,
        log: Vec<String>,
        ended: Option<RefreshRun>,
    ) {
        self.poll.refresh_loading = false;
        let Some(d) = self.data.get_mut(&root) else {
            return;
        };
        let was = d.status.refresh.take();
        d.status.refresh = progress;
        self.refresh_log = log;
        if let Some(was) = was
            && self.data[&root].status.refresh.is_none()
        {
            self.poll.loaded_ms = None;
            if matches!(self.modal, Some(Modal::Background)) {
                self.modal = None;
            }
            let same = ended.filter(|r| r.pid == was.pid && Some(r.since) == was.since);
            let (kind, text) = match same.as_ref().and_then(|r| r.outcome) {
                Some(clove_core::RefreshOutcome::Done) => {
                    (ToastKind::Ok, "the background refresh finished".to_string())
                }
                Some(clove_core::RefreshOutcome::Cancelled) => (
                    ToastKind::Info,
                    "the background refresh was cancelled".to_string(),
                ),
                _ => (
                    ToastKind::Err,
                    format!(
                        "the background refresh failed: {}",
                        same.and_then(|r| r.error).unwrap_or_else(|| "it stopped".into())
                    ),
                ),
            };
            self.toast(kind, text);
        }
    }

    pub(crate) fn background_key(&mut self, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        match find(KEYS, k) {
            Some(BgKey::Close) => (None, vec![]),
            Some(BgKey::Cancel) => match self.current() {
                Some(d) => {
                    let root = d.status.root.clone();
                    (Some(Modal::Background), vec![Effect::CancelRefresh { root }])
                }
                None => (None, vec![]),
            },
            None => (Some(Modal::Background), vec![]),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgKey {
    Close,
    Cancel,
}

pub const KEYS: &[Binding<BgKey>] = &[
    bind(
        &[Any(Esc), Any(Enter), Any(Char('q')), Any(Char('l'))],
        "esc",
        "hide",
        BgKey::Close,
    ),
    bind(&[Any(Char('x'))], "x", "cancel", BgKey::Cancel)
        .tip("stop the build; the current golden image stays"),
];

pub fn hints() -> Vec<Hint> {
    vec![hint(KEYS, BgKey::Cancel), hint(KEYS, BgKey::Close)]
}

/// The clock the steps are drawn against: the TUI's own starts at 0, and a
/// step may have started before it.
fn clock(now_ms: u64) -> u64 {
    now_ms + 1_000_000_000
}

/// The build's steps as the job view shows its own, against [`clock`].
pub fn rows(p: &RefreshProgress, now_ms: u64, now_unix: u64) -> Vec<StepRow> {
    let now_ms = clock(now_ms);
    p.steps
        .iter()
        .map(|s| StepRow {
            name: s.name.clone(),
            state: match s.state {
                RefreshStepState::Pending => StepState::Pending,
                RefreshStepState::Running => StepState::Running {
                    since_ms: now_ms
                        .saturating_sub(now_unix.saturating_sub(s.started_at.unwrap_or(now_unix)) * 1000),
                },
                RefreshStepState::Done => StepState::Done {
                    ms: s.ms.unwrap_or(0.0),
                },
                RefreshStepState::Unchanged => StepState::Skipped {
                    reason: format!("unchanged since gen {}", s.since_gen.unwrap_or(0)),
                },
                RefreshStepState::Skipped => StepState::Skipped {
                    reason: s.detail.clone().unwrap_or_default(),
                },
                RefreshStepState::Cancelled => StepState::Skipped {
                    reason: "cancelled".into(),
                },
                RefreshStepState::Failed => StepState::Failed,
            },
        })
        .collect()
}

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect) {
    let Some(p) = app.current().and_then(|d| d.status.refresh.as_ref()) else {
        return;
    };
    let steps = rows(p, app.now_ms, app.now_unix);
    let w = area.width.saturating_sub(8).min(130);
    let h = ((steps.len().max(app.refresh_log.len()) + 4).max(12) as u16)
        .min(area.height.saturating_sub(4))
        .min(40);
    let rect = centered(area, w, h);
    open_modal(f, &mut out.hits, area, rect);
    let position = p
        .position()
        .map(|(at, of)| format!(" · step {at} of {of}"))
        .unwrap_or_default();
    let elapsed = p
        .since
        .map(|s| format!(" · {}", fmt::secs(app.now_unix.saturating_sub(s) as f64 * 1000.0)))
        .unwrap_or_default();
    let verb = if p.cancelling {
        "cancelling"
    } else {
        "refreshing in the background"
    };
    let block = panel(
        vec![
            Span::styled(format!("{} ", spinner(app.now_ms)), fg(BOTTLE)),
            Span::styled(verb, title()),
            Span::styled(
                format!(
                    "  {}{position}{elapsed}",
                    app.repo().map_or("", |r| r.name.as_str())
                ),
                muted(),
            ),
        ],
        true,
    );
    let inner = block.inner(rect).inner(Margin::new(2, 1));
    f.render_widget(block, rect);
    let wide = inner.width >= 90;
    let [steps_area, log_area] = if wide {
        Layout::horizontal([Constraint::Length(44), Constraint::Fill(1)])
            .spacing(2)
            .areas(inner)
    } else {
        let sh = (steps.len() as u16 + 1).min(inner.height / 2);
        Layout::vertical([Constraint::Length(sh), Constraint::Fill(1)]).areas(inner)
    };

    let sw = steps_area.width as usize;
    let mut tips = SpanTips::default();
    let lines: Vec<Line> = if steps.is_empty() {
        vec![Line::from(Span::styled(
            format!("on {}", p.step.as_deref().unwrap_or("its first step")),
            muted(),
        ))]
    } else {
        steps
            .iter()
            .enumerate()
            .map(|(i, s)| crate::modals::job::step_line(s, clock(app.now_ms), sw, i, &mut tips))
            .collect()
    };
    // Keep the running step in view when they overflow.
    let room = steps_area.height as usize;
    let running = steps
        .iter()
        .position(|s| matches!(s.state, StepState::Running { .. }))
        .unwrap_or(0);
    let skip = (running + 2)
        .saturating_sub(room)
        .min(lines.len().saturating_sub(room));
    let shown: Vec<Line> = lines.into_iter().skip(skip).collect();
    let mut shifted = SpanTips::default();
    for (li, si, t) in tips.0 {
        if li >= skip {
            shifted.add(li - skip, si, Some(t));
        }
    }
    shifted.place(&shown, steps_area, 0, &mut out.tips);
    f.render_widget(Paragraph::new(shown), steps_area);

    let block = panel(
        vec![Span::styled("log", muted().add_modifier(Modifier::BOLD))],
        false,
    );
    let li = block.inner(log_area).inner(Margin::new(1, 0));
    f.render_widget(block, log_area);
    if app.refresh_log.is_empty() {
        empty_state(f, li, vec![Line::from(Span::styled("no output yet", muted()))]);
        return;
    }
    let view = li.height as usize;
    let tw = li.width as usize;
    let from = app.refresh_log.len().saturating_sub(view);
    let mut tips = SpanTips::default();
    let lines: Vec<Line> = app.refresh_log[from..]
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let text = fmt::clean_line(l);
            let style = if text.trim_start().starts_with('!') {
                fg(AMBER)
            } else if text.starts_with("    │") {
                ratatui::style::Style::new()
            } else {
                muted()
            };
            let (text, t) = cut(&text, tw);
            tips.add(i, 0, t);
            Line::from(Span::styled(text, style))
        })
        .collect();
    tips.place(&lines, li, 0, &mut out.tips);
    f.render_widget(Paragraph::new(lines), li);
}
