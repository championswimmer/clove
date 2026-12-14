//! The remove dialog: one clone or worktree, or every marked row at once.

use crate::app::Exit;
use crate::app::{App, Effect};
use crate::fmt::{self, trunc, width};
use crate::jobs::Finish;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint, hit};
use crate::layout::{
    button, button_off, buttons, checkbox, inner_width, modal_block, modal_rect, open_modal, row, title_room,
};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, cut, cut_left};
use crate::ui::Drawn;
use clove_core::{CloneInfo, OtherWorktree, RemoveOptions, Teardown};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct RemoveForm {
    pub name: String,
    pub branch: Option<String>,
    pub path: PathBuf,
    pub mounted: bool,
    pub dirty: Option<bool>,
    pub ahead: Option<u32>,
    pub base: String,
    pub delete_branch: bool,
    pub force: bool,
    /// Index into [`RemoveForm::items`].
    pub focus: usize,
    /// The shell that started the TUI is inside this clone.
    pub inside: bool,
    /// A plain git worktree, not a clone: no force, `git worktree remove`.
    pub worktree: bool,
    /// Why a plain worktree can't go (locked, dirty, ...), if it can't.
    pub blocker: Option<String>,
    /// A plain worktree blocked only by things the user may override: a lock
    /// (`unlock`) and uncommitted changes (`force`).
    pub forceable: bool,
    /// A plain worktree's `git worktree lock`, and its reason.
    pub locked: bool,
    pub lock_reason: Option<String>,
    /// Lift that lock to remove it.
    pub unlock: bool,
    /// Its `git status --short` lines (at most a dozen) and how many there are.
    pub changes: Vec<String>,
    pub changes_total: usize,
    /// Marked rows removed together, one form each; empty for a single one.
    /// The toggles here then apply to all of them.
    pub batch: Vec<RemoveForm>,
    /// Its forks at any depth, deepest first (a single clone only).
    pub forks: Vec<String>,
    /// Remove those forks first; off, they stay as clones of their own.
    pub remove_forks: bool,
    /// Steps with a teardown command, in the order they run (clones only).
    pub teardown: Vec<String>,
    pub run_teardown: bool,
    /// `trash.keep` in seconds: what force does to uncommitted changes (0:
    /// they're deleted).
    pub trash_keep: u64,
}

/// The focusable rows of the remove dialog, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveItem {
    Forks,
    Teardown,
    DeleteBranch,
    Unlock,
    Force,
    Remove,
    Cancel,
}

impl RemoveForm {
    /// The remove button can't act: a plain worktree with a blocker that
    /// force doesn't lift (or force not ticked).
    fn blocked(&self) -> bool {
        // Several: each one that can't go fails on its own.
        if !self.batch.is_empty() {
            return false;
        }
        let overridden =
            self.forceable && (!self.locked || self.unlock) && (self.dirty != Some(true) || self.force);
        self.worktree && self.blocker.is_some() && !overridden
    }

    pub fn items(&self) -> Vec<RemoveItem> {
        let mut v = vec![];
        if !self.batch.is_empty() {
            let b = &self.batch;
            if b.iter().any(|f| f.branch.is_some()) {
                v.push(RemoveItem::DeleteBranch);
            }
            if b.iter().any(|f| !f.worktree) && !self.teardown.is_empty() {
                v.push(RemoveItem::Teardown);
            }
            if b.iter().any(|f| f.worktree && f.forceable && f.locked) {
                v.push(RemoveItem::Unlock);
            }
            if b.iter()
                .any(|f| !f.worktree || (f.forceable && f.dirty == Some(true)))
            {
                v.push(RemoveItem::Force);
            }
            v.extend([RemoveItem::Remove, RemoveItem::Cancel]);
            return v;
        }
        if !self.forks.is_empty() {
            v.push(RemoveItem::Forks);
        }
        if self.branch.is_some() {
            v.push(RemoveItem::DeleteBranch);
        }
        if !self.worktree && !self.teardown.is_empty() {
            v.push(RemoveItem::Teardown);
        }
        if self.worktree && self.forceable && self.locked {
            v.push(RemoveItem::Unlock);
        }
        if !self.worktree || (self.forceable && self.dirty == Some(true)) {
            v.push(RemoveItem::Force);
        }
        v.extend([RemoveItem::Remove, RemoveItem::Cancel]);
        v
    }

