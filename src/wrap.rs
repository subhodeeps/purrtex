//! Runs a program such as Claude Code in a terminal of its own, passes everything on, and draws the formulas on its screen.

use crate::claude::{watch, Known};
use crate::kitty;
use crate::math::{fit, Picture, Room};
use crate::scan::{scan, Found, Page, Span};
use crate::util::Screen;
use libc::{c_char, c_int, pollfd, winsize};
use std::collections::HashMap;
use std::ffi::CString;
use std::num::NonZeroU16;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use vt100::{Color, Parser};

const BEGIN: &[u8] = b"\x1b[?2026h"; // a frame that the terminal shows at once
const END: &[u8] = b"\x1b[?2026l";
const PATIENCE: c_int = 30; // milliseconds that an unfinished frame may wait
const INDENT: usize = 4; // of a displayed formula
const MANY: usize = 400; // pictures to keep

static RESIZED: AtomicBool = AtomicBool::new(false);

extern "C" fn resized(_: c_int) {
    RESIZED.store(true, Relaxed);
}

/// A picture on the screen
struct Cover {
    number: u32,
    cols: usize,
    /// Its first cell. The row can lie above the screen.
    row: isize,
    col: usize,
    /// The rows of the screen on which it may show
    clip: (usize, usize),
    /// Cells of the source, to be cleared
    spans: Vec<Span>,
    /// Cells to close behind it: row, first column, how many, up to which column the text moves
    gap: Option<(usize, usize, usize, usize)>,
    rows: usize,
}

type Key = (String, Room, usize);

struct View {
    /// The screen as the program wrote it
    theirs: Parser,
    /// The screen as the terminal shows it, while formulas cover parts of it
    shown: Option<Parser>,
    held: Vec<u8>,
    last: Vec<(u32, usize)>,
    pictures: HashMap<Key, Option<(u32, Picture)>>,
    known: Known,
    size: winsize,
}

fn parser(size: &winsize) -> Parser {
    let count = |n: u16| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
    Parser::new(count(size.ws_row), count(size.ws_col), 0)
}

/// Whether some bytes end inside a character, an escape sequence or a frame.
fn unfinished(data: &[u8]) -> bool {
    let tail = &data[data.len().saturating_sub(3)..];
    if (1..=tail.len()).any(|k| tail[tail.len() - k] >= 0xc0 && k < tail[tail.len() - k].leading_ones() as usize) {
        return true;
    }
    if let Some(at) = data.iter().rposition(|&b| b == 0x1b) {
        let rest = &data[at + 1..];
        let open = match rest.first() {
            None => true,
            Some(b'[') => !rest[1..].iter().any(|b| (0x40..=0x7e).contains(b)),
            Some(b']' | b'P' | b'_' | b'^' | b'X') => !rest.contains(&7),
            Some(b' '..=b'/') => rest.len() < 2,
            Some(_) => false,
        };
        if open {
            return true;
        }
    }
    let last = |mark: &[u8]| data.windows(mark.len()).rposition(|w| w == mark);
    last(BEGIN) > last(END)
}

/// The code for the background of a cell
fn background(color: Color) -> String {
    match color {
        Color::Default => "\x1b[0m".to_string(),
        Color::Idx(n) => format!("\x1b[0;48;5;{n}m"),
        Color::Rgb(r, g, b) => format!("\x1b[0;48;2;{r};{g};{b}m"),
    }
}

impl View {
    fn new(size: winsize) -> Self {
        View { theirs: parser(&size), shown: None, held: Vec::new(), last: Vec::new(), pictures: HashMap::new(), known: Known::default(), size }
    }

    fn resize(&mut self, size: winsize) {
        let count = |n: u16| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
        self.theirs.set_size(count(size.ws_row), count(size.ws_col));
        if let Some(shown) = &mut self.shown {
            shown.set_size(count(size.ws_row), count(size.ws_col));
        }
        self.size = size;
        let old = self.forget(&[]); // the cells may have another size
        self.held.extend_from_slice(old.as_bytes());
    }

