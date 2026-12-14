//! The progress view of an operation: its steps and output.

use crate::app::{App, Effect};
use crate::fmt::{self, pad, width};
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{centered, empty_state, open_modal, panel, put, scrollbar};
use crate::model::*;
use crate::panes;
use crate::theme::*;
use crate::tooltip::{SpanTips, cut};
use crate::ui::Drawn;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

fn scroll_job(job: &mut Job, d: isize, page: usize) {
    let max = job.log.len().saturating_sub(page);
    let t = (job.scroll.target() as isize + d).clamp(0, max as isize) as usize;
    job.scroll.set(t);
    job.follow = t >= max;
}

impl App {
    pub(crate) fn job_key(&mut self, id: u64, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let page = self.drawn.log_height.max(1);
        let Some(job) = self.job_mut(id) else {
            return (None, vec![]);
        };
        match find(KEYS, k) {
            Some(JobKey::Close) => return (None, vec![]),
            Some(JobKey::Cancel) if job.running() && matches!(job.task, Task::Init | Task::Refresh) => {
                let root = job.repo.clone();
                return (Some(Modal::Job(id)), vec![Effect::CancelRefresh { root }]);
            }
            Some(JobKey::Cancel) => {}
            Some(JobKey::Lines(n)) => scroll_job(job, n, page),
            Some(JobKey::Page(n)) => scroll_job(job, n * page as isize, page),
            Some(JobKey::Top) => {
                job.follow = false;
                job.scroll.set(0);
            }
            Some(JobKey::Follow) => job.follow = true,
            Some(JobKey::Resize(d)) => {
                let s = &mut self.panes.job;
                let changed = if d == 0 {
                    s.reset(panes::JOB_STEPS);
                    true
                } else {
                    s.move_divider(panes::JOB_STEPS, d)
                };
                let fx = if changed { vec![Effect::SaveLayout] } else { vec![] };
                return (Some(Modal::Job(id)), fx);
            }
            None => {}
        }
        (Some(Modal::Job(id)), vec![])
    }

    pub(crate) fn job_wheel(&mut self, d: isize) {
        let page = self.drawn.log_height.max(1);
        if let Some(Modal::Job(id)) = self.modal
            && let Some(j) = self.job_mut(id)
        {
            scroll_job(j, d * 3, page);
        }
    }

    /// `l`: the last operation with progress to watch.
    pub(crate) fn open_last_job(&mut self) {
        if let Some(j) = self.jobs.iter().rev().find(|j| j.has_progress()) {
            self.modal = Some(Modal::Job(j.id));
        } else {
            self.toast(ToastKind::Info, "no activity yet");
        }
    }
}

// ---- drawing -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKey {
    Close,
    /// Stop a running refresh or init.
    Cancel,
    Lines(isize),
    Page(isize),
    Top,
    /// Keep the newest output in view.
    Follow,
    /// Move the border between steps and output; 0 resets it.
    Resize(i32),
}

pub const KEYS: &[Binding<JobKey>] = &[
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "scroll", JobKey::Lines(1)),
    bind(&[Any(Up), Any(Char('k'))], "↑", "scroll", JobKey::Lines(-1)),
    bind(&[Any(PageDown)], "pgdn", "page", JobKey::Page(1)),
    bind(&[Any(PageUp)], "pgup", "page", JobKey::Page(-1)),
    bind(&[Any(Home)], "home", "top", JobKey::Top),
    bind(&[Any(End), Any(Char('G'))], "end", "follow", JobKey::Follow).tip("follow the output as it comes"),
    // Enter just closes; the new clone is selected, so Enter on the list cds.
    bind(
        &[Any(Esc), Any(Enter), Any(Char('q')), Any(Char('l'))],
        "esc",
        "hide",
        JobKey::Close,
    ),
    bind(&[Any(Char('x'))], "x", "cancel", JobKey::Cancel)
        .tip("stop the build; the current golden image stays"),
    bind(&[Any(Char('<'))], "<", "narrower", JobKey::Resize(-2)),
    bind(&[Any(Char('>'))], ">", "wider", JobKey::Resize(2)),
    bind(&[Any(Char('='))], "=", "reset", JobKey::Resize(0)),
];

pub fn hints(job: Option<&Job>) -> Vec<Hint> {
    let mut v: Vec<Hint> = [JobKey::Lines(1), JobKey::Follow, JobKey::Close]
        .map(|a| hint(KEYS, a))
        .to_vec();
    if job.is_some_and(|j| j.running() && matches!(j.task, Task::Init | Task::Refresh)) {
        v.insert(0, hint(KEYS, JobKey::Cancel));
    }
    v
}

