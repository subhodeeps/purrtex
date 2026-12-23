//! Regular expressions, the size of the window and other programs.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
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

/// The groups of the first match, if any.
macro_rules! find {
    ($pattern:expr, $text:expr) => {
        re!($pattern).captures($text).ok().flatten()
    };
}

/// The window in columns, and one cell in pixels
#[derive(Clone, Copy)]
pub struct Screen {
    pub cols: usize,
    pub cw: usize,
    pub ch: usize,
}

pub fn screen() -> Screen {
    let mut w = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCGWINSZ writes one winsize, which outlives the call. Without a terminal it stays zero.
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut w) };
    let cell = |pixels: u16, cells: u16, other| pixels.checked_div(cells).filter(|&n| n > 0).map_or(other, usize::from);
    Screen { cols: if w.ws_col > 0 { w.ws_col.into() } else { 80 }, cw: cell(w.ws_xpixel, w.ws_col, 17), ch: cell(w.ws_ypixel, w.ws_row, 36) }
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

pub fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|folder| folder.join(name)).find(|path| path.is_file())
}

/// The output of a program that reads `input`, and whether it succeeded.
pub fn pipe(command: &mut Command, input: &str) -> Option<(String, bool)> {
    let errors = if std::io::stderr().is_terminal() { Stdio::inherit() } else { Stdio::null() };
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(errors).spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    std::thread::scope(|threads| {
        threads.spawn(move || stdin.write_all(input.as_bytes())); // meanwhile its output is read, so neither side waits
        let done = child.wait_with_output().ok()?;
        Some((String::from_utf8_lossy(&done.stdout).into_owned(), done.status.success()))
    })
}
