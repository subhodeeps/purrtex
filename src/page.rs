//! Shows Markdown with typeset formulas and pictures.

use crate::kitty;
use crate::math::{typeset, Picture};
use crate::util::{pipe, plain, Cells, Terminal};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::collections::VecDeque;
use std::mem::take;
use std::path::Path;
use std::process::Command;
use unicode_width::UnicodeWidthStr;

const OFF: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const ITALIC: &str = "\x1b[3m";
const STRUCK: &str = "\x1b[9m";
const CODE: &str = "\x1b[36m";
const HEAD: &str = "\x1b[1;35m";
const BAR: &str = "\x1b[2m│\x1b[0m "; // beside a quotation
const WIDEST: usize = 100; // columns of text
const INDENT: &str = "  "; // of code and displayed formulas

/// Text that stays together, with its width in cells and the empty rows that its formulas need around it
#[derive(Default)]
struct Word {
    text: String,
    width: usize,
    above: usize,
    below: usize,
}

impl Word {
    fn new(text: String, width: usize) -> Word {
        Word { text, width, ..Word::default() }
    }

    fn add(&mut self, other: Word) {
        self.text += &other.text;
        self.width += other.width;
        (self.above, self.below) = (self.above.max(other.above), self.below.max(other.below));
    }

    /// Words with a space between them
    fn join(words: impl IntoIterator<Item = Word>) -> Word {
        let mut all = Word::default();
        for (k, word) in words.into_iter().enumerate() {
            if k > 0 {
                all.add(Word::new(" ".into(), 1));
            }
            all.add(word);
        }
        all
    }
}

struct Page<'a> {
    cells: Cells,
    base: &'a Path,
    /// Whether the terminal shows pictures
    draw: bool,
    /// Whether the main heading can have the double size
    large: bool,
    out: String,
    /// The words of the current paragraph, and whether the next text belongs to the last of them
    words: Vec<Word>,
    joined: bool,
    /// The styles in use: the codes that begin and end each
    styles: Vec<(String, &'static str)>,
    /// What stands before each line in quotations and lists, and before the next line if it has a mark
    margin: Vec<String>,
    lead: Option<String>,
    /// The number of the next item of each list, and whether an item is the first
    lists: Vec<Option<u64>>,
    first: bool,
    /// Whether a displayed formula was the last thing in this paragraph
    apart: bool,
    /// The language and the text of a block of code
    code: Option<(String, String)>,
    table: Vec<Vec<Word>>,
    align: Vec<Alignment>,
    /// The file of a picture
    picture: String,
    /// The formulas that come next, or None for those with an error
    formulas: VecDeque<Option<Picture>>,
}

/// Typeset the formulas of a text on all cores, in their order.
fn formulas(events: &[Event], cells: Cells) -> VecDeque<Option<Picture>> {
    let math = events.iter().filter_map(|event| match event {
        Event::InlineMath(tex) => Some((tex.as_ref(), false)),
        Event::DisplayMath(tex) => Some((tex.as_ref(), true)),
        _ => None,
    });
    let math: Vec<(&str, bool)> = math.collect();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        let work = |part: &[(&str, bool)]| part.iter().map(|&(tex, display)| typeset(tex, display, cells)).collect::<Vec<_>>();
        let parts: Vec<_> = math.chunks(math.len().div_ceil(cores).max(4)).map(|part| scope.spawn(move || work(part))).collect();
        parts.into_iter().flat_map(|part| part.join().unwrap_or_default()).collect()
    })
}