    /// Delete the pictures that are not in use.
    fn forget(&mut self, used: &[(u32, usize)]) -> String {
        let mut out = String::new();
        self.pictures.retain(|_, picture| {
            let keep = picture.as_ref().is_some_and(|(n, _)| used.iter().any(|u| u.0 == *n));
            if let (false, Some((n, _))) = (keep, picture) {
                out += &kitty::forget(*n);
            }
            keep
        });
        out
    }

    /// Take output of the program. Returns what to write now.
    fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        self.theirs.process(data);
        if let Some(shown) = &mut self.shown {
            shown.process(data);
        }
        self.held.extend_from_slice(data);
        if unfinished(&self.held) { Vec::new() } else { self.frame() }
    }

    fn cells(&self) -> Screen {
        let (w, h) = (self.size.ws_col.max(1), self.size.ws_row.max(1));
        Screen { cols: w.into(), cw: (self.size.ws_xpixel / w).max(1).into(), ch: (self.size.ws_ypixel / h).max(1).into() }
    }

    /// The output so far, with the formulas drawn on the screen that it leaves.
    fn frame(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.held);
        let mut draw = String::new();
        let covers = if self.theirs.screen().alternate_screen() { self.covers(&mut draw) } else { Vec::new() };
        if covers.is_empty() && self.shown.is_none() {
            return out;
        }
        let screen = self.theirs.screen();
        let color = |s: &Span| screen.cell(s.row as u16, s.from as u16).map_or(Color::Default, |c| c.bgcolor());
        let mut target = parser(&self.size);
        *target.screen_mut() = screen.clone();
        // from right to left, because closing a gap moves what follows it
        for c in covers.iter().rev() {
            let mut edit = String::new();
            for s in &c.spans {
                edit += &format!("{}\x1b[{};{}H\x1b[{}X", background(color(s)), s.row + 1, s.from + 1, s.to - s.from);
            }
            if let Some((row, at, n, limit)) = c.gap {
                edit += &format!("\x1b[{};{}H\x1b[{n}P", row + 1, at + 1);
                edit += &format!("\x1b[{};{}H\x1b[{n}@", row + 1, limit - n + 1);
            }
            target.process(edit.as_bytes());
        }
        draw += &target.screen().contents_diff(self.shown.as_ref().map_or(screen, |p| p.screen()));
        let mut used: HashMap<u32, usize> = HashMap::new();
        let mut placed = Vec::new();
        for c in &covers {
            let first = c.row.max(c.clip.0 as isize);
            let rows = (c.row + c.rows as isize).min(c.clip.1 as isize) - first;
            if c.number == 0 || rows <= 0 {
                continue;
            }
            // what was closed before it on its line has moved it
            let line = c.spans.first().map_or(0, |s| s.row);
            let closed: usize = covers.iter().filter_map(|o| o.gap).filter(|g| c.rows == 3 && g.0 == line && g.1 <= c.col && c.col < g.3).map(|g| g.2).sum();
            let k = *used.entry(c.number).and_modify(|k| *k += 1).or_insert(1);
            let on_color = c.spans.first().is_some_and(|s| color(s) != Color::Default);
            draw += &format!("\x1b[{};{}H", first + 1, c.col - closed + 1);
            draw += &kitty::place(c.number, k, c.cols, ((first - c.row) as usize, rows as usize), self.cells(), on_color);
            placed.push((c.number, k));
        }
        for &(n, k) in self.last.iter().filter(|p| !placed.contains(p)) {
            draw += &kitty::remove(n, k);
        }
        draw += &screen.cursor_state_formatted();
        draw += &screen.attributes_formatted();
        self.shown = (!covers.is_empty()).then_some(target);
        if self.pictures.len() > MANY {
            draw += &self.forget(&placed);
        }
        self.last = placed;
        if out.ends_with(END) {
            out.truncate(out.len() - END.len());
        } else {
            out.extend_from_slice(BEGIN);
        }
        out.extend_from_slice(draw.as_bytes());
        out.extend_from_slice(END);
        out
    }

    /// Pictures for the formulas on the screen. A formula without one stays as it is.
    fn covers(&mut self, uploads: &mut String) -> Vec<Cover> {
        let page = scan(self.theirs.screen(), &self.known);
        if page.new {
            self.known.see(&page.whole);
        }
        page.found.iter().filter_map(|f| if f.display { self.block(f, &page, uploads) } else { self.inline(f, uploads) }).collect()
    }

    fn block(&mut self, f: &Found, page: &Page, uploads: &mut String) -> Option<Cover> {
        let (first, last) = (f.spans.first()?, f.spans.last()?);
        let rows = f.hidden.0 + (last.row + 1 - first.row) + f.hidden.1 + 2;
        let col = f.spans.iter().map(|s| s.from).min()? + INDENT;
        let room = Room { display: true, rows, free: f.free };
        let (number, cols) = self.picture(&f.tex, room, usize::from(self.size.ws_col).saturating_sub(col + 1), uploads)?;
        let row = first.row as isize - f.hidden.0 as isize - 1;
        Some(Cover { number, cols, row, col, clip: (page.top, page.bottom), spans: f.spans.clone(), gap: None, rows })
    }

    fn inline(&mut self, f: &Found, uploads: &mut String) -> Option<Cover> {
        let (first, last) = (*f.spans.first()?, *f.spans.last()?);
        let height = usize::from(self.size.ws_row);
        let room = Room { display: false, rows: 3, free: (true, true) };
        let close = |n: usize, at: usize| (n > 0).then_some((last.row, at, n, last.limit));
        if f.hidden.0 > 0 {
            // the picture is on a line above the edge
            return Some(Cover { number: 0, cols: 0, row: 0, col: 0, clip: (0, 0), spans: f.spans.clone(), gap: close(last.to - last.from, last.from), rows: 3 });
        }
        let one = f.spans.len() == 1 && f.hidden.1 == 0;
        let (number, cols, at) = if one {
            let (number, cols) = self.picture(&f.tex, room, first.to - first.from, uploads)?;
            (number, cols, first)
        } else {
            // it goes where its source begins, or on the last line if there is more space
            let begin = first.limit.saturating_sub(first.from + 1);
            let end = if f.hidden.1 > 0 { 0 } else { last.to - last.from };
            let (cols, at) = if begin >= end { (begin, first) } else { (end, last) };
            let (number, cols) = self.picture(&f.tex, room, cols, uploads)?;
            (number, cols, at)
        };
        let gap = if at.row == last.row { close((last.to - last.from).saturating_sub(cols), last.from + cols) } else { close(last.to - last.from, last.from) };
        let gap = gap.filter(|_| f.hidden.1 == 0);
        Some(Cover { number, cols, row: at.row as isize - 1, col: at.from, clip: (0, height), spans: f.spans.clone(), gap, rows: 3 })
    }

    /// The number of the picture of a formula and its width in cells; typeset and sent at its first use.
    fn picture(&mut self, tex: &str, room: Room, cols: usize, uploads: &mut String) -> Option<(u32, usize)> {
        let cells = self.cells();
        // the same picture serves wherever it fits
        for key in [(tex.to_string(), room, cells.cols), (tex.to_string(), room, cols)] {
            let entry = self.pictures.entry(key).or_insert_with_key(|k| fit(&k.0, room, k.2, cells).map(|picture| (0, picture)));
            let Some((number, picture)) = entry.as_mut().filter(|e| e.1.cols <= cols) else { continue };
            if *number == 0 {
                let (n, data) = kitty::upload(&picture.png, true);
                *number = n;
                *uploads += &data;
                picture.png = Vec::new();
            }
            return Some((*number, picture.cols));
        }
        None
    }
}

