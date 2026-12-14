//! docs/reference/*.md, rendered from the clap definitions and the config
//! descriptors. `CLOVE_BLESS=1 cargo test -p clove-cli reference` rewrites them.

use crate::args::Cli;
use clap::{Arg, Command, CommandFactory};
use clove_core::config::{DefaultValue, FIELDS, Kind, STEP_FIELDS};
use std::fmt::Write;

const REGENERATE: &str = "CLOVE_BLESS=1 cargo test -p clove-cli reference";

fn header(title: &str, guide: &str) -> String {
    format!(
        "# {title}\n\n[← README](../../README.md)\n\n\
         Generated from the source by `{REGENERATE}`; edit the source, not this file. \
         The guide is [{guide}](../{guide}).\n"
    )
}

/// One line of Markdown: `|` escaped, and `<` too outside code spans, where
/// `<DIR>` would read as an HTML tag.
fn cell(s: &str) -> String {
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, part) in line.split('`').enumerate() {
        if i > 0 {
            out.push('`');
        }
        if i % 2 == 0 {
            out.push_str(&part.replace('<', "&lt;"));
        } else {
            out.push_str(part);
        }
    }
    out.replace('|', "\\|")
}

fn visible(cmd: &Command) -> impl Iterator<Item = &Command> {
    cmd.get_subcommands()
        .filter(|c| !c.is_hide_set() && c.get_name() != "help")
}

fn args_of(cmd: &Command, globals: bool) -> Vec<&Arg> {
    cmd.get_arguments()
        .filter(|a| !a.is_hide_set() && a.is_global_set() == globals)
        .filter(|a| !matches!(a.get_id().as_str(), "help" | "version"))
        .collect()
}

fn arg_name(a: &Arg) -> String {
    let value = a
        .get_value_names()
        .map(|v| v.iter().map(|n| format!("<{n}>")).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|| format!("<{}>", a.get_id().as_str().to_uppercase()));
    if a.is_positional() {
        let dots = if a.get_num_args().is_some_and(|n| n.max_values() > 1) {
            "..."
        } else {
            ""
        };
        return format!("{value}{dots}");
    }
    let mut names = vec![];
    if let Some(s) = a.get_short() {
        names.push(format!("-{s}"));
    }
    if let Some(l) = a.get_long() {
        names.push(format!("--{l}"));
    }
    let takes_value = a.get_num_args().is_some_and(|n| n.takes_values());
    if takes_value {
        format!("{} {value}", names.join(", "))
    } else {
        names.join(", ")
    }
}

fn arg_help(a: &Arg) -> String {
    let mut parts: Vec<String> = a
        .get_long_help()
        .or(a.get_help())
        .map(|h| h.to_string())
        .into_iter()
        .collect();
    let defaults: Vec<_> = a
        .get_default_values()
        .iter()
        .map(|v| v.to_string_lossy())
        .collect();
    if !defaults.is_empty() && a.get_num_args().is_some_and(|n| n.takes_values()) {
        parts.push(format!("Default: `{}`", defaults.join(" ")));
    }
    let values: Vec<_> = a
        .get_possible_values()
        .into_iter()
        .filter(|v| !v.is_hide_set())
        .map(|v| format!("`{}`", v.get_name()))
        .collect();
    if !values.is_empty() {
        parts.push(format!("One of {}", values.join(", ")));
    }
    cell(&parts.join(". "))
}

fn arg_table(out: &mut String, args: &[&Arg]) {
    if args.is_empty() {
        return;
    }
    out.push_str("\n| Argument | Description |\n|---|---|\n");
    for a in args {
        let _ = writeln!(out, "| `{}` | {} |", arg_name(a), arg_help(a));
    }
}

fn about(cmd: &Command, long: bool) -> String {
    let text = if long {
        cmd.get_long_about().or(cmd.get_about())
    } else {
        cmd.get_about()
    };
    text.map(|t| t.to_string()).unwrap_or_default()
}

