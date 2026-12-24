# purrtex

<img src="icon/icon.png" align="left" width="84" alt="The purrtex icon: a square root with the ears of a cat">

`purrtex` draws LaTeX in the terminals [Kitty](https://sw.kovidgoyal.net/kitty/) and [Ghostty](https://ghostty.org). It runs a program such as Claude Code or Codex CLI and draws each formula in the place where the program prints its source. It also shows Markdown files and typesets formulas at the zsh prompt. It is written in Rust and does not need LaTeX.

![Formulas drawn by purrtex in three Kitty windows and one Ghostty window (top right)](screenshots/claude-combined.png)

## Usage

```bash
purrtex claude                # Claude Code with typeset formulas
purrtex claude --resume       # arguments go to the program
purrtex codex --no-daemon     # Codex CLI with typeset formulas
purrtex PROGRAM               # any other program
purrtex notes.md              # a Markdown file
pbpaste | purrtex             # Markdown from the clipboard
purrtex --claude              # the last reply of Claude Code in this folder
purrtex --claude 2            # the reply before it
```

Codex CLI 0.180.0 converts ordinary LaTeX into terminal text. To keep the TeX available to `purrtex`, ask Codex to put each display equation on its own line, enclose it in double dollar signs, and wrap the whole expression in Markdown backticks. For example, the Markdown source of one such equation is `` `$$r_{\rm ph}=3GM/c^2$$` ``.

The left Kitty window shows Codex’s derivation of the Schwarzschild photon sphere and shadow, with the equations typeset by `purrtex`. The right windows show a Markdown note and the zsh prompt.

![Codex deriving the photon sphere and shadow in Kitty, beside the logistic-map note and two zsh formulas](screenshots/codex-kitty.png)

Claude Code often writes math as plain text, so ask it for LaTeX. To start it through `purrtex` every time, add this line to `~/.zshrc`:

```bash
alias claude='purrtex claude'
```

To typeset formulas at the zsh prompt, add `source ~/Documents/purrtex/purrtex.zsh` with the path of your copy. Then type LaTeX between dollar signs and press Enter:

```
$E = mc^2$                                 inline style
$$\int_0^\infty e^{-x^2}\,dx$$             display style
```

No quotes are needed. The line stays in the history as it was typed. Other commands, such as `echo $HOME`, are passed to zsh unchanged.

In Kitty, this line in `kitty.conf` shows the last reply of Claude Code over the current window when you press <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>M</kbd>, and any key closes it:

```
map cmd+shift+m launch --type=overlay --cwd=current --title "Claude's reply" zsh -c '~/.local/bin/purrtex --claude; read -sk1'
```

## Installation

`purrtex` needs Kitty, or Ghostty 1.4 or later, and, to build it, [Rust](https://www.rust-lang.org/tools/install) (`brew install rust`). If `bat` is installed, it colors the code blocks of Markdown files.

```bash
git clone https://github.com/subhodeeps/purrtex
cd purrtex
cargo install --path . --root ~/.local
```

This puts the program in `~/.local/bin`, which has to be in your `PATH`. It has been tested on macOS with Kitty 0.51.1 and Ghostty 1.4.0.

## Formulas in a running program

`purrtex` runs the program in a terminal of its own and keeps a copy of its screen. When a formula appears there, `purrtex` draws it over the source and moves the rest of the line to the left to close the gap. A displayed formula takes the rows of its source and the blank rows around it. If the formula does not fit, it is made smaller, down to 45% of its size.

Each picture is tied to a character cell, so it moves with the text and stays with it in the history. This works in both displays of Claude Code: in fullscreen, where Claude Code scrolls its own screen, and in the classic display, where it prints into the terminal and the terminal scrolls.

Claude Code removes some backslashes from LaTeX before it prints, for example the one in `\,`. For this reason `purrtex` reads the original text of the conversation from the log that Claude Code keeps in `~/.claude/projects`, or in the folder `projects` of `CLAUDE_CONFIG_DIR` if that variable is set.

Ctrl+Z, a change of the window size, SIGTERM and the exit status work as they do without `purrtex`. In another terminal, in tmux, or when the input or output is a file or a pipe, the program runs without `purrtex`.

## Supported input

* On the screen of a program: `$...$` and `$$...$$`. Prices such as $5, variables such as `$HOME` and the dollar signs of patterns such as `'s/ $//; s/x$//'` are not read as math.
* In Markdown also `\(...\)`, `\[...\]`, environments such as `align` without delimiters, and a code block with the language `math`. A `\tag` is printed after the equation.
* Headings, bold, italic, links, lists, quotations, tables and code blocks
* Local PNG pictures on a line of their own, `![](figure.png)`

[RaTeX](https://github.com/erweixin/RaTeX) typesets the formulas and knows most of the commands of [KaTeX](https://katex.org/docs/supported). It does not know `\sideset`, `\prescript` and `\intertext`, for example. A formula that cannot be typeset stays as source.

## Size and color of the math

Math is scaled until its lowercase letters are as tall as those of the text, as in [MathJax](https://docs.mathjax.org/en/v4.0/options/output/chtml.html). The x-height is 0.55 of the font size in JetBrains Mono and 0.43 in the fonts of KaTeX, so the scale is 1.28. The math is light gray, for a dark background. Two variables change this, for example in `~/.zshrc`:

```bash
export PURRTEX_FONT="1.32 1.02 0.55"   # line height, ascent and x-height of the terminal font, divided by its size
export PURRTEX_COLOR="#333333"         # dark gray, for a light background
```

## Limitations

* To the right of a drawn formula the text is moved, so a program that reads the mouse, such as Claude Code in fullscreen, selects other columns there than the ones you see.
* Programs that draw pictures themselves, such as `kitten icat`, have not been tested inside `purrtex`.
* If the size of the window changes while a program prints a lot of text, a part of it can be garbled.
* The formulas of a Markdown file do not rescale when the font size changes. Run `purrtex` again.

## Ghostty

![The same conversation in Kitty (left) and Ghostty (right)](screenshots/claude-compare.png)

Each layout is available for both CLIs.

| Layout | Claude Code | Codex CLI |
| --- | --- | --- |
| Kitty | [Screenshot](screenshots/claude-kitty.png) | [Screenshot](screenshots/codex-kitty.png) |
| Ghostty | [Screenshot](screenshots/claude-ghostty.png) | [Screenshot](screenshots/codex-ghostty.png) |
| Side by side | [Screenshot](screenshots/claude-compare.png) | [Screenshot](screenshots/codex-compare.png) |
| Combined desktop | [Screenshot](screenshots/claude-combined.png) | [Screenshot](screenshots/codex-combined.png) |

To reproduce the Kitty layout on macOS, use the script for the session you want to show. Both scripts use the wallpaper, demo note, and desktop helper in `~/dotfiles_macos`. Set `DOTFILES_MACOS` if your checkout is elsewhere.

```bash
python3 utils/screenshot-codex.py kitty CODEX_SESSION_ID
python3 utils/screenshot-claude.py kitty CLAUDE_SESSION_ID
```

Ghostty follows the [graphics protocol of Kitty](https://sw.kovidgoyal.net/kitty/graphics-protocol/) and can tie a picture to a character since version 1.4, so the formulas are drawn in the same way. There are two differences: Ghostty does not draw large text, so the main heading of a Markdown file has the normal size, and it has no counterpart to the shortcut for the last reply. In an older version the program runs without `purrtex`.

## Icon

<p align="center"><img src="icon/strip.png" width="600" alt="The purrtex icon and its four variants"></p>

`swift icons.swift` in the folder `icon` draws the icon and its variants.

## Tests

```bash
cargo test --release
SEEDS=5000 cargo test --release --test view     # more random documents
```

The tests run `purrtex` in a terminal without a window. One test compares this terminal with the engine of Kitty and is skipped if Kitty is not installed.

## Related projects

`purrtex` uses [RaTeX](https://github.com/erweixin/RaTeX) to typeset formulas, [vt100](https://github.com/doy/vt100-rust) for the copy of the screen and [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark) to read Markdown.

* [TFormula](https://github.com/mikewang817/TFormula) draws formulas over the output of a command-line agent. The idea to do this for Claude Code comes from there.
* [termtex](https://github.com/buun-ch/termtex) draws math in any text on stdin and ties each picture to the text. `purrtex` follows it in this.
* [latexrenderer](https://github.com/ArbitRandomUser/latexrenderer) draws LaTeX in Neovim.
* A [fork of glow](https://mil.ad/blog/2026/latex-in-markdown.html) draws displayed equations with an online renderer.
* [bookokrat](https://github.com/bugzmanov/bookokrat) shows PDF and EPUB files in the terminal.

## License

[MIT](LICENSE)

## Disclaimer

The author used Generative AI to write this program, its tests and this README. The program comes without any warranty.
