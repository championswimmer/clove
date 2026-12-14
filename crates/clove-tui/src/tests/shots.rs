//! The site's TUI screenshots, from demo data. Writes one HTML page per
//! screen into $CLOVE_TUI_SHOTS; site/scripts/tui-shots.sh turns them into PNGs.

use super::*;
use clove_core::{Attention, MergeCheck, Pr, PrState, Reason, Verdict};
use ratatui::style::Modifier;
use std::fmt::Write as _;

const ROOT: &str = "~/src/mono";
const BG: &str = "#0d1210";
const FG: &str = "#e4e2d6";
/// Pixels per cell at 2x: the font is 28px with a 0.6em advance, rows are 36px.
const CELL_W: f64 = 16.8;
const CELL_H: u32 = 36;
const PAD: u32 = 28;

fn demo_clone(name: &str, branch: Option<&str>, ago: u64, mb: u64) -> CloneInfo {
    let mut c = clone(name, branch, true);
    c.path = PathBuf::from(format!("{ROOT}.clove/{name}/mono"));
    c.created_at = NOW - ago;
    c.own_bytes = mb * 1024 * 1024;
    c.golden_generation = 14;
    c
}

fn demo_clones() -> Vec<CloneInfo> {
    let mut a = demo_clone(
        "feat-onboarding-checklist",
        Some("feat/onboarding-checklist"),
        240,
        48,
    );
    a.dirty = Some(true);
    a.ahead = Some(3);
    let mut b = demo_clone("fix-cache-stampede", Some("fix/cache-stampede"), 2280, 96);
    b.ahead = Some(1);
    b.port_offset = Some(30);
    b.id = Some("3fa2c91b".into());
    b.checkpoints = 2;
    let c = demo_clone("review-pr-1432", None, 1320, 12);
    let mut d = demo_clone("feat-billing-v2", Some("feat/billing-v2"), 7200, 412);
    d.ahead = Some(4);
    d.behind = Some(2);
    let mut e = demo_clone("chore-bump-vite", Some("chore/bump-vite"), 86_400, 1200);
    e.golden_generation = 13;
    let mut f = demo_clone("release-2.14", Some("release/2.14"), 3 * 86_400, 160);
    f.failed_steps = vec!["cargo".into()];
    f.behind = Some(31);
    f.golden_generation = 12;
    let mut g = demo_clone("exp-streaming-ssr", Some("exp/streaming-ssr"), 6 * 86_400, 2300);
    g.mounted = false;
    g.dirty = None;
    g.ahead = None;
    g.behind = None;
    vec![a, b, c, d, e, f, g]
}

fn pr(clone: &str, number: u32, state: PrState, reasons: Vec<Reason>) -> (String, MergeCheck) {
    let check = MergeCheck {
        clone: clone.into(),
        branch: None,
        head: None,
        pr: Some(Pr {
            number,
            state,
            head_oid: "abc".into(),
            title: String::new(),
            url: String::new(),
            attention: Attention::new(reasons),
        }),
        verdict: Verdict::Keep,
        reason: format!("PR #{number}"),
        own_bytes: 0,
    };
    (clone.into(), check)
}

fn demo_app() -> App {
    let tabs = [("clove", 2, false), ("mono", 7, true), ("site", 0, false)]
        .into_iter()
        .map(|(n, k, stale)| RepoTab {
            name: n.into(),
            root: PathBuf::from(format!("~/src/{n}")),
            summary: (k > 0).then(|| summary(k, Some(14), stale)),
        })
        .collect();
    let mut app = App::new(tabs, 1);
    app.now_unix = NOW;
    app.now_ms = 10_000;
    app.poll.loaded_ms = Some(10_000);
    app.service = Some(true);
    let cl = demo_clones();
    let mut st = status(true, cl.len());
    st.name = "mono".into();
    st.root = ROOT.into();
    st.clone_root = format!("{ROOT}.clove").into();
    st.mounted = cl.iter().filter(|c| c.mounted).count();
    if let Some(g) = &mut st.golden {
        g.meta.generation = 14;
        g.meta.commit = "8f3c2a1e9b7d6c5b4a39".into();
        g.age_secs = 3 * 3600;
        g.meta.created_at = NOW - 3 * 3600;
        g.behind = Some(23);
        g.image_bytes = 6800 * 1024 * 1024;
    }
    let mut d = data(ROOT, st, cl);
    d.prs = [
        pr(
            "fix-cache-stampede",
            1441,
            PrState::Open,
            vec![
                Reason::ChecksFailing {
                    jobs: vec!["rust-linux".into()],
                },
                Reason::ChangesRequested,
            ],
        ),
        pr("feat-onboarding-checklist", 1450, PrState::Open, vec![]),
        pr("chore-bump-vite", 1428, PrState::Merged, vec![]),
    ]
    .into_iter()
    .collect();
    app.apply_data(d);
    app
}

fn select(app: &mut App, name: &str) {
    for _ in 0..20 {
        if app.selected_clone().is_some_and(|c| c.name == name) {
            return;
        }
        key(app, KeyCode::Down);
    }
    panic!("{name} not in the list");
}

