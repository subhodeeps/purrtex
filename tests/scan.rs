//! Which text on a screen is LaTeX, where it is, and what is left alone.

mod common;
use common::parser;
use purrtex::claude::Known;
use purrtex::scan::{scan, Page};

const RULE: &str = "────────────────────────────────────────";

/// The formulas on the alternate screen with this text
fn page(text: &str, known: &Known) -> Page {
    let mut p = parser(40, 100);
    p.process(b"\x1b[?25l");
    p.process(text.replace('\n', "\r\n").as_bytes());
    scan(p.screen(), known, None)
}

fn known(messages: &[&str]) -> Known {
    let mut known = Known::default();
    known.extend(&messages.iter().map(|m| m.to_string()).collect::<Vec<_>>());
    known
}

/// Their sources
fn formulas(text: &str) -> Vec<String> {
    page(text, &Known::default()).found.into_iter().map(|f| f.tex).collect()
}

/// Their places: row, first column, end
fn places(text: &str, known: &Known) -> Vec<Vec<(usize, usize, usize)>> {
    page(text, known).found.iter().map(|f| f.spans.iter().map(|s| (s.row, s.from, s.to)).collect()).collect()
}

#[test]
fn formulas_in_a_sentence() {
    assert_eq!(formulas("the mass $M$ and the horizon $r_+ = 2M$."), ["M", "r_+ = 2M"]);
    assert_eq!(formulas("($x$), $y$; \"$z$\": $5$ to $6$"), ["x", "y", "z", "5", "6"]);
    assert_eq!(formulas(r"it costs $\$5$"), [r"\$5"]);
    assert_eq!(formulas("für $α$ und 漢字 $β$"), ["α", "β"]);
    assert_eq!(formulas(r"about $40\,\mu$as or $3\,\mu$m, the $n$th"), [r"40\,\mu", r"3\,\mu"]);
    assert_eq!(formulas(r"$|x| < 1$, $|\psi|^2$, $|\psi\rangle$, $|n>$, $|0\rangle\langle 0|$ and $\mu$(r)").len(), 6);
    assert_eq!(page("the $n$th of $n$, not $n$x", &known(&["the $n$th"])).found.len(), 2);
}

#[test]
fn a_formula_goes_on_with_a_minus_sign() {
    assert_eq!(formulas("so $\\beta = 1\n- \\alpha$, and"), ["\\beta = 1 - \\alpha"]);
    assert_eq!(formulas("$$V = -\\frac{2}{r^3}\n- \\frac{6M}{r^4}\n- 1$$"), ["V = -\\frac{2}{r^3} - \\frac{6M}{r^4} - 1"]);
    assert_eq!(formulas("- the mass $M$\n- the charge $Q$\n1. for $5\n2. or $x$"), ["M", "Q", "x"]);
    assert_eq!(formulas("- it costs $5\n- and 10$ more\n\n- $5\n- 10$\n\nso $r\n> 2M$"), [""; 0]);
    assert_eq!(page("so $r\n> 2M$", &known(&["so $r > 2M$"])).found.len(), 1, "known from the log");
    // the same at the edges of the screen
    let log = known(&["the mass $M$\n\n$$V = -\\frac{2}{r^3}\n- \\frac{6M}{r^4}\n- 1$$\n\nthe charge $Q$"]);
    let hidden = |text: &str| page(text, &log).found.iter().map(|f| f.hidden).collect::<Vec<_>>();
    assert_eq!(hidden("- \\frac{6M}{r^4}\n- 1$$\n\nthe charge $Q$").iter().filter(|h| h.0 > 0).count(), 1);
    assert_eq!(hidden(&format!("{}the mass $M$\n\n$$V = -\\frac{{2}}{{r^3}}\n- \\frac{{6M}}{{r^4}}", "\n".repeat(36))).iter().filter(|h| h.1 > 0).count(), 1);
}