    pub fn focused(&self) -> RemoveItem {
        let items = self.items();
        items[self.focus.min(items.len() - 1)]
    }

    fn focus_on(&mut self, item: RemoveItem) {
        if let Some(i) = self.items().iter().position(|x| *x == item) {
            self.focus = i;
        }
    }

    /// Flips a checkbox; false for buttons.
    pub fn toggle(&mut self, item: RemoveItem) -> bool {
        match item {
            RemoveItem::DeleteBranch => self.delete_branch = !self.delete_branch,
            RemoveItem::Force => self.force = !self.force,
            RemoveItem::Unlock => self.unlock = !self.unlock,
            RemoveItem::Forks => self.remove_forks = !self.remove_forks,
            RemoveItem::Teardown => self.run_teardown = !self.run_teardown,
            _ => return false,
        }
        true
    }
}

impl App {
    fn worktree_form(&self, w: &OtherWorktree) -> RemoveForm {
        let base = self.current().map(|d| d.status.base.clone()).unwrap_or_default();
        RemoveForm {
            inside: self.start_dir.starts_with(&w.path),
            name: w.name.clone(),
            branch: w.branch.clone(),
            path: w.path.clone(),
            mounted: !w.missing,
            dirty: w.dirty,
            ahead: None,
            base,
            delete_branch: true,
            force: false,
            focus: 0,
            worktree: true,
            forceable: w.forceable(),
            locked: w.locked,
            lock_reason: w.lock_reason.clone(),
            unlock: false,
            blocker: w.blocker.clone(),
            changes: w.changes.clone(),
            changes_total: w.changes_total,
            batch: vec![],
            forks: vec![],
            remove_forks: false,
            teardown: vec![],
            run_teardown: false,
            trash_keep: 0,
        }
    }

    fn clone_form(&self, c: &CloneInfo) -> RemoveForm {
        let base = self.current().map(|d| d.status.base.clone()).unwrap_or_default();
        RemoveForm {
            name: c.name.clone(),
            branch: c.branch.clone(),
            path: c.path.clone(),
            mounted: c.mounted,
            dirty: c.dirty,
            ahead: c.ahead,
            base,
            delete_branch: true,
            force: c.dirty == Some(true),
            inside: c.path.parent().is_some_and(|m| self.start_dir.starts_with(m)),
            forks: self.forks_of(&c.name),
            remove_forks: true,
            teardown: self.teardown_names(),
            run_teardown: true,
            trash_keep: self.trash_keep(),
            ..Default::default()
        }
    }

    fn trash_keep(&self) -> u64 {
        self.current().map_or(0, |d| d.config.trash.keep_secs)
    }

    fn teardown_names(&self) -> Vec<String> {
        self.current().map_or(vec![], |d| {
            d.status
                .steps
                .iter()
                .rev()
                .filter(|s| s.teardown.is_some())
                .map(|s| s.name.clone())
                .collect()
        })
    }

    /// Forms for the marked rows that still exist and aren't busy, in list order.
    fn marked_forms(&self) -> Vec<RemoveForm> {
        let mut v = vec![];
        let Some(d) = self.current() else {
            return v;
        };
        for c in &d.clones {
            if self.marked(&Mark::Clone(c.name.clone())) && self.busy(&c.name).is_none() {
                // Marked rows go as marked: forks only when marked too.
                v.push(RemoveForm {
                    forks: vec![],
                    ..self.clone_form(c)
                });
            }
        }
        for w in &d.worktrees {
            if self.marked(&Mark::Worktree(w.path.clone())) && self.busy_worktree(&w.path).is_none() {
                v.push(self.worktree_form(w));
            }
        }
        v
    }

