//! Typesetting: sizes, errors, and input that no one should write.

mod common;
use common::Random;
use purrtex::math::{fit, Fitted, Look, Room, LOOK};
use purrtex::util::Cells;

const CELLS: Cells = Cells { cols: 120, cw: 17, ch: 36 };

fn block(rows: usize) -> Room {
    Room { display: true, rows, free: (true, true) }
}

const LINE: Room = Room { display: false, rows: 3, free: (true, true) };

fn png_size(png: &[u8]) -> (usize, usize) {
    let number = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
    (number(16), number(20))
}

/// Which rows of pixels have ink, from the PNG
fn pixels(png: &[u8]) -> Vec<bool> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    data[..info.buffer_size()].chunks(info.line_size).map(|r| r.chunks(4).any(|p| p[3] > 40)).collect()
}

/// Which rows of the room have ink
fn ink(f: &Fitted, rows: usize) -> Vec<bool> {
    let drawn: Vec<bool> = pixels(&f.png).chunks(CELLS.ch).map(|r| r.contains(&true)).collect();
    (0..rows).map(|row| row.checked_sub(f.top).and_then(|k| drawn.get(k)).is_some_and(|&d| d)).collect()
}

#[test]
fn the_look_is_read_from_text() {
    assert_eq!(Look::read("", " "), Ok(LOOK));
    assert_eq!(Look::read("1.2 0.95 0.5", "#102aFF"), Ok(Look { line: 1.2, ascent: 0.95, xheight: 0.5, ink: [16, 42, 255] }));
    for (font, color) in [("1.2 0.9", ""), ("1.2 0.9 x", ""), ("0.9 1.2 0.5", ""), ("0 0 0", ""), ("1 1 1 1", ""), ("nan 1 1", ""), ("", "#ccc"), ("", "+12345"), ("", "red")] {
        assert!(Look::read(font, color).is_err(), "{font:?} {color:?}");
    }
}

const FORMULAS: &[&str] = &[
    r"E = mc^2",
    r"ds^2 = -\left(1-\frac{2M}{r}\right)dt^2 + \left(1-\frac{2M}{r}\right)^{-1}dr^2 + r^2\,d\Omega^2",
    r"\begin{aligned} a &= b \\ &= \frac{c}{d} \end{aligned}",
    r"s = \begin{cases} 0 & \text{scalar}, \\ 1 & \text{electromagnetic} \end{cases}",
    r"\begin{pmatrix} g_{\phi\phi} & -g_{t\phi} \\ -g_{t\phi} & g_{tt} \end{pmatrix}",
    r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
    r"\sum_{n=0}^{\infty} x^n = \frac{1}{1-x}",
    r"\oint_{\partial\Sigma} \mathbf{B}\cdot d\boldsymbol{\ell} = \mu_0 I",
    r"\hat H\ket{\psi} = i\hbar\,\partial_t\ket{\psi}",
    r"\mathcal{L} = -\tfrac14 F_{\mu\nu}F^{\mu\nu} + \bar\psi(i\gamma^\mu D_\mu - m)\psi",
    r"R_{\mu\nu} - \tfrac12 R g_{\mu\nu} + \Lambda g_{\mu\nu} = 8\pi G\,T_{\mu\nu}",
    r"\lim_{x\to 0}\frac{\sin x}{x} = 1, \quad \det A = \prod_i \lambda_i",
    r"\underbrace{a+b}_{n} \overset{!}{=} \widetilde{xyz}",
    r"\mbox{text} + 50\% \label{eq:x}",
    r"\begin{equation} x = 1 \end{equation}",
    r"\begin{eqnarray} a &=& b \\ c &=& d \end{eqnarray}",
    r"\begin{multline} a + b \\ + c \end{multline}",
    r"a &= b \\ c &= d",
    r"α + β ≤ ∞",
];

