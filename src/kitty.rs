//! Pictures in Kitty's graphics protocol, tied to a character so that they move with the text.

use crate::math::Picture;
use base64::{prelude::BASE64_STANDARD, Engine};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A number for a picture, from 1 to 2^24 - 1. It starts at a random place, so that windows and runs do not share numbers.
pub fn number() -> u32 {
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

/// The character to which a picture is tied. Kitty shows an image in its place, here a transparent pixel.
pub const ANCHOR: char = '\u{10eeee}';

/// The color of an anchor, which is its number
pub fn color(n: u32) -> vt100::Color {
    vt100::Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// Send the pixel of an anchor.
pub fn anchor(n: u32) -> String {
    format!("\x1b_Ga=T,U=1,i={n},p=1,f=32,s=1,v=1,c=1,r=1,q=2;AAAAAA==\x1b\\")
}

/// The character of an anchor
pub fn cell(n: u32) -> String {
    format!("\x1b[38;2;{};{};{}m{ANCHOR}\u{305}\u{305}\x1b[0m", n >> 16, n >> 8 & 255, n & 255)
}

/// Place a picture relative to an anchor.
pub fn tie(picture: u32, n: u32, place: &str) -> String {
    format!("\x1b_Ga=p,i={picture},p={n},P={n},Q=1,{place},q=2\x1b\\")
}

fn tied(picture: u32, place: &str) -> String {
    let n = number();
    anchor(n) + &cell(n) + &tie(picture, n, place)
}

/// A picture in a line of text, over the first of its cells.
pub fn inline(p: &Picture) -> String {
    let (n, data) = upload(&p.png, false);
    data + &tied(n, &format!("V=-{},c={},r={}", p.up, p.cols, p.rows))
}

/// A picture as strips of one row each, for lines of its own, so that it can scroll off the screen line by line.
pub fn block(png: &[u8], cols: usize, rows: usize) -> Vec<String> {
    let (w, h) = size(png);
    let (n, mut data) = upload(png, false);
    let strip = |k: usize| {
        let (y, end) = (k * h / rows, (k + 1) * h / rows);
        std::mem::take(&mut data) + &tied(n, &format!("x=0,y={y},w={w},h={},c={cols},r=1", (end - y).max(1)))
    };
    (0..rows).map(strip).collect()
}

/// Width and height of a PNG in pixels.
pub fn size(png: &[u8]) -> (usize, usize) {
    let number = |at| png.get(at..at + 4).map_or(1, |b: &[u8]| b.iter().fold(0, |n, &byte| n << 8 | usize::from(byte)));
    (number(16), number(20))
}

/// Forget a picture and what is tied to it.
pub fn forget(n: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={n},q=2\x1b\\")
}