    pub(crate) fn open_remove(&mut self) {
        if !self.list.marks.is_empty() {
            let batch = self.marked_forms();
            if batch.is_empty() {
                return;
            }
            let base = batch[0].base.clone();
            let mut f = RemoveForm {
                base,
                delete_branch: true,
                batch,
                teardown: self.teardown_names(),
                run_teardown: true,
                trash_keep: self.trash_keep(),
                ..Default::default()
            };
            f.focus_on(RemoveItem::Remove);
            self.modal = Some(Modal::Remove(f));
            return;
        }
        if let Some(w) = self.selected_worktree().cloned() {
            if self.busy_worktree(&w.path).is_some() {
                return;
            }
            let mut f = self.worktree_form(&w);
            f.focus_on(RemoveItem::Remove);
            self.modal = Some(Modal::Remove(f));
            return;
        }
        let Some(c) = self.selected_clone().cloned() else {
            return;
        };
        if self.busy(&c.name).is_some() {
            return;
        }
        let mut f = self.clone_form(&c);
        f.focus_on(RemoveItem::Remove);
        self.modal = Some(Modal::Remove(f));
    }

    pub(crate) fn remove_form_key(&mut self, mut f: RemoveForm, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        match find(KEYS, k) {
            Some(RemoveKey::Cancel) => return (None, vec![]),
            Some(RemoveKey::Focus(d)) => {
                let n = f.items().len() as isize;
                f.focus = (f.focus as isize + d).rem_euclid(n) as usize;
            }
            Some(RemoveKey::Swap) => match f.focused() {
                RemoveItem::Remove => f.focus_on(RemoveItem::Cancel),
                RemoveItem::Cancel => f.focus_on(RemoveItem::Remove),
                _ => {}
            },
            Some(RemoveKey::Toggle) if f.toggle(f.focused()) => {}
            Some(a @ (RemoveKey::Toggle | RemoveKey::Press | RemoveKey::Yes)) => {
                // Enter on a checkbox takes the default: remove.
                if f.focused() == RemoveItem::Cancel && a != RemoveKey::Yes {
                    return (None, vec![]);
                }
                if f.blocked() {
                    let b = f.blocker.clone().unwrap_or_default();
                    let hint = if f.forceable {
                        "; tick \"discard these changes\" to remove it anyway"
                    } else {
                        ""
                    };
                    self.toast(ToastKind::Err, format!("{b}{hint}"));
                    return (Some(Modal::Remove(f)), vec![]);
                }
                let targets: Vec<RemoveForm> = if f.batch.is_empty() {
                    vec![f.clone()]
                } else {
                    // Without force, dirty clones stay (the dialog says so).
                    f.batch
                        .iter()
                        .filter(|t| f.force || t.worktree || t.dirty != Some(true))
                        .cloned()
                        .collect()
                };
                if targets.is_empty() {
                    self.toast(
                        ToastKind::Info,
                        "nothing to remove without force: all have uncommitted changes",
                    );
                    return (Some(Modal::Remove(f)), vec![]);
                }
                if targets.iter().any(|t| t.inside) {
                    // The shell sits in one of them and holds its volume: quit,
                    // move the shell to the main checkout, remove from there.
                    let Some(root) = self.root() else {
                        return (None, vec![]);
                    };
                    if !self.integrated {
                        let what = if f.batch.is_empty() {
                            "this clone"
                        } else {
                            "one of them"
                        };
                        self.toast(
                            ToastKind::Err,
                            format!("your shell is inside {what}: quit, cd out, then remove it (or `clove shell-init --install` so clove can do it)"),
                        );
                        return (Some(Modal::Remove(f)), vec![]);
                    }
                    let mut args = vec!["rm".to_string()];
                    if !f.delete_branch {
                        args.push("--keep-branch".into());
                    }
                    if !f.run_teardown {
                        args.push("--no-teardown".into());
                    }
                    if f.force {
                        args.push("--force".into());
                    }
                    if f.unlock {
                        args.push("--unlock".into());
                    }
                    if f.batch.is_empty() && f.remove_forks {
                        args.extend(f.forks.iter().cloned());
                    }
                    args.extend(targets.iter().map(|t| {
                        if t.worktree {
                            t.path.to_string_lossy().to_string()
                        } else {
                            t.name.clone()
                        }
                    }));
                    self.list.marks.clear();
                    self.exit = Some(Exit::CdThen(root, args));
                    return (None, vec![]);
                }
                // One job each: a failure is reported and the rest go on.
                let mut fx = vec![];
                for t in &targets {
                    let task = if t.worktree {
                        Task::RemoveWorktree {
                            path: t.path.clone(),
                            name: t.name.clone(),
                            delete_branch: f.delete_branch,
                            force: f.force && t.forceable,
                            unlock: f.unlock && t.forceable,
                        }
                    } else {
                        let opts = RemoveOptions {
                            force: f.force,
                            delete_branch: f.delete_branch,
                            branch_merged: false,
                            unlock: false,
                            teardown: if f.run_teardown {
                                Teardown::Run
                            } else {
                                Teardown::Skip
                            },
                            ..Default::default()
                        };
                        if t.remove_forks && !t.forks.is_empty() {
                            Task::RemoveTree {
                                name: t.name.clone(),
                                opts,
                                forks: t.forks.clone(),
                            }
                        } else {
                            Task::Remove {
                                name: t.name.clone(),
                                opts,
                            }
                        }
                    };
                    fx.extend(self.spawn(task, After::Nothing));
                }
                self.list.marks.clear();
                return (None, fx);
            }
            None => {}
        }
        (Some(Modal::Remove(f)), vec![])
    }