fn command_section(out: &mut String, cmd: &mut Command, path: &str) {
    let _ = writeln!(out, "\n## {path}\n");
    let aliases: Vec<_> = cmd.get_visible_aliases().map(|a| format!("`{a}`")).collect();
    if !aliases.is_empty() {
        let label = if aliases.len() > 1 { "Aliases" } else { "Alias" };
        let _ = writeln!(out, "{label}: {}\n", aliases.join(", "));
    }
    let _ = writeln!(out, "{}\n", about(cmd, true).trim_end());
    let usage = cmd.render_usage().to_string();
    let lines: Vec<_> = usage
        .trim_start_matches("Usage: ")
        .lines()
        .map(str::trim)
        .collect();
    let _ = writeln!(out, "```\n{}\n```", lines.join("\n"));
    arg_table(out, &args_of(cmd, false));
    let names: Vec<String> = visible(cmd).map(|c| c.get_name().to_string()).collect();
    for name in names {
        let sub = cmd.find_subcommand_mut(&name).unwrap();
        command_section(out, sub, &format!("{path} {name}"));
    }
}

pub fn commands() -> String {
    let mut root = Cli::command();
    root.build();
    let mut out = header("Commands reference", "commands.md");
    let _ = writeln!(out, "\n{}", about(&root, true).trim_end());
    out.push_str("\nGlobal options, accepted by every command:\n");
    arg_table(&mut out, &args_of(&root, true));
    out.push_str("\n| Command | Summary |\n|---|---|\n");
    for c in visible(&root) {
        let name = c.get_name();
        let _ = writeln!(out, "| [`{name}`](#clove-{name}) | {} |", cell(&about(c, false)));
    }
    let names: Vec<String> = visible(&root).map(|c| c.get_name().to_string()).collect();
    for name in names {
        let sub = root.find_subcommand_mut(&name).unwrap();
        command_section(&mut out, sub, &format!("clove {name}"));
    }
    out
}

fn kind(k: Kind) -> String {
    match k {
        Kind::Text => "string".into(),
        Kind::Bool => "bool".into(),
        Kind::Seconds => "seconds (`90`, `5m`, `2h`)".into(),
        Kind::Duration => "duration (`12h`, `2d`)".into(),
        Kind::Int => "integer".into(),
        Kind::Size => "size (`300G`)".into(),
        Kind::MinFree => "size or share (`50G`, `10%`, `0`)".into(),
        Kind::Choice { options } => {
            let o: Vec<_> = options.iter().map(|o| format!("`{o}`")).collect();
            o.join(", ")
        }
        Kind::List => "list of strings".into(),
        Kind::Map => "table of strings".into(),
    }
}

fn default(v: &str) -> String {
    match v {
        "" => "empty".into(),
        "detected" | "required" | "none" | "empty" | "inferred" => v.into(),
        v => format!("`{v}`"),
    }
}

pub fn configuration() -> String {
    let mut out = header("Configuration reference", "configuration.md");
    out.push_str(
        "\nKeys of `~/.config/clove/config.toml`, `.clove.toml` and \
         `~/.config/clove/repos/<repo>.toml`; later files win. \
         Dotted keys live in a table: `refresh.max_age` is `max_age` under `[refresh]`.\n",
    );
    let mut sections: Vec<&str> = vec![];
    for f in FIELDS {
        if !sections.contains(&f.section) {
            sections.push(f.section);
        }
    }
    for s in sections {
        let _ = writeln!(
            out,
            "\n## {s}\n\n| Key | Type | Default | Description |\n|---|---|---|---|"
        );
        for f in FIELDS.iter().filter(|f| f.section == s) {
            let d = match f.default {
                DefaultValue::Value(v) => default(v),
                DefaultValue::Resolved => "per repo".into(),
            };
            let _ = writeln!(out, "| `{}` | {} | {d} | {} |", f.key, kind(f.kind), cell(f.help));
        }
    }
    out.push_str(
        "\n## `[[step]]` and `[[add_step]]`\n\n`[[step]]` tables replace the detected steps; `[[add_step]]` tables are \
         appended to them. Both take these keys.\n\n\
         | Key | Type | Default | Description |\n|---|---|---|---|\n",
    );
    for f in STEP_FIELDS {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} |",
            f.key,
            kind(f.kind),
            default(f.default),
            cell(f.help)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    fn check(file: &str, want: String) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/reference")
            .join(file);
        if std::env::var_os("CLOVE_BLESS").is_some_and(|v| v != "0") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "docs/reference/{file} is stale; run `{}` and commit it",
            super::REGENERATE
        );
    }

    #[test]
    fn commands_reference_is_current() {
        check("commands.md", super::commands());
    }

    #[test]
    fn configuration_reference_is_current() {
        check("configuration.md", super::configuration());
    }
}
