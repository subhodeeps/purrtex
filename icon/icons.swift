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

/// A cat that sits with its back to us. Its tail is an integral sign, and the cursor waits for the integrand.
func integral(_ pen: Pen, _ color: UInt32, _ cursor: UInt32) {
    let cat = CGMutablePath()
    cat.move(to: p(442, 724)); cat.addLine(to: p(288, 724))
    cat.addCurve(to: p(288, 500), control1: p(194, 724), control2: p(194, 570))
    cat.addLines(between: [p(288, 500), p(260, 312), p(342, 376), p(414, 376), p(496, 312), p(468, 500)])
    cat.addCurve(to: p(534, 610), control1: p(504, 526), control2: p(528, 566))
    pen.stroke(cat, 56, color)
    let tail = CGMutablePath()
    tail.move(to: p(560, 706)); tail.addCurve(to: p(608, 736), control1: p(570, 724), control2: p(586, 736))
    tail.addCurve(to: p(672, 512), control1: p(658, 736), control2: p(660, 636))
    tail.addCurve(to: p(736, 288), control1: p(684, 388), control2: p(686, 288))
    tail.addCurve(to: p(784, 318), control1: p(758, 288), control2: p(774, 300))
    pen.stroke(tail, 56, color)
    pen.line([p(750, 728), p(810, 728)], 48, cursor)
}

/// A cat that walks to the left. Its back and legs are the letter pi, the bar of the letter is also its chin, and its mouth is the cursor.
func walkingPi(_ pen: Pen, _ color: UInt32, _ cursor: UInt32) {
    let cat = CGMutablePath()
    cat.addLines(between: [p(465, 408), p(474, 278), p(392, 340), p(306, 340), p(224, 278), p(234, 392)])
    cat.addCurve(to: p(350, 508), control1: p(240, 466), control2: p(276, 508))
    cat.addLine(to: p(682, 508)); cat.addCurve(to: p(812, 314), control1: p(772, 508), control2: p(804, 446))
    cat.move(to: p(452, 516)); cat.addCurve(to: p(354, 748), control1: p(452, 616), control2: p(419, 693))
    cat.move(to: p(636, 516)); cat.addLine(to: p(636, 666)); cat.addCurve(to: p(740, 714), control1: p(636, 758), control2: p(697, 764))
    pen.stroke(cat, 56, color)
    pen.line([p(322, 424), p(378, 424)], 48, cursor)
}

/// A sign of infinity whose left loop is the head of a cat
func infinity(_ pen: Pen, _ color: UInt32, _ cursor: UInt32) {
    let cat = CGMutablePath()
    cat.move(to: p(500, 552)); cat.addCurve(to: p(684, 684), control1: p(560, 617), control2: p(606, 684))
    cat.addCurve(to: p(824, 536), control1: p(761, 684), control2: p(824, 618))
    cat.addCurve(to: p(684, 388), control1: p(824, 454), control2: p(761, 388))
    cat.addCurve(to: p(500, 552), control1: p(590, 388), control2: p(560, 487))
    cat.addCurve(to: p(334, 684), control1: p(440, 617), control2: p(406, 684))
    cat.addCurve(to: p(214, 560), control1: p(268, 684), control2: p(214, 628))
    cat.addLine(to: p(214, 356)); cat.addLine(to: p(296, 420)); cat.addLine(to: p(368, 420)); cat.addLine(to: p(450, 356))
    cat.addCurve(to: p(500, 552), control1: p(448, 446), control2: p(452, 500))
    pen.stroke(cat, 56, color)
    pen.line([p(308, 572), p(368, 572)], 48, cursor)
}

let icons: [(Pen) -> Void] = [
    { $0.tile(); root($0, white, teal) },
    { $0.tile(light: true); root($0, dark, deepTeal) },
    { $0.tile(); integral($0, white, teal) },
    { $0.tile(); walkingPi($0, white, teal) },
    { $0.tile(); infinity($0, white, teal) },
]
// For the start of the README: the tile at the upper left, without a shadow. The free space on the right and below
// (12 of 84 points) keeps the text and the screenshot away from it in viewers that add no space of their own.
let whole = picture([{ $0.c.translateBy(x: -100, y: -100); $0.tile(shadow: false); root($0, white, teal) }], 1024)
save(NSBitmapImageRep(cgImage: whole.cgImage!.cropping(to: CGRect(x: 0, y: 0, width: 961, height: 961))!), "icon.png")
save(picture(icons, 480), "strip.png")
