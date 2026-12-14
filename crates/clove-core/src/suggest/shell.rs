//! Just enough shell to read an agent's command line: split it where one
//! command ends and the next starts, and a command into words.

/// The commands in a line: split at unquoted `&&`, `||`, `;`, `|`, `&` and
/// newlines; subshell parentheses dropped.
pub fn segments(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    let push = |cur: &mut String, out: &mut Vec<String>| {
        let t = cur.trim().trim_matches(['(', ')']).trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
        cur.clear();
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), _) if c == q => {
                quote = None;
                cur.push(c);
            }
            (Some('"'), '\\') => {
                cur.push(c);
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), _) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                cur.push(c);
            }
            (None, '\\') => match chars.next() {
                Some('\n') | None => cur.push(' '),
                Some(n) => {
                    cur.push(c);
                    cur.push(n);
                }
            },
            (None, ';' | '\n') => push(&mut cur, &mut out),
            (None, '&') => {
                // `2>&1` and `&>` are redirections, not separators.
                if cur.ends_with('>') || chars.peek() == Some(&'>') {
                    cur.push(c);
                    continue;
                }
                if chars.peek() == Some(&'&') {
                    chars.next();
                }
                push(&mut cur, &mut out);
            }
            (None, '|') => {
                if chars.peek() == Some(&'|') {
                    chars.next();
                }
                push(&mut cur, &mut out);
            }
            _ => cur.push(c),
        }
    }
    push(&mut cur, &mut out);
    out
}

/// A command's words, quotes removed. Redirections are dropped.
pub fn words(cmd: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let mut any = false;
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), _) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            _ => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    let mut kept = vec![];
    let mut it = out.into_iter();
    while let Some(w) = it.next() {
        let redirect = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        if redirect.starts_with('>') || redirect.starts_with('<') {
            // `> file` takes the next word; `>file` and `2>&1` don't.
            if redirect.trim_start_matches(['>', '<']).is_empty() {
                it.next();
            }
            continue;
        }
        kept.push(w);
    }
    kept
}

/// A word as a shell would need it written.
pub fn quote(w: &str) -> String {
    if !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+%".contains(c))
    {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', r"'\''"))
    }
}

pub fn join(words: &[String]) -> String {
    words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_separators_outside_quotes() {
        assert_eq!(
            segments("cd a && pnpm i; echo 'x && y' | tee f 2>&1 || true"),
            ["cd a", "pnpm i", "echo 'x && y'", "tee f 2>&1", "true"]
        );
        assert_eq!(segments("(cd b && make gen)"), ["cd b", "make gen"]);
        assert_eq!(segments("a \\\n  --flag"), ["a    --flag"]);
    }

    #[test]
    fn words_drop_quotes_and_redirections() {
        assert_eq!(
            words(r#"pnpm --filter "@r/b^..." build 2>&1 > /dev/null"#),
            ["pnpm", "--filter", "@r/b^...", "build"]
        );
        assert_eq!(words("echo ''"), ["echo", ""]);
        assert_eq!(
            join(&words("pnpm --filter '@r/b^...' build")),
            "pnpm --filter '@r/b^...' build"
        );
    }
}