fn hex(c: ratatui::style::Color) -> Option<String> {
    use ratatui::style::Color::*;
    Some(match c {
        Reset => return None,
        Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Black => "#000000".into(),
        Red | LightRed => "#d0454c".into(),
        Green | LightGreen => "#5fa87c".into(),
        Yellow | LightYellow => "#c9932b".into(),
        Blue | LightBlue => "#5b8ec2".into(),
        Magenta | LightMagenta => "#9d7296".into(),
        Cyan | LightCyan => "#3d9b9b".into(),
        Gray | DarkGray => "#859089".into(),
        White => FG.into(),
        Indexed(_) => return None,
    })
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The buffer as a page of styled runs, sized to the terminal.
fn html(buf: &Buffer) -> String {
    let (w, h) = (buf.area.width, buf.area.height);
    let mut rows = String::new();
    for y in 0..h {
        rows.push_str("<div>");
        let mut x = 0;
        while x < w {
            let cell = &buf[(x, y)];
            let (mut fg, mut bg) = (hex(cell.fg), hex(cell.bg));
            let m = cell.modifier;
            if m.contains(Modifier::REVERSED) {
                (fg, bg) = (bg.or(Some(BG.into())), fg.or(Some(FG.into())));
            }
            let mut style = String::new();
            if let Some(c) = fg {
                write!(style, "color:{c};").unwrap();
            }
            if let Some(c) = bg {
                write!(style, "background:{c};").unwrap();
            }
            if m.contains(Modifier::BOLD) {
                style.push_str("font-weight:700;");
            }
            if m.contains(Modifier::DIM) {
                style.push_str("opacity:.6;");
            }
            if m.contains(Modifier::ITALIC) {
                style.push_str("font-style:italic;");
            }
            if m.contains(Modifier::UNDERLINED) {
                style.push_str("text-decoration:underline;");
            }
            // One span per run of cells with the same style.
            let mut text = String::new();
            let mut cells = 0;
            while x < w {
                let c = &buf[(x, y)];
                if c.fg != cell.fg || c.bg != cell.bg || c.modifier != cell.modifier {
                    break;
                }
                let s = c.symbol();
                let sw = s.width().max(1) as u16;
                text.push_str(if s.is_empty() { " " } else { s });
                cells += sw;
                x += sw;
            }
            write!(
                rows,
                "<span style=\"{style}width:{}px\">{}</span>",
                cells as f64 * CELL_W,
                esc(&text)
            )
            .unwrap();
        }
        rows.push_str("</div>\n");
    }
    let (pw, ph) = page_size(w, h);
    format!(
        r#"<!doctype html><meta charset="utf-8">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=JetBrains+Mono:wght@400;700&display=block">
<style>
html,body{{margin:0;background:{BG};width:{pw}px;height:{ph}px;overflow:hidden}}
.t{{padding:{PAD}px;color:{FG};font:28px/{CELL_H}px "JetBrains Mono",monospace;font-variant-ligatures:none}}
.t div{{height:{CELL_H}px;white-space:pre;display:flex}}
.t span{{display:inline-block;flex:none;overflow:hidden}}
</style>
<div class="t">
{rows}</div>
"#
    )
}

fn page_size(w: u16, h: u16) -> (u32, u32) {
    (
        (w as f64 * CELL_W).ceil() as u32 + 2 * PAD,
        h as u32 * CELL_H + 2 * PAD,
    )
}

/// Writes <name>.html and <name>.size ("W,H", the viewport for the screenshot).
fn save(dir: &std::path::Path, name: &str, buf: &Buffer) {
    std::fs::write(dir.join(format!("{name}.html")), html(buf)).unwrap();
    let (w, h) = page_size(buf.area.width, buf.area.height);
    std::fs::write(dir.join(format!("{name}.size")), format!("{w},{h}")).unwrap();
}

#[test]
#[ignore = "writes the site's TUI screenshots: site/scripts/tui-shots.sh"]
fn site_shots() {
    let dir = PathBuf::from(std::env::var("CLOVE_TUI_SHOTS").expect("CLOVE_TUI_SHOTS"));
    std::fs::create_dir_all(&dir).unwrap();

    let mut app = demo_app();
    select(&mut app, "fix-cache-stampede");
    let (_, buf) = render(&mut app, 150, 30);
    save(&dir, "tui-main", &buf);

    use clove_core::update::{Strategy, Update};
    let mut app = demo_app();
    for d in app.data.values_mut() {
        d.config.update.resolver = Some("claude".into());
    }
    select(&mut app, "feat-billing-v2");
    let task = Task::Update {
        name: "feat-billing-v2".into(),
        step: UpdateStep::Run,
    };
    let id = match app.spawn(task, After::Nothing).first() {
        Some(Effect::Spawn { id, .. }) => *id,
        other => panic!("{other:?}"),
    };
    app.modal = None;
    app.on_msg(Msg::Done(
        id,
        Ok(Outcome::Updated(Some(Update::Conflict {
            base: "origin/main".into(),
            strategy: Strategy::Rebase,
            files: vec![
                "apps/web/src/billing/proration.ts".into(),
                "apps/web/src/billing/plans.ts".into(),
            ],
        }))),
    ));
    let (_, buf) = render(&mut app, 120, 30);
    save(&dir, "tui-conflict", &buf);
}
