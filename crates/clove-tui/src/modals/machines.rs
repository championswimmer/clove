//! `M`: other computers clove runs on (`clove machines`). Picking one opens
//! its TUI here over ssh; quitting it comes back to this one.

use crate::app::{App, Effect, Exit};
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{modal_block, modal_rect, open_modal};
use crate::model::Modal;
use crate::theme::*;
use crate::ui::Drawn;
use clove_core::machines::Machine;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode::*, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

#[derive(Debug, Clone, Default)]
pub struct MachinesView {
    pub machines: Vec<Machine>,
    /// 0 is this computer; then `machines`.
    pub sel: usize,
    pub error: Option<String>,
}

/// The machine this TUI runs on, when `clove on` (or the app) started it.
pub fn here() -> Option<&'static str> {
    static ON: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    ON.get_or_init(|| std::env::var("CLOVE_ON").ok().filter(|s| !s.is_empty()))
        .as_deref()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Move(isize),
    Open,
    Close,
}

impl App {
    pub(crate) fn open_machines(&mut self) {
        let mut v = MachinesView::default();
        match clove_core::machines::list() {
            Ok(m) => v.machines = m,
            Err(e) => v.error = Some(format!("{e:#}")),
        }
        self.modal = Some(Modal::Machines(v));
    }

    pub(crate) fn machines_key(&mut self, mut v: MachinesView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        match find(KEYS, k) {
            Some(Act::Close) => return (None, vec![]),
            Some(Act::Move(d)) => {
                let n = v.machines.len() + 1;
                v.sel = (v.sel as isize + d).rem_euclid(n as isize) as usize;
            }
            Some(Act::Open) => {
                return match v.sel.checked_sub(1).and_then(|i| v.machines.get(i)) {
                    Some(m) => {
                        self.exit = Some(Exit::On(m.name.clone()));
                        (None, vec![])
                    }
                    // This computer: from a remote TUI, quitting goes back to it.
                    None if here().is_some() => {
                        self.exit = Some(Exit::Quit);
                        (None, vec![])
                    }
                    None => (None, vec![]),
                };
            }
            None => {}
        }
        (Some(Modal::Machines(v)), vec![])
    }
}

// ---- drawing -----------------------------------------------------------

pub const KEYS: &[Binding<Act>] = &[
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "move", Act::Move(1)),
    bind(&[Any(Up), Any(Char('k'))], "↑", "move", Act::Move(-1)),
    bind(&[Any(Enter)], "⏎", "open", Act::Open),
    bind(
        &[Any(Esc), Any(Char('q')), Any(Char('M'))],
        "esc",
        "close",
        Act::Close,
    ),
];

pub fn hints() -> Vec<Hint> {
    vec![
        hint(KEYS, Act::Move(1)),
        hint(KEYS, Act::Open),
        hint(KEYS, Act::Close),
    ]
}

const W: u16 = 64;

pub fn draw(f: &mut Frame, out: &mut Drawn, area: Rect, v: &MachinesView) {
    let mut lines: Vec<Line> = vec![];
    let row = |sel: bool, name: String, detail: String, current: bool| {
        let mark = if sel { "▌ " } else { "  " };
        let style = if sel {
            selected()
        } else {
            ratatui::style::Style::new()
        };
        Line::from(vec![
            Span::styled(mark, fg(BOTTLE)),
            Span::styled(format!("{name:<16}"), style.add_modifier(Modifier::BOLD)),
            Span::styled(detail, muted()),
            Span::styled(if current { "  ● here" } else { "" }, fg(SAGE)),
        ])
    };
    lines.push(row(
        v.sel == 0,
        "this computer".into(),
        String::new(),
        here().is_none(),
    ));
    for (i, m) in v.machines.iter().enumerate() {
        lines.push(row(
            v.sel == i + 1,
            m.name.clone(),
            format!("ssh {}", m.ssh),
            here() == Some(m.name.as_str()),
        ));
    }
    lines.push(Line::from(""));
    match &v.error {
        Some(e) => lines.push(Line::from(Span::styled(format!("✗ {e}"), fg(RED)))),
        None if v.machines.is_empty() => lines.push(Line::from(Span::styled(
            "add one: clove machines add <name> <ssh destination>",
            muted(),
        ))),
        None => lines.push(Line::from(Span::styled(
            "⏎ opens its TUI over ssh; q there comes back here",
            muted(),
        ))),
    }
    let rect = modal_rect(area, W, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("machines", title())]);
    f.render_widget(Paragraph::new(lines).block(block), rect);
}
