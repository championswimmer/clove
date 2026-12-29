//! The new-clone composer: branch and base fields with suggestions, inline
//! at the bottom of the clone list.

use crate::app::{App, Effect};
use crate::fmt::{self, trunc, width};
use crate::jobs::Finish;
use crate::keys::{Binding, Hint, Key::Any, bind, find, hint};
use crate::layout::{panel, put, row};
use crate::model::*;
use crate::theme::*;
use crate::tooltip::{cut, cut_left};
use crate::ui::{Drawn, occlude, tip};
use clove_core::NewOptions;
use clove_core::repo::sanitize_name;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode::*;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear};

#[derive(Debug, Clone, Default)]
pub struct NewForm {
    pub branch: Input,
    pub base: Input,
    /// 0 = branch, 1 = base.
    pub focus: usize,
    /// Highlighted suggestion, once the user moves into the list.
    pub pick: Option<usize>,
}

impl NewForm {
    pub fn field(&self) -> &Input {
        if self.focus == 0 { &self.branch } else { &self.base }
    }
    fn field_mut(&mut self) -> &mut Input {
        if self.focus == 0 {
            &mut self.branch
        } else {
            &mut self.base
        }
    }
}

impl App {
    /// Candidates for the focused field of the new-clone form, best first.
    pub fn suggestions(&self, form: &NewForm) -> Vec<String> {
        let q = form.field().text.to_lowercase();
        let pool: Vec<&str> = if form.focus == 0 {
            // An empty branch field means "new branch": nothing to pick yet.
            if q.is_empty() {
                return vec![];
            }
            self.branches.candidates.iter().map(|b| b.name.as_str()).collect()
        } else {
            self.branches.refs.iter().map(|r| r.name.as_str()).collect()
        };
        let mut prefix = vec![];
        let mut inner = vec![];
        for n in pool {
            let l = n.to_lowercase();
            if q.is_empty() || l.starts_with(&q) {
                prefix.push(n);
            } else if l.contains(&q) {
                inner.push(n);
            }
        }
        prefix.extend(inner);
        let out: Vec<String> = prefix.into_iter().take(6).map(String::from).collect();
        if out.len() == 1 && out[0] == form.field().text {
            return vec![];
        }
        out
    }

    /// What `new` will do with the form as typed, for the preview line.
    fn new_preview(&self, form: &NewForm) -> (String, Option<String>) {
        let base = if form.base.text.trim().is_empty() {
            self.current().map(|d| d.status.base.clone()).unwrap_or_default()
        } else {
            form.base.text.trim().to_string()
        };
        let b = form.branch.text.trim();
        if b.is_empty() {
            return (
                format!("a generated name, new branch from {base} · or type a branch, pr:123 or a PR URL"),
                None,
            );
        }
        let pr = match clove_core::forge::parse_pr_spec(b) {
            Ok(pr) => pr,
            Err(e) => return (String::new(), Some(e.to_string())),
        };
        let name = sanitize_name(&match &pr {
            Some(spec) => format!("pr/{}", spec.number),
            None => b.to_string(),
        });
        if name.is_empty() {
            return (
                String::new(),
                Some("that branch name has no usable characters".into()),
            );
        }
        if self
            .current()
            .is_some_and(|d| d.clones.iter().any(|c| c.name == name))
        {
            return (String::new(), Some(format!("clone `{name}` already exists")));
        }
        let local = self
            .branches
            .refs
            .iter()
            .any(|r| r.kind == RefKind::Local && r.name == b);
        let remote = self
            .branches
            .refs
            .iter()
            .any(|r| r.kind == RefKind::Remote && r.name == format!("origin/{b}"));
        let what = if let Some(spec) = &pr {
            match &spec.repo {
                Some((owner, repo)) => format!("pull request #{} of {owner}/{repo}", spec.number),
                None => {
                    // pr:N comes from the configured base's remote, whatever the form's base.
                    let base = self.current().map(|d| d.status.base.as_str()).unwrap_or_default();
                    let remote = base.split_once('/').map_or("origin", |(r, _)| r);
                    format!("pull request #{} from {remote}", spec.number)
                }
            }
        } else if local {
            format!("existing branch {b}")
        } else if remote {
            format!("tracks origin/{b}")
        } else {
            format!("new branch from {base}")
        };
        let path = self
            .current()
            .map(|d| {
                let mount = d.status.clone_root.join(&name);
                if d.config.flat_worktree {
                    mount
                } else {
                    mount.join(&d.status.name)
                }
            })
            .map(|p| fmt::tilde(&p))
            .unwrap_or_default();
        (format!("{name} · {what} · {path}"), None)
    }

