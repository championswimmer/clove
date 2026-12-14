//! Terminal output: styles, the live progress reporter, tables.

use anstream::{eprintln, println};
use anstyle::{AnsiColor, Style};
use clove_core::{Event, Reporter, Timing};
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DIM: Style = Style::new().dimmed();
pub const BOLD: Style = Style::new().bold();
pub const GREEN: Style = AnsiColor::Green.on_default();
pub const YELLOW: Style = AnsiColor::Yellow.on_default();
pub const RED: Style = AnsiColor::Red.on_default();
pub const CYAN: Style = AnsiColor::Cyan.on_default();
pub const MAGENTA: Style = AnsiColor::Magenta.on_default();

pub fn paint(style: Style, s: impl std::fmt::Display) -> String {
    format!("{style}{s}{style:#}")
}

pub use clove_core::util::{human_ms as secs, tilde};

/// The "s" of a plural noun: `format!("{n} clone{}", plural(n))`.
pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

pub fn total_ms(t: &[Timing]) -> f64 {
    t.iter().map(|t| t.ms).sum()
}

/// The brand green, for spinners and bars.
pub const ACCENT: Style =
    Style::new().fg_color(Some(anstyle::Color::Rgb(anstyle::RgbColor(0x3f, 0x8f, 0x63))));

const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const NAME_W: usize = 24;
/// Steps slower than this get their time in bold.
const SLOW_MS: f64 = 10_000.0;

struct Running {
    step: String,
    since: Instant,
    last: String,
}

#[derive(Default)]
struct State {
    running: Vec<Running>,
    /// A live line is on screen and must be cleared before printing.
    drawn: bool,
    frame: usize,
}

/// Prints each step as it finishes. In a terminal, the running step gets a
/// spinner, a ticking timer and its latest output line, redrawn by a small
/// ticker thread; piped output stays one plain line per finished step.
pub struct TermReporter {
    live: bool,
    verbose: bool,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    ticker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl TermReporter {
    pub fn new(verbose: bool) -> Self {
        Self {
            live: std::io::stderr().is_terminal(),
            verbose,
            state: Arc::new(Mutex::new(State::default())),
            stop: Arc::new(AtomicBool::new(false)),
            ticker: Mutex::new(None),
        }
    }

    fn ensure_ticker(&self) {
        let mut t = self.ticker.lock().unwrap();
        if t.is_some() || !self.live {
            return;
        }
        let (state, stop) = (self.state.clone(), self.stop.clone());
        *t = Some(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(80));
                let mut s = state.lock().unwrap();
                if !s.running.is_empty() {
                    s.frame += 1;
                    draw(&mut s);
                }
            }
        }));
    }
}

impl TermReporter {
    /// A step that started before this process saw it (`clove refresh --follow`).
    pub fn started_at(&self, step: &str, since: Instant) {
        self.state.lock().unwrap().running.push(Running {
            step: step.to_string(),
            since,
            last: String::new(),
        });
        if self.live {
            draw(&mut self.state.lock().unwrap());
            self.ensure_ticker();
        }
    }
}

impl Drop for TermReporter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.ticker.lock().unwrap().take() {
            let _ = t.join();
        }
        clear(&mut self.state.lock().unwrap());
    }
}

/// One line on stderr for a wait with no steps of its own: shown only in a
/// terminal, and only once the wait passes a second; gone when dropped.
pub struct LiveLine {
    text: Arc<Mutex<(String, bool)>>,
    stop: Arc<AtomicBool>,
    ticker: Option<std::thread::JoinHandle<()>>,
}

