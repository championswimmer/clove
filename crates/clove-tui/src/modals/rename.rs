//! Gives a clone a new name; its branch may follow. Or renames only its branch.

use crate::app::{App, Effect};
use crate::fmt::{self, trunc, trunc_left, width};
use crate::jobs::Finish;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{
    button, button_off, buttons, checkbox, inner_width, modal_block, modal_rect, open_modal, row, title_room,
};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::cut_left;
use crate::ui::Drawn;
use clove_core::repo::sanitize_name;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;

/// What has focus in the rename dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenameItem {
    #[default]
    Name,
    KeepBranch,
    Force,
    BranchOnly,
    Rename,
    Cancel,
}

/// Gives a clone a new name.
#[derive(Debug, Clone)]
pub struct RenameForm {
    pub name: String,
    pub path: PathBuf,
    pub branch: Option<String>,
    /// The clone's new name.
    pub input: Input,
    /// The branch's new name, when renaming only the branch.
    pub branch_input: Input,
    pub keep_branch: bool,
    pub force: bool,
    /// Rename only the branch: the clone keeps its name and folder.
    pub branch_only: bool,
    pub focus: RenameItem,
}

impl RenameForm {
    pub const ITEMS: [RenameItem; 6] = [
        RenameItem::Name,
        RenameItem::KeepBranch,
        RenameItem::Force,
        RenameItem::BranchOnly,
        RenameItem::Rename,
        RenameItem::Cancel,
    ];

    /// Whether `item` is on screen.
    fn shows(&self, item: RenameItem) -> bool {
        match item {
            RenameItem::KeepBranch => self.branch.is_some() && !self.branch_only,
            RenameItem::Force => !self.branch_only,
            RenameItem::BranchOnly => self.branch.is_some(),
            _ => true,
        }
    }

    fn move_focus(&mut self, d: isize) {
        let n = Self::ITEMS.len() as isize;
        let mut i = Self::ITEMS.iter().position(|x| *x == self.focus).unwrap_or(0) as isize;
        loop {
            i = (i + d).rem_euclid(n);
            if self.shows(Self::ITEMS[i as usize]) {
                break;
            }
        }
        self.focus = Self::ITEMS[i as usize];
    }

    /// Flips a checkbox; false for the field and buttons.
    pub fn toggle(&mut self, item: RenameItem) -> bool {
        match item {
            RenameItem::KeepBranch => self.keep_branch = !self.keep_branch,
            RenameItem::Force => self.force = !self.force,
            RenameItem::BranchOnly => self.branch_only = !self.branch_only,
            _ => return false,
        }
        true
    }

    /// The field being typed in: the clone's name, or the branch's.
    pub fn field(&self) -> &Input {
        if self.branch_only {
            &self.branch_input
        } else {
            &self.input
        }
    }

    fn field_mut(&mut self) -> &mut Input {
        if self.branch_only {
            &mut self.branch_input
        } else {
            &mut self.input
        }
    }
}

impl App {
    pub(crate) fn open_rename(&mut self) {
        if self.selected_worktree().is_some() {
            self.toast(
                ToastKind::Info,
                "N renames a clone; for a plain git worktree, `git worktree move`",
            );
            return;
        }
        let Some(c) = self.selected_clone().cloned() else {
            return;
        };
        if self.busy(&c.name).is_some() {
            return;
        }
        self.modal = Some(Modal::Rename(RenameForm {
            input: Input::new(&c.name),
            branch_input: Input::new(c.branch.as_deref().unwrap_or_default()),
            name: c.name,
            path: c.path,
            branch: c.branch,
            keep_branch: false,
            force: false,
            branch_only: false,
            focus: RenameItem::Name,
        }));
    }

