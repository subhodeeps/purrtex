//! Pictures in Kitty's graphics protocol, tied to a character so that they move with the text.

use crate::math::Picture;
use crate::util::Screen;
use base64::{prelude::BASE64_STANDARD, Engine};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A number for a picture, from 1 to 2^24 - 1. It starts at a random place, so that windows and runs do not share numbers.
fn number() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if NEXT.load(Ordering::Relaxed) == 0 {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.subsec_nanos());
        NEXT.store(time ^ std::process::id() << 12 | 1, Ordering::Relaxed);
    }
    NEXT.fetch_add(1, Ordering::Relaxed) % 0xFFFFFF + 1
}

/// Send a picture without showing it. One to `keep` also gets an invisible place, so that it outlives a cleared screen.
pub fn upload(png: &[u8], keep: bool) -> (u32, String) {
    let (n, data) = (number(), BASE64_STANDARD.encode(png));
    let mut out = String::with_capacity(data.len() + data.len() / 100 + 100);
    for (k, part) in data.as_bytes().chunks(4096).enumerate() {
        let head = match (k, keep) {
            (0, true) => format!("a=T,U=1,c=1,r=1,f=100,i={n},q=2,"),
            (0, false) => format!("a=t,f=100,i={n},q=2,"),
            _ => String::new(),
        };
        let more = u8::from((k + 1) * 4096 < data.len());
        out += &format!("\x1b_G{head}m={more};{}\x1b\\", std::str::from_utf8(part).unwrap_or_default());
    }
    (n, out)
}

/// One character cell with placement k of a picture tied to it. The cell holds a transparent
/// pixel as a Unicode placeholder, and the picture is placed relative to it.
fn anchor(picture: u32, k: usize, place: &str) -> String {
    let n = number();
    let (r, g, b) = (n >> 16, n >> 8 & 255, n & 255);
    format!(
        "\x1b_Ga=T,U=1,i={n},p=1,f=32,s=1,v=1,c=1,r=1,q=2;AAAAAA==\x1b\\\x1b[38;2;{r};{g};{b}m\u{10eeee}\u{305}\u{305}\x1b[0m\
         \x1b_Ga=p,i={picture},p={k},P={n},Q=1,{place},q=2\x1b\\"
    )
}

/// A picture in a line of text, over the first of its cells.
pub fn inline(p: &Picture) -> String {
    let (n, data) = upload(&p.png, false);
    data + &anchor(n, 1, &format!("V=-{},c={},r={}", p.up, p.cols, p.rows))
}

/// A picture on lines of its own. Each line carries its strip, so it can scroll off the top line by line.
pub fn block(png: &[u8], cols: usize, rows: usize, indent: usize) -> String {
    let (w, h) = size(png);
    let (n, mut out) = upload(png, false);
    for k in 0..rows {
        let (y, end) = (k * h / rows, (k + 1) * h / rows);
        let strip = format!("x=0,y={y},w={w},h={},c={cols},r=1", (end - y).max(1));
        out += &format!("{:indent$}{}\n", "", anchor(n, k + 1, &strip));
    }
    out
}

/// Width and height of a PNG in pixels.
pub fn size(png: &[u8]) -> (usize, usize) {
    let number = |at| png.get(at..at + 4).map_or(1, |b: &[u8]| b.iter().fold(0, |n, &byte| n << 8 | usize::from(byte)));
    (number(16), number(20))
}

/// Show some rows of a picture at the cursor, or move it there. The text stays on top of it.
pub fn place(n: u32, k: usize, cols: usize, crop: (usize, usize), screen: Screen, on_color: bool) -> String {
    let (first, rows) = crop;
    let (y, w, h) = (first * screen.ch, cols * screen.cw, rows * screen.ch);
    let z = if on_color { -1 } else { i32::MIN / 2 - 1 }; // above or below the colored background of a cell
    format!("\x1b_Ga=p,i={n},p={k},x=0,y={y},w={w},h={h},c={cols},r={rows},C=1,z={z},q=2\x1b\\")
}

/// Take away one place of a picture.
pub fn remove(n: u32, k: usize) -> String {
    format!("\x1b_Ga=d,d=i,i={n},p={k},q=2\x1b\\")
}

/// Forget a picture.
pub fn forget(n: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={n},q=2\x1b\\")
}
