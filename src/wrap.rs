//! Runs a program such as Claude Code in a terminal of its own, and shows its screen with typeset formulas.

use crate::claude::watch;
use crate::util::{terminal, Terminal};
use crate::view::View;
use libc::{c_char, c_int, pollfd, termios, winsize};
use std::ffi::{CStr, CString};
use std::io::{ErrorKind, IsTerminal};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PATIENCE: c_int = 30; // milliseconds that an unfinished frame may wait
const ANSWER: Duration = Duration::from_millis(200); // for the place of the cursor
const ASK: &[u8] = b"\x1b[6n";
/// Ends a frame, shows the cursor, and turns off reports of the mouse, of the focus and of pasted text and the keys of Kitty
const RESET: &[u8] = b"\x1b[?2026l\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[<u\x1b[0m";
const FAULT: c_int = 70; // the exit status after a fault in purrtex itself

/// The window has another size. The program has stopped or ended. Someone asks purrtex to end.
static RESIZED: AtomicBool = AtomicBool::new(false);
static CHANGED: AtomicBool = AtomicBool::new(false);
static ENDING: AtomicBool = AtomicBool::new(false);
/// What the last panic said
static MESSAGE: Mutex<String> = Mutex::new(String::new());
/// The end of a pipe that ends the wait for input
static WAKE: AtomicI32 = AtomicI32::new(-1);

fn wake() {
    // SAFETY: write reads one byte. A signal handler may call it.
    unsafe { libc::write(WAKE.load(Relaxed), b"!".as_ptr().cast(), 1) };
}

extern "C" fn signal(number: c_int) {
    match number {
        libc::SIGWINCH => &RESIZED,
        libc::SIGTERM => &ENDING,
        _ => &CHANGED,
    }
    .store(true, Relaxed);
    wake();
}

fn window() -> winsize {
    let mut size = winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCGWINSZ writes one winsize, which outlives the call.
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut size) };
    size
}

/// Take each key as it is. Returns the settings of the terminal before.
fn raw() -> termios {
    // SAFETY: plain C calls with pointers to live values.
    unsafe {
        let mut normal: termios = std::mem::zeroed();
        libc::tcgetattr(0, &mut normal);
        let mut raw = normal;
        libc::cfmakeraw(&mut raw);
        libc::tcsetattr(0, libc::TCSANOW, &raw);
        normal
    }
}

fn poll(fds: &mut [pollfd], wait: c_int) -> c_int {
    // SAFETY: the pointer and the length describe `fds`.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) }
}

fn write_all(fd: c_int, mut data: &[u8]) {
    while !data.is_empty() {
        // SAFETY: the pointer and the length describe `data`.
        match unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) } {
            n if n > 0 => data = &data[n as usize..],
            _ if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted => {}
            _ => return,
        }
    }
}

/// Write as much of the input as the program has room for, and keep the rest. To wait for room here would stop both:
/// a program that is busy writing reads no input until its output has been read.
fn pass_on(master: c_int, input: &mut Vec<u8>) {
    let mut done = 0;
    while done < input.len() {
        // SAFETY: the pointer and the length describe the rest of `input`.
        match unsafe { libc::write(master, input[done..].as_ptr().cast(), input.len() - done) } {
            n if n > 0 => done += n as usize,
            _ => match std::io::Error::last_os_error().kind() {
                ErrorKind::Interrupted => {}
                ErrorKind::WouldBlock => break,
                _ => done = input.len(), // the program has gone
            },
        }
    }
    input.drain(..done);
}

/// What can be read now, which may be nothing, or None at the end.
fn read(fd: c_int, buffer: &mut [u8]) -> Option<&[u8]> {
    // SAFETY: at most buffer.len() bytes are written to `buffer`.
    let n = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
    if n < 0 && matches!(std::io::Error::last_os_error().kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) {
        return Some(&[]);
    }
    (n > 0).then(|| &buffer[..n as usize])
}

/// Take the answer of the terminal, "ESC [ row ; column R", out of the input.
pub fn answer(input: &mut Vec<u8>) -> Option<(u16, u16)> {
    let start = (0..input.len()).find(|&k| {
        let rest = input[k..].strip_prefix(b"\x1b[").unwrap_or_default();
        let end = rest.iter().position(|b| !b.is_ascii_digit() && *b != b';');
        end.is_some_and(|e| rest[e] == b'R' && rest[..e].contains(&b';'))
    })?;
    let end = start + input[start..].iter().position(|&b| b == b'R')?;
    let answer = String::from_utf8_lossy(&input[start + 2..end]).into_owned();
    input.drain(start..=end);
    let (row, col) = answer.split_once(';')?;
    Some((row.parse().ok()?, col.parse().ok()?))
}