/// Lay out Markdown whose pictures are in the folder `base`. In another terminal formulas stay as source.
pub fn layout(markdown: &str, base: &Path, cells: Cells, terminal: Terminal) -> String {
    let draw = terminal != Terminal::Other;
    let text: String = markdown.chars().filter(|&c| (!c.is_control() || matches!(c, '\n' | '\t')) && c != kitty::ANCHOR).collect();
    let mut page = Page {
        cells,
        base,
        draw,
        large: terminal == Terminal::Kitty,
        out: String::new(),
        words: Vec::new(),
        joined: false,
        styles: Vec::new(),
        margin: Vec::new(),
        lead: None,
        lists: Vec::new(),
        first: true,
        apart: false,
        code: None,
        table: Vec::new(),
        align: Vec::new(),
        picture: String::new(),
        formulas: VecDeque::new(),
    };
    let options = Options::ENABLE_MATH | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let text = dollars(&text);
    let events: Vec<Event> = Parser::new_ext(&text, options).collect();
    if draw {
        page.formulas = formulas(&events, Cells { cols: page.room(), ..cells });
    }
    events.into_iter().for_each(|event| page.event(event));
    page.out + "\n"
}

/// Put math that has other delimiters between dollar signs.
fn dollars(markdown: &str) -> String {
    let math = concat!(
        r"(?ms)^[ \t>]*(?P<fence>`{3,}|~{3,}).*?(?:^[ \t>]*(?P=fence)|\z)|(?P<tick>`+)(?!`).+?(?<!`)(?P=tick)(?!`)|\$\$.+?\$\$", // stays
        r"|\\\[(?P<d>.+?)\\\]|(?P<e>\\begin\{(?P<n>(?:equation|align|alignat|flalign|gather|multline|eqnarray)\*?)\}.+?\\end\{(?P=n)\})",
        r"|\\\((?P<i>.+?)\\\)"
    );
    sub!(math, markdown, |m: &fancy_regex::Captures<str>| match (m.name("d").or(m.name("e")), m.name("i")) {
        (Some(tex), _) => format!("$${}$$", tex.as_str()),
        (_, Some(tex)) => format!("${}$", tex.as_str().trim()),
        _ => m[0].to_string(),
    })
}

/// Color a block of code with bat, if it is installed.
fn highlight(language: &str, code: &str) -> String {
    let language = if language.is_empty() { "txt" } else { language };
    let mut bat = Command::new("bat");
    bat.args(["--style=plain", "--color=always", "--paging=never", "-l", language]);
    pipe(&mut bat, code).unwrap_or_else(|| code.to_string())
}

