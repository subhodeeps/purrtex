//! The whole program, in a terminal of its own.

mod common;
use common::{size, Terminal};
use std::fs::{create_dir_all, read_to_string, write};
use std::io::{Error, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PURRTEX: &str = env!("CARGO_BIN_EXE_purrtex");

/// A window of the terminal: it shows what a program writes and answers where the cursor is.
struct Window {
    terminal: Terminal,
    child: Child,
    master: OwnedFd,
    output: Vec<u8>,
}

impl Window {
    fn open(command: &mut Command, rows: u16, cols: u16) -> Self {
        let (mut master, mut slave, mut size) = (0, 0, size(rows, cols));
        // SAFETY: openpty writes two descriptors, which are owned from here on.
        let (master, slave) = unsafe {
            assert_eq!(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut size), 0);
            libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
            (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
        };
        let end = || Stdio::from(slave.try_clone().unwrap());
        command.stdin(end()).stdout(end()).stderr(end()).env("TERM", "xterm-kitty").env_remove("CLAUDE_CONFIG_DIR");
        // SAFETY: both calls are allowed between fork and exec.
        let child = unsafe {
            command.pre_exec(|| match libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                true => Err(Error::last_os_error()),
                false => Ok(()),
            })
        }
        .spawn()
        .unwrap();
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()); // close the other ends
        Window { terminal: Terminal::new(rows, cols), child, master, output: Vec::new() }
    }

    fn run(script: &str) -> Self {
        Self::open(Command::new(PURRTEX).args(["sh", "-c", script]), 24, 80)
    }

    fn type_in(&self, text: &str) {
        // SAFETY: the pointer and the length describe `text`.
        assert_eq!(unsafe { libc::write(self.master.as_raw_fd(), text.as_ptr().cast(), text.len()) }, text.len() as isize);
    }

    /// Type in a long text, while the window goes on to show the output.
    fn paste(&self, text: String) {
        let mut master = std::fs::File::from(self.master.try_clone().unwrap());
        std::thread::spawn(move || master.write_all(text.as_bytes()));
    }

    /// Read what comes within some milliseconds. False at the end.
    fn read(&mut self, wait: i32) -> bool {
        let mut fd = libc::pollfd { fd: self.master.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let mut data = [0u8; 1 << 16];
        // SAFETY: poll gets one entry, and read at most the length of `data`.
        let n = unsafe {
            if libc::poll(&mut fd, 1, wait) == 0 {
                return true;
            }
            libc::read(fd.fd, data.as_mut_ptr().cast(), data.len())
        };
        let Some(new) = usize::try_from(n).ok().filter(|&n| n > 0).map(|n| &data[..n]) else { return false };
        self.terminal.write(new);
        self.output.extend_from_slice(new);
        if common::find(new, b"\x1b[6n").is_some() {
            let (row, col) = self.terminal.screen.screen().cursor_position();
            self.type_in(&format!("\x1b[{};{}R", row + 1, col + 1));
        }
        true
    }

    /// Wait until the screen shows a text.
    fn wait_for(&mut self, text: &str) {
        let start = Instant::now();
        while !self.terminal.rows(0).iter().any(|row| row.contains(text)) {
            assert!(start.elapsed() < Duration::from_secs(10), "no {text:?} on\n{}", self.terminal.rows(0).join("\n"));
            self.read(50);
        }
    }

    /// Wait until `purrtex` reads the keys. Only then does the terminal no longer turn Ctrl+C into a signal.
    fn wait_for_purrtex(&mut self) {
        let start = Instant::now();
        loop {
            // SAFETY: tcgetattr fills in the settings of an open terminal.
            let signals = unsafe {
                let mut settings: libc::termios = std::mem::zeroed();
                assert_eq!(libc::tcgetattr(self.master.as_raw_fd(), &mut settings), 0);
                settings.c_lflag & libc::ISIG != 0
            };
            if !signals {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "purrtex has not started");
            self.read(20);
        }
    }

    /// The exit status, after all output
    fn end(&mut self) -> i32 {
        let start = Instant::now();
        while self.read(50) {
            if let Some(status) = self.child.try_wait().unwrap() {
                // until the terminal is closed, or a program in the background keeps it open but is silent
                let (mut length, mut last) = (self.output.len(), Instant::now());
                while self.read(50) && last.elapsed() < Duration::from_secs(1) {
                    if self.output.len() > length {
                        (length, last) = (self.output.len(), Instant::now());
                    }
                }
                return status.code().unwrap();
            }
            assert!(start.elapsed() < Duration::from_secs(20), "still running");
        }
        self.child.wait().unwrap().code().unwrap()
    }
}

