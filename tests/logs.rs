//! The formulas and replies in the logs of Claude Code.

use purrtex::claude::{reply, skeleton, watch, Formula, Known};
use std::fs::{create_dir_all, OpenOptions};
use std::io::Write;
use std::time::Duration;

fn known(messages: &[&str]) -> Known {
    let mut known = Known::default();
    known.extend(&messages.iter().map(|m| m.to_string()).collect::<Vec<_>>());
    known
}

fn formula(tex: &str) -> Formula {
    Formula { name: skeleton(tex), tex: tex.to_string(), display: false }
}

/// A line of a log
fn line(kind: &str, content: serde_json::Value, more: &[(&str, bool)]) -> String {
    let mut entry = serde_json::json!({"type": kind, "message": {"role": kind, "content": content}});
    more.iter().for_each(|&(key, value)| entry[key] = value.into());
    entry.to_string() + "\n"
}

fn text(text: &str) -> serde_json::Value {
    serde_json::json!([{"type": "text", "text": text}])
}

#[test]
fn a_formula_is_found_by_what_markdown_leaves_of_it() {
    let known = known(&[r"$$\begin{aligned} a &= b \\ &= \{c\}\, d \end{aligned}$$ and $x_1 * y$"]);
    let find = |shown: &str| known.find(&skeleton(shown)).flatten().map(|f| f.tex.as_str());
    let exact = r"\begin{aligned} a &= b \\ &= \{c\}\, d \end{aligned}";
    assert_eq!(find("\\begin{aligned} a &= b \\\n   &= {c}, d \\end{aligned}"), Some(exact));
    assert_eq!(find("\\begin{aligned} a &= b \\ &= {c} d \\end{aligned}"), None);
    assert_eq!(find("x1  y"), Some("x_1 * y"));
}

#[test]
fn examples_in_code_are_no_formulas() {
    let known = known(&["write `$a$` or ``$b$``\n```tex\n$c$\n```\n~~~\n$$d$$\n~~~\nfor $e$. It costs \\$5 or $6 or $7."]);
    for name in ["a", "b", "c", "d"] {
        assert!(matches!(known.find(name), Some(None)), "{name}");
    }
    assert!(known.find("e").flatten().is_some());
    assert!(known.find("6 or ").is_none() && known.find("6or").is_none());
}

#[test]
fn letters_may_follow_a_formula() {
    let known = known(&[r"about $40\,\mu$as, the $n$th, but not $a$b"]);
    assert_eq!(["40,mu", "n", "a"].map(|name| known.find(name).flatten().is_some()), [true, true, false]);
}

#[test]
fn the_rows_of_a_source() {
    let block = Formula { display: true, ..formula("\na = b\n") };
    assert_eq!(block.rows(80), 3);
    assert_eq!(Formula { display: true, ..formula("aaaa bbbb cccc") }.rows(12), 2);
}

#[test]
fn neighbors_are_those_that_agree_with_the_screen() {
    let known = known(&["$a$ $b$ $c$ $d$", "$x$ $b$ $c$ $y$"]);
    let page = [formula("b"), formula("c")];
    let any = |_: &&Formula| true;
    assert_eq!(known.before(&page, any).unwrap().tex, "x", "the last place");
    assert_eq!(known.after(&page, 0, any).unwrap().tex, "y");
    assert_eq!(known.before(&page, |f| f.name == "a").unwrap().tex, "a");
    assert!(known.before(&page, |f| f.name == "q").is_none());
    assert!(known.before(&[], any).is_none() && known.after(&[], 0, any).is_none());
}

#[test]
fn neighbors_seen_on_the_screen() {
    let mut known = Known::default();
    known.see(&[formula("a"), formula("b"), formula("c")]);
    assert_eq!(known.before(&[formula("b")], |_| true).unwrap().tex, "a");
    assert_eq!(known.after(&[formula("b")], 0, |_| true).unwrap().tex, "c");
}

/// One test, because it changes the home and the current folder of this process
#[test]
fn logs_are_followed() {
    let home = std::env::temp_dir().join(format!("purrtex-logs-{}", std::process::id()));
    let here = home.join("my_work.d");
    create_dir_all(&here).unwrap();
    std::env::set_current_dir(&here).unwrap();
    let here = std::env::current_dir().unwrap(); // without links
    std::env::set_var("HOME", &home);
    std::env::remove_var("CLAUDE_CONFIG_DIR");
    let name: String = here.to_str().unwrap().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let folder = home.join(".claude/projects").join(name);
    create_dir_all(&folder).unwrap();
    let mut log = OpenOptions::new().create(true).append(true).open(folder.join("one.jsonl")).unwrap();
    let mut write = |text: &str| log.write_all(text.as_bytes()).unwrap();

    write("not JSON $a$\n");
    write(&line("user", "what is $q$?".into(), &[]));
    write(&line("assistant", text("first $a$"), &[]));
    write(&line("assistant", text("aside $s$"), &[("isSidechain", true)]));
    write(&line("user", text("hidden $m$"), &[("isMeta", true)]));
    write(&line("user", serde_json::json!([{"type": "tool_result", "content": "$t$"}]), &[]));
    write(&line("assistant", text("second"), &[]));
    write(&line("user", "again".into(), &[]));
    write(&line("assistant", text("third é $b$"), &[]));
    let (woken, wake) = std::sync::mpsc::channel();
    let news = watch(move || woken.send(()).unwrap());
    let next = || {
        wake.recv_timeout(Duration::from_secs(5)).unwrap();
        news.try_iter().flatten().collect::<Vec<String>>()
    };
    assert_eq!(next(), ["what is $q$?", "first $a$", "third é $b$"]);
    assert_eq!((reply(1).as_str(), reply(2).as_str()), ("third é $b$", "first $a$\n\nsecond"));

    // a line that is still being written
    let new = line("assistant", text("new $c$"), &[]);
    write(&new[..30]);
    std::thread::sleep(Duration::from_millis(600));
    assert!(news.try_recv().is_err());
    write(&new[30..]);
    assert_eq!(next(), ["new $c$"]);
    // another conversation
    std::fs::write(folder.join("two.jsonl"), line("assistant", text("other $d$"), &[])).unwrap();
    assert_eq!(next(), ["other $d$"]);
    // the same folder under another name
    std::fs::rename(home.join(".claude"), home.join("config")).unwrap();
    std::env::set_var("CLAUDE_CONFIG_DIR", home.join("config"));
    assert_eq!(reply(1), "other $d$");
    std::fs::remove_dir_all(&home).unwrap();
}
