//! Markdown on a page: the layout of the text, and the pictures in it.

mod common;
use common::{Picture, Terminal, CELL};
use purrtex::page::layout;
use purrtex::util::{self, Cells};
use std::path::Path;

const COLS: u16 = 60;

fn cells() -> Cells {
    Cells { cols: COLS.into(), cw: CELL.0.into(), ch: CELL.1.into() }
}

/// The page in a terminal, without the empty line at its top and with the size of titles left out
fn page(markdown: &str) -> (Vec<String>, Vec<Picture>) {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files");
    let mut terminal = Terminal::new(80, COLS);
    let out = layout(markdown, Path::new(folder), cells(), util::Terminal::Kitty);
    terminal.write(out.replace('\n', "\r\n").as_bytes());
    let mut rows = terminal.rows(0);
    rows.truncate(rows.iter().rposition(|r| !r.is_empty()).map_or(0, |k| k + 1));
    (rows, terminal.pictures(0))
}

fn text(markdown: &str) -> String {
    page(markdown).0.join("\n")
}

#[test]
fn paragraphs_and_lists() {
    assert_eq!(text("one\ntwo\n\nthree  \nfour"), "\none two\n\nthree\nfour");
    assert_eq!(text("- a\n- b\n  1. c\n  2. d\n- e\n\nend"), "\n• a\n• b\n  1. c\n  2. d\n• e\n\nend");
    assert_eq!(text("9. a\n10. b\n\n    more"), "\n9. a\n\n10. b\n\n    more");
    assert_eq!(text("- [x] done\n- [ ] open"), "\n• ☑ done\n• ☐ open");
    assert_eq!(text("> quoted\n> text\n>\n> - item\n\nend"), "\n│ quoted text\n│\n│ • item\n\nend");
    let long = "word ".repeat(40);
    let rows = page(&format!("- {long}\n\n> {long}")).0;
    assert!(rows.iter().all(|r| r.chars().count() < COLS.into()), "{rows:?}");
    assert!(rows[2].starts_with("  word") && rows.last().unwrap().starts_with("│ word"), "lines stay in their list or quotation");
}

#[test]
fn styles_and_links() {
    let out = layout("**bold** *it* `code x` ~~no~~ [link](https://example.org)", Path::new("."), cells(), util::Terminal::Kitty);
    for part in ["\x1b[1mbold\x1b[0m ", "\x1b[3mit\x1b[0m", "\x1b[36mcode\x1b[0m \x1b[36mx\x1b[0m", "\x1b[9mno\x1b[0m", "\x1b]8;;https://example.org\x1b\\link\x1b]8;;\x1b\\"] {
        assert!(out.contains(part), "{part:?} is not in {out:?}");
    }
    assert!(layout("# A *title*", Path::new("."), cells(), util::Terminal::Kitty).contains("\x1b]66;s=2;A title\x1b\\"));
    let title = layout("# A *title*", Path::new("."), cells(), util::Terminal::Ghostty);
    assert!(!title.contains("\x1b]66") && title.contains("title"), "Ghostty does not draw large text");
    assert_eq!(text("## Section\ntext"), "\nSection\n\ntext");
    assert_eq!(text("a<br>b <kbd>K</kbd>"), "\na\nb K");
}

#[test]
fn nothing_in_a_file_reaches_the_terminal_as_a_command() {
    let out = layout("a\x1b]0;title\x07b \u{10eeee}\u{305} `\x1b[2J`", Path::new("."), cells(), util::Terminal::Kitty);
    assert!(!out.contains("\x1b]0") && !out.contains("\x1b[2J") && !out.contains('\x07') && !out.contains('\u{10eeee}'));
}

#[test]
fn code_stays_as_it_is() {
    let code = "  if a:\n      print(\"$x$\", '**b**')\n\n  end";
    assert_eq!(text(&format!("text\n\n```\n{code}\n```\n\n`$y$`")), format!("\ntext\n\n{}\n\n$y$", code.lines().map(|l| format!("  {l}").trim_end().to_string()).collect::<Vec<_>>().join("\n")));
}

#[test]
fn formulas() {
    let (rows, pictures) = page("the mass $M$, and\n$$E = \\frac{p^2}{2m}$$\nends.");
    let (inline, block) = (pictures[0], &pictures[1..]);
    assert_eq!((inline.row + inline.rows as isize > 1, inline.col), (true, 9));
    let cells = rows[1].find(", and").unwrap() - 9;
    assert!((inline.cols - 1..=inline.cols).contains(&cells), "a formula may reach a little into the next space");
    assert!(block.iter().enumerate().all(|(k, p)| (p.row, p.col, p.rows) == (3 + k as isize, 2, 1)), "{block:?}");
    assert_eq!(rows[3 + block.len() + 1], "ends.");
    assert_eq!(text("costs $5 or $10"), "\ncosts $5 or $10");
    assert_eq!(text("an error $\\frac{a}$ here\n\n$$\n\\frac{b}\n$$"), "\nan error $\\frac{a}$ here\n\n  $$\n  \\frac{b}$$");
}

#[test]
fn other_delimiters() {
    for source in ["\\[a = b\\]", "\\begin{align}a &= b\\end{align}", "```math\na = b\n```", "$$a = b$$", "> \\[a = b\\]"] {
        assert!(!page(source).1.is_empty() && !text(source).contains('='), "{source}");
    }
    assert_eq!(page("with \\(x\\) and \\(y\\)").1.len(), 2);
    assert_eq!(text("`\\(x\\)` and\n\n```\n\\[y\\]\n```"), "\n\\(x\\) and\n\n  \\[y\\]");
}

#[test]
fn tables() {
    let (rows, pictures) = page("| name | value |\n|---|--:|\n| $r_s$ | $2M$ |\n| long name | 1 |");
    assert_eq!((rows[1].as_str(), rows[4].as_str()), ("name        value", "long name       1"));
    assert_eq!(rows[2], "─".repeat(17));
    assert_eq!((pictures.len(), pictures[0].col), (2, 0), "aligned at the left");
    assert!((17..=18).contains(&(pictures[1].col + pictures[1].cols)), "aligned at the right");
}

#[test]
fn pictures() {
    let (rows, pictures) = page("before\n\n![a wave](wave.png)\n\nafter");
    assert!(pictures.len() > 1 && pictures.iter().all(|p| p.col == 2 && p.cols == pictures[0].cols), "{pictures:?}");
    assert_eq!(rows[3 + pictures.len() + 1], "after");
    assert_eq!(text("see ![a wave](missing.png)"), "\nsee\na wave");
}

#[test]
fn without_kitty_the_source_stays() {
    let out = layout("# Title\n\nthe mass $M$\n\n$$\na\n$$\n\n![a wave](wave.png)", Path::new("."), cells(), util::Terminal::Other);
    assert!(!out.contains("\x1b_G") && !out.contains("\x1b]66"));
    assert!(out.contains("$M$") && out.contains("$$") && out.contains("wave"));
}

#[test]
fn a_long_text() {
    let markdown = "the mass $M_{1}$ and\n\n$$x^2$$\n\n".repeat(300);
    let start = std::time::Instant::now();
    let out = layout(&markdown, Path::new("."), cells(), util::Terminal::Kitty);
    assert_eq!(out.matches("a=t,f=100").count(), 600);
    assert!(start.elapsed().as_secs() < 5);
}
