//! Setup suggestions (`clove suggest`): steps the golden image could run,
//! learned from what agents ran by hand in the repo's clones.

use crate::app::{App, Effect};
use crate::fmt::{self, pad, trunc, width};
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{
    focus_mark, inner_width, key_row, modal_block, modal_width, open_modal, tall_modal_rect,
};
use crate::model::*;
use crate::theme::*;
use crate::ui::Drawn;
use crate::worker::guarded;
use clove_core::Clove;
use clove_core::suggest::{Confidence, Report, Scope};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Default)]
pub struct SuggestView {
    pub cursor: usize,
    /// Asking whether to add the picked one to the personal config.
    pub confirm: bool,
}

impl App {
    /// `I`: the current repo's setup suggestions, read again.
    pub(crate) fn open_suggest(&mut self) {
        if self.repo().is_none() {
            return;
        }
        self.modal = Some(Modal::Suggest(SuggestView::default()));
        self.poll.suggest_ms = None;
    }

    /// The current repo's suggestions, once read.
    pub fn setup_report(&self) -> Option<&Report> {
        self.suggestions.get(&self.repo()?.root)
    }

    pub(crate) fn suggest_key(&mut self, mut v: SuggestView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let n = self.setup_report().map_or(0, |r| r.suggestions.len());
        if v.confirm {
            match find(CONFIRM, k) {
                Some(true) => {
                    v.confirm = false;
                    self.apply_suggestion(v.cursor);
                }
                Some(false) => v.confirm = false,
                None => {}
            }
            return (Some(Modal::Suggest(v)), vec![]);
        }
        match find(KEYS, k) {
            Some(SuggestKey::Close) => return (None, vec![]),
            Some(SuggestKey::Move(d)) => {
                v.cursor = v.cursor.saturating_add_signed(d).min(n.saturating_sub(1))
            }
            Some(SuggestKey::Apply) if n > 0 => v.confirm = true,
            Some(SuggestKey::Apply) | None => {}
        }
        (Some(Modal::Suggest(v)), vec![])
    }

    fn apply_suggestion(&mut self, i: usize) {
        let (Some(root), Some(s)) = (
            self.root(),
            self.setup_report().and_then(|r| r.suggestions.get(i)).cloned(),
        ) else {
            return;
        };
        match Clove::open(&root).and_then(|c| c.apply_suggestion(&s)) {
            Ok(path) => {
                self.toast(
                    ToastKind::Ok,
                    format!(
                        "added {} to {}; refresh builds it into the golden image",
                        s.name,
                        fmt::tilde(&path)
                    ),
                );
                self.poll.suggest_ms = None;
                self.poll.loaded_ms = None;
            }
            Err(e) => self.toast(ToastKind::Err, format!("{e:#}")),
        }
    }

    pub(crate) fn on_suggestions(&mut self, root: PathBuf, result: Result<Report, String>) {
        self.poll.suggest_loading = false;
        match result {
            Ok(r) => {
                self.suggestions.insert(root, r);
            }
            Err(e) => self.toast(ToastKind::Err, format!("setup suggestions: {e}")),
        }
        let n = self.setup_report().map_or(0, |r| r.suggestions.len());
        if let Some(Modal::Suggest(v)) = &mut self.modal {
            v.cursor = v.cursor.min(n.saturating_sub(1));
        }
    }
}

// ---- background work ---------------------------------------------------

/// Reads the sessions that ran in the repo's clones. The first time reads
/// each one whole; after, only logs that changed.
pub fn load_suggestions(tx: Sender<Msg>, root: PathBuf) {
    std::thread::spawn(move || {
        let result = guarded(|| {
            let c = Clove::open(&root).map_err(|e| format!("{e:#}"))?;
            c.suggestions().map_err(|e| format!("{e:#}"))
        });
        let _ = tx.send(Msg::Suggestions { root, result });
    });
}

// ---- drawing -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestKey {
    Close,
    Move(isize),
    Apply,
}

pub const KEYS: &[Binding<SuggestKey>] = &[
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "pick", SuggestKey::Move(1)),
    bind(&[Any(Up), Any(Char('k'))], "↑", "pick", SuggestKey::Move(-1)),
    bind(&[Any(Char('a'))], "a", "add to your config", SuggestKey::Apply),
    bind(
        &[Any(Esc), Any(Char('q')), Any(Char('I'))],
        "esc",
        "close",
        SuggestKey::Close,
    ),
];

pub const CONFIRM: &[Binding<bool>] = &[
    bind(&[Any(Char('y')), Any(Enter)], "y", "add it", true),
    bind(&[Any(Char('n')), Any(Esc)], "n", "cancel", false),
];

pub fn hints(v: &SuggestView) -> Vec<Hint> {
    if v.confirm {
        return vec![hint(CONFIRM, true), hint(CONFIRM, false)];
    }
    [SuggestKey::Move(1), SuggestKey::Apply, SuggestKey::Close]
        .map(|a| hint(KEYS, a))
        .to_vec()
}