    /// A click on a toggle row: focus it and flip it.
    pub(crate) fn remove_row_click(&mut self, item: RemoveItem) {
        if let Some(Modal::Remove(f)) = &mut self.modal {
            f.focus_on(item);
            f.toggle(item);
        }
    }

    pub(crate) fn removed(&self, id: u64, fin: &mut Finish) -> String {
        let Some(job) = self.job(id) else {
            return String::new();
        };
        let what = match job.forks().len() {
            0 => job.subject().to_string(),
            1 => format!("{} and its fork", job.subject()),
            n => format!("{} and its {n} forks", job.subject()),
        };
        let trashed = match &job.task {
            Task::Remove { opts, .. } | Task::RemoveTree { opts, .. } => {
                !opts.purge
                    && self
                        .data
                        .get(&job.repo)
                        .is_some_and(|d| d.config.trash.keep_secs > 0)
            }
            Task::ForceRemove { .. } => self
                .data
                .get(&job.repo)
                .is_some_and(|d| d.config.trash.keep_secs > 0),
            _ => false,
        };
        if !trashed {
            return fin.ok(format!("removed {what}"));
        }
        let s = format!("moved {what} to the trash");
        let mut names = vec![job.subject().to_string()];
        names.extend(job.forks().iter().cloned());
        fin.undo = Some((
            s.clone(),
            Undo {
                root: job.repo.clone(),
                repo: job.repo_name.clone(),
                names,
            },
        ));
        s
    }

    /// In use: it goes as soon as nothing uses it.
    pub(crate) fn removed_when_free(&self, id: u64, users: Vec<String>, fin: &mut Finish) -> String {
        let subject = self.job(id).map_or("", |j| j.subject());
        let s = format!(
            "{subject} is in use by {}: removing it as soon as {} exit",
            users.join(", "),
            if users.len() == 1 { "it" } else { "they" }
        );
        fin.toast(ToastKind::Info, s.clone());
        s
    }
}

// ---- drawing -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveKey {
    Cancel,
    /// To the next (1) or previous (-1) row.
    Focus(isize),
    /// Between the two buttons.
    Swap,
    /// Flips the focused checkbox; on a button, presses it.
    Toggle,
    /// Presses the focused button; on a checkbox, removes.
    Press,
    /// Removes, whatever has focus.
    Yes,
}