fn exit_code(status: c_int) -> c_int {
    if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) }
}

/// Run a program in the new terminal and end with its status. This process stays its parent and stops when it stops:
/// a program with no parent in its own session could not be suspended with Ctrl+Z.
///
/// # Safety
/// To be called right after a fork, with a list of strings that ends with null.
unsafe fn run(program: *const *const c_char) -> ! {
    let front = |group| {
        libc::signal(libc::SIGTTOU, libc::SIG_IGN);
        libc::setpgid(group, group);
        libc::tcsetpgrp(0, group);
        libc::signal(libc::SIGTTOU, libc::SIG_DFL);
    };
    let child = libc::fork();
    if child == 0 {
        front(libc::getpid());
        libc::execvp(*program, program);
        eprintln!("purrtex: {}: {}", CStr::from_ptr(*program).to_string_lossy(), std::io::Error::last_os_error());
        libc::_exit(127);
    }
    front(child);
    let mut status = 0;
    while libc::waitpid(child, &mut status, libc::WUNTRACED) == child && libc::WIFSTOPPED(status) {
        libc::raise(libc::SIGSTOP);
        libc::kill(-child, libc::SIGCONT);
    }
    libc::_exit(exit_code(status))
}

/// Run a program until it ends. Returns its exit status.
pub fn wrap(command: &[String]) -> c_int {
    let args: Vec<CString> = command.iter().filter_map(|a| CString::new(a.as_str()).ok()).collect();
    let pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).chain([std::ptr::null()]).collect();
    if terminal() == Terminal::Other || !std::io::stdin().is_terminal() {
        // SAFETY: the list ends with null.
        unsafe { libc::execvp(pointers[0], pointers.as_ptr()) }; // no place for pictures, so the program runs by itself
        eprintln!("purrtex: {}: {}", command[0], std::io::Error::last_os_error());
        return 127;
    }
    // no messages on the screen of the program
    std::panic::set_hook(Box::new(|panic| {
        if let Ok(mut message) = MESSAGE.lock() {
            *message = panic.to_string();
        }
    }));
    let normal = raw();
    let mut alternate = false;
    let status = catch_unwind(AssertUnwindSafe(|| follow(command, &pointers, normal, &mut alternate)));
    if status.is_err() {
        write_all(1, if alternate { b"\x1b[?1049l" } else { b"" });
        write_all(1, RESET);
    }
    // SAFETY: the settings are those that the terminal had.
    unsafe { libc::tcsetattr(0, libc::TCSANOW, &normal) };
    status.unwrap_or_else(|_| {
        eprintln!("\npurrtex: a fault in purrtex ended the program: {}", MESSAGE.lock().map_or(String::new(), |m| m.clone()));
        FAULT
    })
}

