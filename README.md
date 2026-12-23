# purrtex

<p align="center"><img src="icon/icon.png" width="160" alt="The purrtex icon: a square root with the ears of a cat"></p>

`purrtex` draws LaTeX in the terminals [Kitty](https://sw.kovidgoyal.net/kitty/) and [Ghostty](https://ghostty.org). It runs a program such as Claude Code and draws each formula in the place where the program prints its source. It also shows Markdown files and typesets formulas at the zsh prompt. It is written in Rust and does not need LaTeX.

![Formulas drawn by purrtex in three Kitty windows and one Ghostty window (top right)](screenshots/combined.png)

## Usage

```bash
purrtex claude                # Claude Code with typeset formulas
purrtex claude --resume       # arguments go to the program
purrtex PROGRAM               # any other program
purrtex notes.md              # a Markdown file
pbpaste | purrtex             # Markdown from the clipboard
purrtex --claude              # the last reply of Claude Code in this folder
purrtex --claude 2            # the reply before it
```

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

Claude Code removes some backslashes from LaTeX before it prints, for example the one in `\,`. For this reason `purrtex` reads the original text of the conversation from the log that Claude Code keeps in `~/.claude/projects`.

Ctrl+Z, a change of the window size and the exit status work as they do without `purrtex`. In another terminal, in tmux, or when the input or output is a file or a pipe, the program runs without `purrtex`.

## Supported input

* On the screen of a program: `$...$` and `$$...$$`. Prices such as $5 and variables such as `$HOME` are not read as math.
* In Markdown also `\(...\)`, `\[...\]`, environments such as `align` without delimiters, and a code block with the language `math`. A `\tag` is printed after the equation.
* Headings, bold, italic, links, lists, quotations, tables and code blocks
* Local PNG pictures on a line of their own, `![](figure.png)`

[RaTeX](https://github.com/erweixin/RaTeX) typesets the formulas and knows most of the commands of [KaTeX](https://katex.org/docs/supported). It does not know `\sideset`, `\prescript` and `\intertext`, for example. A formula that cannot be typeset stays as source.

## Size and color of the math

Math is scaled until its lowercase letters are as tall as those of the text, as in [MathJax](https://docs.mathjax.org/en/v4.0/options/output/chtml.html). The x-height is 0.55 of the font size in JetBrains Mono and 0.43 in the fonts of KaTeX, so the scale is 1.28. For another terminal font, change `FONT_LINE`, `FONT_ASCENT` and `FONT_XHEIGHT` at the top of `src/math.rs`.

The math is light gray, for a dark background. The value is `INK` in the same file.

## Limitations

* To the right of a drawn formula the text is moved, so a program that reads the mouse, such as Claude Code in fullscreen, selects other columns there than the ones you see.
* Programs that draw pictures themselves, such as `kitten icat`, have not been tested inside `purrtex`.
* The formulas of a Markdown file do not rescale when the font size changes. Run `purrtex` again.

## Ghostty

![The same conversation in Kitty (left) and Ghostty (right)](screenshots/compare.png)

The folder [`screenshots`](screenshots) also has a picture of [Kitty alone](screenshots/kitty.png) and of [Ghostty alone](screenshots/ghostty.png).

Kitty is the terminal for which `purrtex` is written. Ghostty follows its [graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/) and can tie a picture to a character since version 1.4, so the formulas are drawn in the same way. There are two differences: Ghostty does not draw large text, so the main heading of a Markdown file has the normal size, and it has no counterpart to the shortcut for the last reply. In an older version the program runs without `purrtex`.

## Icon

<p align="center"><img src="icon/strip.png" width="480" alt="The purrtex icon and its three variants"></p>

The icon is a square root with the ears of a cat. Its face is made of `^` and `_`, the signs of LaTeX for superscripts and subscripts. `swift icons.swift` in the folder `icon` draws it and the variants.

## Tests

```bash
cargo test --release
SEEDS=5000 cargo test --release --test view     # more random documents
```

The tests run `purrtex` in a terminal without a window. One test compares this terminal with the engine of Kitty and is skipped if Kitty is not installed. Ghostty has been checked by eye, in its window.

## Related projects

`purrtex` uses [RaTeX](https://github.com/erweixin/RaTeX) to typeset formulas, [vt100](https://github.com/doy/vt100-rust) for the copy of the screen and [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark) to read Markdown.

* [TFormula](https://github.com/mikewang817/TFormula) draws formulas over the output of a command-line agent. The idea to do this for Claude Code comes from there.
* [termtex](https://github.com/buun-ch/termtex) draws math in any text on stdin and ties each picture to the text. `purrtex` follows it in this.
* [latexrenderer](https://github.com/ArbitRandomUser/latexrenderer) draws LaTeX in Neovim.
* A [fork of glow](https://mil.ad/blog/2026/latex-in-markdown.html) draws displayed equations with an online renderer.
* [bookokrat](https://github.com/bugzmanov/bookokrat) shows PDF and EPUB files in the terminal.

## Disclaimer

The author used Generative AI to write this program, its tests and this README. The program comes without any warranty.
