//! The formulas and replies in the logs that Claude Code keeps of its conversations.

use crate::util::quit;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, SystemTime};

/// A formula in a conversation
#[derive(Clone)]
pub struct Formula {
    /// What the Markdown of Claude Code leaves of it, see `skeleton`
    pub name: String,
    pub tex: String,
    pub display: bool,
}

/// Text without the characters that Markdown may take away, so that the screen and the log agree.
pub fn skeleton(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\\' | '*' | '_' | '~' | '`')).collect()
}

impl Formula {
    /// How many rows its source takes on a screen of this width, with its dollar signs.
    pub fn rows(&self, width: usize) -> usize {
        let shown = sub!(r"\\([!-/:-@\[-`{-~])", &format!("$${}$$", self.tex), "$1");
        let mut rows = 0;
        for line in shown.trim().lines() {
            rows += 1;
            let mut used = 0;
            for word in line.split(' ') {
                let n = word.chars().count();
                if used > 0 && used + n > width {
                    rows += 1;
                    used = 0;
                }
                used += n + 1;
            }
        }
        rows
    }
}

/// The formulas of all conversations in this folder, in their order
#[derive(Default)]
pub struct Known {
    list: Vec<Formula>,
    /// Where a formula is in the list, or None if it is an example in code
    names: HashMap<String, Option<usize>>,
    /// The neighbors of the formulas on the screen that are in no log, for example while a reply is being written
    previous: HashMap<String, Formula>,
    next: HashMap<String, Formula>,
}

impl Known {
    pub fn find(&self, name: &str) -> Option<Option<&Formula>> {
        self.names.get(name).map(|place| place.map(|k| &self.list[k]))
    }

    /// Add the formulas of a message in Markdown.
    fn add(&mut self, markdown: &str) {
        // a letter may follow LaTeX, as in $\mu$m, or a number, as in $n$th
        let math = r"(?s)\$\$(.+?)\$\$|(?<![\\$\w])\$(?=[^\s$])((?:\\.|[^$\\])+?)(?<!\s)\$(?!\$)(?:(?!\w)|(?=(?:s|st|nd|rd|th)\b)|(?<=\\[A-Za-z]{2}[^$]{0,200}\$))";
        let code = r"(?ms)^\s*(`{3,}|~{3,}).*?(?:^\s*\1|\z)|(`+)(?!`).+?(?<!`)\2(?!`)";
        for part in re!(code).find_iter(markdown).flatten().filter(|m| m.as_str().contains('$')) {
            for m in re!(math).captures_iter(part.as_str()).flatten() {
                self.names.entry(skeleton(m.get(1).or(m.get(2)).map_or("", |g| g.as_str()))).or_insert(None);
            }
        }
        let prose = sub!(code, markdown, "`");
        for m in re!(math).captures_iter(&prose).flatten() {
            let Some(tex) = m.get(1).or(m.get(2)) else { continue };
            let name = skeleton(tex.as_str());
            self.names.insert(name.clone(), Some(self.list.len()));
            self.list.push(Formula { name, tex: tex.as_str().to_string(), display: m.get(1).is_some() });
        }
    }

    pub fn extend(&mut self, new: &[String]) {
        new.iter().for_each(|text| self.add(text));
    }

    /// Remember which formulas follow each other on the screen.
    pub fn see(&mut self, page: &[Formula]) {
        for pair in page.windows(2) {
            self.next.insert(pair[0].name.clone(), pair[1].clone());
            self.previous.insert(pair[1].name.clone(), pair[0].clone());
        }
    }

    /// Where all or three of the formulas on the screen follow each other in a conversation, the last places first
    fn places<'a>(&'a self, page: &'a [Formula], first: bool) -> impl Iterator<Item = usize> + 'a {
        let some = page.len().min(3);
        let few = if first { &page[..some] } else { &page[page.len() - some..] };
        [page, few].into_iter().flat_map(move |part| {
            let same = move |w: &[Formula]| w.iter().zip(part).all(|(a, b)| a.name == b.name);
            let places = self.list.windows(part.len().max(1)).enumerate().rev().filter(move |(_, w)| same(w));
            places.map(move |(k, _)| if first { k } else { k + part.len() })
        })
    }

    /// The formula before those on the screen that agrees with what is visible of it.
    pub fn before(&self, page: &[Formula], fits: impl Fn(&&Formula) -> bool) -> Option<&Formula> {
        let first = page.first()?;
        let log = self.places(page, true).filter_map(|k| self.list.get(k.checked_sub(1)?)).find(&fits);
        log.or_else(|| self.previous.get(&first.name).filter(&fits))
    }