    pub(crate) fn open_new(&mut self) -> Vec<Effect> {
        if self.current().is_none() {
            return vec![];
        }
        if !self.has_golden() {
            self.toast(ToastKind::Info, "build the golden image first: press i");
            return vec![];
        }
        let base = self.current().map(|d| d.status.base.clone()).unwrap_or_default();
        if self.branches.root != self.root() {
            self.branches.refs.clear();
        }
        self.modal = Some(Modal::New(NewForm {
            base: Input::new(&base),
            ..Default::default()
        }));
        vec![Effect::LoadRefs]
    }

    pub(crate) fn new_form_key(&mut self, mut f: NewForm, k: KeyEvent) -> (Option<Modal>, Vec<Effect>) {
        let sugg = self.suggestions(&f);
        match find(KEYS, k) {
            Some(NewKey::Back) => {
                if f.pick.is_some() {
                    f.pick = None;
                } else {
                    return (None, vec![]);
                }
            }
            Some(NewKey::Create) => {
                if let Some(i) = f.pick
                    && let Some(s) = sugg.get(i)
                {
                    f.field_mut().set(s);
                    f.pick = None;
                    return (Some(Modal::New(f)), vec![]);
                }
                let (_, err) = self.new_preview(&f);
                if let Some(e) = err {
                    self.toast(ToastKind::Err, e);
                    return (Some(Modal::New(f)), vec![]);
                }
                let branch = f.branch.text.trim();
                let base = f.base.text.trim();
                let opts = NewOptions {
                    branch: (!branch.is_empty()).then(|| branch.to_string()),
                    base: (!base.is_empty()).then(|| base.to_string()),
                    ..Default::default()
                };
                return (None, self.spawn(Task::New(opts), After::Nothing));
            }
            Some(NewKey::Complete) => {
                let cand = f.pick.and_then(|i| sugg.get(i)).or(sugg.first());
                match cand {
                    Some(s) if *s != f.field().text => {
                        f.field_mut().set(s);
                        f.pick = None;
                    }
                    _ => {
                        f.focus = 1 - f.focus;
                        f.pick = None;
                    }
                }
            }
            Some(NewKey::Field) => {
                f.focus = 1 - f.focus;
                f.pick = None;
            }
            Some(NewKey::Pick(1)) => {
                if !sugg.is_empty() {
                    f.pick = Some(f.pick.map_or(0, |i| (i + 1) % sugg.len()));
                }
            }
            Some(NewKey::Pick(_)) => {
                if !sugg.is_empty() {
                    f.pick = Some(
                        f.pick
                            .map_or(sugg.len() - 1, |i| (i + sugg.len() - 1) % sugg.len()),
                    );
                }
            }
            Some(NewKey::Accept) => {
                let i = f.field_mut();
                if i.cursor == i.text.chars().count() {
                    // At the end, → accepts the top suggestion like a shell.
                    if let Some(s) = f.pick.and_then(|p| sugg.get(p)).or(sugg.first()) {
                        f.field_mut().set(s);
                        f.pick = None;
                    }
                } else {
                    i.right();
                }
            }
            None => {
                let space = matches!(k.code, KeyCode::Char(c) if c.is_whitespace());
                if !space && f.field_mut().edit(k) == Some(true) {
                    f.pick = None;
                }
            }
        }
        (Some(Modal::New(f)), vec![])
    }

    pub(crate) fn new_paste(&mut self, s: &str) {
        if let Some(Modal::New(f)) = &mut self.modal {
            for c in s.chars().filter(|c| !c.is_control()) {
                f.field_mut().insert(c);
            }
            f.pick = None;
        }
    }

