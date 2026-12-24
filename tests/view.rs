//! The screen of a program with pictures: what is shown, what stays, and that nothing else changes.

mod common;
use common::{find, size, Picture, Random, Session};
use fancy_regex::Regex;
use purrtex::view::View;

const TEXT: &[&str] = &[
    "",
    "plain text without a formula",
    "\x1b[1mbold\x1b[m and \x1b[38;5;203mred\x1b[m text, 漢字, naïve",
    "it costs $5 or $10",
    "the mass $M$ sets the scale, as in $\\frac{GM}{c^2}$, and more text",
    "$x$ first, and last $y$",
    "\x1b[48;5;237mon a background $r_+ = 2M$ too\x1b[m",
    "a long line that the terminal wraps: aaaaaaaaaaaaaaaaaaa $E = mc^2$ bbbbbbbbbbbbbbbbbbbbbbbbbb and $\\Omega$ at its end",
    "│ $r_s$    │ $2GM/c^2$ │",
    "a line that wraps in its formula: aaaaaaaaaaaaaa $\\sin\\alpha = \\frac{a}{b}$, bbbbbbbb, or in $\\beta = 1 - \\alpha$.",
    "$$a = b$$",
    "\r\n$$\r\nE = \\frac{p^2}{2m}\r\n$$\r\n",
    "\r\n$$\r\n\\begin{aligned} a &= b \\\\\r\n&= c \\\\\r\n&= d \\end{aligned}\r\n$$\r\n",
];

/// The end of a row at which the terminal broke a line
const BREAK: char = '\u{1}';

/// A text without what matches a pattern, and the lines of each match, which stay as empty lines
fn remove(pattern: &str, text: &str) -> (String, Vec<(usize, usize)>) {
    let (mut left, mut at, mut found) = (String::new(), 0, Vec::new());
    for m in Regex::new(pattern).unwrap().find_iter(text).flatten() {
        left += &text[at..m.start()];
        let (first, lines) = (left.matches(['\n', BREAK]).count(), m.as_str().matches(['\n', BREAK]).count());
        left += &"\n".repeat(lines);
        found.push((first, first + lines));
        at = m.end();
    }
    (left + &text[at..], found)
}

/// The rows of a document as they should be, without spaces, because gaps are closed; and the rows of its formulas
fn expected(text: &str) -> (Vec<String>, Vec<(usize, usize)>) {
    let (text, _) = remove(r"\x1b\[[\d;]*m", text);
    let (text, mut found) = remove(r"(?s)\$\$.+?\$\$", &text);
    let (text, more) = remove(r"(?<!\w)\$(?=\S)[^$]+?(?<!\s)\$(?!\w)", &text);
    found.extend(more);
    (text.split(['\n', BREAK]).map(|row| row.replace(' ', "")).collect(), found)
}

/// The same with the lines of each formula put together, because the end of a word can move to another one of them
fn joined(rows: &[String], formulas: &[(usize, usize)]) -> Vec<String> {
    let mut first: Vec<usize> = (0..rows.len()).collect();
    let mut formulas = formulas.to_vec();
    formulas.sort();
    for (from, to) in formulas {
        let start = first[from];
        first[from + 1..=to].fill(start);
    }
    let mut out = vec![String::new(); rows.len()];
    for (row, k) in rows.iter().zip(first) {
        out[k] += &row.replace(' ', "");
    }
    out
}

/// Whether a picture lies on these rows
fn is_drawn(pictures: &[Picture], (first, last): (usize, usize)) -> bool {
    pictures.iter().any(|p| (first as isize..=last as isize).contains(&p.line))
}

fn document(random: &mut Random, lines: usize) -> String {
    (0..lines).map(|_| TEXT[random.below(TEXT.len())].to_string() + "\r\n").collect::<String>() + "the end\r\n"
}

#[test]
fn output_without_formulas_is_unchanged() {
    let mut view = View::new(size(24, 80), (1, 1));
    for data in ["text\r\n", "\x1b[31mred\x1b[m 漢字\r\n", "it costs $5\r\n", "$HOME\r\n", "\x1b[?1049h\x1b[2J\x1b[5;5Hhi", "\x1b[?2026h\x1b[Ha\x1b[?2026l", "\x1b[?1049l", "\x1b]0;$a$\x07", "\x1b_Gi=1,a=q;AA\x1b\\", "$ "] {
        assert_eq!(String::from_utf8(view.feed(data.as_bytes())).unwrap(), data);
    }
    let large = "0123456789 no formula here\r\n".repeat(100_000);
    assert!(view.feed(large.as_bytes()) == large.as_bytes());
}