#[test]
fn formulas_fill_their_cells_exactly() {
    for tex in FORMULAS {
        for room in [block(3), block(8), LINE] {
            let Some(f) = fit(tex, room, 110, CELLS) else {
                assert!(room == LINE || tex.contains("\\\\"), "not typeset: {tex}");
                continue;
            };
            assert_eq!(png_size(&f.png), (f.cols * CELLS.cw, f.rows * CELLS.ch), "{tex}");
            assert!(f.top + f.rows <= room.rows, "{tex}");
            let drawn = pixels(&f.png);
            assert!(drawn.contains(&true), "empty: {tex}");
            assert!(f.top == 0 || !drawn[0], "cut off at the top: {tex}");
            assert!(f.top + f.rows == room.rows || !drawn[drawn.len() - 1], "cut off at the bottom: {tex}");
        }
    }
}

#[test]
fn a_block_is_as_large_as_the_text_when_it_can() {
    let width = |rows, cols| fit(FORMULAS[1], block(rows), cols, CELLS).map(|f| f.cols);
    assert!(width(3, 110) < width(5, 110), "a fraction needs more than one line");
    assert_eq!(width(5, 110), width(9, 110), "more rows do not make it larger");
    assert!(width(9, 30).unwrap() <= 30);
    assert_eq!(width(9, 8), None, "too small to read");
}

#[test]
fn rows_that_are_not_free_stay_empty() {
    let tall = r"\frac{\frac{a}{b}}{\frac{c}{d}}";
    let f = fit(tall, Room { display: true, rows: 5, free: (false, false) }, 110, CELLS).unwrap();
    assert_eq!(ink(&f, 5), [false, true, true, true, false]);
}

#[test]
fn a_line_stays_in_its_row() {
    // only accents, indices and fractions reach a little into the next rows
    let f = fit("x + a", LINE, 110, CELLS).unwrap();
    assert_eq!((f.top, f.rows), (1, 1), "a picture of one row");
    assert_eq!(ink(&f, 3), [false, true, false]);
    assert_eq!(fit(r"\dfrac{a}{b}", LINE, 110, CELLS), fit(r"\frac{a}{b}", LINE, 110, CELLS), "no large fractions in a line");
}

#[test]
fn errors_give_nothing() {
    for tex in [r"\frac{a}", r"\left( a", r"\begin{aligned} a", "a^b^c", "}{", r"\unknowncommand{x}"] {
        assert!(fit(tex, block(3), 110, CELLS).is_none(), "{tex}");
    }
}

#[test]
fn monsters_do_no_harm() {
    let deep = |a: &str, b: &str, n: usize| a.repeat(n) + "x" + &b.repeat(n);
    for tex in [deep("{", "}", 50_000), deep(r"\sqrt{", "}", 5000), deep(r"\left(", r"\right)", 5000), deep(r"\begin{matrix}", r"\end{matrix}", 5000), "x".repeat(1_000_000), "x^{".repeat(3000)] {
        assert!(fit(&tex, block(3), 110, CELLS).is_none());
    }
    assert!(fit(&deep(r"\sqrt{", "}", 8), block(9), 110, CELLS).is_some());
}

#[test]
fn random_input_does_no_harm() {
    std::panic::set_hook(Box::new(|_| {}));
    let parts = [r"\frac", "{", "}", "^", "_", "x", r"\left", r"\right", "(", ")", "&", r"\\", r"\begin{matrix}", r"\end{matrix}", r"\sqrt", "[", "]", " ", r"\sum", "1", r"\text{a}", "$", "%", "é", "∑", "\\", "#", "~"];
    let mut random = Random(1);
    for _ in 0..3000 {
        let tex: String = (0..1 + random.below(14)).map(|_| parts[random.below(parts.len())]).collect();
        if let Some(f) = fit(&tex, block(3), 40, CELLS) {
            assert_eq!(png_size(&f.png), (f.cols * CELLS.cw, f.rows * CELLS.ch), "{tex}");
        }
    }
}
