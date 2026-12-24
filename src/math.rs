//! From the source of a formula to a picture that fits the character cells.

use crate::util::Cells;
use ratex_layout::{layout, to_display_list, LayoutOptions};
use ratex_render::{render_to_png, RenderOptions};
use ratex_types::{color::Color, display_item::{DisplayItem, DisplayList}, math_style::MathStyle};
use std::sync::OnceLock;

/// The x-height of the fonts of KaTeX, as a fraction of their size
const MATH_XHEIGHT: f64 = 0.4306;
/// How far a formula may reach into the next lines, in rows.
const SPILL_UP: f64 = 0.22;
const SPILL_DOWN: f64 = 0.08;
/// The part of an empty row next to it that a displayed formula may use. Two formulas can share such a row.
const SHARE: f64 = 0.6;
/// A formula that has to shrink below this part of its size stays as source.
const SMALLEST: f64 = 0.45;

/// The terminal font, as fractions of its size, and the color of the math
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub line: f64,
    pub ascent: f64,
    pub xheight: f64,
    pub ink: [u8; 3],
}

/// JetBrains Mono on a dark background
pub const LOOK: Look = Look { line: 1.32, ascent: 1.02, xheight: 0.55, ink: [204; 3] };

impl Look {
    /// The look with a font such as "1.32 1.02 0.55" (line, ascent and x-height) and a color such as "#cccccc". Empty text changes nothing.
    pub fn read(font: &str, color: &str) -> Result<Look, String> {
        let mut look = LOOK;
        if !font.trim().is_empty() {
            let sizes: Vec<f64> = font.split_whitespace().filter_map(|n| n.parse().ok()).filter(|n| (0.1..=4.0).contains(n)).collect();
            match sizes[..] {
                [line, ascent, xheight] if font.split_whitespace().count() == 3 && ascent <= line => (look.line, look.ascent, look.xheight) = (line, ascent, xheight),
                _ => return Err(format!("PURRTEX_FONT is {font:?}, but should be line, ascent and x-height, such as \"1.32 1.02 0.55\"")),
            }
        }
        if !color.trim().is_empty() {
            let digits = color.trim().trim_start_matches('#');
            let number = u32::from_str_radix(digits, 16).ok().filter(|_| digits.len() == 6 && !digits.starts_with('+'));
            let [_, ink @ ..] = number.ok_or_else(|| format!("PURRTEX_COLOR is {color:?}, but should be a color such as \"#cccccc\""))?.to_be_bytes();
            look.ink = ink;
        }
        Ok(look)
    }
}

/// The look that the variables PURRTEX_FONT and PURRTEX_COLOR ask for
pub fn look() -> Result<Look, String> {
    static L: OnceLock<Result<Look, String>> = OnceLock::new();
    let get = |name| std::env::var(name).unwrap_or_default();
    L.get_or_init(|| Look::read(&get("PURRTEX_FONT"), &get("PURRTEX_COLOR"))).clone()
}

/// The same for drawing. The program has checked it at its start.
fn chosen() -> Look {
    look().unwrap_or(LOOK)
}

/// A drawn formula. It takes `cells` columns of its line; the picture is `cols` x `rows`
/// and starts `up` rows higher. `above`, `below`: blank rows it needs around the line.
pub struct Picture {
    pub png: Vec<u8>,
    pub cols: usize,
    pub rows: usize,
    pub cells: usize,
    pub up: usize,
    pub above: usize,
    pub below: usize,
}

/// Pixels per em at which the lowercase letters of the math are as tall as those of text in cells `ch` pixels high.
pub fn em(ch: usize) -> f64 {
    let Look { line, xheight, .. } = chosen();
    xheight / MATH_XHEIGHT * ch as f64 / line
}

/// A formula with the few forms that RaTeX does not read written in another way.
fn source(tex: &str) -> String {
    let s = sub!(r"(?<!\\)%.*\n", tex, "\n"); // a comment; any other % is meant as a character
    let s = sub!(r"(?<!\\)%", &s, r"\%");
    let s = sub!(r"\\label\s*\{[^}]*\}|\\(?:begin|end)\{displaymath\}", &s, "");
    let s = sub!(r"\\mbox(?![A-Za-z])", &s, r"\text");
    let s = sub!(r"\\tag\*?\s*\{([^{}]*)\}", &s, r"\qquad\text{($1)}");
    let s = sub!(r"\\(begin|end)\{flalign(\*?)\}", &s, r"\$1{align$2}");
    let s = sub!(r"\\(begin|end)\{multline(\*?)\}", &s, r"\$1{gather$2}");
    let s = sub!(r"\\begin\{eqnarray\*?\}", &s, r"\begin{array}{rcl}");
    let s = sub!(r"\\end\{eqnarray\*?\}", &s, r"\end{array}");
    if !s.contains(r"\begin") && has!(r"\\\\|(?<!\\)&", &s) {
        return format!(r"\begin{{aligned}}{s}\end{{aligned}}"); // several lines without an environment
    }
    s
}

/// Whether a formula is so long or so deep that the parser could run out of memory.
fn is_monster(tex: &str) -> bool {
    let depth = tex.bytes().scan(0i32, |depth, b| {
        *depth += i32::from(b == b'{') - i32::from(b == b'}');
        Some(*depth)
    });
    tex.len() > 20_000 || depth.max().unwrap_or(0) > 60 || tex.matches("\\left").count() > 60 || tex.matches("\\begin").count() > 60
}

