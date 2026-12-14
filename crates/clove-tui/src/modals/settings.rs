//! Settings: config values per layer, the service, agents and shell
//! integration.

use crate::app::{App, Effect};
use crate::fmt::{self, pad, trunc, trunc_left, width};
use crate::jobs::Finish;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{
    focus_mark, inner_width, modal_block, modal_width, open_modal, row, scrollbar, tall_modal_rect,
};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{SpanTips, Tip, cut, cut_left};
use crate::ui::Drawn;
use clove_core::settings::{self, FIELDS, FieldState, Kind, Layer};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct SettingsView {
    pub scroll: Smooth,
    /// Index into [`crate::app::App::settings_actions`].
    pub cursor: usize,
    /// Keep the cursor in view (arrow keys); off after wheel scrolling.
    pub follow: bool,
    /// The config file edits are written to (←/→).
    pub target: Layer,
    /// A setting being typed in.
    pub editing: Option<FieldEdit>,
}

/// An open value editor on a settings row.
#[derive(Debug, Clone)]
pub struct FieldEdit {
    /// Index into [`clove_core::settings::FIELDS`].
    pub field: usize,
    pub input: Input,
}

/// What a focusable settings row does on Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    /// Edit config layer `n` (0 all repos, 1 team, 2 you).
    Edit(usize),
    /// Setting `n` of [`clove_core::settings::FIELDS`]: toggle or type a value.
    Field(usize),
    Service,
    Agents,
    Shell,
}

/// One setting to write to (or, with no value, remove from) a config file.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigWrite {
    pub path: PathBuf,
    pub layer: Layer,
    pub key: &'static str,
    pub value: Option<String>,
}

/// What the settings modal draws, and where its clickable parts are.
struct SettingsLayout {
    lines: Vec<Line<'static>>,
    /// Line of each actionable row.
    rows: Vec<(usize, SettingsAction)>,
    /// "save edits to" choices: line, column, width.
    chips: Vec<(usize, u16, u16, Layer)>,
    /// Text cursor of the open editor: line, column.
    cursor: Option<(usize, u16)>,
    tips: SpanTips,
}

impl App {
    /// The settings rows Enter can act on, top to bottom.
    pub fn settings_actions(&self) -> Vec<SettingsAction> {
        let mut v = vec![
            SettingsAction::Edit(0),
            SettingsAction::Edit(1),
            SettingsAction::Edit(2),
        ];
        v.extend((0..FIELDS.len()).map(SettingsAction::Field));
        v.push(SettingsAction::Service);
        if self.agents.is_some() {
            v.push(SettingsAction::Agents);
        }
        // Nothing to do once this shell has it.
        if !self.integrated {
            v.push(SettingsAction::Shell);
        }
        v
    }

    /// A setting's values per layer, from the last load.
    fn field_state(&self, i: usize) -> Option<&FieldState> {
        let key = FIELDS.get(i)?.key;
        self.current()?.fields.iter().find(|s| s.field.key == key)
    }

    /// Writes `value` (None: removes) for setting `i` to the view's target file.
    fn write_setting(&mut self, v: &SettingsView, i: usize, value: Option<String>) -> Vec<Effect> {
        let Some(d) = self.current() else {
            return vec![];
        };
        let f = &FIELDS[i];
        let path = v.target.path(&d.root, &d.status.name);
        if value.is_some()
            && let Some(src) = self.field_state(i).and_then(|s| s.source)
            && src.index() > v.target.index()
        {
            self.toast(
                ToastKind::Warn,
                format!(
                    "{} sets {}, which wins over {}",
                    src.label(),
                    f.key,
                    v.target.label()
                ),
            );
        }
        vec![
            Effect::SetConfig(ConfigWrite {
                path,
                layer: v.target,
                key: f.key,
                value,
            }),
            Effect::Load,
        ]
    }