/// An empty folder for one test
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("purrtex-{name}-{}", std::process::id()));
    create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

#[test]
fn the_exit_status_is_that_of_the_program() {
    assert_eq!(Window::run("exit 7").end(), 7);
    assert_eq!(Window::run("true").end(), 0);
    assert_eq!(Window::run("kill -9 $$").end(), 128 + 9);
    let mut missing = Window::open(Command::new(PURRTEX).arg("no-such-program"), 24, 80);
    assert_eq!(missing.end(), 127);
    assert!(missing.terminal.rows(0)[0].starts_with("purrtex: no-such-program: "));
}

#[test]
fn a_program_left_in_the_background_does_not_hold_it() {
    let start = Instant::now();
    assert_eq!(Window::run("sleep 8 & exit 3").end(), 3);
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn input_reaches_the_program() {
    let mut w = Window::open(Command::new(PURRTEX).arg("cat"), 24, 80);
    w.type_in("typed before it starts\r");
    w.wait_for("typed before it starts");
    w.type_in("the mass $M$ is\r\r");
    w.wait_for("the mass     is"); // its picture takes three columns, as its source did
    assert!(!w.terminal.rows(0).concat().contains("R"), "the place of the cursor is no input");
    w.type_in("\x04");
    assert_eq!(w.end(), 0);
    // in the line that was typed and in the copy of cat
    assert_eq!(w.terminal.pictures(0).len(), 2);
}

/// The program writes more than the terminal holds after each part of its input, while the rest of the input waits.
#[test]
fn a_long_paste_does_not_stop_a_program_that_writes() {
    let script = "stty raw -echo; echo ready; got=0; while [ $got -lt 20000 ]; do n=$(dd bs=4096 count=1 2>/dev/null | wc -c); got=$((got+n)); seq 1 5000; done; printf '\\033[2J\\033[Hall %d' $got";
    let mut w = Window::run(script);
    w.wait_for("ready");
    w.paste("p".repeat(20000));
    w.wait_for("all 20000");
    assert_eq!(w.end(), 0);
}

#[test]
fn a_request_to_end_reaches_the_program() {
    let mut w = Window::run("trap 'echo asked to end; exit 9' TERM; echo ready; while :; do sleep 0.05; done");
    w.wait_for("ready");
    // SAFETY: the process is a child of this one and has not been waited for.
    unsafe { libc::kill(w.child.id() as i32, libc::SIGTERM) };
    assert_eq!(w.end(), 9);
    assert!(w.terminal.rows(0).iter().any(|row| row.contains("asked to end")));
}

#[test]
fn a_wrong_setting_is_an_error() {
    let output = Command::new(PURRTEX).arg("true").env("PURRTEX_COLOR", "red").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("purrtex: PURRTEX_COLOR is \"red\""));
}

#[test]
fn keys_and_signals() {
    let mut w = Window::run("trap 'echo interrupted' INT; echo ready; read x; read x; echo \"got $x\"");
    w.wait_for("ready");
    w.type_in("\x03");
    w.wait_for("interrupted");
    w.type_in("a\rb\r");
    w.end();
    assert!(w.terminal.rows(0).iter().any(|row| row.starts_with("got ")));
}