#[test]
fn formulas_become_pictures() {
    let mut s = Session::new(24, 80);
    s.write("the mass $M$ is\r\n\r\n$$\r\nE = \\frac{p^2}{2m}\r\n$$\r\n\r\nend\r\n");
    let pictures = s.pictures();
    let inline = pictures[0];
    assert_eq!((inline.row, inline.col, inline.rows), (0, 9, 1), "only its line, because it does not reach into the next ones");
    assert_eq!(s.rows()[0], format!("the mass {} is", " ".repeat(inline.cols)), "the text follows the picture");
    let block = &pictures[1..];
    let same = |k: isize| Picture { row: 2 + k, col: 4, cols: block[0].cols, rows: 1, line: 2 + k };
    assert_eq!(block, (0..3).map(same).collect::<Vec<_>>(), "one strip for each row that has a part of it");
    s.check_cursor();
}

#[test]
fn the_end_of_a_word_goes_with_a_broken_formula() {
    let drawn = |start: &str, end: &str| {
        let mut s = Session::new(24, 50);
        s.write(format!("{start} $\\sin\\alpha = b\r\n+ \\sqrt{{f(r)}}/r${end}\r\nnext\r\n"));
        let (rows, pictures) = (s.rows(), s.pictures());
        let behind = pictures[0].col + pictures[0].cols;
        assert_eq!((pictures[0].row, rows[2].as_str()), (-1, "next"), "on the first line");
        (rows[0].get(behind..).unwrap_or("").to_string(), rows[1].clone(), s)
    };
    for (end, first, second) in [
        (". The edge", ".", "The edge"),
        (" and more", "", "and more"),
        ("as). The edge", "as).", "The edge"),
        ("。漢字 more", "。漢字", "more"),
        (".", ".", ""),
        ("", "", ""),
    ] {
        let (a, b, _) = drawn("in this frame", end);
        assert_eq!((a.as_str(), b.as_str()), (first, second), "behind it: {end:?}");
    }
    let (a, b, mut s) = drawn("in this frame", ", $y$ too");
    assert_eq!((a.as_str(), b.trim_start(), s.pictures()[1].col), (",", "too", 0), "another formula follows");
    let (a, b, _) = drawn("the first line has no space left", "-dimensional space");
    assert_eq!((a.as_str(), b.as_str()), ("", "-dimensional space"));
    let mut narrow = Session::new(24, 50);
    narrow.write("a formula that has to shrink $\\sin\\alpha = x + y\r\n+ z + \\beta + w$. The edge\r\nnext\r\n");
    let (row, p) = (narrow.rows()[0].clone(), narrow.pictures()[0]);
    assert_eq!((row.chars().nth(p.col + p.cols), narrow.rows()[1].as_str()), (Some('.'), "The edge"), "{p:?}");
    let (_, _, s) = drawn("in this frame", "\x1b[1;31m!\x1b[m Red");
    let screen = s.terminal.screen.screen();
    let mark = (0..50).filter_map(|col| screen.cell(0, col)).find(|c| c.contents() == "!").unwrap();
    assert_eq!((mark.fgcolor(), mark.bold()), (vt100::Color::Idx(1), true), "it keeps its color");
}

#[test]
fn a_period_leaves_with_its_formula() {
    let mut s = Session::new(6, 50);
    let lines = ["in this frame $\\sin\\alpha = b", "+ \\sqrt{f(r)}/r$. The edge", "", "with $y$", "", "", "", ""].map(str::to_string);
    s.view.known.extend(&[lines[..4].join("\n")]);
    s.write("\x1b[?1049h");
    s.write(frame(&lines, 0, 6));
    assert_eq!(s.rows()[1], "The edge");
    s.write(frame(&lines, 1, 6));
    assert_eq!(s.rows()[0], "The edge", "below the edge of the screen");
}