    /// Enter on a setting: flips a toggle, or opens the value editor on what
    /// the target file holds (else the effective value).
    fn settings_field(&mut self, mut v: SettingsView, i: usize) -> (Option<Modal>, Vec<Effect>) {
        let Some(st) = self.field_state(i).cloned() else {
            return (Some(Modal::Settings(v)), vec![]);
        };
        if st.field.kind == Kind::Bool {
            let on = st.effective == "true";
            let fx = self.write_setting(&v, i, Some((!on).to_string()));
            return (Some(Modal::Settings(v)), fx);
        }
        let start = match st.get(v.target) {
            Some(x) => x.to_string(),
            None if st.field.kind == Kind::List && st.source.is_none() => String::new(),
            None => st.effective.clone(),
        };
        v.editing = Some(FieldEdit {
            field: i,
            input: Input::new(&start),
        });
        (Some(Modal::Settings(v)), vec![])
    }

    fn settings_edit_key(&mut self, mut v: SettingsView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let Some(mut e) = v.editing.take() else {
            return (Some(Modal::Settings(v)), vec![]);
        };
        let f = &FIELDS[e.field];
        let choices = match f.kind {
            Kind::Choice { options } => Some(options),
            _ => None,
        };
        match (find(EDIT, k), choices) {
            (Some(EditKey::Cancel), _) => return (Some(Modal::Settings(v)), vec![]),
            (Some(EditKey::Save), _) => {
                if let Err(err) = settings::parse_value(f, &e.input.text) {
                    self.toast(ToastKind::Err, format!("{err:#}"));
                    v.editing = Some(e);
                    return (Some(Modal::Settings(v)), vec![]);
                }
                let fx = self.write_setting(&v, e.field, Some(e.input.text.clone()));
                return (Some(Modal::Settings(v)), fx);
            }
            // A choice cycles through its options; nothing to type.
            (Some(EditKey::Cycle(d)), Some(opts)) => {
                let n = opts.len();
                let at = opts.iter().position(|o| *o == e.input.text).unwrap_or(0);
                e.input
                    .set(opts[(at as isize + d).rem_euclid(n as isize) as usize]);
            }
            (_, Some(_)) => {}
            (_, None) => {
                e.input.edit(k);
            }
        }
        v.editing = Some(e);
        (Some(Modal::Settings(v)), vec![])
    }

    fn settings_agents(&mut self, v: SettingsView, install: bool) -> (Option<Modal>, Vec<Effect>) {
        if self.running().any(|j| matches!(j.task, Task::Agents { .. })) {
            return (Some(Modal::Settings(v)), vec![]);
        }
        self.modal = Some(Modal::Settings(v));
        (None, self.spawn(Task::Agents { install }, After::Nothing))
    }

    fn settings_act(&mut self, v: SettingsView, a: SettingsAction) -> (Option<Modal>, Vec<Effect>) {
        match a {
            SettingsAction::Field(i) => self.settings_field(v, i),
            SettingsAction::Edit(i) => {
                let fx = self
                    .current()
                    .map(|d| clove_core::config::layer_paths(&d.root, &d.status.name))
                    .map(|p| vec![Effect::EditConfig(p[i].1.clone())])
                    .unwrap_or_default();
                (Some(Modal::Settings(v)), fx)
            }
            SettingsAction::Shell => {
                self.modal = Some(Modal::Settings(v));
                (None, self.spawn(Task::ShellInstall, After::Nothing))
            }
            SettingsAction::Agents => {
                // Installed: take out. Missing or outdated: (re)install.
                let install = self.agents != Some(clove_core::agents::State::Installed);
                self.settings_agents(v, install)
            }
            SettingsAction::Service => {
                if self.running().any(|j| matches!(j.task, Task::Service { .. })) {
                    return (Some(Modal::Settings(v)), vec![]);
                }
                let install = !self.service.unwrap_or(false);
                self.modal = Some(Modal::Settings(v));
                (None, self.spawn(Task::Service { install }, After::Nothing))
            }
        }
    }

