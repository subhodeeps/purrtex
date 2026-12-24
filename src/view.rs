//! The screen of a program, with pictures in place of its LaTeX.

use crate::claude::Known;
use crate::kitty;
use crate::math::{fit, Fitted, Room};
use crate::scan::{scan_program, Found, Page, Span};
use crate::util::Cells;
use libc::winsize;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU16;
use vt100::{Color, Parser, Screen};

const BEGIN: &[u8] = b"\x1b[?2026h"; // a frame that the terminal shows at once
const END: &[u8] = b"\x1b[?2026l";
const LEAVE: &[u8] = b"\x1b[?1049l"; // the alternate screen
const INDENT: usize = 4; // of a displayed formula
const MANY: usize = 200; // pictures and free anchors to keep
const MEMORY: usize = 16 << 20; // bytes that the pictures of the alternate screen may take before unused ones are deleted
const HISTORY: usize = 5000; // anchors in the history to remember

/// A picture on the screen
#[derive(Clone)]
struct Cover {
    /// Its number, or 0 if none of it is visible
    picture: u32,
    cols: usize,
    /// Its first cell. The row can lie above the screen.
    row: isize,
    col: usize,
    rows: usize,
    /// The first of its rows with a part of the picture, and how many
    ink: (usize, usize),
    /// Each row of a displayed formula has an anchor of its own. An inline formula has one, in its second row.
    block: bool,
    /// The rows of the screen on which it may show
    clip: (usize, usize),
    /// The first row of the source, and its cells on the screen with their text
    first: isize,
    spans: Vec<(Span, String)>,
    /// Cells to close behind it: row, first column, how many, up to which column the text moves
    gap: Option<(usize, usize, usize, usize)>,
    /// The end of the word behind a broken formula, such as a period. It moves to the line of the picture.
    tail: Option<(Span, String)>,
}

/// A character cell to which a picture, or one row of it, is tied, so that it moves with the text
struct Anchor {
    number: u32,
    picture: u32,
    part: usize,
    /// Where the picture lies relative to it, or empty while it is not tied
    place: String,
    row: usize,
    col: usize,
}

struct Sheet {
    /// 0 until it is sent
    number: u32,
    png: Vec<u8>,
    cols: usize,
    ink: (usize, usize),
    /// The memory it takes in the terminal
    bytes: usize,
}

/// The pictures of the main or of the alternate screen
#[derive(Default)]
struct Layer {
    sheets: HashMap<(String, Room, usize), Option<Sheet>>,
    anchors: Vec<Anchor>,
    free: Vec<Anchor>,
    /// Anchors that have moved into the history, the oldest first
    gone: Vec<Anchor>,
    covers: Vec<Cover>,
}

pub struct View {
    /// The screen as the program wrote it
    theirs: Parser,
    /// The screen as the terminal shows it, while formulas cover parts of it
    shown: Option<Parser>,
    held: Vec<u8>,
    /// How many lines were written since the last look at the screen, and whether a dollar sign can be on it
    lines: usize,
    dollars: bool,
    /// Whether the program has begun a frame
    inside: bool,
    /// Whether the place of the cursor is unknown, after a change of the window
    lost: bool,
    layers: [Layer; 2],
    pub known: Known,
    pub(crate) codex: bool,
    size: winsize,
}

fn parser(size: &winsize) -> Parser {
    let count = |n: u16| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
    Parser::new(count(size.ws_row), count(size.ws_col), 1000)
}

fn last(data: &[u8], mark: &[u8]) -> Option<usize> {
    data.windows(mark.len()).rposition(|w| w == mark)
}

/// Whether some bytes end inside a character or an escape sequence.
fn is_cut(data: &[u8]) -> bool {
    let tail = &data[data.len().saturating_sub(3)..];
    if (1..=tail.len()).any(|k| tail[tail.len() - k] >= 0xc0 && k < tail[tail.len() - k].leading_ones() as usize) {
        return true;
    }
    let Some(at) = data.iter().rposition(|&b| b == 0x1b) else { return false };
    let rest = &data[at + 1..];
    match rest.first() {
        None => true,
        Some(b'[') => !rest[1..].iter().any(|b| (0x40..=0x7e).contains(b)),
        Some(b']' | b'P' | b'_' | b'^' | b'X') => !rest.contains(&7),
        Some(b' '..=b'/') => rest.len() < 2,
        Some(_) => false,
    }
}