impl LiveLine {
    pub fn new(text: &str) -> Self {
        let text = Arc::new(Mutex::new((text.to_string(), false)));
        let stop = Arc::new(AtomicBool::new(false));
        let ticker = std::io::stderr().is_terminal().then(|| {
            let (text, stop) = (text.clone(), stop.clone());
            std::thread::spawn(move || {
                let since = Instant::now();
                let mut frame = 0;
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(80));
                    if since.elapsed() < Duration::from_secs(1) {
                        continue;
                    }
                    frame += 1;
                    let mut t = text.lock().unwrap();
                    let mut e = anstream::stderr();
                    let _ = write!(
                        e,
                        "\r\x1b[2K  {} {}  {}",
                        paint(ACCENT, FRAMES[frame % FRAMES.len()]),
                        t.0,
                        paint(DIM, secs(since.elapsed().as_secs_f64() * 1000.0))
                    );
                    let _ = e.flush();
                    t.1 = true;
                }
            })
        });
        Self { text, stop, ticker }
    }

    pub fn set(&self, text: String) {
        self.text.lock().unwrap().0 = text;
    }
}

impl Drop for LiveLine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.ticker.take() {
            let _ = t.join();
        }
        if self.text.lock().unwrap().1 {
            let mut e = std::io::stderr();
            let _ = write!(e, "\r\x1b[2K");
            let _ = e.flush();
        }
    }
}