    pub(crate) fn settings_key(&mut self, mut v: SettingsView, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        if v.editing.is_some() {
            return self.settings_edit_key(v, k);
        }
        let page = self.drawn.settings_height.max(1);
        let actions = self.settings_actions();
        let n = actions.len();
        let on = actions[v.cursor.min(n - 1)];
        match find(KEYS, k) {
            Some(SettingsKey::Layer(d)) => {
                let i = (v.target.index() as isize + d).rem_euclid(3) as usize;
                v.target = Layer::ALL[i];
            }
            Some(SettingsKey::Reset) => {
                if let SettingsAction::Field(i) = on {
                    let fx = if self.field_state(i).is_some_and(|s| s.get(v.target).is_none()) {
                        self.toast(
                            ToastKind::Info,
                            format!("{} isn't set in {}", FIELDS[i].key, v.target.label()),
                        );
                        vec![]
                    } else {
                        self.write_setting(&v, i, None)
                    };
                    return (Some(Modal::Settings(v)), fx);
                }
                if matches!(on, SettingsAction::Agents)
                    && self.agents == Some(clove_core::agents::State::Outdated)
                {
                    return self.settings_agents(v, false);
                }
            }
            Some(SettingsKey::Close) => return (None, vec![]),
            Some(SettingsKey::Move(d)) => {
                v.cursor = (v.cursor as isize + d).rem_euclid(n as isize) as usize;
                v.follow = true;
            }
            Some(SettingsKey::Page(d)) => {
                v.follow = false;
                v.scroll
                    .set(v.scroll.target().saturating_add_signed(d * page as isize));
            }
            Some(SettingsKey::Act) => {
                let a = actions[v.cursor.min(n - 1)];
                return self.settings_act(v, a);
            }
            Some(SettingsKey::Do(SettingsAction::Agents)) if self.agents.is_none() => {}
            Some(SettingsKey::Do(a)) => return self.settings_act(v, a),
            None => {}
        }
        (Some(Modal::Settings(v)), vec![])
    }

    pub(crate) fn settings_row_click(&mut self, a: SettingsAction) {
        let actions = self.settings_actions();
        if let Some(Modal::Settings(v)) = &mut self.modal
            && let Some(i) = actions.iter().position(|x| *x == a)
        {
            v.cursor = i;
        }
    }

    pub(crate) fn settings_layer_click(&mut self, l: Layer) {
        if let Some(Modal::Settings(v)) = &mut self.modal {
            v.target = l;
        }
    }

    pub(crate) fn settings_wheel(&mut self, d: isize) {
        if let Some(Modal::Settings(v)) = &mut self.modal {
            v.follow = false;
            let t = v.scroll.target() as isize + d * 2;
            v.scroll.set(t.max(0) as usize);
        }
    }

    /// `s`: settings of the current repo, once loaded.
    pub(crate) fn open_settings(&mut self) {
        if self.current().is_some() {
            self.modal = Some(Modal::Settings(SettingsView::default()));
        } else {
            self.toast(ToastKind::Info, "settings show once the repo has loaded");
        }
    }

    pub(crate) fn service_done(&mut self, on: bool, fin: &mut Finish) -> String {
        self.service = Some(on);
        fin.ok(if on {
            "service installed: refreshes on fetch, remounts at login".into()
        } else {
            "service removed".into()
        })
    }

    pub(crate) fn agents_done(
        &mut self,
        state: Option<clove_core::agents::State>,
        install: bool,
        opencode_skipped: bool,
        skipped_foreign: usize,
        fin: &mut Finish,
    ) -> String {
        self.agents = state;
        let (kind, s) = if install && state == Some(clove_core::agents::State::Installed) {
            (
                ToastKind::Ok,
                "coding agents now know clove; restart their sessions to pick it up",
            )
        } else if install {
            (ToastKind::Info, "coding agent setup needs attention")
        } else {
            (ToastKind::Ok, "clove taken out of agent instructions")
        };
        fin.toast(kind, s);
        if skipped_foreign > 0 {
            fin.toast(
                ToastKind::Warn,
                format!(
                    "skipped {skipped_foreign} existing file{} not written by clove",
                    if skipped_foreign == 1 { "" } else { "s" }
                ),
            );
        }
        if opencode_skipped {
            fin.toast(ToastKind::Warn, clove_core::agents::OPENCODE_SKIPPED_NOTICE);
        }
        s.to_string()
    }
}

