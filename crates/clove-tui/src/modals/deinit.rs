//! Stops using clove on the current repo (`clove deinit --all`): checks the
//! clones first, lists what goes and what work would be lost, then asks.

use crate::app::{App, Effect};
use crate::fmt::{self, pad, trunc, trunc_left, width};
use crate::jobs::Finish;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint, hit};
use crate::layout::{
    button, button_off, buttons, checkbox, inner_width, modal_block, modal_width, open_modal, row,
    tall_modal_rect, title_room,
};
use crate::model::*;
use crate::theme::*;
use crate::ui::Drawn;
use clove_core::{DeinitAll, DeinitPlan};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct DeinitView {
    pub root: PathBuf,
    pub name: String,
    /// None while the clones are being checked.
    pub plan: Option<DeinitPlan>,
    pub error: Option<String>,
    pub force: bool,
    pub focus_cancel: bool,
    pub started_ms: u64,
}

impl DeinitView {
    fn risky(&self) -> usize {
        self.plan.as_ref().map_or(0, |p| p.needs_force().len())
    }

    /// The plan is in and nothing it found needs force, or force is ticked.
    pub fn ready(&self) -> bool {
        self.plan.is_some() && (self.risky() == 0 || self.force)
    }
}

impl App {
    /// `x`: checks the clones, then asks before removing the repo from clove.
    pub(crate) fn open_deinit(&mut self) -> Vec<Effect> {
        let Some(repo) = self.repo().cloned() else {
            return vec![];
        };
        if !self.has_golden() {
            return vec![];
        }
        self.modal = Some(Modal::Deinit(DeinitView {
            root: repo.root,
            name: repo.name,
            plan: None,
            error: None,
            force: false,
            focus_cancel: false,
            started_ms: self.now_ms,
        }));
        self.spawn(Task::DeinitPlan, After::Nothing)
    }

    pub(crate) fn deinit_key(&mut self, mut v: DeinitView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        match find(KEYS, k) {
            Some(DeinitKey::Cancel) => return (None, vec![]),
            Some(DeinitKey::Swap) => v.focus_cancel = !v.focus_cancel,
            Some(DeinitKey::Force) if v.risky() > 0 => v.force = !v.force,
            Some(DeinitKey::Press) if v.focus_cancel => return (None, vec![]),
            Some(DeinitKey::Press) if v.plan.is_some() && !v.ready() => {
                self.toast(
                    ToastKind::Err,
                    "some clones hold work that would be lost, or are in use; tick force to go ahead",
                );
            }
            Some(DeinitKey::Yes) if !v.ready() => {}
            Some(DeinitKey::Press | DeinitKey::Yes) if v.ready() => {
                let force = v.force && v.risky() > 0;
                return (None, self.spawn(Task::Deinit { force }, After::Nothing));
            }
            _ => {}
        }
        (Some(Modal::Deinit(v)), vec![])
    }

    pub(crate) fn deinit_planned(&mut self, plan: DeinitPlan) -> String {
        if let Some(Modal::Deinit(v)) = &mut self.modal
            && v.root == plan.root
        {
            v.plan = Some(plan);
        }
        String::new()
    }

    pub(crate) fn deinit_plan_failed(&mut self, msg: &str) {
        if let Some(Modal::Deinit(v)) = &mut self.modal {
            v.error = Some(msg.to_string());
        }
    }