/// Terminal width from the tty itself; COLUMNS is rarely exported.
pub fn term_width() -> usize {
    // SAFETY: TIOCGWINSZ fills a zeroed winsize; fd 2 may not be a tty, then rc != 0.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::ioctl(2, libc::TIOCGWINSZ, &mut ws) };
    if rc == 0 && ws.ws_col > 0 {
        return ws.ws_col as usize;
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(100)
}

fn clear(s: &mut State) {
    if s.drawn {
        let mut e = std::io::stderr();
        let _ = write!(e, "\r\x1b[2K");
        let _ = e.flush();
        s.drawn = false;
    }
}

fn pad(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.chars().take(w).collect()
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

/// Right-aligned step time; slow ones in bold so they stand out.
fn time_cell(ms: f64) -> String {
    let t = format!("{:>6}", secs(ms));
    if ms >= SLOW_MS {
        paint(BOLD, t)
    } else {
        paint(DIM, t)
    }
}

/// The live line: spinner, step (+N when several run), timer, last output.
fn draw(s: &mut State) {
    let Some(cur) = s.running.last() else {
        return;
    };
    let width = term_width();
    let others = s.running.len() - 1;
    let name = if others > 0 {
        format!("{} +{others}", cur.step)
    } else {
        cur.step.clone()
    };
    let ms = cur.since.elapsed().as_secs_f64() * 1000.0;
    // "  ⠋ " + name + " " + time(6) + "  "
    let used = 4 + NAME_W + 1 + 6 + 2;
    let room = width.saturating_sub(used + 1);
    let last: String = cur.last.chars().filter(|c| !c.is_control()).take(room).collect();
    let mut e = anstream::stderr();
    let _ = write!(
        e,
        "\r\x1b[2K  {} {} {}  {}",
        paint(ACCENT, FRAMES[s.frame % FRAMES.len()]),
        pad(&name, NAME_W),
        time_cell(ms),
        paint(DIM, last)
    );
    let _ = e.flush();
    s.drawn = true;
}

impl Reporter for TermReporter {
    fn event(&self, event: Event) {
        let mut s = self.state.lock().unwrap();
        match event {
            Event::Start { step } => {
                s.running.push(Running {
                    step,
                    since: Instant::now(),
                    last: String::new(),
                });
                if self.live {
                    draw(&mut s);
                    drop(s);
                    self.ensure_ticker();
                    return;
                }
            }
            Event::Done { step, took } => {
                s.running.retain(|r| r.step != step);
                clear(&mut s);
                eprintln!(
                    "  {} {} {}",
                    paint(GREEN, "✓"),
                    pad(&step, NAME_W),
                    time_cell(took.as_secs_f64() * 1000.0)
                );
            }
            Event::Skip { step, reason } => {
                clear(&mut s);
                eprintln!(
                    "  {} {} {}",
                    paint(DIM, "·"),
                    paint(DIM, pad(&step, NAME_W)),
                    paint(DIM, reason)
                );
            }
            Event::Output { step, line } => {
                if self.verbose {
                    clear(&mut s);
                    eprintln!("    {} {}", paint(DIM, "│"), paint(DIM, line));
                } else if let Some(r) = s.running.iter_mut().find(|r| r.step == step) {
                    let line = line.trim();
                    if !line.is_empty() {
                        r.last = line.to_string();
                    }
                }
            }
            Event::Info { message } => {
                clear(&mut s);
                eprintln!("  {} {}", paint(DIM, "·"), paint(DIM, &message));
                if message.starts_with(clove_core::REFRESH_WAIT) {
                    eprintln!(
                        "  {} {}",
                        paint(DIM, "·"),
                        paint(DIM, "`clove refresh --cancel` stops it")
                    );
                }
            }
            Event::Warn { message } => {
                // A step's error starts with its label: it stops running.
                s.running
                    .retain(|r| !message.starts_with(&format!("{} failed", r.step)));
                clear(&mut s);
                for (i, l) in message.lines().enumerate() {
                    if i == 0 {
                        eprintln!("  {} {}", paint(YELLOW, "!"), paint(YELLOW, l));
                    } else {
                        eprintln!("    {}", paint(DIM, l));
                    }
                }
            }
        }
        if self.live && !s.running.is_empty() {
            draw(&mut s);
        }
    }
}

/// A running golden build's steps, one line each, under "step 4 of 9".
pub fn refresh_steps(p: &clove_core::RefreshProgress) -> Vec<String> {
    use clove_core::RefreshStepState as S;
    let Some((at, of)) = p.position() else {
        return vec![];
    };
    let mut out = vec![paint(DIM, format!("step {at} of {of}"))];
    let now = clove_core::util::now_unix();
    for s in &p.steps {
        let name = pad(&s.name, NAME_W);
        let line = match s.state {
            S::Done => format!("{} {name} {}", paint(GREEN, "✓"), time_cell(s.ms.unwrap_or(0.0))),
            S::Running => format!(
                "{} {} {}",
                paint(ACCENT, "▸"),
                paint(BOLD, name),
                time_cell(
                    s.started_at
                        .map_or(0.0, |t| now.saturating_sub(t) as f64 * 1000.0)
                )
            ),
            S::Unchanged => paint(
                DIM,
                format!("= {name} unchanged since gen {}", s.since_gen.unwrap_or(0)),
            ),
            S::Skipped => paint(
                DIM,
                format!("· {name} {}", s.detail.as_deref().unwrap_or("skipped")),
            ),
            S::Failed => format!("{} {}", paint(RED, "✗"), paint(RED, &s.name)),
            S::Cancelled => format!("{} {name} cancelled", paint(YELLOW, "■")),
            S::Pending => paint(DIM, format!("○ {}", s.name)),
        };
        out.push(line);
    }
    out
}

/// After a long operation: one bar per step that took a real share of the
/// time, scaled to the slowest, so where the time went is obvious.
pub fn timing_bars(timings: &[Timing]) {
    let total = total_ms(timings);
    if total < 10_000.0 || !std::io::stderr().is_terminal() {
        return;
    }
    let shown: Vec<&Timing> = timings.iter().filter(|t| t.ms >= total * 0.03).collect();
    let max = shown.iter().map(|t| t.ms).fold(0.0, f64::max);
    let bar_w = term_width().saturating_sub(4 + NAME_W + 1 + 8).clamp(10, 40);
    const EIGHTHS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    eprintln!();
    for t in shown {
        let cells = t.ms / max * bar_w as f64;
        let full = cells.floor() as usize;
        let part = ((cells - full as f64) * 8.0) as usize;
        let bar = format!("{}{}", "█".repeat(full), EIGHTHS[part.min(7)]);
        let pad_n = bar_w.saturating_sub(full + usize::from(part > 0));
        eprintln!(
            "    {} {}{} {}",
            paint(DIM, pad(&t.step, NAME_W)),
            paint(ACCENT, bar),
            " ".repeat(pad_n),
            time_cell(t.ms)
        );
    }
}

/// Asks a yes/no question: a short bold question, then the details on dim,
/// indented lines wrapped to the terminal, then the answer hint. End of
/// input (Ctrl-D, a closed pipe) counts as no; Enter takes the default.
pub fn ask(question: &str, details: &[String], default_yes: bool) -> std::io::Result<bool> {
    let width = term_width().clamp(40, 100) - 4;
    eprintln!("\n{} {}", paint(ACCENT, "?"), paint(BOLD, question));
    for d in details {
        for l in wrap(d, width) {
            eprintln!("    {}", paint(DIM, l));
        }
    }
    let hint = if default_yes { "[Y/n]" } else { "[y/N]" };
    let mut e = anstream::stderr();
    let _ = write!(e, "  {} ", paint(DIM, hint));
    let _ = e.flush();
    let mut answer = String::new();
    let read = std::io::stdin().read_line(&mut answer)?;
    let a = answer.trim().to_ascii_lowercase();
    Ok(read > 0
        && match a.as_str() {
            "" => default_yes,
            "y" | "yes" => true,
            _ => false,
        })
}

/// Greedy word wrap; a word longer than the width gets its own line.
fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = vec![];
    let mut line = String::new();
    for w in s.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + w.chars().count() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Left-aligned columns, widths from content. Styled cells must pass their
/// visible width so ANSI codes do not break alignment.
pub struct Table {
    rows: Vec<Vec<(String, usize)>>,
    /// Lines printed whole before the row at that index, outside the columns.
    sections: Vec<(usize, String)>,
}

impl Table {
    pub fn new(headers: &[&str]) -> Self {
        Self {
            rows: vec![
                headers
                    .iter()
                    .map(|h| (paint(DIM, h), h.chars().count()))
                    .collect(),
            ],
            sections: vec![],
        }
    }

    /// A heading line before the next row.
    pub fn section(&mut self, line: String) {
        self.sections.push((self.rows.len(), line));
    }

    pub fn row(&mut self, cells: Vec<(String, usize)>) {
        self.rows.push(cells);
    }

    pub fn print(&self) {
        let cols = self.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let widths: Vec<usize> = (0..cols)
            .map(|c| {
                self.rows
                    .iter()
                    .filter_map(|r| r.get(c))
                    .map(|x| x.1)
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        for (n, r) in self.rows.iter().enumerate() {
            for (_, s) in self.sections.iter().filter(|(at, _)| *at == n) {
                println!("{s}");
            }
            let mut line = String::new();
            for (i, (s, w)) in r.iter().enumerate() {
                line.push_str(s);
                if i + 1 < r.len() {
                    line.push_str(&" ".repeat(widths[i] - w + 2));
                }
            }
            println!("{}", line.trim_end());
        }
    }
}

/// A group's colour as a terminal style.
pub fn group_style(color: &str) -> Style {
    let (r, g, b) = clove_core::groups::rgb(color);
    Style::new().fg_color(Some(anstyle::Color::Rgb(anstyle::RgbColor(r, g, b))))
}

pub fn cell(s: impl Into<String>) -> (String, usize) {
    let s = s.into();
    let w = s.chars().count();
    (s, w)
}

pub fn styled(style: Style, s: impl Into<String>) -> (String, usize) {
    let s = s.into();
    let w = s.chars().count();
    (paint(style, s), w)
}

#[cfg(test)]
mod tests {
    #[test]
    fn wraps_on_words() {
        assert_eq!(
            super::wrap("one two three four", 9),
            vec!["one two", "three", "four"]
        );
        assert_eq!(
            super::wrap("averyveryverylongword x", 5),
            vec!["averyveryverylongword", "x"]
        );
    }
}