pub const KEYS: &[Binding<RemoveKey>] = &[
    bind(
        &[Any(Down), Any(Char('j')), Any(Tab)],
        "↑↓",
        "move",
        RemoveKey::Focus(1),
    ),
    bind(
        &[Any(Up), Any(Char('k')), Any(BackTab)],
        "↑",
        "move",
        RemoveKey::Focus(-1),
    ),
    bind(&[Any(Left), Any(Right)], "←→", "move", RemoveKey::Swap),
    bind(&[Any(Char(' '))], "space", "toggle", RemoveKey::Toggle),
    bind(&[Any(Enter)], "⏎", "remove", RemoveKey::Press),
    bind(&[Any(Char('y'))], "y", "remove", RemoveKey::Yes),
    bind(
        &[Any(Esc), Any(Char('n')), Any(Char('q'))],
        "esc",
        "cancel",
        RemoveKey::Cancel,
    ),
];

pub fn hints(f: &RemoveForm) -> Vec<Hint> {
    let mut v = vec![hint(KEYS, RemoveKey::Focus(1))];
    if matches!(
        f.focused(),
        RemoveItem::Forks
            | RemoveItem::Teardown
            | RemoveItem::DeleteBranch
            | RemoveItem::Unlock
            | RemoveItem::Force
    ) {
        v.push(hint(KEYS, RemoveKey::Toggle));
    }
    let press = hint(KEYS, RemoveKey::Press);
    v.push(if f.focused() == RemoveItem::Cancel {
        press.label("cancel")
    } else {
        press
    });
    v.push(hint(KEYS, RemoveKey::Cancel));
    v
}

/// The dialog's width.
const W: u16 = 62;