    /// What renaming to the typed name does, or why it can't: (summary, error).
    /// The branch line is the likely outcome; the core decides for sure
    /// (a branch with an upstream but no origin ref also stays).
    pub fn rename_preview(&self, f: &RenameForm) -> (Vec<String>, Option<String>) {
        let has = |kind: RefKind, n: &str| self.branches.refs.iter().any(|r| r.kind == kind && r.name == n);
        if f.branch_only
            && let Some(cur) = &f.branch
        {
            let b = f.branch_input.text.trim();
            if b.is_empty() || b.contains(char::is_whitespace) {
                return (vec![], Some("type a branch name, without spaces".into()));
            }
            if b == cur {
                return (vec![], Some("that's its branch already".into()));
            }
            if has(RefKind::Local, b) {
                return (vec![], Some(format!("branch {b} already exists")));
            }
            let mut lines = vec![format!("branch {cur} → {b}")];
            if has(RefKind::Remote, &format!("origin/{cur}")) {
                lines.push(format!("origin/{cur} keeps the old name, and so does any PR"));
            }
            return (lines, None);
        }
        let raw = f.input.text.trim();
        let to = sanitize_name(raw);
        if to.is_empty() {
            return (vec![], Some("type a name: letters, digits, . _ -".into()));
        }
        if to == f.name {
            return (vec![], Some("that's its name already".into()));
        }
        let d = self.current();
        if d.is_some_and(|d| d.clones.iter().any(|c| c.name == to)) {
            return (vec![], Some(format!("clone `{to}` already exists")));
        }
        let mut lines = vec![];
        if let Some(d) = d {
            match d.clones.iter().find(|c| c.name == f.name) {
                Some(c) if c.placed => lines.push(format!("stays at {}", fmt::tilde(&c.path))),
                Some(c) if c.path == d.status.clone_root.join(&c.name) => {
                    lines.push(format!("→ {}", fmt::tilde(&d.status.clone_root.join(&to))))
                }
                _ => lines.push(format!(
                    "→ {}",
                    fmt::tilde(&d.status.clone_root.join(&to).join(&d.status.name))
                )),
            }
        }
        match &f.branch {
            None => {}
            Some(b) if f.keep_branch => lines.push(format!("branch {b} stays")),
            Some(b) if sanitize_name(b) != f.name => {
                lines.push(format!("branch {b} stays: it isn't named after the clone"))
            }
            Some(b) if has(RefKind::Remote, &format!("origin/{b}")) => {
                lines.push(format!("branch {b} stays: it was pushed"))
            }
            Some(b) => {
                let target = if sanitize_name(raw) == to && !raw.contains(char::is_whitespace) {
                    raw.to_string()
                } else {
                    to.clone()
                };
                if &target == b {
                    lines.push(format!("branch {b} stays"));
                } else if has(RefKind::Local, &target) {
                    lines.push(format!("branch {b} stays: a branch {target} exists"));
                } else {
                    lines.push(format!("branch {b} → {target}"));
                }
            }
        }
        (lines, None)
    }

    pub(crate) fn rename_key(&mut self, mut f: RenameForm, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let typing = f.focus == RenameItem::Name;
        match find(KEYS, k) {
            Some(RenameKey::Cancel) => return (None, vec![]),
            Some(RenameKey::Focus(d)) => f.move_focus(d),
            Some(RenameKey::Press) if f.focus == RenameItem::Cancel => return (None, vec![]),
            Some(RenameKey::Press) => {
                if let (_, Some(err)) = self.rename_preview(&f) {
                    self.toast(ToastKind::Err, err);
                    return (Some(Modal::Rename(f)), vec![]);
                }
                let task = if f.branch_only {
                    Task::Rename {
                        name: f.name.clone(),
                        to: f.name.clone(),
                        keep_branch: false,
                        branch: Some(f.branch_input.text.trim().to_string()),
                        force: false,
                    }
                } else {
                    Task::Rename {
                        name: f.name.clone(),
                        to: f.input.text.trim().to_string(),
                        keep_branch: f.keep_branch,
                        branch: None,
                        force: f.force,
                    }
                };
                return (None, self.spawn(task, After::Nothing));
            }
            Some(RenameKey::Toggle) if !typing => {
                if !f.toggle(f.focus) {
                    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
                    return self.rename_key(f, enter);
                }
            }
            Some(RenameKey::Side(d)) if !typing => f.move_focus(d),
            _ if !typing => {}
            _ => {
                f.field_mut().edit(k);
            }
        }
        (Some(Modal::Rename(f)), vec![])
    }

    /// A click on a row or button: focus it, then toggle or press it.
    pub(crate) fn rename_row_click(&mut self, item: RenameItem) -> Vec<Effect> {
        let Some(Modal::Rename(f)) = &mut self.modal else {
            return vec![];
        };
        f.focus = item;
        if f.toggle(item) || item == RenameItem::Name {
            return vec![];
        }
        self.on_modal_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
    }

    pub(crate) fn renamed(&mut self, d: clove_core::Renamed, fin: &mut Finish) -> String {
        let branch = match (&d.old_branch, &d.clone.branch) {
            (Some(old), Some(new)) if d.branch_renamed => Some(format!("branch {old} → {new}")),
            _ => None,
        };
        let s = match branch {
            Some(b) if d.from == d.clone.name => format!("renamed {b} in {}", d.from),
            Some(b) => format!("renamed {} to {} · {b}", d.from, d.clone.name),
            None => format!("renamed {} to {}", d.from, d.clone.name),
        };
        let s = fin.ok(s);
        if let Some(note) = d.branch_note {
            fin.toast(ToastKind::Info, note);
        }
        if let Some(remote) = d.pushed {
            fin.toast(
                ToastKind::Info,
                format!("{remote} keeps the old name, and so does any PR from it"),
            );
        }
        self.list.pending_select = Some(d.clone.name);
        s
    }
}

