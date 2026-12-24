use purrtex::{claude, math, page, util, wrap};
use std::io::{IsTerminal, Read};
use std::path::Path;

const HELP: &str = "purrtex draws LaTeX in the terminals Kitty and Ghostty.

  purrtex PROGRAM [ARGUMENTS]   run a program and draw the formulas on its screen
  purrtex FILE.md ...           show Markdown files
  ... | purrtex                 show Markdown from another program
  purrtex --claude [N]          show the last reply of Claude Code in this folder, or the Nth from the end";

fn show(markdown: &str, base: &Path) {
    let text = page::layout(markdown, base, util::cells(), util::terminal());
    util::print(&if std::io::stdout().is_terminal() { text } else { util::plain(&text) });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_markdown = |name: &str| [".md", ".markdown"].iter().any(|end| name.to_lowercase().ends_with(end));
    if let Err(error) = math::look() {
        util::quit(&format!("purrtex: {error}"));
    }
    match args.first().map(String::as_str) {
        None if std::io::stdin().is_terminal() => util::quit(HELP),
        None => {
            let mut text = Vec::new();
            if let Err(error) = std::io::stdin().read_to_end(&mut text) {
                util::quit(&format!("purrtex: {error}"));
            }
            show(&String::from_utf8_lossy(&text), Path::new("."));
        }
        Some("-h" | "--help") => util::print(&format!("{HELP}\n")),
        Some("-V" | "--version") => util::print(concat!("purrtex ", env!("CARGO_PKG_VERSION"), "\n")),
        Some("--claude") => {
            let back = args.get(1).map_or(Ok(1), |n| n.parse());
            show(&claude::reply(back.unwrap_or(0)), Path::new("."));
        }
        Some(name) if is_markdown(name) => {
            for path in args.iter().map(Path::new) {
                match std::fs::read(path) {
                    Ok(text) => show(&String::from_utf8_lossy(&text), path.parent().unwrap_or(Path::new("."))),
                    Err(error) => util::quit(&format!("purrtex: {}: {error}", path.display())),
                }
            }
        }
        Some(_) => std::process::exit(wrap::wrap(&args)),
    }
}