pub fn draw(f: &mut Frame, out: &mut Drawn, area: Rect, r: &RemoveForm) {
    if !r.batch.is_empty() {
        return draw_remove_many(f, out, area, r);
    }
    let iw = inner_width(W);
    let mut lines = vec![];
    let mut tips = SpanTips::default();
    let bw = r.branch.as_deref().map(width).unwrap_or(0);
    let name_room = if bw > 0 {
        iw.saturating_sub(5 + bw.min(iw / 2))
    } else {
        iw
    };
    let (name, name_tip) = cut(&r.name, name_room);
    tips.add(0, 0, name_tip);
    let name_w = width(&name);
    let mut head = vec![Span::styled(name, bold())];
    if let Some(b) = &r.branch {
        let (b, t) = cut(b, iw.saturating_sub(name_w + 5));
        tips.add(0, 2, t);
        head.push(Span::styled("  on ", muted()));
        head.push(Span::styled(b, fg(PLUM)));
    }
    lines.push(Line::from(head));
    let (path, path_tip) = cut_left(&fmt::tilde(&r.path), iw);
    tips.add(1, 0, path_tip);
    lines.push(Line::from(Span::styled(path, muted())));
    lines.push(Line::from(""));
    if r.worktree {
        lines.push(Line::from(Span::styled(
            "plain git worktree: removed with `git worktree remove`",
            muted(),
        )));
        let gone = || {
            Line::from(Span::styled(
                "· its folder is gone: removing drops git's record of it",
                muted(),
            ))
        };
        match &r.blocker {
            Some(_) if r.forceable => {
                if r.locked {
                    let why = r.lock_reason.as_deref().unwrap_or("no reason given");
                    for l in fmt::wrap(&format!("! locked: {why}"), iw) {
                        lines.push(Line::from(Span::styled(
                            l,
                            fg(AMBER).add_modifier(Modifier::BOLD),
                        )));
                    }
                }
                if !r.mounted {
                    lines.push(gone());
                }
            }
            _ => {}
        }
        match &r.blocker {
            Some(_) if r.forceable && r.dirty != Some(true) => {}
            Some(_) if r.forceable => {
                let n = r.changes_total;
                let count = if n == 0 {
                    "uncommitted changes".to_string()
                } else {
                    format!("{n} uncommitted change{}", if n == 1 { "" } else { "s" })
                };
                lines.push(Line::from(Span::styled(
                    format!(
                        "! {count}{}{}",
                        if r.force { ", discarded on remove" } else { "" },
                        if n == 0 { "" } else { ":" }
                    ),
                    fg(AMBER).add_modifier(Modifier::BOLD),
                )));
                let shown = r.changes.len().min(6);
                for c in &r.changes[..shown] {
                    lines.push(Line::from(Span::styled(
                        format!("  {}", trunc(c, iw.saturating_sub(2))),
                        muted(),
                    )));
                }
                if n > shown {
                    lines.push(Line::from(Span::styled(
                        format!("  and {} more", n - shown),
                        muted(),
                    )));
                }
            }
            Some(b) => {
                for l in fmt::wrap(&format!("✗ {b}"), iw) {
                    lines.push(Line::from(Span::styled(
                        l,
                        fg(AMBER).add_modifier(Modifier::BOLD),
                    )));
                }
            }
            None if !r.mounted => lines.push(gone()),
            None => lines.push(Line::from(Span::styled("✓ working tree is clean", fg(SAGE)))),
        }
    } else {
        match (r.mounted, r.dirty) {
            (true, Some(true)) => {
                let what = if r.force {
                    format!("they {}", forced_fate(r))
                } else {
                    "it stays unless force".into()
                };
                for l in fmt::wrap(&format!("! uncommitted changes: {what}"), iw) {
                    lines.push(Line::from(Span::styled(
                        l,
                        fg(AMBER).add_modifier(Modifier::BOLD),
                    )));
                }
            }
            (true, Some(false)) => lines.push(Line::from(Span::styled("✓ working tree is clean", fg(SAGE)))),
            (true, None) => lines.push(Line::from(Span::styled("· working tree state unknown", muted()))),
            (false, _) => lines.push(Line::from(Span::styled(
                "○ not mounted: anything uncommitted inside the image goes too",
                muted(),
            ))),
        }
    }
    if !r.forks.is_empty() {
        let n = r.forks.len();
        let what = format!("{n} fork{}", if n == 1 { "" } else { "s" });
        let s = if r.remove_forks {
            format!("· its {what} go first:")
        } else {
            format!("· its {what} stay, as clones of their own:")
        };
        lines.push(Line::from(Span::styled(s, muted())));
        const SHOWN: usize = 6;
        for name in r.forks.iter().take(SHOWN) {
            lines.push(Line::from(vec![
                Span::styled("  ", muted()),
                Span::styled(trunc(name, iw.saturating_sub(2)), Style::new()),
            ]));
        }
        if n > SHOWN {
            lines.push(Line::from(Span::styled(
                format!("  and {} more", n - SHOWN),
                muted(),
            )));
        }
    }
    if let Some(a) = r.ahead.filter(|a| *a > 0) {
        // `-d` keeps a branch holding commits that are neither in the base
        // nor pushed, so deleting it never loses them.
        let s = format!(
            "· {a} commit{} not on {}{}",
            if a == 1 { "" } else { "s" },
            r.base,
            if r.delete_branch {
                ": branch kept if unpushed"
            } else {
                ""
            }
        );
        let (s, t) = cut(&s, iw);
        tips.add(lines.len(), 0, t);
        lines.push(Line::from(Span::styled(s, muted())));
    }
    if r.inside {
        let what = if r.worktree { "worktree" } else { "clone" };
        for l in fmt::wrap(
            &format!(
                "you're in this {what}: clove quits, moves your shell to the main checkout, then removes it"
            ),
            iw,
        ) {
            lines.push(Line::from(Span::styled(l, muted())));
        }
    }
    lines.push(Line::from(""));
    let focused = r.focused();
    // `›` marks the focused checkbox; space toggles it.
    let mut toggles = vec![];
    if !r.forks.is_empty() {
        toggles.push((lines.len(), RemoveItem::Forks));
        let n = r.forks.len();
        lines.push(checkbox(
            focused == RemoveItem::Forks,
            r.remove_forks,
            format!("also remove {n} fork{}", if n == 1 { "" } else { "s" }),
            vec![],
        ));
    }
    if let Some(b) = &r.branch {
        toggles.push((lines.len(), RemoveItem::DeleteBranch));
        let (b, t) = cut(b, iw.saturating_sub(30));
        tips.add(lines.len(), 3, t);
        lines.push(checkbox(
            focused == RemoveItem::DeleteBranch,
            r.delete_branch,
            "also delete branch ",
            vec![Span::styled(b, fg(PLUM))],
        ));
    }
    if !r.worktree && !r.teardown.is_empty() {
        toggles.push((lines.len(), RemoveItem::Teardown));
        lines.push(teardown_box(
            focused == RemoveItem::Teardown,
            r,
            iw,
            &mut tips,
            lines.len(),
        ));
    }
    if r.worktree && r.forceable && r.locked {
        toggles.push((lines.len(), RemoveItem::Unlock));
        lines.push(checkbox(
            focused == RemoveItem::Unlock,
            r.unlock,
            "unlock it (git worktree unlock)",
            vec![],
        ));
    }
    if !r.worktree || (r.forceable && r.dirty == Some(true)) {
        toggles.push((lines.len(), RemoveItem::Force));
        let label = if r.worktree {
            "discard these changes (git worktree remove --force)"
        } else {
            FORCE_LABEL
        };
        lines.push(checkbox(focused == RemoveItem::Force, r.force, label, vec![]));
    }
    lines.push(Line::from(""));
    let danger = r.force && r.dirty == Some(true) && (r.worktree || r.trash_keep == 0);
    let confirm = if danger { "discard & remove" } else { "remove" };
    let b1 = if r.blocked() {
        button_off(confirm)
    } else {
        button(confirm, focused == RemoveItem::Remove, danger)
    };
    let b2 = button("cancel", focused == RemoveItem::Cancel, false);
    let btns = buttons(
        &mut lines,
        iw,
        vec![
            (b1, hit(KEYS, RemoveKey::Yes)),
            (b2, hit(KEYS, RemoveKey::Cancel)),
        ],
    );
    let rect = modal_rect(area, W, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let prefix = if r.worktree { "remove worktree " } else { "remove " };
    let block = modal_block(vec![
        Span::styled(prefix, title()),
        Span::styled(trunc(&r.name, title_room(W, prefix)), bold()),
    ]);
    let inner = block.inner(rect);
    tips.place(&lines, inner, 0, &mut out.tips);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    for (i, item) in toggles {
        out.hits.push((row(inner, i as u16), Hit::RemoveRow(item)));
    }
    btns.place(inner, &mut out.hits);
}

const FORCE_LABEL: &str = "force: even with changes, eject if busy";

/// What force does to a clone's uncommitted changes: the trash keeps them,
/// unless it's off.
fn forced_fate(r: &RemoveForm) -> String {
    clove_core::trash::forced_changes_fate(r.trash_keep, false)
}

/// "run teardown first: db, services", the steps cut to fit.
fn teardown_box(focused: bool, r: &RemoveForm, iw: usize, tips: &mut SpanTips, row: usize) -> Line<'static> {
    let (names, t) = cut(&r.teardown.join(", "), iw.saturating_sub(26));
    tips.add(row, 3, t);
    checkbox(
        focused,
        r.run_teardown,
        "run teardown first: ",
        vec![Span::styled(names, muted())],
    )
}