const W: u16 = 100;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, v: &SuggestView) {
    let w = modal_width(area, W).max(48);
    let iw = inner_width(w);
    let mut lines: Vec<Line> = vec![];
    let mut keys = None;
    match app.setup_report() {
        None => lines.push(Line::from(Span::styled(
            format!(
                "{} reading the agent sessions that ran in clones",
                spinner(app.now_ms)
            ),
            muted(),
        ))),
        Some(r) => {
            lines.push(Line::from(Span::styled(
                format!(
                    "from {} agent session{} in {} clone{}",
                    r.sessions,
                    if r.sessions == 1 { "" } else { "s" },
                    r.clones,
                    if r.clones == 1 { "" } else { "s" }
                ),
                muted(),
            )));
            lines.push(Line::from(""));
            if r.suggestions.is_empty() {
                lines.push(Line::from(Span::styled(
                    "no suggestions: no install, build or codegen agents ran by hand shows up in 2 clones or more",
                    muted(),
                )));
            }
            let cursor = v.cursor.min(r.suggestions.len().saturating_sub(1));
            let nw = r
                .suggestions
                .iter()
                .map(|s| width(&s.name))
                .max()
                .unwrap_or(8)
                .min(iw / 2);
            for (i, s) in r.suggestions.iter().enumerate() {
                let on = i == cursor;
                let (conf, color) = match s.confidence {
                    Confidence::High => ("high", fg(SAGE)),
                    Confidence::Medium => ("medium", fg(AMBER)),
                    Confidence::Low => ("low", muted()),
                };
                lines.push(Line::from(vec![
                    focus_mark(on),
                    Span::styled(
                        pad(&trunc(&s.name, nw), nw),
                        if on { bold() } else { Style::new() },
                    ),
                    Span::raw("  "),
                    Span::styled(pad(conf, 7), color),
                    Span::styled(format!("{} clones", s.evidence.clones.len()), muted()),
                ]));
            }
            if let Some(s) = r.suggestions.get(cursor) {
                let e = &s.evidence;
                lines.push(Line::from(""));
                let mut why = vec![];
                if e.fixes > 0 {
                    why.push(format!("fixed a missing artifact in {}", e.fixes));
                }
                if e.confirmed > 0 {
                    why.push(format!("the failing command passed after it in {}", e.confirmed));
                }
                if e.early > 0 {
                    why.push(format!("ran before the first edit in {}", e.early));
                }
                why.push(match s.scope {
                    Scope::Team => "fits .clove.toml".into(),
                    Scope::You => "names this machine's paths".into(),
                });
                for t in fmt::wrap(&why.join(" · "), iw) {
                    lines.push(Line::from(Span::styled(t, muted())));
                }
                for c in &e.commands {
                    lines.push(Line::from(vec![
                        Span::styled(format!("ran ×{} ", c.count), muted()),
                        Span::raw(trunc(&c.text, iw.saturating_sub(8))),
                    ]));
                }
                for c in &e.errors {
                    lines.push(Line::from(vec![
                        Span::styled(format!("after ×{} ", c.count), muted()),
                        Span::styled(trunc(&c.text, iw.saturating_sub(10)), fg(RED)),
                    ]));
                }
                lines.push(Line::from(Span::styled(
                    trunc(&format!("clones: {}", e.clones.join(", ")), iw),
                    muted(),
                )));
                lines.push(Line::from(""));
                for l in s.toml.lines() {
                    lines.push(Line::from(Span::styled(trunc(l, iw), key())));
                }
                lines.push(Line::from(""));
                if v.confirm {
                    let path = clove_core::settings::Layer::You.path(
                        app.repo().map_or(std::path::Path::new(""), |r| r.root.as_path()),
                        &app.repo().map_or(String::new(), |r| r.name.clone()),
                    );
                    lines.push(Line::from(Span::styled(
                        trunc(&format!("add {} to {}?", s.name, fmt::tilde(&path)), iw),
                        bold(),
                    )));
                    let shown = [
                        (hint(CONFIRM, true), " add it".to_string()),
                        (hint(CONFIRM, false), " cancel".to_string()),
                    ];
                    keys = Some(key_row(&mut lines, &shown));
                } else {
                    let shown = [
                        (
                            hint(KEYS, SuggestKey::Apply),
                            " add to your config for this repo".to_string(),
                        ),
                        (hint(KEYS, SuggestKey::Close), " close".to_string()),
                    ];
                    keys = Some(key_row(&mut lines, &shown));
                }
            }
        }
    }
    let rect = tall_modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("setup suggestions", title())]);
    let inner = block.inner(rect);
    let view = inner.height as usize;
    let visible: Vec<Line> = lines.into_iter().take(view).collect();
    f.render_widget(Paragraph::new(visible).block(block), rect);
    if let Some(k) = keys {
        k.place_clipped(inner, &mut out.hits);
    }
}
