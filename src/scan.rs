//! Finds the LaTeX on a screen, and the cells that each formula takes.

use crate::claude::{skeleton, Formula, Known};
use vt100::{Color, Screen};

/// What no formula contains: code, the border of a table, a label on top of the text
const STOP: char = '\u{fffc}';

/// Cells of one row that belong to a formula. The text behind them, up to `limit`, moves up to a shorter picture.
#[derive(Clone, Copy)]
pub struct Span {
    pub row: usize,
    pub from: usize,
    pub to: usize,
    pub limit: usize,
}

pub struct Found {
    pub tex: String,
    /// It stands on lines of its own.
    pub display: bool,
    pub spans: Vec<Span>,
    /// Rows of its source above and below these, which have scrolled away
    pub hidden: (usize, usize),
    /// Whether the rows above and below the source are empty
    pub free: (bool, bool),
}

/// The part of the screen in which the text scrolls, and its formulas
pub struct Page {
    pub top: usize,
    pub bottom: usize,
    pub found: Vec<Found>,
}

/// A character with its row and column
type Place = (char, usize, usize);

struct Row {
    text: Vec<(char, usize)>,
    stops: Vec<usize>,
    color: Color,
}

impl Row {
    fn read(screen: &Screen, row: usize, cols: usize) -> Row {
        let color = screen.cell(row as u16, 0).map_or(Color::Default, |c| c.bgcolor());
        let (mut text, mut stops) = (Vec::with_capacity(cols), Vec::new());
        for col in 0..cols {
            let Some(cell) = screen.cell(row as u16, col as u16) else { continue };
            let mut c = cell.contents().chars().next().unwrap_or(' ');
            if cell.is_wide_continuation() {
                continue;
            }
            if c == '│' || cell.bgcolor() != color {
                stops.push(col);
                c = STOP;
            } else if c == '$' && color == Color::Default && cell.fgcolor() != Color::Default {
                c = STOP; // code has a color of its own
            } else if c == '▎' {
                c = ' ';
            }
            text.push((c, col));
        }
        let end = text.iter().rposition(|t| t.0 != ' ').map_or(0, |k| k + 1);
        text.truncate(end);
        Row { text, stops, color }
    }

    fn is_rule(&self) -> bool {
        self.text.len() > 20 && self.text[..20].iter().all(|t| t.0 == '─')
    }

    /// Whether a new paragraph starts here: a list item, a message
    fn is_start(&self) -> bool {
        let line: String = self.text.iter().map(|t| t.0).take(12).collect();
        has!(r"^\s*([-*•⏺●❯>]\s|\d+[.)]\s)", &line)
    }
}

/// The places of the dollar signs `mark` in a paragraph that are not escaped.
fn dollars(p: &[Place], from: usize, double: bool) -> Option<usize> {
    let is = |k: usize| p.get(k).is_some_and(|c| c.0 == '$');
    (from..p.len()).find(|&k| is(k) && (!double || is(k + 1)) && (k == 0 || p[k - 1].0 != '\\'))
}

fn text(p: &[Place]) -> String {
    p.iter().map(|c| c.0).collect()
}

/// LaTeX as it was before the Markdown of Claude Code took a backslash from each line break.
fn repair(tex: &str) -> String {
    if tex.contains("\\begin{") { sub!(r"(?<!\\)\\(?=\s|\[|$)", tex, r"\\") } else { tex.to_string() }
}

/// Whether text between two dollar signs is rather a sentence.
fn is_prose(tex: &str) -> bool {
    has!(r"(?:(?<![\\{A-Za-z])[A-Za-z]{2,}[,.;:]?\s+){3}", tex)
}