#[test]
fn a_label_hides_the_beginning_of_a_formula() {
    let text = ["the mass $M$", "so $a$ and then $b + c + d + e$, but $x$ is", "+ 1 and $y$ or $z = 1", "+ 2$ end", ""];
    let row = |col: usize, count: usize, last: usize| {
        let mut s = Session::new(count as u16, 60);
        s.view.known.extend(&[text.join("\n")]);
        let lines = text.map(str::to_string);
        s.write("\x1b[?1049h");
        s.write(frame(&lines, 0, count).replace("\x1b[?2026l", &format!("\x1b[{count};{}H\x1b[48;5;237m{}\x1b[m\x1b[?2026l", col + 1, "#".repeat(last - col))));
        s.rows()[count - 1].clone()
    };
    let is = |shown: String, wanted: &str| assert_eq!(shown.split_whitespace().collect::<Vec<_>>().join(" "), wanted, "{shown}");
    is(row(12, 2, 24), "so and t ############ but is"); // $a$ and $x$ are drawn
    is(row(12, 2, 30), "so and t ##################but is"); // only its last dollar sign was visible
    is(row(6, 3, 17), "+ 1 an###########"); // $y$ is under it, and the next one goes on below the screen
    is(row(6, 3, 19), "+ 1 an############# 1"); // a single character can be anything
    is(row(1, 2, 3), "s## and then , but is"); // it covers the beginning of $a$
}

#[test]
fn a_formula_from_above_and_one_behind_it() {
    let mut s = Session::new(5, 60);
    let lines = ["in this frame $\\sin\\alpha = b", "+ \\sqrt{f(r)}/r$ and $y$ too", "", "", "", "", ""].map(str::to_string);
    s.view.known.extend(&[lines.join("\n")]);
    s.write("\x1b[?1049h");
    s.write(frame(&lines, 1, 5));
    let cols = s.pictures()[0].cols;
    assert_eq!(s.rows()[0], format!("and {} too", " ".repeat(cols)));
}

#[test]
fn errors_and_the_line_of_the_cursor_stay_as_source() {
    let mut s = Session::new(24, 80);
    s.write("an error $\\frac{a}$ here\r\n$x$ typed");
    assert_eq!((s.rows()[0].as_str(), s.rows()[1].as_str()), ("an error $\\frac{a}$ here", "$x$ typed"));
    s.write("\r\n");
    assert_eq!(s.pictures().len(), 1, "drawn when the cursor leaves the line");
}

#[test]
fn a_picture_goes_with_its_text() {
    let mut s = Session::new(24, 80);
    s.write("a $x$\r\nb $y$\r\nc\r\n");
    s.write("\x1b[1;1H\x1b[K\x1b[4;1H");
    assert_eq!((s.pictures().len(), s.rows()[0].as_str()), (1, ""), "an erased line");
    s.write("\x1b[1;1Ha $x$ again\x1b[4;1H");
    assert_eq!(s.pictures().len(), 2);
    s.write("\x1b[2;5H and more\x1b[4;1H");
    assert_eq!(s.rows()[1], s.plain.screen().rows(0, 80).nth(1).unwrap(), "no formula anymore, so its source is back");
    s.write("\x1b[2J\x1b[H$z$\r\n");
    assert_eq!(s.pictures().len(), 1, "after a cleared screen");
}

/// A random document on the main screen, in pieces of random size: the screen and the history must be right.
fn check_history(seed: u64) {
    let mut random = Random(seed);
    let (rows, cols) = (8 + random.below(30) as u16, 60 + random.below(60) as u16);
    let mut s = Session::new(rows, cols);
    let text = document(&mut random, 60);
    let mut rest = text.as_bytes();
    while !rest.is_empty() {
        let largest = [3, 40, 3000][seed as usize % 3];
        let (piece, more) = rest.split_at((1 + random.below(largest)).min(rest.len()));
        s.write(piece);
        rest = more;
    }
    s.check_cursor();
    // all rows, from the first in the history to the last on the screen
    s.plain.screen_mut().set_scrollback(usize::MAX);
    let depth = s.plain.screen().scrollback();
    let (mut plain, mut text, mut shown, mut pictures, mut back) = (Vec::new(), String::new(), Vec::new(), Vec::new(), depth);
    loop {
        s.plain.screen_mut().set_scrollback(back);
        let n = if back == 0 { rows.into() } else { back.min(rows.into()) };
        let top = plain.len() as isize;
        for (k, row) in common::rows(s.plain.screen()).into_iter().enumerate().take(n) {
            text += &row;
            let (screen, k) = (s.plain.screen(), k as u16);
            if screen.row_wrapped(k) && screen.cell(k, cols - 1).unwrap().contents() == " " {
                text.push(' ');
            }
            text.push(if screen.row_wrapped(k) { BREAK } else { '\n' });
            plain.push(row);
        }
        shown.extend(s.terminal.rows(back).drain(..n));
        pictures.extend(s.terminal.pictures(back).iter().map(|p| Picture { row: p.row + top, line: p.line + top, ..*p }));
        if back == 0 {
            break;
        }
        back -= n;
    }
    let (mut wanted, formulas) = expected(&text);
    wanted.truncate(shown.len());
    let wanted = joined(&wanted, &formulas);
    for (k, row) in joined(&shown, &formulas).iter().enumerate() {
        assert_eq!(*row, wanted[k], "seed {seed}, {rows}x{cols}, row {k} of {}: {}", plain.len(), plain[k]);
    }
    for f in formulas {
        assert!(is_drawn(&pictures, f), "seed {seed}, {rows}x{cols}, no picture in rows {f:?}: {}", plain[f.0]);
    }
}