// ---- drawing -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameKey {
    Cancel,
    /// To the next (1) or previous (-1) row.
    Focus(isize),
    /// The same off the name field; on it, the cursor moves.
    Side(isize),
    /// Flips the focused checkbox; on a button, presses it.
    Toggle,
    Press,
}

/// On the name field, other keys (and space, ← →) edit it.
pub const KEYS: &[Binding<RenameKey>] = &[
    bind(&[Any(Tab), Any(Down)], "tab", "move", RenameKey::Focus(1)),
    bind(&[Any(BackTab), Any(Up)], "⇧tab", "move", RenameKey::Focus(-1)),
    bind(&[Any(Right)], "→", "move", RenameKey::Side(1)),
    bind(&[Any(Left)], "←", "move", RenameKey::Side(-1)),
    bind(&[Any(Char(' '))], "space", "toggle", RenameKey::Toggle),
    bind(&[Any(Enter)], "⏎", "rename", RenameKey::Press),
    bind(&[Any(Esc)], "esc", "cancel", RenameKey::Cancel),
];

pub fn hints(f: &RenameForm) -> Vec<Hint> {
    let mut v = vec![hint(KEYS, RenameKey::Focus(1))];
    if matches!(
        f.focus,
        RenameItem::KeepBranch | RenameItem::Force | RenameItem::BranchOnly
    ) {
        v.push(hint(KEYS, RenameKey::Toggle));
    }
    let press = hint(KEYS, RenameKey::Press);
    v.push(if f.focus == RenameItem::Cancel {
        press.label("cancel")
    } else {
        press
    });
    v.push(hint(KEYS, RenameKey::Cancel));
    v
}

/// The dialog's width.
const W: u16 = 62;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, r: &RenameForm) {
    let iw = inner_width(W);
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
    let field_line = lines.len();
    let prefix = if r.branch_only { "branch ❯ " } else { "name ❯ " };
    let pw = width(prefix);
    let tw = iw.saturating_sub(pw + 1);
    let typing = r.focus == RenameItem::Name;
    let (shown, _) = cut_left(&r.field().text, tw);
    lines.push(Line::from(vec![
        Span::styled(prefix, if typing { key() } else { muted() }),
        Span::styled(shown, if typing { bold() } else { Style::new() }),
    ]));
    let (preview, err) = app.rename_preview(r);
    match &err {
        Some(e) => lines.push(Line::from(Span::styled(trunc(&format!("✗ {e}"), iw), fg(RED)))),
        None => {
            for p in preview {
                lines.push(Line::from(Span::styled(trunc_left(&p, iw), muted())));
            }
        }
    }
    lines.push(Line::from(""));
    let about = if r.branch_only {
        "only the branch is renamed: the clone keeps its name and folder, so what works in it carries on"
    } else {
        "its folder moves, so shells, editors and dev servers in it would lose their place: it refuses while something uses it"
    };
    for l in fmt::wrap(about, iw) {
        lines.push(Line::from(Span::styled(l, muted())));
    }
    lines.push(Line::from(""));
    let mut toggles = vec![];
    for (item, on, label) in [
        (RenameItem::KeepBranch, r.keep_branch, "keep the branch's name"),
        (RenameItem::Force, r.force, "force: rename even if in use"),
        (
            RenameItem::BranchOnly,
            r.branch_only,
            "only the branch: keep the clone's name and folder",
        ),
    ] {
        if r.shows(item) {
            toggles.push((lines.len(), item));
            lines.push(checkbox(r.focus == item, on, label, vec![]));
        }
    }
    lines.push(Line::from(""));
    let b1 = if err.is_some() {
        button_off("rename")
    } else {
        button("rename", r.focus == RenameItem::Rename, false)
    };
    let b2 = button("cancel", r.focus == RenameItem::Cancel, false);
    let btns = buttons(
        &mut lines,
        iw,
        vec![
            (b1, Hit::RenameRow(RenameItem::Rename)),
            (b2, Hit::RenameRow(RenameItem::Cancel)),
        ],
    );
    let rect = modal_rect(area, W, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![
        Span::styled("rename ", title()),
        Span::styled(trunc(&r.name, title_room(W, "rename ")), bold()),
    ]);
    let inner = block.inner(rect);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    let fr = row(inner, field_line as u16);
    out.hits.push((fr, Hit::RenameRow(RenameItem::Name)));
    if typing && fr.height > 0 {
        let before: String = r.field().text.chars().take(r.field().cursor).collect();
        let cx = width(&before).min(tw) as u16;
        f.set_cursor_position(Position::new(fr.x + pw as u16 + cx, fr.y));
    }
    for (i, item) in toggles {
        out.hits.push((row(inner, i as u16), Hit::RenameRow(item)));
    }
    btns.place(inner, &mut out.hits);
}