pub fn shell_installed(path: std::path::PathBuf, changed: bool, fin: &mut Finish) -> String {
    let what = if changed { "added to" } else { "already in" };
    fin.ok(format!(
        "{what} {}; open a new terminal to use it",
        fmt::tilde(&path)
    ))
}

// ---- background work ---------------------------------------------------

/// Writes one setting (see [`ConfigWrite`]). Returns what to tell the user.
pub fn write_config(w: &ConfigWrite) -> anyhow::Result<String> {
    use clove_core::settings;
    let label = w.layer.label();
    Ok(match &w.value {
        Some(v) => format!("{} = {} · {label}", w.key, settings::set(&w.path, w.key, v)?),
        None if settings::unset(&w.path, w.key)? => format!("{} reset · {label}", w.key),
        None => format!("{} isn't set in {label}", w.key),
    })
}

// ---- drawing -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsKey {
    Close,
    Move(isize),
    Page(isize),
    /// The next (1) or previous (-1) file edits go to.
    Layer(isize),
    /// Drops the setting from that file.
    Reset,
    /// What Enter does on the focused row.
    Act,
    /// A row's action wherever the cursor is.
    Do(SettingsAction),
}

pub const KEYS: &[Binding<SettingsKey>] = &[
    bind(
        &[Any(Down), Any(Char('j')), Any(Tab)],
        "↑↓",
        "move",
        SettingsKey::Move(1),
    ),
    bind(
        &[Any(Up), Any(Char('k')), Any(BackTab)],
        "↑",
        "move",
        SettingsKey::Move(-1),
    ),
    bind(&[Any(PageDown)], "pgdn", "page", SettingsKey::Page(1)),
    bind(&[Any(PageUp)], "pgup", "page", SettingsKey::Page(-1)),
    bind(&[Any(Enter), Any(Char(' '))], "⏎", "edit", SettingsKey::Act),
    bind(
        &[Any(Char('x')), Any(Delete), Any(Backspace)],
        "x",
        "reset",
        SettingsKey::Reset,
    )
    .tip("drop this setting from the chosen file"),
    bind(&[Any(Right)], "←→", "save to", SettingsKey::Layer(1)).tip("which config file edits go to"),
    bind(&[Any(Left)], "←", "save to", SettingsKey::Layer(-1)),
    bind(
        &[Any(Esc), Any(Char('q')), Any(Char('s')), Any(Char(','))],
        "esc",
        "close",
        SettingsKey::Close,
    ),
    // Earlier single-letter shortcuts still work, unadvertised.
    bind(
        &[Any(Char('E'))],
        "E",
        "edit all repos",
        SettingsKey::Do(SettingsAction::Edit(0)),
    ),
    bind(
        &[Any(Char('t'))],
        "t",
        "edit team",
        SettingsKey::Do(SettingsAction::Edit(1)),
    ),
    bind(
        &[Any(Char('e'))],
        "e",
        "edit yours",
        SettingsKey::Do(SettingsAction::Edit(2)),
    ),
    bind(
        &[Any(Char('i'))],
        "i",
        "shell",
        SettingsKey::Do(SettingsAction::Shell),
    ),
    bind(
        &[Any(Char('S'))],
        "S",
        "service",
        SettingsKey::Do(SettingsAction::Service),
    ),
    bind(
        &[Any(Char('A'))],
        "A",
        "agents",
        SettingsKey::Do(SettingsAction::Agents),
    ),
];

/// What a key does while a value is typed or chosen; other keys type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    Save,
    Cancel,
    /// To the next (1) or previous (-1) option of a choice.
    Cycle(isize),
}

pub const EDIT: &[Binding<EditKey>] = &[
    bind(
        &[Any(Right), Any(Char(' ')), Any(Down)],
        "←→",
        "choose",
        EditKey::Cycle(1),
    ),
    bind(&[Any(Left), Any(Up)], "←", "choose", EditKey::Cycle(-1)),
    bind(&[Any(Enter)], "⏎", "save", EditKey::Save),
    bind(&[Any(Esc)], "esc", "cancel", EditKey::Cancel),
];

