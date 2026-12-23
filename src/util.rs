//! Regular expressions, the size of the window and other programs.

use std::io::{IsTerminal, Write};
use std::process::{Command, Stdio};

/// A regular expression, compiled at its first use.
macro_rules! re {
    ($pattern:expr) => {{
        static R: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
        R.get_or_init(|| fancy_regex::Regex::new(&$pattern).expect("a valid pattern"))
    }};
}

/// Whether a pattern occurs in a text.
macro_rules! has {
    ($pattern:expr, $text:expr) => {
        re!($pattern).is_match($text).unwrap_or(false)
    };
}

/// A text with each match replaced: by a string, in which $1 is a group, or by the result of a function.
macro_rules! sub {
    ($pattern:expr, $text:expr, $new:expr) => {
        re!($pattern).try_replacen($text, 0, $new).map_or_else(|_| $text.to_string(), |s| s.into_owned())
    };
}

/// The window in columns, and one cell in pixels
#[derive(Clone, Copy)]
pub struct Cells {
    pub cols: usize,
    pub cw: usize,
    pub ch: usize,
}

pub fn cells() -> Cells {
    let mut w = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCGWINSZ writes one winsize, which outlives the call. Without a terminal it stays zero.
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut w) };
    let cell = |pixels: u16, cells: u16, other| pixels.checked_div(cells).filter(|&n| n > 0).map_or(other, usize::from);
    Cells { cols: if w.ws_col > 0 { w.ws_col.into() } else { 80 }, cw: cell(w.ws_xpixel, w.ws_col, 17), ch: cell(w.ws_ypixel, w.ws_row, 36) }
}

/// Print text. A reader that has gone, such as head, ends the program.
pub fn print(text: &str) {
    let mut out = std::io::stdout().lock();
    if out.write_all(text.as_bytes()).and_then(|_| out.flush()).is_err() {
        std::process::exit(141);
    }
}

pub fn quit(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}

/// What shows the output
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    /// No pictures: another terminal, a file or a pipe
    Other,
    Kitty,
    /// It draws the pictures of Kitty, but not its large text.
    Ghostty,
}

/// The terminal by the variables that it sets, because its setting `term` can give TERM another value.
/// tmux and an editor that was started from a terminal inherit these variables, but set some of their own.
pub fn terminal() -> Terminal {
    let get = |name| std::env::var(name).unwrap_or_default();
    let (term, program) = (get("TERM"), get("TERM_PROGRAM"));
    // Ghostty can tie a picture to a character since version 1.4
    let version = get("TERM_PROGRAM_VERSION");
    let mut parts = version.split(['.', '-']).map(|n| n.parse().unwrap_or(0));
    let is_new = version.is_empty() || (parts.next(), parts.next()) >= (Some(1), Some(4));
    match program.as_str() {
        _ if !std::io::stdout().is_terminal() => Terminal::Other,
        _ if term == "xterm-kitty" => Terminal::Kitty,
        _ if !get("TMUX").is_empty() => Terminal::Other,
        "ghostty" if is_new => Terminal::Ghostty,
        "" if term == "xterm-ghostty" => Terminal::Ghostty, // over ssh
        "" | "kitty" if !get("KITTY_WINDOW_ID").is_empty() => Terminal::Kitty,
        _ => Terminal::Other,
    }
}

/// A text without the codes for styles and links
pub fn plain(text: &str) -> String {
    sub!(r"\x1b\[[\d;]*m|\x1b\]8;;[^\x1b]*\x1b\\", text, "")
}

/// The output of a program that reads `input`, or None if it fails.
pub fn pipe(command: &mut Command, input: &str) -> Option<String> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    std::thread::scope(|threads| {
        threads.spawn(move || stdin.write_all(input.as_bytes())); // meanwhile its output is read, so neither side waits
        let done = child.wait_with_output().ok()?;
        done.status.success().then(|| String::from_utf8_lossy(&done.stdout).into_owned())
    })
}
