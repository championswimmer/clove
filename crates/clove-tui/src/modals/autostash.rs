//! Offered when an update finds uncommitted changes: set them aside and
//! reapply them after, for this update only?

use crate::app::{App, Effect};
use crate::fmt;
use crate::keys::{Ask, Binding, Hint, Key::Any, bind, find, hint, hit};
use crate::layout::{button, buttons, inner_width, modal_block, modal_rect, modal_width, open_modal};
use crate::model::*;
use crate::theme::*;
use crate::ui::Drawn;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

#[derive(Debug, Clone)]
pub struct AutostashOffer {
    pub name: String,
    /// Cancel has focus (else autostash).
    pub focus_no: bool,
}

impl App {
    pub(crate) fn autostash_offer_key(
        &mut self,
        mut o: AutostashOffer,
        k: KeyEvent,
    ) -> (Option<Modal>, Vec<Effect>) {
        match find(KEYS, k) {
            Some(Ask::No) => (None, vec![]),
            Some(Ask::Swap) => {
                o.focus_no = !o.focus_no;
                (Some(Modal::AutostashOffer(o)), vec![])
            }
            Some(Ask::Press) if o.focus_no => (None, vec![]),
            Some(Ask::Press | Ask::Yes) => {
                let task = Task::Update {
                    name: o.name,
                    step: UpdateStep::Autostash,
                };
                (None, self.spawn(task, After::Nothing))
            }
            Some(Ask::Force) | None => (Some(Modal::AutostashOffer(o)), vec![]),
        }
    }

    /// An update refused for uncommitted changes: offer to autostash once.
    /// False when the failure is another one, or another modal is open.
    pub(crate) fn update_refused(&mut self, task: &Task, e: &TaskError) -> bool {
        let Task::Update {
            name,
            step: UpdateStep::Run,
        } = task
        else {
            return false;
        };
        if !matches!(e.refusal, Some(clove_core::Refusal::Dirty { .. })) || self.modal.is_some() {
            return false;
        }
        self.modal = Some(Modal::AutostashOffer(AutostashOffer {
            name: name.clone(),
            focus_no: false,
        }));
        true
    }
}

// ---- drawing -----------------------------------------------------------

pub const KEYS: &[Binding<Ask>] = &[
    bind(&[Any(Char('y'))], "y", "autostash", Ask::Yes),
    bind(&[Any(Enter), Any(Char(' '))], "⏎", "ok", Ask::Press),
    bind(
        &[Any(Right), Any(Left), Any(Tab), Any(BackTab)],
        "←→",
        "move",
        Ask::Swap,
    ),
    bind(
        &[Any(Esc), Any(Char('n')), Any(Char('q'))],
        "esc",
        "cancel",
        Ask::No,
    ),
];

pub fn hints() -> Vec<Hint> {
    vec![hint(KEYS, Ask::Yes), hint(KEYS, Ask::No)]
}

/// The dialog's width, when the terminal has room.
const W: u16 = 62;

pub fn draw(f: &mut Frame, out: &mut Drawn, area: Rect, o: &AutostashOffer) {
    let w = modal_width(area, W);
    let iw = inner_width(w);
    let mut lines = vec![];
    for l in fmt::wrap(&format!("{} has uncommitted changes.", o.name), iw) {
        lines.push(Line::from(Span::raw(l)));
    }
    lines.push(Line::from(""));
    for l in fmt::wrap(
        "Set them aside and reapply them after this update? Cancel leaves the clone as it is. The update.autostash setting does this every time.",
        iw,
    ) {
        lines.push(Line::from(Span::styled(l, muted())));
    }
    lines.push(Line::from(""));
    let b1 = button("autostash and update", !o.focus_no, false);
    let b2 = button("cancel", o.focus_no, false);
    let btns = buttons(
        &mut lines,
        iw,
        vec![(b1, hit(KEYS, Ask::Yes)), (b2, hit(KEYS, Ask::No))],
    );
    let rect = modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("uncommitted changes", title())]);
    let inner = block.inner(rect);
    f.render_widget(Paragraph::new(lines).block(block), rect);
    btns.place(inner, &mut out.hits);
}