/// SEEDS=5000 tests more documents.
#[test]
fn the_history_keeps_text_and_pictures() {
    let seeds: u64 = std::env::var("SEEDS").map_or(60, |n| n.parse().unwrap());
    let threads = std::thread::available_parallelism().unwrap().get() as u64;
    std::thread::scope(|scope| {
        for k in 1..=threads {
            scope.spawn(move || (k..=seeds).step_by(threads as usize).for_each(check_history));
        }
    });
}

/// A pager on the alternate screen that draws each frame anew
fn frame(lines: &[String], at: usize, rows: usize) -> String {
    let mut out = "\x1b[?2026h\x1b[?25l".to_string();
    for k in 0..rows {
        out += &format!("\x1b[{};1H\x1b[m{}\x1b[K", k + 1, lines.get(at + k).map_or("", |l| l));
    }
    out + "\x1b[?2026l"
}

#[test]
fn a_pager_scrolls() {
    let mut random = Random(5);
    let text = document(&mut random, 150);
    let lines: Vec<String> = text.split("\r\n").map(str::to_string).collect();
    let (wanted, formulas) = expected(&text.replace('\r', ""));
    for log in [true, false] {
        let mut s = Session::new(30, 130);
        s.write("before\r\n$x$ on the main screen\r\n\x1b[?1049h");
        if log {
            s.view.known.extend(std::slice::from_ref(&text));
        }
        let mut at = 0;
        for _ in 0..400 {
            at = (at + random.below(7)).saturating_sub(3) % (lines.len() - 40);
            s.write(frame(&lines, at, 30));
            let (shown, pictures) = (s.rows(), s.pictures());
            // without a log, a formula that an edge cuts can stay as it is
            let is_cut = |k: usize| formulas.iter().any(|f| (f.0 < at || f.1 >= at + 30) && f.0 <= k && k <= f.1);
            for k in (at..at + 30).filter(|&k| log || !is_cut(k)) {
                assert_eq!(shown[k - at].replace(' ', ""), wanted[k], "log {log}, line {at}, row {}: {}", k - at, lines[k]);
            }
            for f in formulas.iter().filter(|f| at <= f.0 && f.1 < at + 30) {
                assert!(is_drawn(&pictures, (f.0 - at, f.1 - at)), "log {log}, line {at}, no picture for {f:?}");
            }
            assert!(pictures.iter().all(|p| p.col + p.cols <= 130));
            s.check_cursor();
        }
        s.write("\x1b[?1049lafter\r\n");
        assert_eq!(s.terminal.images(true), 0, "nothing is left of the alternate screen");
        assert_eq!((s.rows()[0].as_str(), s.rows()[2].as_str(), s.pictures().len()), ("before", "after", 1));
    }
}

#[test]
fn pictures_do_not_pile_up() {
    let mut s = Session::new(30, 100);
    s.write("\x1b[?1049h");
    for k in 0..3000 {
        s.write(format!("\x1b[?2026h\x1b[?25l\x1b[H$x_{{{k}}}$ and $y$\x1b[K\x1b[?2026l"));
        assert_eq!(s.pictures().len(), 2);
    }
    assert!(s.terminal.images(true) < 900, "{}", s.terminal.images(true));
}

#[test]
fn the_history_survives_a_cleared_screen() {
    let mut s = Session::new(10, 80);
    s.write("the mass $M$ here\r\n".repeat(30));
    s.write("\x1b[H\x1b[2J"); // Ctrl+L in a shell
    assert_eq!(s.pictures(), []);
    s.write("plain\r\n");
    assert!(s.terminal.pictures(10).len() > 8, "still drawn in the history");
    s.write("\x1b[H\x1b[2J\x1b[3J"); // clear
    s.write("$x$\r\n");
    assert_eq!((s.pictures().len(), s.terminal.images(false)), (1, 2), "only its picture and its anchor are left");
}