/// Start the program in the new terminal and show its screen until it ends. `alternate` says which screen it uses.
fn follow(command: &[String], pointers: &[*const c_char], mut normal: termios, alternate: &mut bool) -> c_int {
    let mut data = vec![0u8; 1 << 16];
    let mut fds = [pollfd { fd: 0, events: libc::POLLIN, revents: 0 }; 3];
    let mut size = window();

    // where the output will begin; what the user has typed already goes to the program
    let (mut input, mut cursor) = (Vec::new(), None);
    write_all(1, ASK);
    while cursor.is_none() && poll(&mut fds[..1], ANSWER.as_millis() as c_int) > 0 {
        let Some(new) = read(0, &mut data) else { break };
        input.extend_from_slice(new);
        cursor = answer(&mut input);
    }
    let mut view = View::new(size, cursor.unwrap_or((size.ws_row, 1)));

    view.codex = matches!(command[0].rsplit('/').next(), Some("codex" | "agy"));

    let (mut master, mut status, mut pipe) = (0, 0, [-1; 2]);
    // SAFETY: plain C calls with pointers to live values. No other thread runs yet.
    let child = unsafe {
        let child = libc::forkpty(&mut master, std::ptr::null_mut(), &mut normal, &mut size);
        if child == 0 {
            run(pointers.as_ptr());
        }
        libc::pipe(pipe.as_mut_ptr());
        WAKE.store(pipe[1], Relaxed);
        for number in [libc::SIGWINCH, libc::SIGCHLD, libc::SIGTERM] {
            libc::signal(number, signal as *const () as libc::sighandler_t);
        }
        libc::fcntl(master, libc::F_SETFL, libc::fcntl(master, libc::F_GETFL) | libc::O_NONBLOCK);
        child
    };
    CHANGED.store(true, Relaxed); // it may have ended already
    pass_on(master, &mut input);
    let logs = command[0].rsplit('/').next().filter(|&name| name == "claude").map(|_| watch(wake));
    (fds[1].fd, fds[2].fd) = (master, pipe[0]);
    let mut asked: Option<Instant> = None;
    loop {
        if RESIZED.swap(false, Relaxed) {
            size = window();
            view.resize(size);
            // SAFETY: TIOCSWINSZ reads one winsize.
            unsafe { libc::ioctl(master, libc::TIOCSWINSZ, &size) };
        }
        if ENDING.swap(false, Relaxed) {
            // the program puts the terminal in order and ends, and purrtex with it
            // SAFETY: plain C calls. The group is that of the program in front.
            unsafe {
                let group = libc::tcgetpgrp(master);
                libc::kill(if group > 0 { -group } else { child }, libc::SIGTERM);
            }
        }
        if view.is_lost() && asked.is_none() {
            write_all(1, ASK);
            asked = Some(Instant::now());
        }
        // the program waits while the place of the cursor is asked for
        let asking = asked.is_some_and(|time| time.elapsed() < ANSWER);
        fds[1].fd = if asking { -1 } else { master };
        fds[1].events = if input.is_empty() { libc::POLLIN } else { libc::POLLIN | libc::POLLOUT };
        let changed = !asking && CHANGED.load(Relaxed);
        let ready = poll(&mut fds, if changed { 0 } else if asking || view.is_waiting() { PATIENCE } else { -1 });
        if ready == 0 && !asking {
            write_all(1, &view.flush()); // no end in sight, so show what there is
        }
        if ready == 0 && changed {
            CHANGED.store(false, Relaxed);
            // SAFETY: plain C calls with pointers to live values.
            unsafe {
                let now = libc::waitpid(child, &mut status, libc::WNOHANG | libc::WUNTRACED);
                if now == child && libc::WIFSTOPPED(status) {
                    // stop as well, so that the shell comes back, and go on when it does
                    libc::tcsetattr(0, libc::TCSANOW, &normal);
                    libc::raise(libc::SIGTSTP);
                    raw();
                    libc::kill(-child, libc::SIGCONT);
                    RESIZED.store(true, Relaxed);
                } else if now == child {
                    // what it wrote after the last look; a program in the background may go on forever
                    for _ in 0..64 {
                        if poll(&mut fds[1..2], 0) <= 0 {
                            break;
                        }
                        let Some(new) = read(master, &mut data) else { break };
                        write_all(1, &view.feed(new));
                    }
                    write_all(1, &view.flush());
                    break;
                }
            }
        }
        if ready <= 0 {
            continue;
        }
        if fds[2].revents != 0 {
            read(pipe[0], &mut data);
            let new: Vec<String> = logs.iter().flat_map(|l| l.try_iter()).flatten().collect();
            view.known.extend(&new);
            if !new.is_empty() && !view.is_waiting() {
                write_all(1, &view.frame());
            }
        }
        if fds[0].revents != 0 {
            match read(0, &mut data) {
                Some(new) if asked.is_some() => {
                    let mut new = new.to_vec();
                    if let Some(cursor) = answer(&mut new) {
                        asked = None;
                        view.found(cursor);
                    }
                    input.extend(new);
                }
                Some(new) => input.extend_from_slice(new),
                None => fds[0].fd = -1, // the terminal has gone
            }
        }
        if !input.is_empty() {
            pass_on(master, &mut input);
        }
        if fds[1].revents & !libc::POLLOUT != 0 && !asking {
            let Some(new) = read(master, &mut data) else {
                write_all(1, &view.flush());
                // SAFETY: waits for the child started above.
                unsafe { libc::waitpid(child, &mut status, 0) };
                break;
            };
            write_all(1, &view.feed(new));
            *alternate = view.is_alternate();
        }
    }
    exit_code(status)
}