/// The code for the background of a cell
fn background(color: Color) -> String {
    match color {
        Color::Default => "\x1b[0m".to_string(),
        Color::Idx(n) => format!("\x1b[0;48;5;{n}m"),
        Color::Rgb(r, g, b) => format!("\x1b[0;48;2;{r};{g};{b}m"),
    }
}

fn source(screen: &Screen, s: &Span) -> String {
    (s.from..s.to).filter_map(|col| screen.cell(s.row as u16, col as u16)).map(|c| c.contents()).collect()
}

impl Cover {
    /// The last row of its source
    fn last(&self) -> isize {
        if self.block { self.row + self.rows as isize - 2 } else { self.spans.last().map_or(-1, |s| s.0.row as isize) }
    }

    /// This cover after the text has moved up by n rows, if some of its source is still there.
    fn moved(&self, n: usize, screen: &Screen) -> Option<Cover> {
        if self.last() < n as isize {
            return None;
        }
        let mut c = self.clone();
        (c.row, c.first) = (c.row - n as isize, c.first - n as isize);
        c.clip.0 = c.clip.0.saturating_sub(n);
        c.spans.retain(|s| s.0.row >= n);
        c.spans.iter_mut().for_each(|s| s.0.row -= n);
        c.gap = c.gap.filter(|g| g.0 >= n).map(|g| (g.0 - n, g.1, g.2, g.3));
        c.spans.iter().all(|(s, text)| source(screen, s) == *text).then_some(c)
    }
}

impl Layer {
    /// The number of the picture of a formula, its width in cells and its rows; typeset and sent at its first use.
    fn picture(&mut self, tex: &str, room: Room, cols: usize, cells: Cells, out: &mut String) -> Option<(u32, usize, (usize, usize))> {
        // the same picture serves wherever it fits
        for key in [(tex.to_string(), room, cells.cols), (tex.to_string(), room, cols)] {
            let entry = self.sheets.entry(key).or_insert_with_key(|k| {
                let Fitted { png, cols, top, rows } = fit(&k.0, room, k.2, cells)?;
                Some(Sheet { number: 0, png, cols, ink: (top, rows), bytes: 4 * cols * cells.cw * rows * cells.ch })
            });
            let Some(sheet) = entry.as_mut().filter(|s| s.cols <= cols) else { continue };
            if sheet.number == 0 {
                let (number, data) = kitty::upload(&std::mem::take(&mut sheet.png), true);
                sheet.number = number;
                *out += &data;
            }
            return Some((sheet.number, sheet.cols, sheet.ink));
        }
        None
    }

    fn block(&mut self, f: &Found, page: &Page, cells: Cells, out: &mut String) -> Option<Cover> {
        let (first, last) = (f.spans.first()?.row, f.spans.last()?.row);
        let rows = f.hidden.0 + (last + 1 - first) + f.hidden.1 + 2;
        let col = f.spans.iter().map(|s| s.from).min()? + INDENT;
        let room = Room { display: true, rows, free: f.free };
        let (picture, cols, ink) = self.picture(&f.tex, room, cells.cols.saturating_sub(col + 1), cells, out)?;
        let first = first as isize - f.hidden.0 as isize;
        Some(Cover { picture, cols, row: first - 1, col, rows, ink, block: true, clip: (page.top, page.bottom), first, spans: Vec::new(), gap: None, tail: None })
    }