pub fn hints(app: &App, sv: &SettingsView) -> Vec<Hint> {
    use clove_core::agents::State;
    let actions = app.settings_actions();
    if let Some(e) = &sv.editing {
        let mut v = vec![];
        if matches!(FIELDS[e.field].kind, Kind::Choice { .. }) {
            v.push(hint(EDIT, EditKey::Cycle(1)));
        }
        v.extend([hint(EDIT, EditKey::Save), hint(EDIT, EditKey::Cancel)]);
        return v;
    }
    let on = actions[sv.cursor.min(actions.len() - 1)];
    let what = match on {
        SettingsAction::Edit(_) => "open file",
        SettingsAction::Field(i) if FIELDS[i].kind == Kind::Bool => "toggle",
        SettingsAction::Field(_) => "edit",
        SettingsAction::Service if app.service == Some(true) => "turn off",
        SettingsAction::Service => "turn on",
        SettingsAction::Agents if app.agents == Some(State::Installed) => "remove",
        SettingsAction::Agents if app.agents == Some(State::Outdated) => "update",
        SettingsAction::Agents => "install",
        SettingsAction::Shell => "install",
    };
    let mut v = vec![
        hint(KEYS, SettingsKey::Move(1)),
        hint(KEYS, SettingsKey::Act).label(what),
    ];
    if matches!(on, SettingsAction::Field(_)) {
        v.push(hint(KEYS, SettingsKey::Reset));
    } else if matches!(on, SettingsAction::Agents) && app.agents == Some(State::Outdated) {
        v.push(hint(KEYS, SettingsKey::Reset).label("remove"));
    }
    v.extend([hint(KEYS, SettingsKey::Layer(1)), hint(KEYS, SettingsKey::Close)]);
    v
}

