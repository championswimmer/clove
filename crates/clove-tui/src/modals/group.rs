//! `G`: files the selected clone (or the marked ones) under a group. Lists
//! the repo's groups and the one its branch suggests; typing filters them or
//! names a new one.

use crate::app::{App, Effect};
use crate::fmt::trunc;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{inner_width, modal_block, modal_rect, open_modal};
use crate::model::*;
use crate::theme::*;
use crate::ui::{Drawn, group_color};
use clove_core::groups::GroupSuggestion;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode::*, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

#[derive(Debug, Clone)]
pub struct GroupPicker {
    /// The clones to file.
    pub clones: Vec<String>,
    /// Their group, when they share one.
    pub current: Option<String>,
    /// Existing groups: name, colour name, clone count.
    pub groups: Vec<(String, Option<String>, usize)>,
    /// The suggestion naming one of the clones, if any.
    pub suggested: Option<GroupSuggestion>,
    pub input: Input,
    pub sel: usize,
    /// The clones' forks, at any depth, not among them.
    pub forks: Vec<String>,
    /// Move the forks too (tab flips it; on by default).
    pub with_forks: bool,
}

/// A row of the picker.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Group(String),
    /// The suggested group, for every clone it names (and the picked ones).
    All(String, Vec<String>),
    New(String),
    Clear,
}

impl GroupPicker {
    pub fn choices(&self) -> Vec<Choice> {
        let q = self.input.text.trim().to_lowercase();
        let hit = |n: &str| q.is_empty() || n.to_lowercase().contains(&q);
        let mut v: Vec<Choice> = vec![];
        if let Some(s) = &self.suggested
            && hit(&s.name)
        {
            if !s.existing {
                v.push(Choice::Group(s.name.clone()));
            }
            let mut all = s.clones.clone();
            all.extend(self.clones.iter().filter(|c| !s.clones.contains(c)).cloned());
            if all.len() > self.clones.len() {
                v.push(Choice::All(s.name.clone(), all));
            }
        }
        for (g, _, _) in &self.groups {
            if hit(g) && self.current.as_ref() != Some(g) && !v.contains(&Choice::Group(g.clone())) {
                v.push(Choice::Group(g.clone()));
            }
        }
        let typed = self.input.text.trim();
        if !typed.is_empty() && !self.groups.iter().any(|(g, _, _)| g == typed) {
            v.push(Choice::New(typed.to_string()));
        }
        if self.current.is_some() {
            v.push(Choice::Clear);
        }
        v
    }

    fn color(&self, g: &str) -> ratatui::style::Color {
        let picked = self
            .groups
            .iter()
            .find(|(n, _, _)| n == g)
            .and_then(|(_, c, _)| c.as_deref());
        group_color(picked, g)
    }
}

impl App {
    pub(crate) fn open_group(&mut self) {
        if self.selected_worktree().is_some() {
            self.toast(ToastKind::Info, "groups hold clones; c makes this worktree one");
            return;
        }
        let Some(d) = self.current() else { return };
        let marked: Vec<String> = self
            .list
            .marks
            .iter()
            .filter_map(|m| match m {
                Mark::Clone(n) => Some(n.clone()),
                Mark::Worktree(_) => None,
            })
            .collect();
        let clones = if marked.is_empty() {
            match self.selected_clone() {
                Some(c) => vec![c.name.clone()],
                None => return,
            }
        } else {
            marked
        };
        let of = |n: &str| {
            d.clones
                .iter()
                .find(|c| c.name == n)
                .and_then(|c| c.group.clone())
        };
        let first = of(&clones[0]);
        let current = clones.iter().all(|c| of(c) == first).then_some(first).flatten();
        let mut groups: Vec<(String, Option<String>, usize)> = vec![];
        for c in &d.clones {
            if let Some(g) = &c.group {
                match groups.iter_mut().find(|x| &x.0 == g) {
                    Some(x) => x.2 += 1,
                    None => groups.push((g.clone(), d.group_colors.get(g).cloned(), 1)),
                }
            }
        }
        groups.sort();
        let suggested = clove_core::groups::suggest_clones(&d.clones)
            .into_iter()
            .find(|s| clones.iter().any(|c| s.clones.contains(c)));
        let mut forks: Vec<String> = clones.iter().flat_map(|c| self.forks_of(c)).collect();
        forks.retain(|f| !clones.contains(f));
        forks.sort();
        forks.dedup();
        self.modal = Some(Modal::Group(GroupPicker {
            forks,
            with_forks: true,
            clones,
            current,
            groups,
            suggested,
            input: Input::default(),
            sel: 0,
        }));
    }

