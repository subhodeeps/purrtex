//! A terminal for the tests: the text on its screen and in its history, and the pictures tied to it.
#![allow(dead_code)]

use purrtex::{kitty::ANCHOR, view::View};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU16;
use vt100::Parser;

/// The width and height of a character in pixels
pub const CELL: (u16, u16) = (17, 36);

pub fn size(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: cols * CELL.0, ws_ypixel: rows * CELL.1 }
}

pub fn parser(rows: u16, cols: u16) -> Parser {
    Parser::new(NonZeroU16::new(rows).unwrap(), NonZeroU16::new(cols).unwrap(), 5000)
}

/// A picture: its row, its column and its size in cells. A displayed formula has one for each of its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Picture {
    pub row: isize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    /// The row of its anchor, which is in the line of an inline formula
    pub line: isize,
}

pub struct Terminal {
    pub screen: Parser,
    /// The images of the main and of the alternate screen, and what is tied to each anchor
    images: [HashSet<u32>; 2],
    ties: [HashMap<u32, Picture>; 2],
    /// The beginning of a command whose end has not come yet
    held: Vec<u8>,
}

impl Terminal {
    pub fn new(rows: u16, cols: u16) -> Self {
        Terminal { screen: parser(rows, cols), images: Default::default(), ties: Default::default(), held: Vec::new() }
    }

    fn layer(&self) -> usize {
        usize::from(self.screen.screen().alternate_screen())
    }

    /// Does with the output of purrtex what Kitty does, as tests/kitty.py checks.
    pub fn write(&mut self, data: &[u8]) {
        self.held.extend_from_slice(data);
        let data = std::mem::take(&mut self.held);
        let mut rest = &data[..];
        while let Some(at) = find(rest, b"\x1b_G") {
            self.text(&rest[..at]);
            rest = &rest[at..];
            let Some(end) = find(rest, b"\x1b\\") else { break };
            self.command(&String::from_utf8_lossy(&rest[3..end]));
            rest = &rest[end + 2..];
        }
        if rest.starts_with(b"\x1b_") || [&b"\x1b"[..], b"\x1b_"].iter().any(|start| rest.ends_with(start)) {
            self.held.extend_from_slice(rest);
        } else {
            self.text(rest);
        }
    }

    fn text(&mut self, data: &[u8]) {
        for clear in [&b"\x1b[2J"[..], b"\x1b[3J", b"\x1bc"] {
            if find(data, clear).is_some() {
                let k = self.layer();
                self.ties[k].clear(); // Kitty deletes what is on a cleared screen
            }
        }
        self.screen.process(data);
    }

    fn command(&mut self, command: &str) {
        let head = command.split(';').next().unwrap();
        let get = |key: &str| head.split(',').find_map(|p| p.strip_prefix(key)?.strip_prefix('=')).map(str::to_string);
        let number = |key: &str| get(key).and_then(|v| v.parse::<i64>().ok());
        let (k, Some(id)) = (self.layer(), number("i").map(|n| n as u32)) else { return };
        match get("a").as_deref() {
            Some("T" | "t") => {
                self.images[k].insert(id);
            }
            Some("p") => {
                let anchor = number("P").unwrap() as u32;
                assert!(self.images[k].contains(&id) && self.images[k].contains(&anchor), "placed before it was sent");
                let count = |key| number(key).unwrap() as usize;
                self.ties[k].insert(anchor, Picture { row: number("V").unwrap_or(0) as isize, col: 0, cols: count("c"), rows: count("r"), line: 0 });
            }
            Some("d") => {
                assert_eq!(get("d").as_deref(), Some("I"));
                self.images[k].remove(&id);
                self.ties[k].remove(&id);
            }
            other => panic!("unknown command {other:?}"),
        }
    }

    pub fn images(&self, alternate: bool) -> usize {
        self.images[usize::from(alternate)].len()
    }

    /// The rows of the screen, or of the view `back` rows up in the history. Anchors are blank.
    pub fn rows(&mut self, back: usize) -> Vec<String> {
        self.screen.screen_mut().set_scrollback(back);
        let rows = rows(self.screen.screen());
        self.screen.screen_mut().set_scrollback(0);
        rows
    }

    pub fn pictures(&mut self, back: usize) -> Vec<Picture> {
        self.screen.screen_mut().set_scrollback(back);
        let screen = self.screen.screen();
        let (rows, cols) = screen.size();
        let mut found = Vec::new();
        for (row, col) in (0..rows.get()).flat_map(|r| (0..cols.get()).map(move |c| (r, c))) {
            let Some(cell) = screen.cell(row, col).filter(|c| c.contents().starts_with(ANCHOR)) else { continue };
            let vt100::Color::Rgb(r, g, b) = cell.fgcolor() else { panic!("an anchor without a number") };
            let tie = self.ties[self.layer()].get(&(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)));
            let tie = tie.unwrap_or_else(|| panic!("an anchor without a picture at {row}, {col}"));
            found.push(Picture { row: row as isize + tie.row, col: col.into(), line: row as isize, ..*tie });
        }
        self.screen.screen_mut().set_scrollback(0);
        found
    }
}

pub fn find(data: &[u8], mark: &[u8]) -> Option<usize> {
    data.windows(mark.len()).position(|w| w == mark)
}

/// The rows of a screen, one character for each cell
pub fn rows(screen: &vt100::Screen) -> Vec<String> {
    let (rows, cols) = screen.size();
    let read = |row| {
        let line = (0..cols.get()).filter_map(|col| screen.cell(row, col)).filter(|c| !c.is_wide_continuation());
        let line: String = line.map(|c| c.contents().chars().next().filter(|&c| c != ANCHOR).unwrap_or(' ')).collect();
        line.trim_end().to_string()
    };
    (0..rows.get()).map(read).collect()
}

/// A program on a view in a terminal, with the screen that it would have without purrtex
pub struct Session {
    pub view: View,
    pub terminal: Terminal,
    pub plain: Parser,
}

impl Session {
    pub fn new(rows: u16, cols: u16) -> Self {
        Session { view: View::new(size(rows, cols), (1, 1)), terminal: Terminal::new(rows, cols), plain: parser(rows, cols) }
    }

    pub fn write(&mut self, data: impl AsRef<[u8]>) {
        self.plain.process(data.as_ref());
        let out = self.view.feed(data.as_ref());
        self.terminal.write(&out);
    }

    pub fn rows(&mut self) -> Vec<String> {
        self.terminal.rows(0)
    }

    pub fn pictures(&mut self) -> Vec<Picture> {
        self.terminal.pictures(0)
    }

    /// The cursor and its attributes must be those of the program.
    pub fn check_cursor(&self) {
        let (a, b) = (self.plain.screen(), self.terminal.screen.screen());
        assert_eq!((a.cursor_position(), a.hide_cursor()), (b.cursor_position(), b.hide_cursor()));
        assert_eq!(a.attributes_formatted(), b.attributes_formatted());
    }
}

/// Random numbers that are the same in each run
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}