    /// A click on suggestion `i`: it fills the focused field.
    pub(crate) fn new_suggestion_click(&mut self, i: usize) {
        let sugg = match &self.modal {
            Some(Modal::New(f)) => self.suggestions(f),
            _ => vec![],
        };
        if let Some(Modal::New(f)) = &mut self.modal
            && let Some(s) = sugg.get(i)
        {
            f.field_mut().set(s);
            f.pick = None;
        }
    }

    pub(crate) fn new_field_click(&mut self, i: usize) {
        if let Some(Modal::New(f)) = &mut self.modal {
            f.focus = i;
            f.pick = None;
        }
    }

    /// A new clone is ready: it gets selected once a load lists it.
    pub(crate) fn cloned(&mut self, id: u64, info: clove_core::CloneInfo, fin: &mut Finish) -> String {
        if let Some(job) = self.job_mut(id) {
            job.path = Some(info.path.clone());
        }
        // The core's own timing: the TUI clock can miss a clone faster than a tick.
        let s = fin.ok(format!("{} ready in {}", info.name, fmt::secs(info.total_ms)));
        if !info.failed_steps.is_empty() {
            fin.toast(
                ToastKind::Warn,
                format!("setup failed: {} (clone is usable)", info.failed_steps.join(", ")),
            );
        }
        self.list.pending_select = Some(info.name);
        s
    }
}

// ---- drawing -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewKey {
    /// Leaves the suggestions, else closes.
    Back,
    Create,
    /// Takes the suggestion, else goes to the other field.
    Complete,
    Field,
    Pick(isize),
    /// At the end of the field, takes the suggestion like a shell.
    Accept,
}

pub const KEYS: &[Binding<NewKey>] = &[
    bind(&[Any(Enter)], "⏎", "create", NewKey::Create),
    bind(&[Any(Tab)], "tab", "complete", NewKey::Complete),
    bind(&[Any(Down)], "↑↓", "pick", NewKey::Pick(1)),
    bind(&[Any(Up)], "↑", "pick", NewKey::Pick(-1)),
    bind(&[Any(BackTab)], "⇧tab", "field", NewKey::Field),
    bind(&[Any(Right)], "→", "accept", NewKey::Accept),
    bind(&[Any(Esc)], "esc", "cancel", NewKey::Back),
];

pub fn hints() -> Vec<Hint> {
    [
        NewKey::Create,
        NewKey::Complete,
        NewKey::Pick(1),
        NewKey::Field,
        NewKey::Back,
    ]
    .map(|a| hint(KEYS, a))
    .to_vec()
}