    pub(crate) fn group_key(&mut self, mut p: GroupPicker, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let n = p.choices().len();
        match find(KEYS, k) {
            Some(Act::Close) => return (None, vec![]),
            Some(Act::Move(d)) if n > 0 => p.sel = (p.sel as isize + d).rem_euclid(n as isize) as usize,
            Some(Act::Move(_)) => {}
            Some(Act::Forks) => p.with_forks = !p.with_forks,
            Some(Act::Pick) => {
                let Some(c) = p.choices().get(p.sel).cloned() else {
                    return (Some(Modal::Group(p)), vec![]);
                };
                let root = match self.current() {
                    Some(d) => d.root.clone(),
                    None => return (None, vec![]),
                };
                let (mut clones, group) = match c {
                    Choice::Group(g) | Choice::New(g) => (p.clones, Some(g)),
                    Choice::All(g, all) => (all, Some(g)),
                    Choice::Clear => (p.clones, None),
                };
                if p.with_forks {
                    clones.extend(
                        p.forks
                            .into_iter()
                            .filter(|f| !clones.contains(f))
                            .collect::<Vec<_>>(),
                    );
                }
                self.list.marks.clear();
                return (None, vec![Effect::SetGroup { root, clones, group }]);
            }
            None => {
                if p.input.edit(k) == Some(true) {
                    p.sel = 0;
                }
            }
        }
        (Some(Modal::Group(p)), vec![])
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Move(isize),
    Pick,
    /// Flips moving the forks too.
    Forks,
    Close,
}

/// Other keys type into the name field.
pub const KEYS: &[Binding<Act>] = &[
    bind(&[Any(Down)], "↑↓", "move", Act::Move(1)),
    bind(&[Any(Up)], "↑", "move", Act::Move(-1)),
    bind(&[Any(Enter)], "⏎", "pick", Act::Pick),
    bind(&[Any(Tab)], "tab", "forks too", Act::Forks),
    bind(&[Any(Esc)], "esc", "cancel", Act::Close),
];

pub fn hints(p: &GroupPicker) -> Vec<Hint> {
    let mut v = vec![hint(KEYS, Act::Move(1)), hint(KEYS, Act::Pick)];
    if !p.forks.is_empty() {
        v.push(hint(KEYS, Act::Forks));
    }
    v.push(hint(KEYS, Act::Close));
    v
}

const W: u16 = 60;

pub fn draw(f: &mut Frame, out: &mut Drawn, area: Rect, p: &GroupPicker) {
    let iw = inner_width(W);
    let mut lines: Vec<Line> = vec![];
    let who = match p.clones.as_slice() {
        [one] => one.clone(),
        many => format!("{} clones", many.len()),
    };
    let mut head = vec![Span::styled(trunc(&who, iw / 2), bold())];
    match &p.current {
        Some(g) => {
            head.push(Span::styled("  in ", muted()));
            head.push(Span::styled("■ ", ratatui::style::Style::new().fg(p.color(g))));
            head.push(Span::raw(g.clone()));
        }
        None => head.push(Span::styled("  in no group", muted())),
    }
    lines.push(Line::from(head));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("group ❯ ", key()),
        Span::styled(p.input.text.clone(), bold()),
        Span::styled("▏", fg(BOTTLE)),
    ]));
    lines.push(Line::from(""));
    let choices = p.choices();
    if choices.is_empty() {
        lines.push(Line::from(Span::styled(
            "no groups yet: type a name for a new one",
            muted(),
        )));
    }
    for (i, c) in choices.iter().enumerate() {
        let sel = i == p.sel;
        let mark = Span::styled(if sel { "▌ " } else { "  " }, fg(BOTTLE));
        let style = if sel {
            selected()
        } else {
            ratatui::style::Style::new()
        };
        let dot = |g: &str| Span::styled("■ ", ratatui::style::Style::new().fg(p.color(g)));
        let mut l = vec![mark];
        match c {
            Choice::Group(g) => {
                l.push(dot(g));
                l.push(Span::styled(trunc(g, iw / 2), style));
                let count = p.groups.iter().find(|x| &x.0 == g).map(|x| x.2);
                l.push(Span::styled(
                    match count {
                        Some(n) => format!("  {n} clone{}", if n == 1 { "" } else { "s" }),
                        None => "  suggested from the branch".into(),
                    },
                    muted(),
                ));
            }
            Choice::All(g, all) => {
                l.push(dot(g));
                l.push(Span::styled(
                    trunc(&format!("group these {} clones as {g}", all.len()), iw - 4),
                    style,
                ));
            }
            Choice::New(g) => {
                l.push(Span::styled("+ ", fg(BOTTLE)));
                l.push(Span::styled(trunc(&format!("new group {g}"), iw - 4), style));
            }
            Choice::Clear => {
                l.push(Span::styled("□ ", muted()));
                l.push(Span::styled("remove from group", style));
            }
        }
        lines.push(Line::from(l));
    }
    if !p.forks.is_empty() {
        let n = p.forks.len();
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(if p.with_forks { "[x] " } else { "[ ] " }, key()),
            Span::raw(format!("also move its {n} fork{}", if n == 1 { "" } else { "s" })),
            Span::styled("  tab", muted()),
        ]));
    }
    if let Some(s) = &p.suggested
        && choices.iter().any(|c| matches!(c, Choice::All(..)))
    {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            trunc(&format!("{} share the word {}", s.clones.join(", "), s.name), iw),
            muted(),
        )));
    }
    let rect = modal_rect(area, W, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("move to group", title())]);
    f.render_widget(Paragraph::new(lines).block(block), rect);
}