/// One step of a job, its name and detail cut to `w`; tips for both go on
/// line `li` of `tips`.
pub(crate) fn step_line<'a>(s: &StepRow, now_ms: u64, w: usize, li: usize, tips: &mut SpanTips) -> Line<'a> {
    let (icon, istyle, nstyle, right) = match &s.state {
        StepState::Running { since_ms } => (
            spinner(now_ms).to_string(),
            fg(BOTTLE),
            bold(),
            fmt::secs(now_ms.saturating_sub(*since_ms) as f64),
        ),
        StepState::Done { ms } => ("✓".into(), fg(SAGE), Style::new(), fmt::secs(*ms)),
        StepState::Skipped { reason } => ("–".into(), muted(), muted(), reason.clone()),
        StepState::Failed => ("✗".into(), fg(RED), fg(RED), "failed".into()),
        StepState::Pending => ("○".into(), muted(), muted(), String::new()),
    };
    // A skipped step keeps its name; its reason gives way instead.
    let (name, right) = if matches!(s.state, StepState::Skipped { .. }) {
        let (name, t) = cut(&s.name, w.saturating_sub(6).max(4));
        tips.add(li, 1, t);
        let room = w.saturating_sub(2 + width(&name) + 2);
        let (right, t) = cut(&right, room);
        tips.add(li, 3, t.map(|t| t.note(format!("{} skipped", s.name))));
        (name, right)
    } else {
        let nw = w.saturating_sub(width(&right) + 3).max(4);
        let (name, t) = cut(&s.name, nw);
        tips.add(li, 1, t);
        (name, right)
    };
    let fill = w.saturating_sub(2 + width(&name) + width(&right)).max(1);
    Line::from(vec![
        Span::styled(format!("{icon} "), istyle),
        Span::styled(name, nstyle),
        Span::raw(" ".repeat(fill)),
        Span::styled(right, muted()),
    ])
}

/// Where the progress view's panels go: its rect, the steps, and the output
/// (beside them when wide enough, through the resizable split, else below).
pub struct JobLayout {
    area: Rect,
    rect: Rect,
    steps: Rect,
    log: Rect,
    wide: bool,
}