/// The parts of a formula to draw, with their size in em, or None if it has an error.
fn arrange(tex: &str, display: bool) -> Option<DisplayList> {
    if is_monster(tex) {
        return None;
    }
    let [r, g, b] = chosen().ink.map(|c| f32::from(c) / 255.0);
    let color = Color { r, g, b, a: 1.0 };
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let nodes = ratex_parser::parse(&source(tex)).ok()?;
    Some(to_display_list(&layout(&nodes, &LayoutOptions { style, color, ..Default::default() })))
}

/// Draw a formula on cols x rows cells, x pixels from the left and with its baseline at `line` pixels from the top.
fn draw(mut list: DisplayList, em: f64, x: f64, line: f64, cols: usize, rows: usize, screen: Cells) -> Option<Vec<u8>> {
    let (dx, dy) = (x.round() / em, line.round() / em - list.height);
    for item in &mut list.items {
        let (DisplayItem::GlyphPath { x, y, .. } | DisplayItem::Line { x, y, .. } | DisplayItem::Rect { x, y, .. } | DisplayItem::Path { x, y, .. }) = item;
        *x += dx;
        *y += dy;
    }
    // slightly less than the cells, because RaTeX rounds the size up
    list.width = ((cols * screen.cw) as f64 - 0.1) / em;
    list.height = ((rows * screen.ch) as f64 - 0.1) / em;
    list.depth = 0.0;
    let background_color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    render_to_png(&list, &RenderOptions { font_size: em as f32, padding: 0.0, background_color, ..Default::default() }).ok()
}

fn count(cells: f64) -> usize {
    cells.ceil().max(0.0) as usize
}

/// Typeset a formula at the size of the text. It may need more than one row.
pub fn typeset(tex: &str, display: bool, screen: Cells) -> Option<Picture> {
    let list = arrange(tex, display)?;
    let (cw, ch) = (screen.cw as f64, screen.ch as f64);
    let room = screen.cols.saturating_sub(4).max(1) as f64 * cw;
    let em = em(screen.ch) * (room / (list.width * em(screen.ch) + 2.0)).min(1.0); // shrink a formula that is too wide
    let (w, h, d) = (list.width * em, list.height * em, list.depth * em);
    if display {
        let (cols, rows) = (count((w + 2.0) / cw), count((h + d) / ch + 0.25));
        let png = draw(list, em, 1.0, (rows as f64 * ch + h - d) / 2.0, cols, rows, screen)?;
        return Some(Picture { png, cols, rows, cells: cols, up: 0, above: 0, below: 0 });
    }
    let base = chosen().ascent / chosen().line;
    let (over, under) = (h / ch - base, d / ch - (1.0 - base));
    let (up, cells) = (count(over), count(w / cw - 0.25).max(1));
    let x = (cells as f64 * cw - w).max(0.0) / 2.0;
    let (cols, rows) = (count((x + w + 1.0) / cw), up + 1 + count(under));
    let png = draw(list, em, x, (up as f64 + base) * ch, cols, rows, screen)?;
    Some(Picture { png, cols, rows, cells, up, above: count(over - SPILL_UP), below: count(under - SPILL_DOWN) })
}

/// The rows of a picture that covers the source of a formula. Its first and last row are those above and below the source.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Room {
    pub display: bool,
    pub rows: usize,
    /// Whether the formula may use a part of the first and of the last row
    pub free: (bool, bool),
}

/// A formula drawn for a room, without the rows of the room that stay empty
#[derive(Debug, PartialEq)]
pub struct Fitted {
    pub png: Vec<u8>,
    pub cols: usize,
    /// The first row of the room that it covers, and how many
    pub top: usize,
    pub rows: usize,
}

/// Typeset a formula for a room of at most `cols` columns, smaller if it has to be. None if it would be too small to read.
pub fn fit(tex: &str, room: Room, cols: usize, screen: Cells) -> Option<Fitted> {
    // a fault in the typesetter must not end the program around it
    std::panic::catch_unwind(|| fit_or_panic(tex, room, cols, screen)).ok().flatten()
}

fn fit_or_panic(tex: &str, room: Room, cols: usize, screen: Cells) -> Option<Fitted> {
    let small = (!room.display).then(|| tex.replace("\\dfrac", "\\frac").replace("\\displaystyle", ""));
    let list = arrange(small.as_deref().unwrap_or(tex), room.display)?;
    let (cw, ch, em) = (screen.cw as f64, screen.ch as f64, em(screen.ch));
    let (over, under) = if room.display { (SHARE, SHARE) } else { (SPILL_UP, SPILL_DOWN) };
    let top = (1.0 - if room.free.0 { over } else { 0.0 }) * ch;
    let bottom = (room.rows as f64 - 1.0 + if room.free.1 { under } else { 0.0 }) * ch;
    let scale = ((cols as f64 * cw - 2.0) / (list.width * em)).min((bottom - top) / ((list.height + list.depth) * em)).min(1.0);
    if scale < SMALLEST {
        return None;
    }
    let em = em * scale;
    let (h, d) = (list.height * em, list.depth * em);
    let line = if room.display { (top + bottom + h - d) / 2.0 } else { ((1.0 + chosen().ascent / chosen().line) * ch).min(bottom - d).max(top + h) };
    let cols = count((list.width * em + 2.0) / cw).clamp(1, cols);
    // the terminal keeps four bytes for each pixel, also for empty ones. A stroke can reach a little out of its box.
    let slack = 1.0 + 0.05 * em;
    let first = ((line - h - slack) / ch).floor().max(0.0) as usize;
    let end = count((line + d + slack) / ch).clamp(first + 1, room.rows);
    let png = draw(list, em, 1.0, line - first as f64 * ch, cols, end - first, screen)?;
    Some(Fitted { png, cols, top: first, rows: end - first })
}