    fn inline(&mut self, f: &Found, screen: &Screen, cells: Cells, out: &mut String) -> Option<Cover> {
        let (first, last) = (*f.spans.first()?, *f.spans.last()?);
        let room = Room { display: false, rows: 3, free: (true, true) };
        let close = |n: usize, at: usize| (n > 0).then_some((last.row, at, n, last.limit));
        let clip = (0, screen.size().0.get().into());
        let cover = |picture, cols, ink, at: Span, gap, tail| {
            Some(Cover { picture, cols, row: at.row as isize - 1, col: at.from, rows: 3, ink, block: false, clip, first: first.row as isize, spans: Vec::new(), gap, tail })
        };
        // if the picture is on another line, the last one begins with the next word
        let cell = |col: usize| screen.cell(last.row as u16, col as u16).filter(|_| col < last.limit);
        let is_blank = |col: usize| cell(col).is_some_and(|c| matches!(c.contents(), "" | " ") && !c.is_wide_continuation());
        let word = (last.to..last.limit).find(|&col| is_blank(col) || cell(col).is_some_and(|c| c.contents() == "$")).unwrap_or(last.limit);
        let begin_at = |col: usize| close(col + usize::from(is_blank(col)) - last.from, last.from);
        if f.hidden.0 > 0 {
            // the picture is on a line above the edge, and so is a period
            let is_sign = (last.to..word).filter_map(cell).all(|c| c.contents().chars().all(|c| c.is_ascii_punctuation()));
            return cover(0, 0, (0, 0), first, begin_at(if is_sign { word } else { last.to }), None);
        }
        // it goes where its source begins, or on the last line if there is more space
        let more = f.spans.len() > 1 || f.hidden.1 > 0;
        let begin = if more { first.limit.saturating_sub(first.from + 1) } else { first.to - first.from };
        let end = if f.hidden.1 > 0 { 0 } else { last.to - last.from };
        let (space, at) = if begin >= end { (begin, first) } else { (end, last) };
        // a formula that has to shrink leaves space for a period
        let sign = if at.row < last.row && f.hidden.1 == 0 { word - last.to } else { 0 };
        let smaller = if (1..=3).contains(&sign) { self.picture(&f.tex, room, space.saturating_sub(sign), cells, out) } else { None };
        let (picture, cols, ink) = smaller.or_else(|| self.picture(&f.tex, room, space, cells, out))?;
        if f.hidden.1 > 0 {
            return cover(picture, cols, ink, at, None, None);
        }
        if at.row == last.row {
            return cover(picture, cols, ink, at, close((last.to - last.from).saturating_sub(cols), last.from + cols), None);
        }
        let to = if cols + word - last.to <= begin { word } else { last.to };
        let text = screen.rows_formatted(last.to as u16, (to - last.to) as u16).nth(last.row).filter(|_| to > last.to);
        let tail = text.map(|t| (Span { from: last.to, to, ..last }, t));
        cover(picture, cols, ink, at, begin_at(to), tail)
    }

    fn bytes(&self) -> usize {
        self.sheets.values().flatten().map(|s| s.bytes).sum()
    }

    /// Delete the n oldest anchors of the history, and the pictures that no other anchor uses.
    fn lose(&mut self, n: usize) -> String {
        let lost: Vec<Anchor> = self.gone.drain(..n).collect();
        let used: HashSet<u32> = self.gone.iter().chain(&self.anchors).chain(&self.free).map(|a| a.picture).collect();
        let unused: HashSet<u32> = lost.iter().map(|a| a.picture).filter(|p| !used.contains(p)).collect();
        self.sheets.retain(|_, sheet| !sheet.as_ref().is_some_and(|s| unused.contains(&s.number)));
        lost.iter().map(|a| a.number).chain(unused).map(kitty::forget).collect()
    }

    /// Delete what is neither on the screen nor in the history.
    fn forget(&mut self) -> String {
        let mut out: String = self.free.drain(..).map(|a| kitty::forget(a.number)).collect();
        if !self.gone.is_empty() {
            // send the others again when they come back, because Kitty drops the oldest pictures at some point
            let used: HashSet<u32> = self.anchors.iter().map(|a| a.picture).collect();
            self.sheets.retain(|_, sheet| sheet.as_ref().is_some_and(|s| used.contains(&s.number)));
            return out;
        }
        let anchors = &self.anchors;
        self.sheets.retain(|_, sheet| {
            let keep = sheet.as_ref().is_some_and(|s| anchors.iter().any(|a| a.picture == s.number));
            if let (false, Some(s)) = (keep, sheet) {
                if s.number > 0 {
                    out += &kitty::forget(s.number);
                }
            }
            keep
        });
        out
    }