impl Page<'_> {
    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some((_, code)) => *code += &text,
                None => self.text(&text),
            },
            Event::Code(text) => {
                self.styles.push((CODE.into(), OFF));
                self.text(&text);
                self.styles.pop();
            }
            Event::InlineMath(tex) => self.inline(&tex),
            Event::DisplayMath(tex) => {
                let picture = self.formulas.pop_front().flatten();
                self.display(&tex, picture);
            }
            Event::SoftBreak => self.joined = false,
            Event::HardBreak => self.flow(),
            Event::InlineHtml(tag) if tag.starts_with("<br") => self.flow(),
            Event::Rule => {
                self.gap();
                let line = "─".repeat(self.room());
                self.put(Word::new(format!("{DIM}{line}{OFF}"), 1));
            }
            Event::TaskListMarker(done) => self.text(if done { "☑ " } else { "☐ " }),
            _ => {} // HTML
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {
                if self.lead.is_none() || !self.first {
                    self.gap();
                }
            }
            Tag::Heading { .. } => {
                self.gap();
                self.styles.push((HEAD.into(), OFF));
            }
            Tag::BlockQuote(_) => {
                self.gap();
                self.margin.push(BAR.into());
                (self.lead, self.first) = (Some(self.margin.concat()), true);
            }
            Tag::CodeBlock(kind) => {
                self.gap();
                let language = if let CodeBlockKind::Fenced(name) = kind { name.split([' ', ',']).next().unwrap_or_default().to_string() } else { String::new() };
                self.code = Some((language, String::new()));
            }
            Tag::List(number) => {
                if self.lists.is_empty() {
                    self.gap();
                } else {
                    self.flow(); // the text of the item around it
                }
                self.lists.push(number);
                self.first = true;
            }
            Tag::Item => {
                let mark = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".into(),
                };
                self.lead = Some(self.margin.concat() + &mark);
                self.margin.push(" ".repeat(mark.width()));
            }
            Tag::Table(align) => {
                self.gap();
                self.align = align;
            }
            Tag::TableHead => {
                self.table.push(Vec::new());
                self.styles.push((BOLD.into(), OFF));
            }
            Tag::TableRow => self.table.push(Vec::new()),
            Tag::Emphasis => self.styles.push((ITALIC.into(), OFF)),
            Tag::Strong => self.styles.push((BOLD.into(), OFF)),
            Tag::Strikethrough => self.styles.push((STRUCK.into(), OFF)),
            Tag::Link { dest_url, .. } => self.styles.push((format!("\x1b]8;;{dest_url}\x1b\\"), "\x1b]8;;\x1b\\")),
            Tag::Image { dest_url, .. } => {
                self.flow();
                self.picture = dest_url.to_string();
                self.styles.push((DIM.into(), OFF));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flow(),
            TagEnd::Heading(level) => {
                self.styles.pop();
                let title = Word::join(take(&mut self.words));
                // Kitty can show text in double size, but no formula
                if level == HeadingLevel::H1 && self.large && 2 * title.width < self.room() && !title.text.contains(kitty::ANCHOR) {
                    self.put(Word { text: format!("{HEAD}\x1b]66;s=2;{}\x1b\\{OFF}", plain(&title.text)), below: 1, ..title });
                } else {
                    self.words.push(title);
                    self.flow();
                }
            }
            TagEnd::BlockQuote(_) => {
                self.margin.pop();
                self.lead = None;
            }
            TagEnd::CodeBlock => {
                let (language, code) = self.code.take().unwrap_or_default();
                if language == "math" {
                    let picture = typeset(&code, true, Cells { cols: self.room(), ..self.cells }).filter(|_| self.draw);
                    return self.display(&code, picture);
                }
                for line in highlight(&language, &code).lines() {
                    self.put(Word::new(format!("{INDENT}{line}"), 1));
                }
            }
            TagEnd::List(_) => {
                self.lists.pop();
                self.first = false;
            }
            TagEnd::Item => {
                self.flow();
                if self.lead.is_some() {
                    self.put(Word::default()); // an empty item
                }
                self.margin.pop();
                self.first = false;
            }
            TagEnd::TableCell => {
                let cell = Word::join(take(&mut self.words));
                self.joined = false;
                if let Some(row) = self.table.last_mut() {
                    row.push(cell);
                }
            }
            TagEnd::TableHead => drop(self.styles.pop()),
            TagEnd::Table => self.write_table(),
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => drop(self.styles.pop()),
            TagEnd::Image => {
                self.styles.pop();
                let path = take(&mut self.picture);
                let text = take(&mut self.words);
                if !self.show_picture(&path) {
                    self.words = text;
                    self.joined = true;
                }
            }
            _ => {}
        }
    }

    /// Columns for text
    fn room(&self) -> usize {
        let margin: usize = self.margin.iter().map(|m| if m == BAR { 2 } else { m.width() }).sum();
        self.cells.cols.saturating_sub(margin + 1).min(WIDEST)
    }

    /// An empty line before a block
    fn gap(&mut self) {
        self.apart = false;
        self.out += &(self.margin.concat() + "\n");
    }

    /// Add to the last word, or begin a new one after a space.
    fn push(&mut self, word: Word) {
        match self.words.last_mut().filter(|_| self.joined) {
            Some(last) => last.add(word),
            None => self.words.push(word),
        }
        self.joined = true;
    }

    fn text(&mut self, text: &str) {
        for part in text.split_inclusive([' ', '\t', '\n']) {
            let word = part.trim_end_matches([' ', '\t', '\n']);
            if !word.is_empty() {
                let begin: String = self.styles.iter().map(|s| s.0.as_str()).collect();
                let end: String = self.styles.iter().rev().map(|s| s.1).collect();
                self.push(Word::new(begin + word + &end, word.width()));
            }
            self.joined &= word.len() == part.len();
        }
    }

    fn inline(&mut self, tex: &str) {
        match self.formulas.pop_front().flatten() {
            Some(p) => self.push(Word { text: kitty::inline(&p) + &" ".repeat(p.cells - 1), width: p.cells, above: p.above, below: p.below }),
            None => self.push(Word::new(format!("{CODE}${tex}${OFF}"), tex.width() + 2)),
        }
    }

    fn display(&mut self, tex: &str, picture: Option<Picture>) {
        if self.apart || !self.words.is_empty() {
            self.flow();
            self.gap();
        }
        match picture {
            Some(p) => self.strips(&p.png, p.cols, p.rows),
            None => format!("$${}$$", tex.trim_end()).lines().for_each(|line| self.put(Word::new(format!("{INDENT}{CODE}{line}{OFF}"), 1))),
        }
        self.apart = true;
    }

    /// Write a picture on lines of its own.
    fn strips(&mut self, png: &[u8], cols: usize, rows: usize) {
        for strip in kitty::block(png, cols, rows) {
            self.put(Word::new(format!("{INDENT}{strip}"), 1));
        }
    }

    /// Show a picture, not wider than the text. False if there is none that Kitty can read.
    fn show_picture(&mut self, path: &str) -> bool {
        let Some(png) = std::fs::read(self.base.join(path)).ok().filter(|data| self.draw && data.starts_with(b"\x89PNG")) else { return false };
        let ((w, h), Cells { cw, ch, .. }) = (kitty::size(&png), self.cells);
        let cols = w.div_ceil(cw).clamp(1, self.room().saturating_sub(INDENT.len()).max(1));
        self.strips(&png, cols, (h * cols * cw).div_ceil(w.max(1) * ch).max(1));
        true
    }

    /// Write the words of a paragraph, broken into lines.
    fn flow(&mut self) {
        let words = take(&mut self.words);
        self.joined = false;
        if self.apart && !words.is_empty() {
            self.gap();
        }
        let mut line = Word::default();
        for word in words {
            if line.width > 0 && line.width + 1 + word.width > self.room() {
                self.put(take(&mut line));
            }
            line = if line.width > 0 { Word::join([line, word]) } else { word };
        }
        if line.width > 0 {
            self.put(line);
        }
    }

    /// Write one line.
    fn put(&mut self, line: Word) {
        let margin = self.margin.concat();
        let empty = margin.clone() + "\n";
        self.out += &empty.repeat(line.above);
        self.out += &(self.lead.take().unwrap_or(margin) + &line.text + "\n");
        self.out += &empty.repeat(line.below);
    }

    fn write_table(&mut self) {
        let table = take(&mut self.table);
        let columns = self.align.len();
        let widths: Vec<usize> = (0..columns).map(|k| table.iter().filter_map(|row| row.get(k)).map(|cell| cell.width).max().unwrap_or(0)).collect();
        for (n, row) in table.into_iter().enumerate() {
            let mut line = Word::default();
            for (k, cell) in row.into_iter().enumerate() {
                let space = widths[k] - cell.width;
                let before = match self.align[k] {
                    Alignment::Right => space,
                    Alignment::Center => space / 2,
                    _ => 0,
                };
                let after = space - before + if k + 1 < columns { 3 } else { 0 };
                line.add(Word::new(" ".repeat(before), before));
                line.add(cell);
                line.add(Word::new(" ".repeat(after), after));
            }
            self.put(line);
            if n == 0 {
                let rule = "─".repeat(widths.iter().sum::<usize>() + 3 * columns.saturating_sub(1));
                self.put(Word::new(format!("{DIM}{rule}{OFF}"), 1));
            }
        }
    }
}
