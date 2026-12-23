// Draws the icon of purrtex, its variants and the strip of the README.
// Rebuild:  cd icon && swift icons.swift
import AppKit
import SwiftUI

let cs = CGColorSpace(name: CGColorSpace.sRGB)!
func rgb(_ h: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: cs, components: [CGFloat(h >> 16 & 255) / 255, CGFloat(h >> 8 & 255) / 255, CGFloat(h & 255) / 255, a])!
}
func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
let white: UInt32 = 0xf4f4f2, dark: UInt32 = 0x2b2d32, teal: UInt32 = 0x22c1c3, deepTeal: UInt32 = 0x0fa3a8

/// One icon on a grid of 1024, y down. `k` is the number of pixels per grid unit.
struct Pen {
    let c: CGContext, k: CGFloat

    func stroke(_ path: CGPath, _ width: CGFloat, _ color: UInt32) {
        c.addPath(path); c.setLineWidth(width); c.setStrokeColor(rgb(color)); c.strokePath()
    }
    func line(_ points: [CGPoint], _ width: CGFloat, _ color: UInt32) {
        let path = CGMutablePath(); path.addLines(between: points); stroke(path, width, color)
    }
    /// A filled shape whose corners are rounded by a line around it
    func solid(_ path: CGPath, _ width: CGFloat, _ color: UInt32) {
        c.addPath(path); c.setLineWidth(width); c.setFillColor(rgb(color)); c.setStrokeColor(rgb(color)); c.drawPath(using: .fillStroke)
    }
    /// The tile has 824 of the 1024 units, like the icons of Apple.
    func tile(light: Bool = false, shadow: Bool = true) {
        if light {  // a white tile looks larger than a dark one of the same size
            c.translateBy(x: 512 * 0.03, y: 512 * 0.03); c.scaleBy(x: 0.97, y: 0.97)
        }
        let (top, bottom): (UInt32, UInt32) = light ? (0xffffff, 0xe6e7ea) : (0x3a3d44, 0x222428)
        let shape = Path(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerRadius: 212, style: .continuous).cgPath
        c.saveGState()
        if shadow { c.setShadow(offset: CGSize(width: 0, height: -10 * k), blur: 22 * k, color: rgb(0, 0.32)) }
        c.addPath(shape); c.setFillColor(rgb(bottom)); c.fillPath(); c.restoreGState()
        c.saveGState(); c.addPath(shape); c.clip()
        c.drawLinearGradient(CGGradient(colorsSpace: cs, colors: [rgb(top), rgb(bottom)] as CFArray, locations: [0, 1])!,
                             start: p(512, 100), end: p(512, 924), options: [])
        c.restoreGState()
    }
}

/// Draw icons side by side, each `size` pixels wide.
func picture(_ icons: [(Pen) -> Void], _ size: Int) -> NSBitmapImageRep {
    let c = CGContext(data: nil, width: size * icons.count, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let k = CGFloat(size) / 1024
    c.translateBy(x: 0, y: CGFloat(size)); c.scaleBy(x: k, y: -k)
    c.setLineCap(.round); c.setLineJoin(.round)
    for icon in icons {
        c.saveGState(); icon(Pen(c: c, k: k)); c.restoreGState()
        c.translateBy(x: 1024, y: 0)
    }
    return NSBitmapImageRep(cgImage: c.makeImage()!)
}
func save(_ picture: NSBitmapImageRep, _ path: String) {
    try! picture.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
}

/// A square root with the ears of a cat
func root(_ pen: Pen, _ color: UInt32, _ cursor: UInt32) {
    pen.line([p(236, 548), p(296, 516), p(384, 724), p(440, 316), p(540, 404), p(676, 404), p(776, 316), p(776, 470)], 56, color)
    pen.line([p(508, 566), p(552, 518), p(596, 566)], 44, color)
    pen.line([p(660, 566), p(704, 518), p(748, 566)], 44, color)
    pen.line([p(588, 684), p(668, 684)], 48, cursor)
}

/// The signs for a superscript and a subscript as a face: ^_^
func face(_ pen: Pen, head: UInt32, eye: UInt32, cursor: UInt32) {
    let h = CGMutablePath()
    h.move(to: p(512, 736))
    h.addCurve(to: p(284, 540), control1: p(372, 736), control2: p(284, 664))
    h.addLine(to: p(284, 326)); h.addLine(to: p(418, 420)); h.addLine(to: p(606, 420)); h.addLine(to: p(740, 326)); h.addLine(to: p(740, 540))
    h.addCurve(to: p(512, 736), control1: p(740, 664), control2: p(652, 736)); h.closeSubpath()
    pen.solid(h, 56, head)
    pen.line([p(346, 562), p(402, 494), p(458, 562)], 48, eye)
    pen.line([p(566, 562), p(622, 494), p(678, 562)], 48, eye)
    pen.line([p(472, 654), p(552, 654)], 48, cursor)
}

let icons: [(Pen) -> Void] = [
    { $0.tile(); root($0, white, teal) },
    { $0.tile(light: true); root($0, dark, deepTeal) },
    { $0.tile(); face($0, head: white, eye: 0x282a2e, cursor: deepTeal) },
    { $0.tile(light: true); face($0, head: dark, eye: white, cursor: teal) },
]
// For the start of the README: the tile at the upper left, without a shadow. The free space on the right and below
// (12 of 84 points) keeps the text and the screenshot away from it in viewers that add no space of their own.
let whole = picture([{ $0.c.translateBy(x: -100, y: -100); $0.tile(shadow: false); root($0, white, teal) }], 1024)
save(NSBitmapImageRep(cgImage: whole.cgImage!.cropping(to: CGRect(x: 0, y: 0, width: 961, height: 961))!), "icon.png")
save(picture(icons, 480), "strip.png")