    /// What to send after the program has cleared the screen, which unties all pictures, or also the history.
    fn clear(&mut self, history: bool) -> String {
        self.anchors.iter_mut().chain(&mut self.free).for_each(|a| a.place.clear());
        if history {
            self.free.append(&mut self.gone);
            return self.forget();
        }
        self.gone.iter().map(|a| kitty::tie(a.picture, a.number, &a.place)).collect()
    }
}

impl View {
    /// A view of a window whose cursor is in this row and column, counted from 1.
    pub fn new(size: winsize, cursor: (u16, u16)) -> Self {
        let mut theirs = parser(&size);
        theirs.process(format!("\x1b[{};{}H", cursor.0, cursor.1).as_bytes());
        View { theirs, shown: None, held: Vec::new(), lines: 0, dollars: false, inside: false, lost: false, layers: Default::default(), known: Known::default(), codex: false, size }
    }

    pub fn is_alternate(&self) -> bool {
        self.theirs.screen().alternate_screen()
    }

    fn cells(&self) -> Cells {
        let (w, h) = (self.size.ws_col.max(1), self.size.ws_row.max(1));
        Cells { cols: w.into(), cw: (self.size.ws_xpixel / w).max(1).into(), ch: (self.size.ws_ypixel / h).max(1).into() }
    }

    /// Whether to ask for the place of the cursor. The main screen flows anew when the window changes, so its rows are not known.
    pub fn is_lost(&self) -> bool {
        self.lost && !self.is_alternate()
    }

    pub fn resize(&mut self, size: winsize) {
        let count = |n: u16| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
        self.theirs.set_size(count(size.ws_row), count(size.ws_col));
        if let Some(shown) = &mut self.shown {
            shown.set_size(count(size.ws_row), count(size.ws_col));
        }
        (self.size, self.lost) = (size, true);
        for layer in &mut self.layers {
            layer.sheets.clear(); // the cells may have another size
        }
    }

    /// Start anew on the main screen, below what is there. The pictures stay with their text.
    pub fn found(&mut self, cursor: (u16, u16)) {
        let mut theirs = parser(&self.size);
        theirs.process(format!("{}\x1b[{};{}H", self.theirs.screen().state_formatted(), cursor.0, cursor.1).as_bytes());
        theirs.process(format!("\x1b7\x1b[2J\x1b8{}", self.theirs.screen().attributes_formatted()).as_bytes());
        (self.theirs, self.shown, self.lost) = (theirs, None, false);
        let old = std::mem::take(&mut self.layers[0]);
        self.layers[0].gone.extend(old.gone.into_iter().chain(old.anchors));
    }