pub fn draw(f: &mut Frame, app: &App, out: &mut Drawn, list: Rect, form: &NewForm) {
    // Inline composer at the bottom of the clone list.
    let h = 4;
    if list.height < h + 2 {
        return;
    }
    let r = Rect::new(list.x + 1, list.bottom() - 1 - h, list.width - 2, h);
    f.render_widget(Clear, r);
    occlude(out, r);
    let block = panel(vec![Span::styled("new clone", title())], true);
    let inner = block.inner(r).inner(Margin::new(1, 0));
    f.render_widget(block, r);

    let bw = (inner.width as usize * 3 / 5) as u16;
    let fields = [
        ("branch", &form.branch, Rect::new(inner.x, inner.y, bw, 1)),
        (
            "base",
            &form.base,
            Rect::new(inner.x + bw + 2, inner.y, inner.width.saturating_sub(bw + 2), 1),
        ),
    ];
    for (i, (label, input, fr)) in fields.iter().enumerate() {
        let focus = form.focus == i;
        let lstyle = if focus { key() } else { muted() };
        let prefix = format!("{label} ❯ ");
        let pw = width(&prefix) as u16;
        let tw = fr.width.saturating_sub(pw + 1) as usize;
        let shown = if input.text.is_empty() && i == 0 {
            Span::styled(trunc("(generated)", tw), muted())
        } else {
            let (s, t) = cut_left(&input.text, tw);
            tip(
                out,
                Rect::new(fr.x + pw, fr.y, width(&s) as u16, 1).intersection(*fr),
                t,
            );
            Span::styled(s, if focus { bold() } else { Style::new() })
        };
        put(f, *fr, Line::from(vec![Span::styled(prefix, lstyle), shown]));
        out.hits.push((*fr, Hit::Field(i)));
        if focus {
            let before: String = input.text.chars().take(input.cursor).collect();
            let cx = (width(&before).min(tw)) as u16;
            f.set_cursor_position(Position::new(fr.x + pw + cx, fr.y));
        }
    }
    let (preview, err) = app.new_preview(form);
    let pr = row(inner, 1);
    let pl = match err {
        Some(e) => {
            let (s, t) = cut(&format!("✗ {e}"), inner.width as usize);
            tip(out, pr, t);
            Line::from(Span::styled(s, fg(RED)))
        }
        None => {
            let (s, t) = cut(&preview, (inner.width as usize).saturating_sub(2));
            tip(out, pr, t);
            Line::from(vec![Span::styled("→ ", fg(BOTTLE)), Span::styled(s, muted())])
        }
    };
    put(f, row(inner, 1), pl);

    // Suggestions pop up above the focused field.
    let sugg = app.suggestions(form);
    if sugg.is_empty() {
        return;
    }
    let field = fields[form.focus].2;
    let q = form.field().text.to_lowercase();
    let tagw = 7;
    let sw = sugg.iter().map(|s| width(s)).max().unwrap_or(0) + tagw + 6;
    let sw = (sw as u16).max(28).min(list.width.saturating_sub(4));
    let sh = sugg.len() as u16 + 2;
    if r.y < list.y + sh {
        return;
    }
    let x = (field.x.saturating_sub(2)).min(list.right().saturating_sub(sw + 1));
    let sr = Rect::new(x, r.y - sh, sw, sh);
    f.render_widget(Clear, sr);
    occlude(out, sr);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border());
    let si = block.inner(sr).inner(Margin::new(1, 0));
    f.render_widget(block, sr);
    for (i, s) in sugg.iter().enumerate() {
        let rr = row(si, i as u16);
        let tag = ref_tag(app, s, form.focus);
        let nw = (si.width as usize).saturating_sub(tagw + 1);
        let (shown, t) = cut(s, nw);
        tip(out, Rect::new(rr.x, rr.y, nw as u16, 1).intersection(rr), t);
        let mut spans = highlight(&shown, &q);
        spans.push(Span::raw(" ".repeat(nw.saturating_sub(width(&shown)) + 1)));
        spans.push(Span::styled(format!("{tag:>tagw$}"), muted()));
        put(f, rr, Line::from(spans));
        if form.pick == Some(i) {
            f.buffer_mut().set_style(rr, selected());
        }
        out.hits.push((rr, Hit::Suggestion(i)));
    }
}

/// Bolds the first case-insensitive match of `q` in `s`.
fn highlight<'a>(s: &str, q: &str) -> Vec<Span<'a>> {
    if q.is_empty() {
        return vec![Span::raw(s.to_string())];
    }
    let lower = s.to_lowercase();
    match lower.find(q) {
        // Lowercasing can change byte lengths for some scripts; only split when safe.
        Some(i) if lower.len() == s.len() && s.is_char_boundary(i + q.len()) => vec![
            Span::raw(s[..i].to_string()),
            Span::styled(s[i..i + q.len()].to_string(), key()),
            Span::raw(s[i + q.len()..].to_string()),
        ],
        _ => vec![Span::raw(s.to_string())],
    }
}

fn ref_tag(app: &App, name: &str, focus: usize) -> &'static str {
    let has = |k: RefKind, n: &str| app.branches.refs.iter().any(|r| r.kind == k && r.name == n);
    if focus == 0 {
        match app.branches.candidates.iter().find(|b| b.name == name) {
            Some(b) if b.remote => "origin",
            _ => "local",
        }
    } else if has(RefKind::Local, name) {
        "local"
    } else if has(RefKind::Tag, name) {
        "tag"
    } else {
        "remote"
    }
}
