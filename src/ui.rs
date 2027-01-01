use std::ffi::OsStr;
use std::io::{IsTerminal, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static KEEP_GOING: AtomicBool = AtomicBool::new(false);

/// `run` calls this so a closed stdout (`run | less`, then `q`) only stops the printing.
pub fn keep_going_when_stdout_closes() {
    KEEP_GOING.store(true, Ordering::Relaxed);
}

/// A closed stdout ends a read-only command quietly, but not a night in `run`.
pub fn stdout_closed() {
    if !KEEP_GOING.load(Ordering::Relaxed) {
        std::process::exit(0);
    }
}

/// Like `println!`, but a closed stdout (e.g. `sleepytoken replay | head`) exits
/// quietly instead of panicking.
macro_rules! safe_println {
    ($($arg:tt)*) => {{
        if let Err(e) = writeln!(std::io::stdout(), $($arg)*)
            && e.kind() == std::io::ErrorKind::BrokenPipe
        {
            $crate::ui::stdout_closed();
        }
    }};
}
pub(crate) use safe_println;

/// Like `print!`, but a closed stdout (e.g. `sleepytoken report | head`) exits
/// quietly instead of panicking.
macro_rules! safe_print {
    ($($arg:tt)*) => {{
        if let Err(e) = write!(std::io::stdout(), $($arg)*)
            && e.kind() == std::io::ErrorKind::BrokenPipe
        {
            $crate::ui::stdout_closed();
        }
    }};
}
pub(crate) use safe_print;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        color_choice(
            std::env::var_os("NO_COLOR").as_deref(),
            std::env::var_os("CLICOLOR_FORCE").as_deref(),
        )
        .unwrap_or_else(|| std::io::stdout().is_terminal())
    })
}

/// Colors from `NO_COLOR` and `CLICOLOR_FORCE`, or None to decide by the terminal. An empty
/// `NO_COLOR` does not count (https://no-color.org).
fn color_choice(no_color: Option<&OsStr>, clicolor_force: Option<&OsStr>) -> Option<bool> {
    if no_color.is_some_and(|v| !v.is_empty()) {
        return Some(false);
    }
    if clicolor_force.is_some_and(|v| v != "0") {
        return Some(true);
    }
    None
}

fn paint(code: &str, text: &str) -> String {
    if enabled() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

pub fn shown(t: &str) -> String {
    if enabled() {
        t.to_string()
    } else {
        strip_ansi(t)
    }
}

/// The visible text of `t`: colour and cursor codes (CSI), hyperlinks and titles
/// (OSC, and the other string sequences), and charset switches are dropped whole,
/// so a sequence that carries letters of its own, like a link's address, does not
/// end early and eat the text after it.
pub(crate) fn strip_ansi(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // CSI: parameter and intermediate bytes, then one final byte.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC and the other string sequences run to BEL or ST (ESC followed by a backslash).
            Some(']' | 'P' | 'X' | '^' | '_') => {
                let mut prev = '\0';
                for c in chars.by_ref() {
                    if c == '\x07' || (prev == '\x1b' && c == '\\') {
                        break;
                    }
                    prev = c;
                }
            }
            // Intermediate bytes (charset switches and the like), then one final byte.
            Some(' '..='/') => {
                for c in chars.by_ref() {
                    if !(' '..='/').contains(&c) {
                        break;
                    }
                }
            }
            // Any other escape is two characters, or a trailing ESC on its own.
            _ => {}
        }
    }
    out
}

pub fn bold(t: &str) -> String {
    paint("1", t)
}
pub fn dim(t: &str) -> String {
    paint("2", t)
}
pub fn moon(t: &str) -> String {
    paint("1;38;5;141", t)
}
pub fn green(t: &str) -> String {
    paint("38;5;114", t)
}
pub fn amber(t: &str) -> String {
    paint("38;5;214", t)
}
pub fn red(t: &str) -> String {
    paint("38;5;203", t)
}
pub fn blue(t: &str) -> String {
    paint("38;5;75", t)
}

pub fn bar(left_percent: Option<f64>, width: usize) -> String {
    match left_percent {
        None => dim(&format!("{:<width$}", "?".to_string())),
        Some(left) => {
            let left = left.clamp(0.0, 100.0);
            let filled = ((left / 100.0) * width as f64).round() as usize;
            let body = "█".repeat(filled);
            let rest = "░".repeat(width - filled);
            let colored = if left >= 50.0 {
                green(&body)
            } else if left >= 15.0 {
                amber(&body)
            } else {
                red(&body)
            };
            format!("{colored}{}", dim(&rest))
        }
    }
}

pub fn banner(version: &str) {
    safe_println!("{} {}", moon("☾ sleepytoken"), dim(&format!("v{version}")));
}

pub fn step(text: &str) {
    safe_println!("{} {text}", blue("▸"));
}

pub fn ok(text: &str) {
    safe_println!("{} {text}", green("✓"));
}

/// Errors go to stderr, so `ideas --json > file` keeps the error out of the file. A closed
/// stderr exits quietly, as `safe_println!` does for stdout.
pub fn fail(text: &str) {
    if let Err(e) = writeln!(std::io::stderr(), "{} {text}", red("✗"))
        && e.kind() == std::io::ErrorKind::BrokenPipe
    {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_ansi_keeps_the_visible_text() {
        assert_eq!(strip_ansi("\x1b[31mred\x1b[0m"), "red");
        assert_eq!(strip_ansi("\x1b[?25lshown"), "shown");
        // An OSC 8 hyperlink: the address and the ST carry letters of their own.
        assert_eq!(
            strip_ansi("\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\ done"),
            "link done"
        );
        // An OSC title ends at BEL.
        assert_eq!(strip_ansi("\x1b]0;My Title\x07hello"), "hello");
        assert_eq!(strip_ansi("\x1b(Bhello"), "hello");
        assert_eq!(strip_ansi("\x1b%Ghello"), "hello");
        assert_eq!(strip_ansi("\x1b-Ahello"), "hello");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn empty_no_color_does_not_count() {
        let empty = Some(OsStr::new(""));
        let one = Some(OsStr::new("1"));
        assert_eq!(color_choice(None, None), None);
        assert_eq!(color_choice(empty, None), None);
        assert_eq!(color_choice(one, None), Some(false));
        assert_eq!(color_choice(None, one), Some(true));
        assert_eq!(color_choice(empty, one), Some(true));
        assert_eq!(color_choice(one, one), Some(false));
        assert_eq!(color_choice(None, Some(OsStr::new("0"))), None);
    }
}