pub fn scan(screen: &Screen, known: &Known) -> Page {
    let (height, width) = screen.size();
    let (height, width) = (height.get() as usize, width.get() as usize);
    let rows: Vec<Row> = (0..height).map(|row| Row::read(screen, row, width)).collect();
    // Claude Code: a header line above, and an empty line and the input between two rules below
    let box_top = (0..height).rev().filter(|&r| rows[r].is_rule()).nth(1);
    let bottom = box_top.map_or(height, |r| if r > 0 && rows[r - 1].text.is_empty() { r - 1 } else { r });
    let top = usize::from(rows[0].color != Color::Default);
    let empty = |r: usize| r < top || r >= bottom || rows[r].text.is_empty();

    let mut paragraphs: Vec<Vec<Place>> = Vec::new();
    for r in 0..bottom {
        let row = &rows[r];
        if row.text.is_empty() || row.is_rule() {
            continue;
        }
        let table = row.stops.len() > 1;
        let new = r == 0 || r == top || table || rows[r - 1].text.is_empty() || rows[r - 1].stops.len() > 1 || row.color != rows[r - 1].color || row.is_start();
        if new {
            paragraphs.push(Vec::new());
        }
        if let Some(p) = paragraphs.last_mut() {
            p.extend(row.text.iter().map(|&(c, col)| (c, r, col)));
            p.push((' ', r, width));
        }
    }

    let spans = |p: &[Place]| -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for &(c, row, col) in p.iter().filter(|c| c.2 < width) {
            match spans.last_mut().filter(|s| s.row == row) {
                Some(span) => span.to = col + 1,
                None if c == ' ' => {} // the margin of the next row
                None => spans.push(Span { row, from: col, to: col + 1, limit: width }),
            }
        }
        for s in &mut spans {
            s.limit = rows[s.row].stops.iter().copied().find(|&stop| stop >= s.to).unwrap_or(width);
        }
        spans
    };
    let place = |tex: String, display: bool, p: &[Place], hidden: (usize, usize)| -> Option<Found> {
        let spans = spans(p);
        let (first, last) = (spans.first()?.row, spans.last()?.row);
        let free = (hidden.0 > 0 || first == 0 || empty(first - 1), hidden.1 > 0 || empty(last + 1));
        Some(Found { tex, display, spans, hidden, free })
    };

    let mut found = Vec::new();
    let mut names: Vec<String> = Vec::new(); // of the formulas in the order of the text
    let (mut open, mut close) = (None, None); // a formula that the lower or the upper edge cuts
    for (n, p) in paragraphs.iter().enumerate() {
        let mut at = 0;
        while let Some(start) = dollars(p, at, false) {
            let double = p.get(start + 1).is_some_and(|c| c.0 == '$');
            let inner = start + 1 + usize::from(double);
            let end = dollars(p, inner, double).filter(|&e| e > inner && !p[start..e].iter().any(|c| c.0 == STOP));
            let side = |k: Option<usize>| k.and_then(|k| p.get(k)).map_or(' ', |c| c.0);
            let word = |c: char| c.is_alphanumeric() || c == '$';
            let opens = double || !word(side(start.checked_sub(1))) && !side(Some(inner)).is_whitespace();
            let end = end.filter(|&e| opens && (double || !p[e - 1].0.is_whitespace() && !word(side(Some(e + 1)))));
            let Some(end) = end else {
                if p[0].1 == top && found.is_empty() && close.is_none() {
                    close = Some((n, start, double));
                }
                if opens && p[p.len() - 1].1 + 1 == bottom {
                    open = Some((n, start, double, names.len()));
                }
                at = inner;
                continue;
            };
            at = end + 1 + usize::from(double);
            let source = text(&p[inner..end]);
            let name = skeleton(&source);
            let tex = match known.find(&name) {
                Some(None) => continue, // it is in code
                Some(Some(formula)) => formula.tex.clone(),
                None if !double && is_prose(&source) => continue,
                None => repair(&source),
            };
            let alone = double && p[..start].iter().chain(&p[at..]).all(|c| matches!(c.0, ' ' | '⏺' | '●'));
            names.push(name);
            found.extend(place(tex, alone, &p[start..at], (0, 0)));
        }
    }

    let rows_of = |f: &Formula| f.rows(width.saturating_sub(2));
    if let Some((n, end, double)) = close {
        let p = &paragraphs[n];
        let inside = skeleton(&text(&p[..end]));
        if let Some(f) = known.before(&names).filter(|f| f.display == double && f.name.ends_with(&inside) && (double || !inside.is_empty())) {
            let seen = &p[..end + 1 + usize::from(double)];
            let hidden = if double { rows_of(f).saturating_sub(p[end].1 + 1 - p[0].1) } else { 1 };
            found.extend(place(f.tex.clone(), double, seen, (hidden, 0)));
        }
    }
    if let Some((n, start, double, k)) = open {
        let p = &paragraphs[n];
        let inner = start + 1 + usize::from(double);
        let end = p.iter().position(|c| c.0 == STOP).filter(|&e| e > start).unwrap_or(p.len());
        let inside = skeleton(&text(&p[inner..end]));
        if let Some(f) = known.after(&names[..k]).filter(|f| f.display == double && f.name.starts_with(&inside) && (double || !inside.is_empty())) {
            let hidden = if double { rows_of(f).saturating_sub(p[p.len() - 1].1 + 1 - p[start].1) } else { 1 };
            found.extend(place(f.tex.clone(), double, &p[start..end], (0, hidden)));
        }
    }
    Page { top, bottom, found }
}