/// Resolved config for the current repo, where each part comes from, and the
/// machine-wide pieces: service, shell integration, state folder. Settings
/// render from [`clove_core::settings::FIELDS`], one widget per kind.
fn settings_lines(app: &App, iw: usize) -> SettingsLayout {
    let mut out = SettingsLayout {
        lines: vec![],
        rows: vec![],
        chips: vec![],
        cursor: None,
        tips: SpanTips::default(),
    };
    let Some(d) = app.current() else {
        out.lines.push(Line::from(Span::styled("loading", muted())));
        return out;
    };
    let actions = app.settings_actions();
    let view = match &app.modal {
        Some(Modal::Settings(v)) => v.clone(),
        _ => SettingsView::default(),
    };
    let cur = actions
        .get(view.cursor.min(actions.len().saturating_sub(1)))
        .copied();
    let kw = 15;
    // An actionable row: `›` and a bold label when it has the cursor.
    let kva = |a: SettingsAction, k: &str, v: Vec<Span<'static>>| {
        let on = cur == Some(a);
        let mut s = vec![
            focus_mark(on),
            Span::styled(pad(k, kw), if on { bold() } else { muted() }),
        ];
        s.extend(v);
        Line::from(s)
    };
    let c = &d.config;
    let st = &d.status;
    let section = |s: &str| {
        Line::from(Span::styled(
            s.to_uppercase(),
            muted().add_modifier(Modifier::BOLD),
        ))
    };
    let kv = |k: &str, v: Vec<Span<'static>>| {
        let mut s = vec![Span::styled(format!("  {}", pad(k, kw)), muted())];
        s.extend(v);
        Line::from(s)
    };
    let l = &mut out.lines;
    let tips = &mut out.tips;
    l.push(Line::from(vec![
        Span::styled(st.name.clone(), bold()),
        Span::raw("  "),
        Span::styled(fmt::tilde(&st.root), muted()),
    ]));
    l.push(Line::from(""));

    l.push(section("config files · later ones win"));
    let layers = clove_core::config::layer_paths(&st.root, &st.name);
    let pw = layers
        .iter()
        .map(|(_, p)| width(&fmt::tilde(p)))
        .max()
        .unwrap_or(0)
        .min(iw.saturating_sub(kw + 14));
    for (i, (label, path)) in layers.into_iter().enumerate() {
        let exists = path.exists();
        let (p, t) = cut_left(&fmt::tilde(&path), pw);
        let p = pad(&p, pw);
        tips.add(l.len(), 2, t);
        out.rows.push((l.len(), SettingsAction::Edit(i)));
        l.push(kva(
            SettingsAction::Edit(i),
            label,
            vec![
                Span::styled(p, if exists { Style::new() } else { muted() }),
                Span::styled(if exists { "" } else { "  (none)" }, muted()),
            ],
        ));
    }
    // Where edits go: ←/→ or a click.
    let mut chip_line = vec![Span::styled(format!("  {}", pad("save edits to", kw)), muted())];
    let mut x = (2 + kw) as u16;
    for layer in Layer::ALL {
        let text = format!(" {} ", layer.label());
        let w = width(&text) as u16;
        out.chips.push((l.len(), x, w, layer));
        chip_line.push(if layer == view.target {
            Span::styled(text, selected())
        } else {
            Span::styled(text, muted())
        });
        chip_line.push(Span::raw(" "));
        x += w + 1;
    }
    chip_line.push(Span::styled(" ←→", key()));
    l.push(Line::from(chip_line));

    let mut sections: Vec<&str> = vec![];
    for f in FIELDS {
        if !sections.contains(&f.section) {
            sections.push(f.section);
        }
    }
    let vw = iw.saturating_sub(kw + 2 + 20).max(10);
    // Values pad to a column so the source lines up after short ones.
    let col = vw.min(26);
    for sec in sections {
        l.push(Line::from(""));
        l.push(match sec {
            "steps" if c.steps_detected => section("steps · detected from the repo"),
            "steps" => section("steps · from config"),
            _ => section(sec),
        });
        for (i, f) in FIELDS.iter().enumerate().filter(|(_, f)| f.section == sec) {
            let Some(fs) = d.fields.iter().find(|s| s.field.key == f.key) else {
                continue;
            };
            let a = SettingsAction::Field(i);
            let editing = view.editing.as_ref().filter(|e| e.field == i);
            let mut v = vec![];
            match (editing, f.kind) {
                (Some(e), Kind::Choice { .. }) => {
                    v.push(Span::styled("‹ ", key()));
                    v.push(Span::styled(e.input.text.clone(), bold()));
                    v.push(Span::styled(" ›", key()));
                }
                (Some(e), _) => {
                    let shown = trunc_left(&e.input.text, vw);
                    let before: String = e.input.text.chars().take(e.input.cursor).collect();
                    let cx = width(&before).min(vw) as u16;
                    out.cursor = Some((l.len(), (2 + kw) as u16 + cx));
                    v.push(Span::styled(
                        pad(&shown, vw),
                        bold().add_modifier(Modifier::UNDERLINED),
                    ));
                }
                (None, Kind::Bool) => v.push(if fs.effective == "true" {
                    Span::styled(pad("● on", col), fg(SAGE))
                } else {
                    Span::styled(pad("○ off", col), muted())
                }),
                (None, _) if fs.effective.is_empty() => v.push(Span::styled(pad("none", col), muted())),
                (None, _) => {
                    let (s, t) = cut(&fs.effective, vw);
                    tips.add(l.len(), 2, t);
                    v.push(Span::raw(pad(&s, col)));
                }
            }
            if editing.is_some() {
                v.push(Span::styled(format!("  → {}", view.target.label()), fg(BOTTLE)));
            } else {
                let from = fs.source.map(|s| s.label()).unwrap_or("default");
                v.push(Span::styled(format!(" {from}"), muted()));
                if let Some(mine) = fs.get(view.target)
                    && fs.source != Some(view.target)
                {
                    tips.add(
                        l.len(),
                        2 + v.len(),
                        Some(Tip::new(format!(
                            "{} sets {mine}, but {from} wins.",
                            view.target.label()
                        ))),
                    );
                    v.push(Span::styled(
                        format!("  ({}: {}, overridden)", view.target.label(), trunc(mine, 16)),
                        fg(AMBER),
                    ));
                }
            }
            out.rows.push((l.len(), a));
            l.push(kva(a, f.label, v));
            if cur == Some(a) {
                let (help, t) = cut(f.help, iw.saturating_sub(kw + 2));
                tips.add(l.len(), 1, t);
                l.push(Line::from(vec![
                    Span::raw(format!("  {}", " ".repeat(kw))),
                    Span::styled(help, muted().add_modifier(Modifier::ITALIC)),
                ]));
            }
        }
        // Read-only context that is not a setting.
        match sec {
            "clones" if c.copy.is_none() && !st.copy.is_empty() => {
                let (s, t) = cut(
                    &format!("detected: {}", st.copy.join(", ")),
                    iw.saturating_sub(kw + 2),
                );
                tips.add(l.len(), 1, t);
                l.push(kv("", vec![Span::styled(s, muted())]));
            }
            "steps" => {
                l.push(kv(
                    "",
                    vec![Span::styled(
                        "edit [[step]] and [[add_step]] in a config file",
                        muted(),
                    )],
                ));
                let cmd_w = iw.saturating_sub(kw + 8);
                for (i, step) in c.steps.iter().enumerate() {
                    let origin = c.step_origins.get(i).map(|o| o.label()).unwrap_or("");
                    l.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(step.name.clone(), bold()),
                        Span::styled(format!("  {origin}"), muted()),
                    ]));
                    if let Some(w) = &step.warm {
                        let (s, t) = cut(w, cmd_w);
                        tips.add(l.len(), 1, t);
                        l.push(kv("  warm", vec![Span::raw(s)]));
                    }
                    if let Some(s) = &step.setup {
                        let (s, t) = cut(s, cmd_w);
                        tips.add(l.len(), 1, t);
                        l.push(kv("  setup", vec![Span::raw(s)]));
                    }
                    let (watch, t) = if step.watch.is_empty() {
                        ("always".to_string(), None)
                    } else {
                        cut(&step.watch.join(", "), cmd_w)
                    };
                    tips.add(l.len(), 1, t);
                    l.push(kv("  reruns when", vec![Span::styled(watch, muted())]));
                }
                for o in &c.step_overlaps {
                    for w in fmt::wrap(&format!("! {}", o.message()), iw.saturating_sub(2)) {
                        l.push(Line::from(vec![Span::raw("  "), Span::styled(w, fg(AMBER))]));
                    }
                }
                for n in &c.nested.notes {
                    let (mark, style) = if n.warn { ("!", fg(AMBER)) } else { ("·", muted()) };
                    for w in fmt::wrap(&format!("{mark} {}", n.what), iw.saturating_sub(2)) {
                        l.push(Line::from(vec![Span::raw("  "), Span::styled(w, style)]));
                    }
                    for d in &n.dirs {
                        let (s, t) = cut(d, iw.saturating_sub(4));
                        tips.add(l.len(), 1, t);
                        l.push(Line::from(vec![Span::raw("    "), Span::styled(s, muted())]));
                    }
                }
            }
            "freshness" => {
                if let Some(fr) = &st.freshness {
                    let span = match &fr.reason {
                        Some(r) => {
                            let (s, t) = cut(&format!("stale: {r}"), iw.saturating_sub(kw + 2));
                            tips.add(l.len(), 1, t);
                            Span::styled(s, fg(AMBER))
                        }
                        None => Span::styled("fresh", fg(SAGE)),
                    };
                    l.push(kv("now", vec![span]));
                }
            }
            _ => {}
        }
    }
    l.push(Line::from(""));

    l.push(section("this machine"));
    out.rows.push((l.len(), SettingsAction::Service));
    l.push(kva(
        SettingsAction::Service,
        "service",
        vec![
            match app.service {
                Some(true) => Span::styled("● on   ", fg(SAGE)),
                _ => Span::styled("○ off  ", muted()),
            },
            Span::styled(
                "refreshes stale images when you pull, remounts clones at login",
                muted(),
            ),
        ],
    ));
    if let Some(state) = app.agents {
        use clove_core::agents::State;
        out.rows.push((l.len(), SettingsAction::Agents));
        l.push(kva(
            SettingsAction::Agents,
            "coding agents",
            match state {
                State::Installed => vec![
                    Span::styled("● on   ", fg(SAGE)),
                    Span::styled("installed coding agents use clove for worktrees", muted()),
                ],
                State::Outdated => vec![
                    Span::styled("◐ old  ", fg(AMBER)),
                    Span::styled("agent setup needs attention; Enter updates it", muted()),
                ],
                State::Missing => vec![
                    Span::styled("○ off  ", muted()),
                    Span::styled("agents don't know clove and use git worktree add", muted()),
                ],
            },
        ));
    }
    let active = app.integrated;
    let in_rc = clove_core::shellrc::detect().is_some_and(clove_core::shellrc::installed);
    let shell_spans = if active {
        vec![
            Span::styled("● on", fg(SAGE)),
            Span::styled("   Enter cds into a clone", muted()),
        ]
    } else if in_rc {
        vec![
            Span::styled("◐ installed", fg(AMBER)),
            Span::styled("   open a new terminal so Enter can cd", muted()),
        ]
    } else {
        vec![
            Span::styled("○ off  ", muted()),
            Span::styled("installs it so Enter can cd into a clone", muted()),
        ]
    };
    if active {
        l.push(kv("shell", shell_spans));
    } else {
        out.rows.push((l.len(), SettingsAction::Shell));
        l.push(kva(SettingsAction::Shell, "shell", shell_spans));
    }
    l.push(kv(
        "state",
        vec![Span::raw(fmt::tilde(&clove_core::state_home()))],
    ));
    out
}