#[test]
fn a_displayed_formula_keeps_all_its_rows() {
    let line = |k| match k % 5 {
        0 => format!("\r\n$$\r\n\\int_0^{{{k}}} \\frac{{x^2}}{{1 + x^2}}\\,dx\r\n$$\r\n\r\n"),
        _ => format!("{k:2} the mass $M_{{{k}}}$ and the horizon $r_+ = 2GM/c^2$\r\n"),
    };
    let text: String = (1..=40).map(line).collect::<String>() + "end\r\n";
    for (cols, rows, piece) in (40..72).flat_map(|c| [20, 30, 36].map(|r| (c, r, 64))).chain((40..72).map(|c| (c, 36, 1000))) {
        let mut s = Session::new(rows, cols);
        text.as_bytes().chunks(piece).for_each(|p| s.write(p));
        s.plain.screen_mut().set_scrollback(usize::MAX);
        let depth = s.plain.screen().scrollback();
        let mut lines = std::collections::BTreeSet::new();
        for back in (0..=depth).rev() {
            lines.extend(s.terminal.pictures(back).iter().filter(|p| p.col == 4).map(|p| p.line - back as isize));
        }
        let lines: Vec<isize> = lines.into_iter().collect();
        assert!(lines.len() == 8 * 3 && lines.chunks(3).all(|l| l[2] - l[0] == 2), "{rows}x{cols}, {piece} bytes at a time: {lines:?}");
    }
}

#[test]
fn a_long_history_loses_its_oldest_pictures() {
    let mut s = Session::new(24, 80);
    for k in 0..9000 {
        s.write(format!("the mass $M_{{{k}}}$ is\r\n"));
    }
    let images = s.terminal.images(false); // a picture and an anchor for each formula
    assert!((10_000..10_600).contains(&images), "{images} images");
    assert_eq!(s.terminal.pictures(4900).len(), 24, "the later ones stay");
}

#[test]
fn a_formula_used_again_outlives_its_first_place() {
    let mut s = Session::new(24, 80);
    for k in 0..6000 {
        s.write(format!("the mass $M_{{{}}}$ is\r\n", k % 7));
    }
    assert!(s.terminal.images(false) < 5400);
    assert_eq!((s.terminal.pictures(4900).len(), s.pictures().len()), (24, 23));
}

#[test]
fn the_window_changes() {
    let mut s = Session::new(30, 100);
    s.write("\x1b[?1049h\x1b[?25l\x1b[H$x$ and");
    let size = size(20, 60);
    s.view.resize(size);
    assert!(!s.view.is_lost(), "the alternate screen does not flow anew");
    s.terminal.screen.screen_mut().set_size(20.try_into().unwrap(), 60.try_into().unwrap());
    s.write("\x1b[2J\x1b[H$x$ again $y$");
    assert_eq!(s.pictures().len(), 2);
    s.write("\x1b[?1049l");
    assert!(s.view.is_lost(), "the main screen has");
    s.view.found((7, 1));
    s.terminal.write(b"\x1b[7;1H");
    s.write("$z$\r\nend");
    assert_eq!(s.pictures(), [Picture { row: 6, col: 0, cols: s.pictures()[0].cols, rows: 1, line: 6 }]);
}

#[test]
fn an_unfinished_frame_waits() {
    let mut s = Session::new(24, 80);
    let first = s.view.feed(b"\x1b[?2026h$x$ and\r\n");
    assert!(first.is_empty() && s.view.is_waiting());
    let shown = s.view.flush();
    assert_eq!(shown, b"\x1b[?2026h$x$ and\r\n", "shown as it is when it takes too long");
    s.terminal.write(&shown);
    let rest = s.view.feed(b"\r\n\x1b[?2026l");
    assert_eq!(rest.windows(8).filter(|w| w == b"\x1b[?2026l").count(), 1, "one frame, not two");
    s.terminal.write(&rest);
    assert_eq!(s.pictures().len(), 1);
}

#[test]
fn the_log_corrects_what_the_screen_lost() {
    let mut s = Session::new(24, 80);
    s.write("\r\n$$\\begin{aligned} a \\ b \\end{aligned}$$\r\n\r\n$\\frac{a}$\r\n");
    let before = s.pictures().len();
    s.view.known.extend(&["$$\\begin{aligned} a \\\\ b \\end{aligned}$$ and $\\frac\\{a\\}$".to_string()]);
    let out = s.view.frame();
    s.terminal.write(&out);
    assert!(before > 0 && find(&out, b"\x1b_G").is_some(), "drawn again");
    s.check_cursor();
}
