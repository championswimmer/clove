//! `clove prs`: PRs of clones (open, merged or closed), what needs
//! attention on the open ones, and the agent session that owns each clone.

use crate::args::PrsArgs;
use crate::ctx::Ctx;
use crate::output::{self, PrRow, PrSession};
use crate::render::*;
use anstream::eprintln;
use anyhow::Result;
use clove_core::{MergeCheck, PrState, sessions};

pub fn prs(ctx: &Ctx, a: &PrsArgs) -> Result<()> {
    let repos = match (a.all, ctx.repo()) {
        (false, Ok(c)) => vec![c],
        (false, Err(e)) if ctx.dir.is_some() => return Err(e),
        _ => ctx.targets(true)?,
    };
    let env = sessions::Env::user();
    let mut index: Option<(sessions::Index, _)> = None;
    let mut rows = vec![];
    for c in &repos {
        let checks = match c.pr_checks_for_ui(false) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("{} {}: {e:#}", paint(YELLOW, "warning:"), c.name);
                continue;
            }
        };
        if !checks.iter().any(|m| m.pr.is_some()) {
            continue;
        }
        if index.is_none() {
            index = Some((sessions::Index::refresh(&env)?.0, sessions::live_sessions(&env)));
        }
        let Some((idx, live)) = &index else { continue };
        let mut links = sessions::link(idx, &env, &c.root, &c.clone_refs()?);
        for l in links.values_mut().flatten() {
            sessions::mark_live(&mut l.session, live);
        }
        let record = !ctx.json;
        rows.extend(pr_rows(&c.name, &checks, &links, |clone, keys| {
            clove_core::attention::news(&c.state, "you", clone, keys, record)
        }));
    }
    if ctx.json {
        return output::emit(&rows);
    }
    if rows.is_empty() {
        eprintln!("{}", paint(DIM, "no PRs on clones"));
        return Ok(());
    }
    let many = repos.len() > 1;
    let mut heads = vec!["CLONE", "PR", "NEEDS", "AGENT"];
    if many {
        heads.insert(0, "REPO");
    }
    let mut t = Table::new(&heads);
    let w = term_width().saturating_sub(60).clamp(20, 60);
    for r in &rows {
        let needs = match (&r.state, &r.attention) {
            (PrState::Merged, _) => styled(GREEN, "merged"),
            (PrState::Closed, _) => styled(DIM, "closed"),
            (_, Some(a)) if r.new => styled(RED, format!("● {}", sessions::one_line(&a.summary, w))),
            (_, Some(a)) => styled(YELLOW, sessions::one_line(&a.summary, w)),
            (_, None) => styled(DIM, "-"),
        };
        let agent = match &r.session {
            Some(s) => {
                let glyph = sessions::source(&s.source).map_or("?", |x| x.glyph());
                let text = format!("{glyph} {} {}", s.source, &s.id[..s.id.len().min(8)]);
                if s.live {
                    styled(GREEN, format!("{text} ●"))
                } else {
                    cell(text)
                }
            }
            None => styled(DIM, "-"),
        };
        let mut row = vec![cell(&r.clone), cell(format!("#{}", r.number)), needs, agent];
        if many {
            row.insert(0, cell(&r.repo));
        }
        t.row(row);
    }
    t.print();
    Ok(())
}

/// The PRs among `checks`, with their best session; `is_new` says
/// whether an open PR's attention keys are new to the viewer.
fn pr_rows(
    repo: &str,
    checks: &[MergeCheck],
    links: &sessions::Links,
    mut is_new: impl FnMut(&str, &[String]) -> bool,
) -> Vec<PrRow> {
    let mut out = vec![];
    for m in checks {
        let Some(pr) = m.pr.as_ref() else {
            continue;
        };
        let keys = pr
            .attention
            .as_ref()
            .map(|a| a.keys(&pr.head_oid))
            .unwrap_or_default();
        // Links come strongest first, then latest.
        let best = links.get(&m.clone).and_then(|l| l.first());
        out.push(PrRow {
            repo: repo.to_string(),
            clone: m.clone.clone(),
            branch: m.branch.clone(),
            number: pr.number,
            state: pr.state.clone(),
            title: pr.title.clone(),
            url: pr.url.clone(),
            attention: pr.attention.clone(),
            new: is_new(&m.clone, &keys),
            session: best.map(|l| PrSession {
                source: l.session.source.clone(),
                id: l.session.id.clone(),
                title: l.session.title.clone(),
                link: l.strength.label(),
                live: l.session.live.is_some(),
            }),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn prs_json_lists_prs_with_state_attention_and_best_session() {
        use clove_core::sessions::{Link, Session, Strength};
        let pr = |n: u32, state, reasons: Vec<clove_core::Reason>| clove_core::Pr {
            number: n,
            state,
            head_oid: "abc".into(),
            title: format!("pr {n}"),
            url: format!("https://github.com/o/r/pull/{n}"),
            attention: clove_core::Attention::new(reasons),
        };
        let check = |clone: &str, p: Option<clove_core::Pr>| clove_core::MergeCheck {
            clone: clone.into(),
            branch: Some(format!("feat/{clone}")),
            head: Some("abc".into()),
            pr: p,
            verdict: clove_core::Verdict::Keep,
            reason: String::new(),
            own_bytes: 0,
        };
        let checks = vec![
            check(
                "a",
                Some(pr(
                    1,
                    clove_core::PrState::Open,
                    vec![clove_core::Reason::Conflicts],
                )),
            ),
            check("b", Some(pr(2, clove_core::PrState::Open, vec![]))),
            check("c", Some(pr(3, clove_core::PrState::Merged, vec![]))),
            check("d", None),
        ];
        let session = |id: &str, parent: Option<&str>| Session {
            source: "claude".into(),
            source_label: "Claude Code".into(),
            id: id.into(),
            kind: parent.map(|_| "subagent".into()),
            parent: parent.map(String::from),
            title: format!("session {id}"),
            description: None,
            parent_title: None,
            cwd: None,
            log: PathBuf::new(),
            first_at: 0,
            last_at: 0,
            prompts: 1,
            can_read: true,
            can_resume: true,
            live: None,
        };
        let mut links = clove_core::sessions::Links::new();
        links.insert(
            "a".into(),
            vec![
                Link {
                    session: session("sub1", Some("top1")),
                    strength: Strength::Made,
                    why: String::new(),
                },
                Link {
                    session: session("top1", None),
                    strength: Strength::Strong,
                    why: String::new(),
                },
            ],
        );
        let rows = pr_rows("app", &checks, &links, |clone, keys| {
            clone == "a" && !keys.is_empty()
        });
        insta::assert_snapshot!(serde_json::to_string_pretty(&rows).unwrap());
        let v = serde_json::to_value(&rows).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 3);
        assert_eq!(v[0]["state"], "open");
        assert_eq!(v[2]["clone"], "c");
        assert_eq!(v[2]["state"], "merged");
        assert_eq!(v[2]["new"], false);
        assert_eq!(v[0]["clone"], "a");
        assert_eq!(v[0]["number"], 1);
        assert_eq!(v[0]["new"], true);
        assert_eq!(v[0]["attention"]["summary"], "merge conflicts");
        assert_eq!(v[0]["attention"]["reasons"][0]["kind"], "conflicts");
        assert_eq!(v[0]["session"]["id"], "sub1");
        assert_eq!(v[0]["session"]["link"], "made");
        assert_eq!(v[1]["clone"], "b");
        assert_eq!(v[1]["attention"], serde_json::Value::Null);
        assert_eq!(v[1]["new"], false);
        assert_eq!(v[1]["session"], serde_json::Value::Null);
    }
}