fn window() -> winsize {
    let mut size = winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCGWINSZ writes one winsize, which outlives the call.
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut size) };
    size
}

fn write_all(fd: c_int, mut data: &[u8]) {
    while !data.is_empty() {
        // SAFETY: the pointer and the length describe `data`.
        match unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) } {
            n if n > 0 => data = &data[n as usize..],
            _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            _ => return,
        }
    }
}

/// Run a program until it ends. Returns its exit status.
pub fn wrap(command: &[String]) -> c_int {
    let args: Vec<CString> = command.iter().filter_map(|a| CString::new(a.as_str()).ok()).collect();
    let pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).chain([std::ptr::null()]).collect();
    let mut size = window();
    let (mut master, mut status) = (0, 0);
    // SAFETY: plain C calls with pointers to live values. Between fork and exec the child calls only exec and _exit.
    let (child, normal) = unsafe {
        let mut normal: libc::termios = std::mem::zeroed();
        libc::tcgetattr(0, &mut normal);
        let child = libc::forkpty(&mut master, std::ptr::null_mut(), &mut normal, &mut size);
        if child == 0 {
            libc::execvp(pointers[0], pointers.as_ptr());
            libc::_exit(127);
        }
        let mut raw = normal;
        libc::cfmakeraw(&mut raw);
        libc::tcsetattr(0, libc::TCSANOW, &raw);
        libc::signal(libc::SIGWINCH, resized as *const () as libc::sighandler_t);
        (child, normal)
    };
    let mut view = View::new(size);
    let mut pipe = [-1; 2];
    let logs = command.first().is_some_and(|c| c.rsplit('/').next() == Some("claude")).then(|| {
        // SAFETY: pipe writes two descriptors, and write reads one byte.
        unsafe { libc::pipe(pipe.as_mut_ptr()) };
        let end = pipe[1];
        watch(move || unsafe { libc::write(end, b"!".as_ptr().cast(), 1); })
    });
    let mut data = vec![0u8; 1 << 16];
    let mut fds = [0, master, pipe[0]].map(|fd| pollfd { fd, events: libc::POLLIN, revents: 0 });
    loop {
        if RESIZED.swap(false, Relaxed) {
            size = window();
            view.resize(size);
            // SAFETY: TIOCSWINSZ reads one winsize.
            unsafe { libc::ioctl(master, libc::TIOCSWINSZ, &size) };
        }
        let wait = if view.held.is_empty() { -1 } else { PATIENCE };
        // SAFETY: `fds` holds three entries.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 3, wait) };
        if ready == 0 {
            write_all(1, &std::mem::take(&mut view.held)); // no end in sight, so show what there is
        }
        if ready <= 0 {
            continue;
        }
        if fds[2].revents != 0 {
            // SAFETY: reads at most data.len() bytes into `data`.
            unsafe { libc::read(pipe[0], data.as_mut_ptr().cast(), data.len()) };
            logs.iter().flat_map(|l| l.try_iter()).for_each(|new| view.known.extend(&new));
            if view.held.is_empty() {
                write_all(1, &view.frame());
            }
        }
        for (k, to) in [(0, master), (1, 1)] {
            if fds[k].revents == 0 {
                continue;
            }
            // SAFETY: at most data.len() bytes are written to `data`.
            let n = unsafe { libc::read(fds[k].fd, data.as_mut_ptr().cast(), data.len()) };
            if n > 0 {
                let bytes = &data[..n as usize];
                if k == 0 { write_all(to, bytes) } else { write_all(to, &view.feed(bytes)) }
            } else if k == 0 {
                fds[0].fd = -1; // no more input
            } else {
                write_all(1, &view.held);
                write_all(1, view.forget(&[]).as_bytes());
                // SAFETY: waits for the child started above and restores the terminal.
                unsafe {
                    libc::waitpid(child, &mut status, 0);
                    libc::tcsetattr(0, libc::TCSANOW, &normal);
                }
                return if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) };
            }
        }
    }
}
