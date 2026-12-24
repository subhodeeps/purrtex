//! Finds the LaTeX on a screen, and the cells that each formula takes.

use crate::claude::{skeleton, Formula, Known};
use vt100::{Color, Screen};

/// What no formula contains: code or the border of a table
const STOP: char = '\u{fffc}';
/// A label of the program on top of the text, and how many formulas it can hide
const LABEL: char = '\u{fffd}';
const UNDER: usize = 4;
/// A colored dollar from a Codex code span. Only a pair can delimit a display equation.
const CODE_DOLLAR: char = '\u{fffb}';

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
    /// The formulas that are complete, in their order, and whether some are in no log
    pub whole: Vec<Formula>,
    pub new: bool,
    /// Whether there is a dollar sign at all
    pub dollars: bool,
}

/// A character with its row and column
type Place = (char, usize, usize);

struct Row {
    text: Vec<(char, usize)>,
    stops: Vec<usize>,
    color: Color,
    /// Whether it is a row of a table
    table: bool,
    dollar: bool,
}

impl Row {
    fn read(screen: &Screen, row: usize, cols: usize, codex: bool) -> Row {
        let color = screen.cell(row as u16, 0).map_or(Color::Default, |c| c.bgcolor());
        let (mut text, mut stops, mut dollar) = (Vec::with_capacity(cols), Vec::new(), false);
        for col in 0..cols {
            let Some(cell) = screen.cell(row as u16, col as u16) else { continue };
            let mut c = cell.contents().chars().next().unwrap_or(' ');
            if cell.is_wide_continuation() {
                continue;
            }
            dollar |= c == '$';
            if c == '│' || cell.bgcolor() != color {
                stops.push(col);
                c = if c == '│' { STOP } else { LABEL };
            } else if c == '$' && color == Color::Default && cell.fgcolor() != Color::Default {
                c = if codex { CODE_DOLLAR } else { STOP };
            } else if c == '▎' {
                c = ' ';
            }
            text.push((c, col));
        }
        let end = text.iter().rposition(|t| t.0 != ' ' && t.0 != LABEL).map_or(0, |k| k + 1);
        text.truncate(end);
        // A standalone display equation can survive Codex's text renderer inside
        // a Markdown code span. Its opening and closing may be on different rows.
        if codex && dollar {
            let start = text.iter().position(|t| !matches!(t.0, ' ' | '•')).unwrap_or(end);
            for at in [start, end.saturating_sub(2)] {
                if let Some(pair) = text.get_mut(at..at + 2) {
                    if pair.iter().all(|t| t.0 == CODE_DOLLAR) {
                        pair.iter_mut().for_each(|t| t.0 = '$');
                    }
                }
            }
            for (c, _) in &mut text {
                if *c == CODE_DOLLAR { *c = STOP; }
            }
        }
        let table = text.iter().filter(|t| t.0 == STOP && stops.contains(&t.1)).count() > 1;
        Row { text, stops, color, table, dollar }
    }

    fn is_rule(&self) -> bool {
        self.text.len() > 20 && self.text[..20].iter().all(|t| t.0 == '─')
    }

    fn start(&self) -> String {
        self.text.iter().map(|t| t.0).take(12).collect()
    }

    /// Whether a message or an item with a bullet starts here
    fn is_start(&self) -> bool {
        has!(r"^\s*[•⏺●❯]\s", &self.start())
    }

    /// Whether a list item starts here, or a formula goes on with a minus sign
    fn is_item(&self) -> bool {
        has!(r"^\s*([-*>]\s|\d+[.)]\s)", &self.start())
    }
}

/// The places of the dollar signs `mark` in a paragraph that are not escaped.
fn dollars(p: &[Place], from: usize, double: bool) -> Option<usize> {
    let is = |k: usize| p.get(k).is_some_and(|c| c.0 == '$');
    (from..p.len()).find(|&k| is(k) && (!double || is(k + 1)) && (k == 0 || p[k - 1].0 != '\\'))
}