    pub(crate) fn deinited(&mut self, d: DeinitAll, fin: &mut Finish) -> String {
        let n = d.removed.len();
        fin.ok(format!(
            "clove no longer manages {}: {n} clone{} removed, {} freed",
            d.deinit,
            if n == 1 { "" } else { "s" },
            fmt::bytes(d.freed_bytes)
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeinitKey {
    Press,
    /// Remove, whichever button has focus: what a click on it replays.
    Yes,
    Swap,
    Force,
    Cancel,
}

pub const KEYS: &[Binding<DeinitKey>] = &[
    bind(&[Any(Enter)], "⏎", "remove from clove", DeinitKey::Press),
    bind(&[Any(Char('y'))], "y", "remove from clove", DeinitKey::Yes),
    bind(
        &[Any(Tab), Any(BackTab), Any(Left), Any(Right)],
        "tab",
        "move",
        DeinitKey::Swap,
    ),
    bind(
        &[Any(Char(' ')), Any(Char('f'))],
        "space",
        "force",
        DeinitKey::Force,
    ),
    bind(
        &[Any(Esc), Any(Char('n')), Any(Char('q'))],
        "esc",
        "cancel",
        DeinitKey::Cancel,
    ),
];

pub fn hints(v: &DeinitView) -> Vec<Hint> {
    let mut out = vec![hint(KEYS, DeinitKey::Swap)];
    if v.risky() > 0 {
        out.push(hint(KEYS, DeinitKey::Force));
    }
    let press = hint(KEYS, DeinitKey::Press);
    out.push(if v.focus_cancel {
        press.label("cancel")
    } else {
        press
    });
    out.push(hint(KEYS, DeinitKey::Cancel));
    out
}

const W: u16 = 78;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, v: &DeinitView) {
    let w = modal_width(area, W);
    let iw = inner_width(w);
    let mut lines = vec![Line::from(Span::styled(
        trunc_left(&fmt::tilde(&v.root), iw),
        muted(),
    ))];
    lines.push(Line::from(""));
    let mut force_row = None;
    match (&v.plan, &v.error) {
        (_, Some(e)) => {
            for l in fmt::wrap(&format!("✗ {e}"), iw) {
                lines.push(Line::from(Span::styled(l, fg(RED))));
            }
        }
        (None, None) => {
            let secs = app.now_ms.saturating_sub(v.started_ms) / 1000;
            let took = if secs >= 1 {
                format!("  {secs}s")
            } else {
                String::new()
            };
            lines.push(Line::from(Span::styled(
                format!(
                    "{} checking the clones for uncommitted and unpushed work{took}",
                    spinner(app.now_ms)
                ),
                muted(),
            )));
        }
        (Some(p), None) => {
            let n = p.clones.len();
            let mut what = vec![];
            if n > 0 {
                what.push(format!("{n} clone{}", if n == 1 { "" } else { "s" }));
            }
            if p.trash > 0 {
                what.push(format!("{} in the trash", p.trash));
            }
            what.push("the golden image".into());
            let say = format!("Deletes {}, freeing {}.", what.join(", "), fmt::bytes(p.bytes));
            for l in fmt::wrap(&say, iw) {
                lines.push(Line::from(l));
            }
            for l in fmt::wrap(
                "The checkout, its branches and .clove.toml stay; `clove init` sets it up again.",
                iw,
            ) {
                lines.push(Line::from(Span::styled(l, muted())));
            }
            if n > 0 {
                lines.push(Line::from(""));
            }
            let nw = p.clones.iter().map(|c| width(&c.name)).max().unwrap_or(4).min(28);
            for c in &p.clones {
                let (icon, st, why) = match c.risk() {
                    Some(why) => ("! ", fg(AMBER), why),
                    None => ("· ", muted(), c.branch.clone().unwrap_or_default()),
                };
                let room = iw.saturating_sub(nw + 4);
                lines.push(Line::from(vec![
                    Span::styled(icon, st),
                    Span::styled(pad(&trunc(&c.name, nw), nw), bold()),
                    Span::raw("  "),
                    Span::styled(trunc(&why, room), st),
                ]));
            }
            if v.risky() > 0 {
                lines.push(Line::from(""));
                force_row = Some(lines.len());
                lines.push(checkbox(
                    false,
                    v.force,
                    "force: delete uncommitted changes for good, unmount busy clones",
                    vec![],
                ));
                lines.push(Line::from(Span::styled(
                    "    commits stay on their branches either way",
                    muted(),
                )));
            }
        }
    }
    lines.push(Line::from(""));
    let go = if v.ready() {
        button("remove from clove", !v.focus_cancel, true)
    } else {
        button_off("remove from clove")
    };
    let btns = buttons(
        &mut lines,
        iw,
        vec![
            (go, hit(KEYS, DeinitKey::Yes)),
            (
                button("cancel", v.focus_cancel, false),
                hit(KEYS, DeinitKey::Cancel),
            ),
        ],
    );
    let rect = tall_modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let prefix = "remove from clove: ";
    let block = modal_block(vec![
        Span::styled(prefix, title()),
        Span::styled(trunc(&v.name, title_room(w, prefix)), bold()),
    ]);
    let inner = block.inner(rect);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    if let Some(i) = force_row {
        out.hits.push((row(inner, i as u16), hit(KEYS, DeinitKey::Force)));
    }
    btns.place(inner, &mut out.hits);
}