#[test]
fn text_that_is_no_formula() {
    for text in [
        "it costs $5 or $10, not $15.",
        "$HOME and $PATH, $HOME/$USER",
        "export A=${a}${b} B=$(date)$(pwd)",
        r"\$5 and \$6",
        "US$5 and US$6, a$b$c",
        "$ ls\n$ cd src",
        "$the cost of this is$ large",
        "a $ b $ c",
        "$$",
        "$",
        "$x\n\ny$",
        "cost: $1,000-$2,000 per $100",
        "\"$a\" \"$b\" '$c'",
        "for f in $FILES; do echo $f; done",
        "awk '{print $1, $2}' | sort -k$3",
        "$1$2",
        r#"printf "$a\n$b\n""#,
        "sed 's/ $//; s/x$//' file",
        r"perl -pe 's/^\s+|\s+$//g; s/a$/b/'",
        "grep -vE '^$|^b$' file",
        "grep -E '[0-9]$|[a-z]$' file",
        "echo $?; x=$?",
        "A=$HOME/${USER} B=$HOME:$(pwd)",
    ] {
        assert_eq!(formulas(text), [""; 0], "{text}");
    }
}

#[test]
fn code_keeps_its_dollar_signs() {
    // Claude Code gives inline code a color, and a block of code or a selection a background
    assert_eq!(formulas("type \x1b[38;2;177;185;249m$x$\x1b[39m for $x$"), ["x"]);
    assert_eq!(formulas("type \x1b[48;5;237m$x$\x1b[49m for $y$"), ["y"]);
    // an example in a message is no formula, also where the screen has no color for it
    let known = known(&["type `$q$`, or\n```\n$w$\n```\nto get $x$"]);
    assert_eq!(page("$q$ $w$ $x$", &known).found.len(), 1);
}

#[test]
fn displayed_formulas() {
    let page = page("⏺ We find\n\n  $$\n  a = b\n  $$\n\n  $$c$$\n  and $$d$$ in a line\n  $$e$$\n  or\n  $$\n  f\n  $$\n  end", &Known::default());
    let found: Vec<_> = page.found.iter().map(|f| (f.tex.trim(), f.display, f.spans.len(), f.free)).collect();
    let (block, line) = (true, false);
    assert_eq!(found, [("a = b", block, 3, (true, true)), ("c", block, 1, (true, false)), ("d", line, 1, (false, false)), ("e", line, 1, (false, false)), ("f", block, 3, (false, false))]);
}

#[test]
fn a_formula_on_two_lines() {
    let text = format!("{} $\\alpha +\n\\beta$ here", "x".repeat(80));
    assert_eq!(places(&text, &Known::default()), [[(0, 81, 90), (1, 0, 6)]]);
    // the terminal breaks a line inside a word, and at a space
    assert_eq!(formulas(&format!("{}$\\Omega$ here", "x ".repeat(48))), ["\\Omega"]);
    assert_eq!(formulas(&format!("{}$\\pi r$ here", "x ".repeat(48))), ["\\pi r"]);
}

#[test]
fn the_exact_source_comes_from_the_log() {
    let exact = r"\begin{aligned} a &= b \\ c &= d,\, \{e\} \end{aligned}";
    let shown = r"$$\begin{aligned} a &= b \ c &= d,, {e} \end{aligned}$$"; // what its Markdown leaves
    assert_eq!(page(shown, &known(&[&format!("so\n$${exact}$$")])).found[0].tex, exact);
    assert_eq!(formulas(r"$$\begin{aligned} a &= b \ c &= d \end{aligned}$$"), [r"\begin{aligned} a &= b \\ c &= d \end{aligned}"]);
    // a sentence between two dollar signs is a formula if the log says so
    let prose = r"\text{for all the cases}";
    assert_eq!(page(&format!("${prose}$"), &known(&[&format!("${prose}$")])).found.len(), 1);
}