    /// The formula after those on the screen that agrees with what is visible of it. A label can hide some before it.
    pub fn after(&self, page: &[Formula], hidden: usize, fits: impl Fn(&&Formula) -> bool) -> Option<&Formula> {
        let last = page.last()?;
        let log = self.places(page, false).filter_map(|k| self.list.get(k..)?.iter().take(hidden + 1).find(&fits)).next();
        log.or_else(|| self.next.get(&last.name).filter(&fits))
    }
}

/// The folder in which Claude Code keeps its files
fn config() -> PathBuf {
    let get = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    get("CLAUDE_CONFIG_DIR").map_or_else(|| Path::new(&get("HOME").unwrap_or_default()).join(".claude"), PathBuf::from)
}

/// The logs of the conversations in this folder with their sizes, oldest first.
fn conversations(here: &Path) -> Vec<(PathBuf, u64)> {
    let name: String = here.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let folder = config().join("projects").join(name);
    let mut logs: Vec<(SystemTime, PathBuf, u64)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|entry| {
            let about = entry.metadata().ok()?;
            Some((about.modified().ok()?, entry.path(), about.len()))
        })
        .collect();
    logs.sort();
    logs.into_iter().map(|(_, path, size)| (path, size)).collect()
}

/// One line of a log: whether the user wrote it, and its texts. Other lines, such as tool calls, give None.
fn message(line: &str) -> Option<(bool, Vec<String>)> {
    let entry: Value = serde_json::from_str(line).ok()?;
    let user = match entry["type"].as_str()? {
        "user" => true,
        "assistant" => false,
        _ => return None,
    };
    if entry["isSidechain"] == true || entry["isMeta"] == true {
        return None;
    }
    let texts: Vec<String> = match &entry["message"]["content"] {
        Value::String(text) => vec![text.clone()],
        Value::Array(parts) => parts.iter().filter(|p| p["type"] == "text").filter_map(|p| Some(p["text"].as_str()?.to_string())).collect(),
        _ => Vec::new(),
    };
    (!texts.is_empty()).then_some((user, texts))
}

/// Read the complete lines that were added to a file since position `at`.
fn news(path: &Path, at: &mut u64, mut take: impl FnMut(&str)) {
    let Ok(mut file) = File::open(path) else { return };
    if file.metadata().is_ok_and(|m| m.len() <= *at) || file.seek(SeekFrom::Start(*at)).is_err() {
        return;
    }
    let (mut file, mut line) = (BufReader::with_capacity(1 << 16, file), Vec::new());
    while file.read_until(b'\n', &mut line).is_ok() && line.ends_with(b"\n") {
        *at += line.len() as u64;
        take(&String::from_utf8_lossy(&line));
        line.clear();
    }
}

/// Read the logs in the background: first what is there, then each new message. `wake` is called after each addition.
pub fn watch(wake: impl Fn() + Send + 'static) -> Receiver<Vec<String>> {
    let (send, receive) = channel();
    let here = here();
    std::thread::spawn(move || {
        let mut read: HashMap<PathBuf, u64> = HashMap::new();
        loop {
            let mut texts = Vec::new();
            for (log, size) in conversations(&here) {
                let at = read.entry(log.clone()).or_default();
                if size <= *at {
                    continue; // nothing new, so do not open it
                }
                news(&log, at, |line| {
                    if line.contains('$') && (line.contains("\"text\"") || line.contains("\"user\"")) {
                        texts.extend(message(line).into_iter().flat_map(|(_, texts)| texts).filter(|t| t.contains('$')));
                    }
                });
            }
            if !texts.is_empty() {
                if send.send(texts).is_err() {
                    return;
                }
                wake();
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
    receive
}

fn here() -> PathBuf {
    std::env::current_dir().unwrap_or_default()
}

/// The last reply in this folder (back = 1), or an earlier one.
pub fn reply(back: usize) -> String {
    let here = here();
    let Some((log, _)) = conversations(&here).pop() else { quit(&format!("purrtex: no Claude Code conversation in {}", here.display())) };
    let mut turns = vec![Vec::new()];
    news(&log, &mut 0, |line| match message(line) {
        Some((true, _)) => turns.push(Vec::new()),
        Some((false, texts)) => turns.last_mut().into_iter().for_each(|turn| turn.extend(texts.iter().cloned())),
        None => {}
    });
    let mut found: Vec<String> = turns.iter().filter(|t| !t.is_empty()).map(|t| t.join("\n\n")).collect();
    if back == 0 || back > found.len() {
        quit(&format!("purrtex: this conversation has {} replies", found.len()));
    }
    found.swap_remove(found.len() - back)
}
