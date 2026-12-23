//! The formulas and replies in the logs that Claude Code keeps of its conversations.

use crate::util::quit;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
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
    places: HashMap<String, Option<usize>>,
    /// The neighbors of the formulas on the screen that are in no log, for example while a reply is being written
    previous: HashMap<String, Formula>,
    next: HashMap<String, Formula>,
}

impl Known {
    pub fn find(&self, name: &str) -> Option<Option<&Formula>> {
        self.places.get(name).map(|place| place.map(|k| &self.list[k]))
    }

    /// Add the formulas of a message in Markdown.
    fn add(&mut self, markdown: &str) {
        let math = r"(?s)\$\$(.+?)\$\$|(?<![\\$\w])\$(?=[^\s$])((?:\\.|[^$\\])+?)(?<!\s)\$(?![\w$])";
        let code = r"(?ms)^\s*(`{3,}|~{3,}).*?(?:^\s*\1|\z)|(`+)(?!`).+?(?<!`)\2(?!`)";
        for part in re!(code).find_iter(markdown).flatten().filter(|m| m.as_str().contains('$')) {
            for m in re!(math).captures_iter(part.as_str()).flatten() {
                self.places.entry(skeleton(m.get(1).or(m.get(2)).map_or("", |g| g.as_str()))).or_insert(None);
            }
        }
        let prose = sub!(code, markdown, "`");
        for m in re!(math).captures_iter(&prose).flatten() {
            let Some(tex) = m.get(1).or(m.get(2)) else { continue };
            let name = skeleton(tex.as_str());
            self.places.insert(name.clone(), Some(self.list.len()));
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

    /// Where these formulas follow each other in a conversation, the last time.
    fn position(&self, page: &[Formula]) -> Option<usize> {
        self.list.windows(page.len().max(1)).rposition(|w| w.iter().zip(page).all(|(a, b)| a.name == b.name))
    }

    /// The formula before those on the screen.
    pub fn before(&self, page: &[Formula]) -> Option<&Formula> {
        let first = page.first()?;
        let log = self.position(&page[..page.len().min(3)]).and_then(|k| self.list.get(k.checked_sub(1)?));
        log.or_else(|| self.previous.get(&first.name))
    }

    /// The formula after those on the screen.
    pub fn after(&self, page: &[Formula]) -> Option<&Formula> {
        let (last, some) = (page.last()?, &page[page.len().saturating_sub(3)..]);
        let log = self.position(some).and_then(|k| self.list.get(k + some.len()));
        log.or_else(|| self.next.get(&last.name))
    }
}

/// The logs of the conversations in this folder, oldest first.
fn conversations(here: &Path) -> Vec<PathBuf> {
    let name: String = here.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let folder = Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".claude/projects").join(name);
    let mut logs: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    logs.sort();
    logs.into_iter().map(|(_, path)| path).collect()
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

/// What was added to a file since position `at`, up to the last complete line.
fn news(path: &Path, at: &mut u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    if file.metadata().ok()?.len() <= *at {
        return None;
    }
    file.seek(SeekFrom::Start(*at)).ok()?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).ok()?;
    data.truncate(data.iter().rposition(|&b| b == b'\n').map_or(0, |k| k + 1));
    *at += data.len() as u64;
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// Read the logs in the background: first what is there, then each new message. `wake` is called after each addition.
pub fn watch(wake: impl Fn() + Send + 'static) -> Receiver<Vec<String>> {
    let (send, receive) = channel();
    let here = here();
    std::thread::spawn(move || {
        let mut read: HashMap<PathBuf, u64> = HashMap::new();
        loop {
            let mut texts = Vec::new();
            for log in conversations(&here) {
                let new = news(&log, read.entry(log.clone()).or_default()).unwrap_or_default();
                let lines = new.lines().filter(|l| l.contains('$') && l.contains("\"text\"") | l.contains("\"user\""));
                texts.extend(lines.filter_map(message).flat_map(|(_, texts)| texts).filter(|t| t.contains('$')));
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
    let Some(log) = conversations(&here).pop() else { quit(&format!("purrtex: no Claude Code conversation in {}", here.display())) };
    let mut turns = vec![Vec::new()];
    for (user, texts) in news(&log, &mut 0).unwrap_or_default().lines().filter_map(message) {
        if user {
            turns.push(Vec::new());
        } else if let Some(turn) = turns.last_mut() {
            turn.extend(texts);
        }
    }
    let mut found: Vec<String> = turns.iter().filter(|t| !t.is_empty()).map(|t| t.join("\n\n")).collect();
    if back == 0 || back > found.len() {
        quit(&format!("purrtex: this conversation has {} replies", found.len()));
    }
    found.swap_remove(found.len() - back)
}