/// The view's width, when the terminal has room.
const W: u16 = 92;

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, area: Rect, v: &SettingsView) {
    let w = modal_width(area, W);
    let iw = inner_width(w);
    let SettingsLayout {
        lines,
        rows,
        chips,
        cursor,
        tips,
    } = settings_lines(app, iw);
    let rect = tall_modal_rect(area, w, lines.len());
    open_modal(f, &mut out.hits, area, rect);
    let block = modal_block(vec![Span::styled("settings", title())]);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let view = inner.height as usize;
    out.settings_height = view;
    let len = lines.len();
    let mut scroll = v.scroll;
    let cur_row = rows.iter().find(|(_, a)| {
        let actions = app.settings_actions();
        actions.get(v.cursor.min(actions.len().saturating_sub(1))) == Some(a)
    });
    if v.follow
        && let Some((line, _)) = cur_row
    {
        // Keep the help line under the row in view too.
        scroll.follow((*line + 1).min(len.saturating_sub(1)), view, len);
        scroll.follow(*line, view, len);
    }
    scroll.clamp(view, len);
    let off = scroll.offset().min(len.saturating_sub(view));
    out.scrolled.modal = Some(scroll);
    tips.place(&lines, inner, off, &mut out.tips);
    let visible: Vec<Line> = lines.into_iter().skip(off).take(view).collect();
    f.render_widget(Paragraph::new(visible), inner);
    out.hits.push((rect, Hit::ScrollSettings));
    let shown = |line: usize| line >= off && line < off + view;
    for (line, a) in rows {
        if shown(line) {
            out.hits
                .push((row(inner, (line - off) as u16), Hit::SettingsRow(a)));
        }
    }
    for (line, x, w, layer) in chips {
        if shown(line) {
            let y = inner.y + (line - off) as u16;
            out.hits
                .push((Rect::new(inner.x + x, y, w, 1), Hit::SettingsLayer(layer)));
        }
    }
    if let Some((line, x)) = cursor
        && shown(line)
    {
        f.set_cursor_position(Position::new(inner.x + x, inner.y + (line - off) as u16));
    }
    scrollbar(
        f,
        Rect::new(rect.right() - 1, inner.y, 1, inner.height),
        off,
        view,
        len,
    );
}