    /// Take output of the program. Returns what to write now.
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for line in data.split_inclusive(|&b| b == b'\n') {
            self.theirs.process(line);
            if let Some(shown) = &mut self.shown {
                shown.process(line);
            }
            self.held.extend_from_slice(line);
            self.lines += 1;
            self.dollars |= line.contains(&b'$');
            // on the main screen a formula must be seen as a whole before it moves into the history
            if self.lines >= usize::from(self.size.ws_row / 3).max(1) && !self.is_alternate() && !is_cut(&self.held) {
                out.append(&mut self.frame());
            }
        }
        if !is_cut(&self.held) && !self.is_inside() {
            out.append(&mut self.frame());
        }
        out
    }

    fn is_inside(&self) -> bool {
        let (begin, end) = (last(&self.held, BEGIN), last(&self.held, END));
        if begin.is_none() && end.is_none() { self.inside } else { begin > end }
    }

    pub fn is_waiting(&self) -> bool {
        !self.held.is_empty()
    }

    /// The output that waits for the end of a frame, as it is.
    pub fn flush(&mut self) -> Vec<u8> {
        self.inside = self.is_inside();
        std::mem::take(&mut self.held)
    }

    /// The output so far, with the formulas drawn on the screen that it leaves.
    pub fn frame(&mut self) -> Vec<u8> {
        let inside = self.is_inside();
        let mut out = self.flush();
        let scrolled = self.theirs.screen().scrollback_len();
        self.theirs.screen_mut().clear_scrollback();
        if let Some(shown) = &mut self.shown {
            shown.screen_mut().clear_scrollback();
        }
        if let Some(at) = last(&out, LEAVE).filter(|_| !self.layers[1].sheets.is_empty()) {
            self.layers[1].free.append(&mut std::mem::take(&mut self.layers[1].anchors));
            let forget = self.layers[1].forget();
            out.splice(at..at, forget.bytes());
        }
        self.lines = 0;
        let mut draw = String::new();
        let sent = |marks: &[&[u8]]| marks.iter().any(|mark| last(&out, mark).is_some());
        let history = sent(&[b"\x1b[3J", b"\x1bc"]);
        if history || sent(&[b"\x1b[2J", b"\x1b[22J", b"\x1b[?1049h"]) {
            draw = self.layers[usize::from(self.is_alternate())].clear(history);
        }
        if self.is_lost() || !self.dollars && self.shown.is_none() {
            out.extend_from_slice(draw.as_bytes());
            return out;
        }
        let covers = self.covers(scrolled, &mut draw);
        if covers.is_empty() && self.shown.is_none() {
            out.extend_from_slice(draw.as_bytes());
            return out;
        }
        let mut target = self.target(&covers, scrolled, &mut draw);
        let screen = self.theirs.screen();
        draw += &target.screen().contents_diff(self.shown.as_ref().map_or(screen, |p| p.screen()));
        let cursor = screen.cursor_state_formatted() + &screen.attributes_formatted();
        target.process(cursor.as_bytes()); // the program goes on from there, on both screens
        draw += &cursor;
        self.shown = (!covers.is_empty()).then_some(target);
        let alternate = self.is_alternate();
        let layer = &mut self.layers[usize::from(alternate)];
        layer.covers = covers;
        if layer.free.len().max(layer.sheets.len()) > MANY || alternate && layer.bytes() > MEMORY {
            draw += &layer.forget();
        }
        // the drawing belongs to the frame of the program, or is a frame of its own
        if inside {
            out.extend_from_slice(draw.as_bytes());
        } else {
            if out.ends_with(END) {
                out.truncate(out.len() - END.len());
            } else {
                out.extend_from_slice(BEGIN);
            }
            out.extend_from_slice(draw.as_bytes());
            out.extend_from_slice(END);
        }
        out
    }

    /// Pictures for the formulas on the screen. A formula without one stays as it is.
    fn covers(&mut self, scrolled: usize, out: &mut String) -> Vec<Cover> {
        let (cells, alternate) = (self.cells(), self.is_alternate());
        let screen = self.theirs.screen();
        let layer = &mut self.layers[usize::from(alternate)];
        // what sticks out at the top of the main screen stays as it is, with all that is on its rows
        let old = if alternate { Vec::new() } else { std::mem::take(&mut layer.covers) };
        let (mut covers, mut done) = (Vec::new(), 0);
        for c in old.iter().filter_map(|c| c.moved(scrolled, screen)) {
            if c.first < done {
                done = done.max(c.last() + 1);
                covers.push(c);
            }
        }
        let page = scan_program(screen, &self.known, (!alternate).then_some(done as usize), self.codex);
        for f in &page.found {
            let cover = if f.display { layer.block(f, &page, cells, out) } else { layer.inline(f, screen, cells, out) };
            covers.extend(cover.map(|c| {
                let spans = f.spans.iter().chain(c.tail.iter().map(|t| &t.0)).map(|s| (*s, source(screen, s))).collect();
                Cover { spans, ..c }
            }));
        }
        self.dollars = page.dollars;
        if page.new {
            self.known.see(&page.whole);
        }
        covers
    }

    /// The screen as it should be: without the source of the formulas, and with anchors for their pictures.
    fn target(&mut self, covers: &[Cover], scrolled: usize, out: &mut String) -> Parser {
        let (cells, alternate) = (self.cells(), self.is_alternate());
        let screen = self.theirs.screen();
        let color = |row: usize, col: usize| screen.cell(row as u16, col as u16).map_or(Color::Default, |c| c.bgcolor());
        let mut target = parser(&self.size);
        *target.screen_mut() = screen.clone();
        // from right to left, because closing a gap moves what follows it
        for c in covers.iter().rev() {
            let mut edit = String::new();
            for (s, _) in &c.spans {
                edit += &format!("{}\x1b[{};{}H\x1b[{}X", background(color(s.row, s.from)), s.row + 1, s.from + 1, s.to - s.from);
            }
            if let Some((row, at, n, limit)) = c.gap {
                edit += &format!("\x1b[{};{}H\x1b[{n}P\x1b[{};{}H\x1b[{n}@", row + 1, at + 1, row + 1, limit - n + 1);
            }
            if let Some((_, text)) = c.tail.as_ref().filter(|_| c.row >= -1) {
                edit += &format!("\x1b[{};{}H\x1b[0m{text}", c.row + 2, c.col + c.cols + 1);
            }
            target.process(edit.as_bytes());
        }
        let layer = &mut self.layers[usize::from(alternate)];
        let shown = self.shown.as_ref().map_or(screen, |p| p.screen());
        let mut old = Vec::new();
        for mut a in std::mem::take(&mut layer.anchors) {
            let Some(row) = a.row.checked_sub(scrolled) else {
                layer.gone.push(a); // it is in the history, with its line
                continue;
            };
            a.row = row;
            let alive = shown.cell(row as u16, a.col as u16).is_some_and(|c| c.contents().starts_with(kitty::ANCHOR) && c.fgcolor() == kitty::color(a.number));
            if alive { old.push(a) } else { layer.free.push(a) }
        }
        for c in covers.iter().filter(|c| c.picture > 0) {
            // what was closed before it on its line has moved it
            let closed = |row: usize| covers.iter().filter_map(|o| o.gap).filter(|g| g.0 == row && g.1 <= c.col && c.col < g.3).map(|g| g.2).sum::<usize>();
            for part in if c.block { c.ink.0..c.ink.0 + c.ink.1 } else { 1..2 } {
                let Some(row) = usize::try_from(c.row + part as isize).ok().filter(|r| (c.clip.0..c.clip.1).contains(r)) else { continue };
                let col = if c.block { c.col } else { c.col - closed(row) };
                if !target.screen().cell(row as u16, col as u16).is_some_and(|cell| matches!(cell.contents(), "" | " ")) {
                    continue;
                }
                let same = |a: &Anchor| a.picture == c.picture && a.part == part;
                let found = old.iter().position(|a| same(a) && (a.row, a.col) == (row, col)).map(|k| old.swap_remove(k));
                let mut a = found.or_else(|| layer.free.iter().position(same).map(|k| layer.free.swap_remove(k))).unwrap_or_else(|| {
                    let number = kitty::number();
                    *out += &kitty::anchor(number);
                    Anchor { number, picture: c.picture, part, place: String::new(), row, col }
                });
                (a.row, a.col) = (row, col);
                if a.place.is_empty() {
                    // above or below the colored background of a cell; the text is always on top
                    let z = if color(row, col) == Color::Default { i32::MIN / 2 - 1 } else { -1 };
                    a.place = if c.block {
                        format!("x=0,y={},w={},h={},c={},r=1,z={z}", (part - c.ink.0) * cells.ch, c.cols * cells.cw, cells.ch, c.cols)
                    } else {
                        format!("V={},c={},r={},z={z}", c.ink.0 as isize - 1, c.cols, c.ink.1)
                    };
                    *out += &kitty::tie(c.picture, a.number, &a.place);
                }
                target.process(format!("{}\x1b[{};{}H{}", background(color(row, col)), row + 1, col + 1, kitty::cell(a.number)).as_bytes());
                layer.anchors.push(a);
            }
        }
        layer.free.append(&mut old);
        if layer.gone.len() > HISTORY + MANY {
            *out += &layer.lose(layer.gone.len() - HISTORY);
        }
        target
    }
}