/// The remove dialog for marked rows: their names, then toggles for all.
fn draw_remove_many(f: &mut Frame, out: &mut Drawn, area: Rect, r: &RemoveForm) {
    const SHOWN: usize = 8;
    let iw = inner_width(W);
    let b = &r.batch;
    let mut lines = vec![];
    let mut tips = SpanTips::default();
    for t in b.iter().take(SHOWN) {
        let mut flag = vec![];
        if t.worktree {
            flag.push(Span::styled("  worktree", muted()));
        }
        if t.dirty == Some(true) {
            flag.push(Span::styled("  dirty", fg(AMBER)));
        }
        if t.worktree && !t.forceable && t.blocker.is_some() {
            flag.push(Span::styled("  ✗ can't go", fg(AMBER)));
        }
        let fw: usize = flag.iter().map(|s| width(&s.content)).sum();
        let room = iw.saturating_sub(2 + fw);
        let bw = t.branch.as_deref().map(width).unwrap_or(0);
        let name_room = if bw > 0 {
            room.saturating_sub(5 + bw.min(room / 2))
        } else {
            room
        };
        let (name, name_tip) = cut(&t.name, name_room);
        tips.add(lines.len(), 1, name_tip);
        let name_w = width(&name);
        let mut l = vec![Span::styled("· ", muted()), Span::styled(name, bold())];
        if let Some(br) = &t.branch {
            let (br, tip) = cut(br, room.saturating_sub(name_w + 5));
            tips.add(lines.len(), 3, tip);
            l.push(Span::styled("  on ", muted()));
            l.push(Span::styled(br, fg(PLUM)));
        }
        l.extend(flag);
        lines.push(Line::from(l));
    }
    if b.len() > SHOWN {
        lines.push(Line::from(Span::styled(
            format!("  and {} more", b.len() - SHOWN),
            muted(),
        )));
    }
    lines.push(Line::from(""));
    let dirty = |wt: bool| {
        b.iter()
            .filter(|t| t.dirty == Some(true) && t.worktree == wt)
            .count()
    };
    let fate = format!("they {}", forced_fate(r));
    for (k, noun, what) in [
        (dirty(false), "clone", fate.as_str()),
        (dirty(true), "worktree", "discarded"),
    ] {
        if k == 0 {
            continue;
        }
        let what = if r.force { what } else { "kept unless force" };
        let (s, has) = if k == 1 { ("", "has") } else { ("s", "have") };
        for l in fmt::wrap(&format!("! {k} {noun}{s} {has} uncommitted changes: {what}"), iw) {
            lines.push(Line::from(Span::styled(
                l,
                fg(AMBER).add_modifier(Modifier::BOLD),
            )));
        }
    }
    if r.delete_branch {
        for l in fmt::wrap(
            &format!("· branches with unpushed work not on {} stay", r.base),
            iw,
        ) {
            lines.push(Line::from(Span::styled(l, muted())));
        }
    }
    if b.iter().any(|t| t.inside) {
        for l in fmt::wrap(
            "you're in one of them: clove quits, moves your shell to the main checkout, then removes them",
            iw,
        ) {
            lines.push(Line::from(Span::styled(l, muted())));
        }
    }
    lines.push(Line::from(""));
    let focused = r.focused();
    let mut toggles = vec![];
    for item in r.items() {
        let (on, label) = match item {
            RemoveItem::DeleteBranch => (r.delete_branch, "also delete their branches"),
            RemoveItem::Teardown => {
                toggles.push((lines.len(), item));
                lines.push(teardown_box(focused == item, r, iw, &mut tips, lines.len()));
                continue;
            }
            RemoveItem::Unlock => (r.unlock, "unlock locked worktrees"),
            RemoveItem::Force => (r.force, FORCE_LABEL),
            _ => continue,
        };
        toggles.push((lines.len(), item));
        lines.push(checkbox(focused == item, on, label, vec![]));
    }
    lines.push(Line::from(""));
    let danger = r.force
        && b.iter()
            .any(|t| t.dirty == Some(true) && (t.worktree || r.trash_keep == 0));
    let confirm = format!(
        "{} {}",
        if danger { "discard & remove" } else { "remove" },
        b.len()
    );
    let b1 = button(&confirm, focused == RemoveItem::Remove, danger);
    let b2 = button("cancel", focused == RemoveItem::Cancel, false);
    let btns = buttons(
        &mut lines,
        iw,
        vec![
            (b1, hit(KEYS, RemoveKey::Yes)),
            (b2, hit(KEYS, RemoveKey::Cancel)),
        ],
    );
    let rect = modal_rect(area, W, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let wts = b.iter().filter(|t| t.worktree).count();
    let n = |k: usize, one: &str| format!("{k} {one}{}", if k == 1 { "" } else { "s" });
    let what = match (b.len() - wts, wts) {
        (c, 0) => n(c, "clone"),
        (0, w) => n(w, "worktree"),
        (c, w) => format!("{}, {}", n(c, "clone"), n(w, "worktree")),
    };
    let block = modal_block(vec![Span::styled("remove ", title()), Span::styled(what, bold())]);
    let inner = block.inner(rect);
    tips.place(&lines, inner, 0, &mut out.tips);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    for (i, item) in toggles {
        out.hits.push((row(inner, i as u16), Hit::RemoveRow(item)));
    }
    btns.place(inner, &mut out.hits);
}