fn cuts(c: &Place) -> bool {
    c.0 == STOP || c.0 == LABEL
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

/// Whether text between two dollar signs is rather a part of a shell command: `next` is the character behind it.
/// In sed 's/ $//; s/x$//' it begins with a slash, in grep '^$|^b$' with a bar that has no partner, in $A/${B} a bracket follows.
fn is_shell(tex: &str, next: char) -> bool {
    has!(r"^(?:/|[?@#&;].|\|(?!.*(?:>|\\rangle|\\r?[vV]ert|\\mid|\\right))[^|]*$)", tex) || matches!(next, '{' | '(') && !has!(r"\\[A-Za-z]{2}", tex)
}

/// Whether text that goes on in what looks like a list item is math: it has no words, and a sign that a price does not have.
fn is_math(tex: &str) -> bool {
    has!(r"[\\^_=]", tex) && !has!(r"(?<![\\{A-Za-z])[A-Za-z]{2,}[,.;:]?\s", tex)
}

/// The formulas on a screen. On the main screen, whose lines move into the history, the first `main` rows are done.
pub fn scan(screen: &Screen, known: &Known, main: Option<usize>) -> Page {
    scan_program(screen, known, main, false)
}

pub(crate) fn scan_program(screen: &Screen, known: &Known, main: Option<usize>, codex: bool) -> Page {
    let (height, width) = screen.size();
    let (height, width) = (height.get() as usize, width.get() as usize);
    if main.is_some() {
        // a formula ends with a dollar sign that has no space before it, unlike a list of prices or variables
        let (mut dollars, mut ends) = (false, false);
        for row in screen.rows(0, width as u16) {
            for (k, _) in row.match_indices('$') {
                dollars = true;
                ends |= !row[..k].ends_with(' ');
            }
        }
        if !ends {
            return Page { top: 0, bottom: height, found: Vec::new(), whole: Vec::new(), new: false, dollars };
        }
    }
    let rows: Vec<Row> = (0..height).map(|row| Row::read(screen, row, width, codex)).collect();
    // Claude Code: a header line above, and an empty line and the input between two rules below
    let box_top = (0..height).rev().filter(|&r| rows[r].is_rule()).nth(1);
    let bottom = box_top.map_or(height, |r| if r > 0 && rows[r - 1].text.is_empty() { r - 1 } else { r });
    let top = main.unwrap_or(usize::from(rows[0].color != Color::Default));
    // a line is left alone while the cursor is on it
    let cursor = (main.is_some() || !screen.hide_cursor()).then_some(usize::from(screen.cursor_position().0));
    let empty = |r: usize| r < top || r >= bottom || rows[r].text.is_empty();

    // whether the terminal broke the line at its edge, inside a word
    let flows = |r: usize| {
        let full = |c: &vt100::Cell| c.is_wide_continuation() || !matches!(c.contents(), "" | " ");
        screen.row_wrapped(r as u16) && screen.cell(r as u16, width as u16 - 1).is_some_and(full)
    };

    let mut paragraphs: Vec<Vec<Place>> = Vec::new();
    for r in main.unwrap_or(0)..bottom {
        let row = &rows[r];
        if row.text.is_empty() || row.is_rule() {
            continue;
        }
        let new = |above: &Row| row.table || above.text.is_empty() || above.table || row.color != above.color || row.is_start();
        let new = paragraphs.is_empty() || r == top || !flows(r - 1) && new(&rows[r - 1]);
        if new {
            paragraphs.push(Vec::new());
        }
        if let Some(p) = paragraphs.last_mut() {
            if let Some(end) = p.last_mut().filter(|_| !flows(r - 1) && row.is_item()) {
                end.0 = '\n';
            }
            p.extend(row.text.iter().map(|&(c, col)| (c, r, col)));
            if !flows(r) {
                p.push((' ', r, width));
            }
        }
    }

    let spans = |p: &[Place]| -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for &(c, row, col) in p.iter().filter(|c| c.2 < width) {
            match spans.last_mut().filter(|s| s.row == row && !(s.to..col).any(|k| rows[row].stops.contains(&k))) {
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
        if cursor.is_some_and(|row| (first..=last).contains(&row)) {
            return None;
        }
        let free = (hidden.0 > 0 || first == 0 || empty(first - 1), hidden.1 > 0 || empty(last + 1));
        // a single line between two others is typeset like a formula in a sentence
        let display = display && (hidden != (0, 0) || first < last || free.0 || free.1);
        Some(Found { tex, display, spans, hidden, free })
    };

    let mut found = Vec::new();
    let (mut whole, mut starts, mut new) = (Vec::new(), Vec::new(), false);
    let (mut open, mut close) = (Vec::new(), None); // where a formula that an edge or a label cuts may be
    for (n, p) in paragraphs.iter().enumerate() {
        let mut at = 0;
        while let Some(start) = dollars(p, at, false) {
            let double = p.get(start + 1).is_some_and(|c| c.0 == '$');
            let inner = start + 1 + usize::from(double);
            let end = dollars(p, inner, double).filter(|&e| e > inner && !p[start..e].iter().any(cuts));
            let side = |k: Option<usize>| k.and_then(|k| p.get(k)).map_or(' ', |c| c.0);
            let word = |c: char| c.is_alphanumeric() || c == '$';
            let opens = double || !word(side(start.checked_sub(1))) && !side(Some(inner)).is_whitespace();
            let end = end.filter(|&e| opens && (double || !p[e - 1].0.is_whitespace() && side(Some(e + 1)) != '$'));
            // a letter may follow LaTeX, as in $\mu$m, and a formula of the log, as in $n$th
            let end = end.filter(|&e| {
                let next: String = p[e + 1..].iter().map(|c| c.0).take_while(|c| c.is_alphanumeric()).collect();
                let inside = text(&p[inner..e]);
                double || next.is_empty() || has!(r"\\[A-Za-z]{2}", &inside) || has!(r"^(s|st|nd|rd|th)$", &next) && known.find(&skeleton(&inside)).flatten().is_some()
            });
            // in the shell, ${a}${b} or $(a)$(b)
            let bracket = |k| matches!(side(k), '{' | '(');
            let end = end.filter(|&e| double || !bracket(Some(inner)) || !bracket(Some(e + 1)));
            let Some(end) = end else {
                if main.is_none() && p[0].1 == top && found.is_empty() && close.is_none() {
                    close = Some((n, start, double));
                }
                if main.is_none() && opens && p[p.len() - 1].1 + 1 == bottom {
                    open.push((n, start, double, whole.len()));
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
                None if !double && is_shell(&source, side(Some(end + 1))) => {
                    at = inner;
                    continue;
                }
                None if source.contains('\n') && !is_math(&source) => {
                    at = inner;
                    continue;
                }
                None => {
                    new = true;
                    repair(&source.replace('\n', " "))
                }
            };
            let (first, last) = (p[start].1, p[end].1);
            let mut around = p[..start].iter().filter(|c| c.1 == first).chain(p[at..].iter().filter(|c| c.1 == last));
            let alone = double && around.all(|c| matches!(c.0, ' ' | '⏺' | '●' | '•'));
            whole.push(Formula { name, tex: tex.clone(), display: double });
            starts.push((n, start));
            found.extend(place(tex, alone, &p[start..at], (0, 0)));
        }
    }

    let rows_of = |f: &Formula| f.rows(width.saturating_sub(2));
    if let Some((n, end, double)) = close {
        let p = &paragraphs[n];
        let inside = skeleton(&text(&p[..end]));
        if let Some(f) = known.before(&whole, |f| f.display == double && f.name.ends_with(&inside) && (double || !inside.is_empty())) {
            let seen = &p[..end + 1 + usize::from(double)];
            let hidden = if double { rows_of(f).saturating_sub(p[end].1 + 1 - p[0].1) } else { 1 };
            found.extend(place(f.tex.clone(), double, seen, (hidden, 0)));
        }
    }
    for (n, start, double, k) in open {
        let (p, marks) = (&paragraphs[n], 1 + usize::from(double));
        let stop = |from: usize| p[from..].iter().position(cuts).map_or(p.len(), |k| from + k);
        let end = stop(start);
        let inside = skeleton(&text(&p[start + marks..end]));
        let fits = |f: &&Formula| f.display == double && f.name.starts_with(&inside) && (double || !inside.is_empty());
        let under = if p[..start].iter().any(|c| c.0 == LABEL) { UNDER } else { 0 };
        let Some(f) = known.after(&whole[..k], under, fits) else { continue };
        // behind a label the formula may go on to its end
        let behind = (end..p.len()).find(|&k| !cuts(&p[k])).unwrap_or(p.len());
        let close = dollars(p, behind, double).filter(|&e| e < stop(behind) && f.name.ends_with(&skeleton(&text(&p[behind..e]))));
        let rest = match close {
            Some(e) => e + marks,
            None if f.name.contains(&skeleton(&text(&p[behind..]))) => p.len(),
            None => behind,
        };
        let seen: Vec<Place> = p[start..end].iter().chain(&p[behind..rest]).copied().collect();
        let rows = if double { rows_of(f).saturating_sub(p[p.len() - 1].1 + 1 - p[start].1) } else { 1 };
        found.extend(place(f.tex.clone(), double, &seen, (0, if close.is_some() { 0 } else { rows })));
        break;
    }
    // a formula that begins under a label: its picture would lie there, so the rest of its source is hidden
    for (n, p) in paragraphs.iter().enumerate().filter(|_| main.is_none()) {
        let Some(from) = p.iter().rposition(|c| c.0 == LABEL).map(|k| k + 1) else { continue };
        let end = dollars(p, from, false);
        let double = end.is_some_and(|e| p.get(e + 1).is_some_and(|c| c.0 == '$'));
        let seen = &p[from..end.map_or(p.len(), |e| e + 1 + usize::from(double))];
        let inside = skeleton(&text(&p[from..end.unwrap_or(p.len())]));
        let drawn = |c: &Place| found.iter().flat_map(|f: &Found| &f.spans).any(|s| s.row == c.1 && (s.from..s.to).contains(&c.2));
        if seen.iter().any(|c| cuts(c) || drawn(c)) {
            continue;
        }
        let closes = p.get(from + seen.len()).is_none_or(|c| c.0.is_whitespace() || matches!(c.0, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']'));
        let fits = |f: &&Formula| match end {
            Some(_) => f.display == double && closes && f.name.ends_with(&inside),
            None => p[p.len() - 1].1 + 1 == bottom && inside.len() > 1 && f.name.contains(&inside),
        };
        let k = starts.partition_point(|&s| s < (n, from));
        let before = if end.is_some() { known.before(&whole[k..], fits) } else { None };
        if let Some(f) = before.or_else(|| known.after(&whole[..k], UNDER, fits)) {
            found.extend(place(f.tex.clone(), false, seen, (1, 0)));
        }
    }
    found.sort_by_key(|f| f.spans.first().map(|s| (s.row, s.from)));
    let dollars = rows.iter().any(|r| r.dollar);
    Page { top, bottom, found, whole, new, dollars }
}