#[test]
fn the_window_has_the_same_size() {
    let mut w = Window::open(Command::new(PURRTEX).args(["sh", "-c", "trap 'stty size; exit 6' WINCH; stty size; while :; do sleep 0.05; done"]), 30, 100);
    w.wait_for("30 100");
    let new = size(20, 90);
    // SAFETY: TIOCSWINSZ reads one winsize.
    unsafe { libc::ioctl(w.master.as_raw_fd(), libc::TIOCSWINSZ, &new) };
    w.wait_for("20 90");
    assert_eq!(w.end(), 6);
}

#[test]
fn a_large_output_is_complete() {
    let mut w = Window::run("i=0; while [ $i -lt 40 ]; do seq 1 5000; i=$((i+1)); done; echo done");
    assert_eq!(w.end(), 0);
    let wanted: String = (0..40).flat_map(|_| 1..=5000).map(|n| format!("{n}\r\n")).collect::<String>() + "done\r\n";
    // a terminal of macOS whose buffer is full can write the \r of a line break twice
    let output = String::from_utf8_lossy(w.output.strip_prefix(b"\x1b[6n").unwrap()).replace("\r\r\n", "\r\n").into_bytes();
    let same = output.iter().zip(wanted.as_bytes()).take_while(|(a, b)| a == b).count();
    let next = String::from_utf8_lossy(&output[same..output.len().min(same + 60)]);
    assert!(output == wanted.as_bytes(), "{} of {} bytes, the same up to {same}, then {next:?}", output.len(), wanted.len());
}

#[test]
fn formulas_are_drawn_below_what_is_there() {
    let mut w = Window::open(Command::new("sh").args(["-c", "echo before; echo '$x$ from another program'; \"$0\" printf 'the mass $M$ is\\n\\n'; echo after", PURRTEX]), 24, 80);
    w.end();
    let rows = w.terminal.rows(0);
    assert_eq!([&rows[0], &rows[1], &rows[2][..8], &rows[4]], ["before", "$x$ from another program", "the mass", "after"]);
    assert_eq!(w.terminal.pictures(0).iter().map(|p| (p.row, p.col)).collect::<Vec<_>>(), [(2, 9)]);
}

#[test]
fn without_a_place_for_pictures_the_program_runs_by_itself() {
    let script = "printf 'the mass $M$\\n\\n'; exit 4";
    let output = Command::new(PURRTEX).args(["sh", "-c", script]).env("TERM", "xterm-kitty").output().unwrap();
    assert_eq!((output.status.code(), output.stdout.as_slice()), (Some(4), &b"the mass $M$\n\n"[..]), "into a file");
    let run = |variables: &str| {
        let line = format!("unset KITTY_WINDOW_ID TMUX TERM_PROGRAM TERM_PROGRAM_VERSION; TERM=xterm-256color {variables} exec \"$0\" sh -c \"$1\"");
        let mut window = Window::open(Command::new("sh").args(["-c", &line, PURRTEX, script]), 24, 80);
        assert_eq!(window.end(), 4);
        window.terminal.pictures(0).len()
    };
    assert_eq!(run(""), 0, "another terminal");
    assert_eq!(run("KITTY_WINDOW_ID=1"), 1, "Kitty with another value of TERM");
    assert_eq!(run("KITTY_WINDOW_ID=1 TMUX=x"), 0, "tmux in Kitty");
    assert_eq!(run("KITTY_WINDOW_ID=1 TERM_PROGRAM=vscode"), 0, "an editor that was started from Kitty");
    assert_eq!(run("TERM=xterm-ghostty TERM_PROGRAM=ghostty TERM_PROGRAM_VERSION=1.4.0"), 1, "Ghostty");
    assert_eq!(run("TERM_PROGRAM=ghostty TERM_PROGRAM_VERSION=1.10.1"), 1, "a later one with another value of TERM");
    assert_eq!(run("TERM=xterm-ghostty TERM_PROGRAM=ghostty TERM_PROGRAM_VERSION=1.3.1"), 0, "it cannot tie pictures to characters");
    assert_eq!(run("TERM=xterm-ghostty"), 1, "Ghostty over ssh");
    assert_eq!(run("TERM_PROGRAM=ghostty TERM_PROGRAM_VERSION=1.4.0 TMUX=x"), 0, "tmux in Ghostty");
}

