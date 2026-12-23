//! The terminal of these tests against the engine of Kitty itself. Skipped where Kitty is not installed.

mod common;
use common::{Random, Session, CELL};
use serde_json::{json, Value};
use std::process::Command;

/// What a session shows, from the first row of its history to the last of the screen
fn state(s: &mut Session) -> Value {
    s.plain.screen_mut().set_scrollback(usize::MAX);
    let depth = s.plain.screen().scrollback();
    s.plain.screen_mut().set_scrollback(0);
    let views = (0..=depth).step_by(7).map(|back| {
        let mut pictures: Vec<_> = s.terminal.pictures(back).iter().map(|p| (p.row, p.col, p.cols, p.rows)).collect();
        pictures.sort();
        json!({"back": back, "rows": s.terminal.rows(back), "pictures": pictures})
    });
    views.collect()
}

#[test]
fn kitty_shows_the_same() {
    let kitty = ["kitty", "/Applications/kitty.app/Contents/MacOS/kitty"];
    let Some(kitty) = kitty.into_iter().find(|k| Command::new(k).arg("--version").output().is_ok()) else {
        println!("skipped: no Kitty here");
        return;
    };
    let lines = ["text", "", "the mass $M$ and $\\frac{GM}{c^2}$, wide 漢字 $x$", "$$\r\nE = \\frac{p^2}{2m}\r\n$$", "\x1b[48;5;237mcolored $y$\x1b[m", "│ $r_s$ │ $2M$ │"];
    let mut random = Random(3);
    let mut sessions = Vec::new();
    for _ in 0..12 {
        let (rows, cols) = (10 + random.below(20) as u16, 60 + random.below(40) as u16);
        let mut s = Session::new(rows, cols);
        let (mut output, mut steps) = (Vec::new(), Vec::new());
        for step in 0..12 {
            let text: String = match step {
                // a pager, and back to the main screen
                7 | 8 => (0..rows).map(|k| format!("\x1b[{};1H\x1b[K{}", k + 1, lines[(usize::from(k) + step) % 3])).collect(),
                9 => "\x1b[?1049l".into(),
                10 => "\x1b[2J\x1b[Hcleared $z$\r\n\r\n".into(),
                _ => (0..1 + random.below(20)).map(|_| lines[random.below(lines.len())].to_string() + "\r\n").collect(),
            };
            let text = if step == 7 { "\x1b[?1049h\x1b[?25l".to_string() + &text } else { text };
            s.plain.process(text.as_bytes());
            let out = s.view.feed(text.as_bytes());
            s.terminal.write(&out);
            output.push(String::from_utf8(out).unwrap());
            steps.push(if (7..9).contains(&step) { json!([{"back": 0, "rows": s.rows(), "pictures": s.pictures().iter().map(|p| (p.row, p.col, p.cols, p.rows)).collect::<std::collections::BTreeSet<_>>()}]) } else { state(&mut s) });
        }
        sessions.push(json!({"size": [rows, cols], "output": output, "steps": steps}));
    }
    let file = std::env::temp_dir().join(format!("purrtex-kitty-{}.json", std::process::id()));
    std::fs::write(&file, json!({"cell": CELL, "sessions": sessions}).to_string()).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kitty.py");
    let result = Command::new(kitty).args(["+launch", script]).arg(&file).output().unwrap();
    std::fs::remove_file(&file).unwrap();
    let text = String::from_utf8_lossy(&result.stdout) + String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success() && text.contains("views agree"), "{text}");
    println!("{text}");
}