#[test]
fn tables() {
    let text = "┌──────┬───────┐\n│ $r_s$ │ $2M$ │\n├──────┼───────┤\n│ $a$ │ 5$ │\n└──────┴───────┘";
    let page = page(text, &Known::default());
    let found: Vec<_> = page.found.iter().map(|f| (f.tex.as_str(), f.spans[0].limit)).collect();
    assert_eq!(found, [("r_s", 8), ("2M", 15), ("a", 6)], "text moves only up to the border");
}

#[test]
fn the_input_is_left_alone() {
    let text = format!("\x1b[48;2;50;50;50m> $h$ \x1b[K\x1b[49m\n$a$\n\n{RULE}\n❯ $b$\n{RULE}\n  $c$");
    let page = page(&text, &Known::default());
    assert_eq!((page.top, page.bottom), (1, 2));
    assert_eq!(page.found.iter().map(|f| f.tex.as_str()).collect::<Vec<_>>(), ["h", "a"]);
}

#[test]
fn the_line_of_the_cursor_is_left_alone() {
    let mut p = parser(10, 40);
    p.process(b"$a$\r\n$b$");
    let texts = |main| scan(p.screen(), &Known::default(), main).found.into_iter().map(|f| f.tex).collect::<Vec<_>>();
    assert_eq!(texts(Some(0)), ["a"]);
    assert_eq!(texts(None), ["a"]);
    assert_eq!(texts(Some(1)), [""; 0], "rows that are done");
}

#[test]
fn formulas_that_an_edge_cuts() {
    let message = "one $a$\n\n$$\nx = 1 +\n2 + 3\n$$\n\ntwo $b$\n\n$$\ny = 4 +\n5\n$$\n\nend $c$";
    let known = known(&[message]);
    let rule = format!("\n\n{RULE}\n❯\n{RULE}");
    // the first lines are above the edge
    let cut = page(&format!("2 + 3\n$$\n\ntwo $b$\n\n$$\ny = 4 +\n5\n$$\n\nend $c${rule}"), &known);
    let found: Vec<_> = cut.found.iter().map(|f| (f.tex.trim(), f.hidden)).collect();
    assert_eq!(found, [("x = 1 +\n2 + 3", (2, 0)), ("b", (0, 0)), ("y = 4 +\n5", (0, 0)), ("c", (0, 0))]);
    // the last lines are below it
    let cut = page(&format!("one $a$\n\n$$\nx = 1 +\n2 + 3\n$$\n\ntwo $b$\n\n$$\ny = 4 +{rule}"), &known);
    let last = cut.found.last().unwrap();
    assert_eq!((last.tex.trim(), last.hidden), ("y = 4 +\n5", (0, 2)));
}

#[test]
fn a_label_before_a_formula_that_goes_on_below() {
    let text = "radius $3M$, because of the light rays. For M87 with $M=6.5$ and $D=16.8$ Mpc, this gives $\\theta_{\\rm sh}\\approx 40\\,\\mu$as. A ring of $42\\pm3\\,\\mu$as.";
    let label = "\x1b[48;2;50;50;50m Jump to bottom (click) \x1b[49m";
    let shown = format!("radius $3M$, because of the light rays. For M87\nwith {label}his gives $\\theta_{{\\rm\n\n{RULE}\n❯\n{RULE}");
    let found = page(&shown, &known(&[text])).found;
    assert_eq!(found.iter().map(|f| (f.tex.as_str(), f.hidden)).collect::<Vec<_>>(), [("3M", (0, 0)), (r"\theta_{\rm sh}\approx 40\,\mu", (0, 1))]);
}

#[test]
fn a_label_over_the_text() {
    let known = known(&["first $a$ and then $b + c + d + e$ here"]);
    let label = "\x1b[48;2;50;50;50m  Jump to bottom  \x1b[49m";
    let text = format!("first $a$ and then $b + c + \x1b[1;30H{label} here\n\n{RULE}\n❯\n{RULE}");
    let found = page(&text, &known).found;
    assert_eq!(found.last().unwrap().tex, "b + c + d + e");
}