/// Lays out the open progress view; None when no job shows.
pub fn layout(app: &mut App, area: Rect) -> Option<JobLayout> {
    let Some(Modal::Job(id)) = app.modal else {
        return None;
    };
    let job = app.job(id)?;
    // The output panel appears once a step prints something; a quick clone
    // with silent steps is just its step list.
    let has_log = !job.log.is_empty();
    let w = if has_log {
        area.width.saturating_sub(8).min(130)
    } else {
        area.width.saturating_sub(8).min(64)
    };
    // Grow with the content (a quick clone stays small, a refresh's log fills it).
    let steps_h = job.steps.len() + 4;
    let log_h = if has_log { job.log.len() + 2 } else { 0 };
    let want = if area.width.saturating_sub(8) >= 94 {
        steps_h.max(log_h)
    } else {
        steps_h + log_h
    };
    let h = ((want.max(10) + 4) as u16)
        .min(area.height.saturating_sub(4))
        .min(40);
    let rect = centered(area, w, h);
    let inner = panel(vec![], true).inner(rect).inner(Margin::new(2, 1));
    let wide = inner.width >= 90;
    let (steps, log) = if !has_log {
        (inner, Rect::default())
    } else if wide {
        let r = app.panes.job.layout(inner);
        (r[0], r[1])
    } else {
        let sh = (job.steps.len() as u16 + 3).max(4).min(inner.height / 2);
        let [s, l] = Layout::vertical([Constraint::Length(sh), Constraint::Fill(1)]).areas(inner);
        (s, l)
    };
    Some(JobLayout {
        area,
        rect,
        steps,
        log,
        wide: has_log && wide,
    })
}

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, id: u64, laid: Option<&JobLayout>) {
    let (Some(job), Some(laid)) = (app.job(id), laid) else {
        return;
    };
    let has_log = !job.log.is_empty();
    let (area, rect) = (laid.area, laid.rect);
    open_modal(f, &mut out.hits, area, rect);
    let (icon, istyle) = match &job.result {
        None => (spinner(app.now_ms).to_string(), fg(BOTTLE)),
        Some(Ok(_)) => ("✓".into(), fg(SAGE)),
        Some(Err(_)) => ("✗".into(), fg(RED)),
    };
    let elapsed = fmt::secs(job.elapsed_ms(app.now_ms) as f64);
    let block = panel(
        vec![
            Span::styled(format!("{icon} "), istyle),
            Span::styled(job.title(), title()),
            Span::styled(format!("  {} · {elapsed}", job.repo_name), muted()),
        ],
        true,
    );
    f.render_widget(block, rect);
    let (steps_area, log_area) = (laid.steps, laid.log);

    // Steps, newest at the bottom; keep the tail when they overflow.
    let sw = steps_area.width as usize;
    let mut tips = SpanTips::default();
    let mut lines: Vec<Line> = job
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| step_line(s, app.now_ms, sw, i, &mut tips))
        .collect();
    if lines.is_empty() && job.running() {
        lines.push(Line::from(Span::styled(
            format!("{} starting", spinner(app.now_ms)),
            muted(),
        )));
    }
    let mut summary: Vec<Line> = vec![Line::from("")];
    match &job.result {
        None => {}
        Some(Ok(s)) => {
            for l in fmt::wrap(s, sw) {
                summary.push(Line::from(Span::styled(l, fg(SAGE).add_modifier(Modifier::BOLD))));
            }
            if job.path.is_some() {
                summary.push(Line::from(vec![
                    Span::styled("⏎", key()),
                    Span::styled(" close (⏎ again cds into it)", muted()),
                ]));
            }
        }
        Some(Err(e)) => {
            for l in fmt::wrap(e, sw).into_iter().take(4) {
                summary.push(Line::from(Span::styled(l, fg(RED))));
            }
        }
    }
    let room = (steps_area.height as usize).saturating_sub(summary.len());
    let skip = lines.len().saturating_sub(room);
    let mut shown: Vec<Line> = lines.into_iter().skip(skip).collect();
    if job.result.is_some() {
        shown.extend(summary);
    }
    let last = shown.len().saturating_sub(1) as u16;
    let n = shown.len();
    // `shown` starts at step `skip`: shift the tips to match.
    let mut shifted = SpanTips::default();
    for (li, si, t) in tips.0 {
        if li >= skip {
            shifted.add(li - skip, si, Some(t));
        }
    }
    shifted.place(&shown, steps_area, 0, &mut out.tips);
    f.render_widget(Paragraph::new(shown), steps_area);
    if matches!(job.result, Some(Ok(_))) && job.path.is_some() && n > 0 {
        out.hits.push((
            Rect::new(steps_area.x, steps_area.y + last, 14, 1).intersection(steps_area),
            Hit::Key(KeyCode::Enter, KeyModifiers::NONE),
        ));
    }

    if !has_log {
        return;
    }
    // Output log.
    let block = panel(
        vec![
            Span::styled("output", muted().add_modifier(Modifier::BOLD)),
            Span::styled(
                if job.log.is_empty() {
                    String::new()
                } else {
                    format!(" {}", job.log.len() + job.log_dropped)
                },
                muted(),
            ),
        ],
        false,
    );
    let li = block.inner(log_area).inner(Margin::new(1, 0));
    f.render_widget(block, log_area);
    out.hits.push((log_area, Hit::ScrollLog));
    if laid.wide {
        for &(p, r) in app.panes.job.dividers() {
            out.hits.push((r, Hit::Divider(crate::panes::SplitId::Job, p)));
        }
    }
    let view = li.height as usize;
    out.log_height = view;
    let len = job.log.len();
    let follow = job.follow;
    let mut scroll = job.scroll;
    if follow {
        scroll.set(len.saturating_sub(view));
    }
    scroll.clamp(view, len);
    let off = scroll.offset().min(len.saturating_sub(view));
    out.scrolled.job = Some((id, scroll));
    if len == 0 {
        let msg = if job.running() {
            "step output streams here"
        } else {
            "no output"
        };
        empty_state(f, li, vec![Line::from(Span::styled(msg, muted()))]);
        return;
    }
    let pw = job.log[off..(off + view).min(len)]
        .iter()
        .filter_map(|l| l.step.as_deref().map(step_tag))
        .map(width)
        .max()
        .unwrap_or(0)
        .min(12);
    let tw = (li.width as usize).saturating_sub(if pw > 0 { pw + 3 } else { 0 });
    let mut tips = SpanTips::default();
    let lines: Vec<Line> = job.log[off..(off + view).min(len)]
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut s = vec![];
            if pw > 0 {
                let tag = l.step.as_deref().map(step_tag).unwrap_or("");
                s.push(Span::styled(pad(tag, pw), muted()));
                s.push(Span::styled(" │ ", border()));
            }
            let style = match l.kind {
                LogKind::Out => Style::new(),
                LogKind::Warn => fg(AMBER),
                LogKind::Info => muted(),
            };
            let (text, t) = cut(&l.text, tw);
            let t = t.map(|t| match &l.step {
                Some(step) => t.note(step.clone()),
                None => t,
            });
            tips.add(i, s.len(), t);
            s.push(Span::styled(text, style));
            Line::from(s)
        })
        .collect();
    tips.place(&lines, li, 0, &mut out.tips);
    f.render_widget(Paragraph::new(lines), li);
    scrollbar(
        f,
        Rect::new(log_area.right() - 1, li.y, 1, li.height),
        off,
        view,
        len,
    );
    if !follow && len > view {
        let more = len - off - view.min(len - off);
        if more > 0 {
            let s = format!(" ↓ {more} more · end ");
            let sw = width(&s) as u16;
            let r = Rect::new(
                log_area.right().saturating_sub(sw + 2),
                log_area.bottom() - 1,
                sw,
                1,
            );
            put(f, r, Line::from(Span::styled(s, fg(BOTTLE))));
            out.hits.push((r, Hit::Key(KeyCode::End, KeyModifiers::NONE)));
        }
    }
}

/// `setup deps` → `deps`: the log prefix only needs the step's own name.
fn step_tag(s: &str) -> &str {
    s.strip_prefix("setup ")
        .or_else(|| s.strip_prefix("warm "))
        .unwrap_or(s)
}
