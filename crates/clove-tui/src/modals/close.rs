//! Closes a clone's PR and removes it (`clove close`): asks first, listing
//! what it will do.

use crate::app::{App, Effect};
use crate::fmt::{self, trunc, trunc_left};
use crate::jobs::Finish;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{
    button, buttons, checkbox, inner_width, modal_block, modal_rect, open_modal, row, title_room,
};
use crate::model::*;
use crate::theme::*;
use crate::ui::Drawn;
use clove_core::{CloseOptions, Closed, PrState};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseItem {
    KeepRemote,
    Force,
    #[default]
    Close,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct CloseForm {
    pub name: String,
    pub path: PathBuf,
    pub branch: Option<String>,
    pub dirty: Option<bool>,
    /// The PR as clove last saw it (number, state); the close checks GitHub again.
    pub pr: Option<(u32, PrState)>,
    pub keep_remote: bool,
    pub force: bool,
    pub focus: CloseItem,
}

impl CloseForm {
    fn items(&self) -> Vec<CloseItem> {
        let mut v = vec![];
        if self.branch.is_some() {
            v.push(CloseItem::KeepRemote);
        }
        if self.dirty == Some(true) {
            v.push(CloseItem::Force);
        }
        v.extend([CloseItem::Close, CloseItem::Cancel]);
        v
    }

    fn move_focus(&mut self, d: isize) {
        let items = self.items();
        let n = items.len() as isize;
        let i = items.iter().position(|x| *x == self.focus).unwrap_or(0) as isize;
        self.focus = items[((i + d).rem_euclid(n)) as usize];
    }

    pub fn toggle(&mut self, item: CloseItem) -> bool {
        match item {
            CloseItem::KeepRemote => self.keep_remote = !self.keep_remote,
            CloseItem::Force => self.force = !self.force,
            _ => return false,
        }
        true
    }

    /// The three things it will do, as clove knows them before asking GitHub.
    pub fn steps(&self, remote: &str) -> Vec<String> {
        let pr = match self.pr {
            Some((n, PrState::Open)) => format!("close PR #{n} on GitHub"),
            Some((n, PrState::Merged)) => format!("PR #{n} is merged: leave it"),
            Some((n, PrState::Closed)) => format!("PR #{n} is closed: leave it"),
            None => "close its PR on GitHub, if it has one open".into(),
        };
        let mut v = vec![pr, format!("move {} to the trash (T brings it back)", self.name)];
        if let Some(b) = &self.branch {
            v.push(if self.keep_remote {
                format!("delete branch {b}; keep {remote}/{b}")
            } else {
                format!("delete branch {b}, and {remote}/{b} unless someone pushed to it since")
            });
        }
        v
    }
}

impl App {
    pub(crate) fn open_close(&mut self) {
        let Some(c) = self.selected_clone().cloned() else {
            return;
        };
        if self.busy(&c.name).is_some() {
            return;
        }
        let pr = self
            .current()
            .and_then(|d| d.prs.get(&c.name))
            .and_then(|m| m.pr.as_ref())
            .map(|p| (p.number, p.state.clone()));
        self.modal = Some(Modal::Close(CloseForm {
            name: c.name,
            path: c.path,
            branch: c.branch,
            dirty: c.dirty,
            pr,
            keep_remote: false,
            force: false,
            focus: CloseItem::Close,
        }));
    }

    pub(crate) fn close_key(&mut self, mut f: CloseForm, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        match find(KEYS, k) {
            Some(CloseKey::Cancel) => return (None, vec![]),
            Some(CloseKey::Focus(d)) => f.move_focus(d),
            Some(CloseKey::Toggle) if f.toggle(f.focus) => {}
            Some(CloseKey::Toggle | CloseKey::Press) if f.focus == CloseItem::Cancel => {
                return (None, vec![]);
            }
            Some(CloseKey::Toggle | CloseKey::Press) => {
                if f.dirty == Some(true) && !f.force {
                    self.toast(
                        ToastKind::Err,
                        "it has uncommitted changes; tick force to send them to the trash with it",
                    );
                    return (Some(Modal::Close(f)), vec![]);
                }
                let task = Task::Close {
                    name: f.name.clone(),
                    opts: CloseOptions {
                        force: f.force,
                        keep_remote: f.keep_remote,
                        comment: None,
                    },
                };
                return (None, self.spawn(task, After::Nothing));
            }
            None => {}
        }
        (Some(Modal::Close(f)), vec![])
    }

    pub(crate) fn close_row_click(&mut self, item: CloseItem) -> Vec<Effect> {
        let Some(Modal::Close(f)) = &mut self.modal else {
            return vec![];
        };
        f.focus = item;
        if f.toggle(item) {
            return vec![];
        }
        self.on_modal_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
    }

    pub(crate) fn closed(&mut self, d: Closed, fin: &mut Finish) -> String {
        fin.ok(d.done.join(" · "))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseKey {
    Cancel,
    Focus(isize),
    Toggle,
    Press,
}

pub const KEYS: &[Binding<CloseKey>] = &[
    bind(&[Any(Tab), Any(Down)], "tab", "move", CloseKey::Focus(1)),
    bind(&[Any(BackTab), Any(Up)], "⇧tab", "move", CloseKey::Focus(-1)),
    bind(&[Any(Char(' '))], "space", "toggle", CloseKey::Toggle),
    bind(
        &[Any(Enter), Any(Char('y'))],
        "⏎",
        "close PR & remove",
        CloseKey::Press,
    ),
    bind(&[Any(Esc), Any(Char('n'))], "esc", "cancel", CloseKey::Cancel),
];

pub fn hints(f: &CloseForm) -> Vec<Hint> {
    let mut v = vec![hint(KEYS, CloseKey::Focus(1))];
    if matches!(f.focus, CloseItem::KeepRemote | CloseItem::Force) {
        v.push(hint(KEYS, CloseKey::Toggle));
    }
    v.push(hint(KEYS, CloseKey::Press));
    v.push(hint(KEYS, CloseKey::Cancel));
    v
}

const W: u16 = 64;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, r: &CloseForm) {
    let iw = inner_width(W);
    let remote = app
        .current()
        .and_then(|d| d.status.base.split_once('/').map(|(r, _)| r.to_string()))
        .unwrap_or_else(|| "origin".into());
    let mut lines = vec![];
    let mut head = vec![Span::styled(trunc(&r.name, iw / 2), bold())];
    if let Some(b) = &r.branch {
        head.push(Span::styled("  on ", muted()));
        head.push(Span::styled(trunc(b, iw / 2), fg(PLUM)));
    }
    lines.push(Line::from(head));
    lines.push(Line::from(Span::styled(
        trunc_left(&fmt::tilde(&r.path), iw),
        muted(),
    )));
    lines.push(Line::from(""));
    for (i, s) in r.steps(&remote).iter().enumerate() {
        for (j, l) in fmt::wrap(s, iw.saturating_sub(3)).into_iter().enumerate() {
            let n = if j == 0 {
                format!("{}. ", i + 1)
            } else {
                "   ".into()
            };
            lines.push(Line::from(vec![Span::styled(n, muted()), Span::raw(l)]));
        }
    }
    if r.dirty == Some(true) {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "! uncommitted changes: they go to the trash with it if forced",
            fg(AMBER),
        )));
    }
    lines.push(Line::from(""));
    let mut toggles = vec![];
    for item in r.items() {
        let (on, label) = match item {
            CloseItem::KeepRemote => (r.keep_remote, "keep the remote branch"),
            CloseItem::Force => (r.force, "force: even with uncommitted changes"),
            _ => continue,
        };
        toggles.push((lines.len(), item));
        lines.push(checkbox(r.focus == item, on, label, vec![]));
    }
    if !toggles.is_empty() {
        lines.push(Line::from(""));
    }
    let b1 = button("close PR & remove", r.focus == CloseItem::Close, true);
    let b2 = button("cancel", r.focus == CloseItem::Cancel, false);
    let btns = buttons(
        &mut lines,
        iw,
        vec![
            (b1, Hit::CloseRow(CloseItem::Close)),
            (b2, Hit::CloseRow(CloseItem::Cancel)),
        ],
    );
    let rect = modal_rect(area, W, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let prefix = "close ";
    let block = modal_block(vec![
        Span::styled(prefix, title()),
        Span::styled(trunc(&r.name, title_room(W, prefix)), bold()),
    ]);
    let inner = block.inner(rect);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    for (i, item) in toggles {
        out.hits.push((row(inner, i as u16), Hit::CloseRow(item)));
    }
    btns.place(inner, &mut out.hits);
}