#[test]
fn suspended_and_back() {
    let mut w = Window::open(Command::new("sh").arg("-i").env("PS1", "READY> ").env("ENV", "/dev/null").env("PURRTEX", PURRTEX), 24, 80);
    w.wait_for("READY>");
    w.type_in("clear; \"$PURRTEX\" cat\r");
    w.wait_for_purrtex();
    w.type_in("one $x$\r");
    w.wait_for("one");
    w.type_in("\x1a");
    w.wait_for("READY>");
    w.type_in("clear; echo in the shell\r");
    w.wait_for("in the shell");
    w.type_in("fg; echo \"status $?\"\r");
    w.wait_for_purrtex();
    w.type_in("two $y$\r");
    w.wait_for("two");
    w.type_in("\x04");
    w.wait_for("status 0");
    w.type_in("exit 5\r");
    assert_eq!(w.end(), 5);
}

#[test]
fn a_closed_window_ends_the_program() {
    let file = folder("closed").join("pid");
    let mut w = Window::run(&format!("echo $$ > '{}'; echo ready; exec sleep 100", file.display()));
    w.wait_for("ready");
    let pid: i32 = read_to_string(&file).unwrap().trim().parse().unwrap();
    let Window { master, mut child, .. } = w;
    drop(master);
    child.wait().unwrap();
    let start = Instant::now();
    // SAFETY: signal 0 only asks whether the process exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(start.elapsed() < Duration::from_secs(5), "still running");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn claude_code_gets_its_formulas_from_the_log() {
    let home = folder("claude");
    let program = home.join("claude");
    // the screen of Claude Code has lost a backslash and the color of the code
    write(&program, "#!/bin/sh\nprintf '%s\\n' '$q$ and $x,y$' '' ready\nread x\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let name: String = home.to_str().unwrap().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let logs = home.join(".claude/projects").join(name);
    create_dir_all(&logs).unwrap();
    let message = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"`$q$` and $x\\,y$"}]}}"#;
    write(logs.join("one.jsonl"), message.to_string() + "\n").unwrap();
    let mut w = Window::open(Command::new(PURRTEX).arg(&program).env("HOME", &home).current_dir(&home), 24, 80);
    w.wait_for("ready");
    w.wait_for("$q$ and");
    let start = Instant::now();
    while w.terminal.pictures(0).len() != 1 {
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", w.terminal.pictures(0));
        w.read(50);
    }
    w.type_in("\r");
    assert_eq!(w.end(), 0);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn codex_draws_literal_display_equations_in_styled_text() {
    let dir = folder("codex");
    let program = dir.join("codex");
    write(&program, r#"#!/bin/sh
printf '\033[36m%s\033[0m\n' '  $$x=\frac{a}{b}$$' 'keep $$ and $HOME in code'
printf '\n'
"#).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut window = Window::open(Command::new(PURRTEX).arg(&program), 24, 80);
    assert_eq!(window.end(), 0);
    let rows = window.terminal.rows(0).join("\n");
    assert!(!rows.contains(r"\frac"));
    assert!(rows.contains("keep $$ and $HOME in code"));
    assert!(!window.terminal.pictures(0).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn agy_draws_literal_display_equations_in_styled_text() {
    let dir = folder("agy");
    let program = dir.join("agy");
    write(&program, r#"#!/bin/sh
printf '  \033[94m%s\033[m\n' '$$r_{\mathrm{ph}} =' '\frac{3GM}{c^2}$$'
printf '\n'
"#).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut window = Window::open(Command::new(PURRTEX).arg(&program), 24, 80);
    assert_eq!(window.end(), 0);
    let rows = window.terminal.rows(0).join("\n");
    assert!(!rows.contains(r"\frac"));
    assert!(!window.terminal.pictures(0).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
