// Renders the app icon and tray icons with Core Graphics.
//
//   swift scripts/make-icons.swift
//   npx tauri icon src-tauri/icons/app-icon.png -o src-tauri/icons
//
// App icon: Apple's macOS grid (824pt squircle body on a 1024 canvas),
// graphite body lit from above, a luminous coral glass track and a glossy knob.
// Tray: a crisp template glyph sized for the 18pt menu bar (36px @2x), and a
// coloured variant for Linux panels.

import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let out = URL(fileURLWithPath: CommandLine.arguments.count > 1
    ? CommandLine.arguments[1]
    : FileManager.default.currentDirectoryPath + "/src-tauri/icons")
let sRGB = CGColorSpace(name: CGColorSpace.sRGB)!

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: sRGB, components: [
        CGFloat((hex >> 16) & 0xff) / 255, CGFloat((hex >> 8) & 0xff) / 255, CGFloat(hex & 0xff) / 255, a,
    ])!
}
func white(_ a: CGFloat) -> CGColor { rgb(0xffffff, a) }
func black(_ a: CGFloat) -> CGColor { rgb(0x000000, a) }

func gradient(_ stops: [(CGFloat, CGColor)]) -> CGGradient {
    CGGradient(colorsSpace: sRGB, colors: stops.map { $0.1 } as CFArray, locations: stops.map { $0.0 })!
}

func canvas(_ w: Int, _ h: Int) -> CGContext {
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: sRGB,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.setShouldAntialias(true)
    ctx.interpolationQuality = .high
    return ctx
}

func save(_ ctx: CGContext, _ name: String) {
    let url = out.appendingPathComponent(name)
    let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
    CGImageDestinationFinalize(dest)
    print("wrote", url.path)
}

/// Rounded rectangle with Apple's continuous ("squircle") corners: straight
/// sides that blend into the curve, as in UIBezierPath's continuous corners.
func continuousRect(_ rect: CGRect, radius: CGFloat) -> CGPath {
    let r = min(radius, min(rect.width, rect.height) / 2 / 1.52866483)
    func tl(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.minX + x * r, y: rect.maxY - y * r) }
    func tr(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.maxX - x * r, y: rect.maxY - y * r) }
    func br(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.maxX - x * r, y: rect.minY + y * r) }
    func bl(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.minX + x * r, y: rect.minY + y * r) }
    let p = CGMutablePath()
    p.move(to: tl(1.52866483, 0))
    p.addLine(to: tr(1.52866471, 0))
    p.addCurve(to: tr(0.66993427, 0.06549600), control1: tr(1.08849323, 0), control2: tr(0.86840689, 0))
    p.addLine(to: tr(0.63149399, 0.07491100))
    p.addCurve(to: tr(0.07491176, 0.63149399), control1: tr(0.37282392, 0.16905899), control2: tr(0.16906013, 0.37282401))
    p.addCurve(to: tr(0, 1.52866483), control1: tr(0, 0.86840701), control2: tr(0, 1.08849299))
    p.addLine(to: br(0, 1.52866471))
    p.addCurve(to: br(0.06549569, 0.66993493), control1: br(0, 1.08849323), control2: br(0, 0.86840689))
    p.addLine(to: br(0.07491111, 0.63149399))
    p.addCurve(to: br(0.63149399, 0.07491111), control1: br(0.16905883, 0.37282392), control2: br(0.37282392, 0.16905883))
    p.addCurve(to: br(1.52866471, 0), control1: br(0.86840689, 0), control2: br(1.08849323, 0))
    p.addLine(to: bl(1.52866483, 0))
    p.addCurve(to: bl(0.66993397, 0.06549569), control1: bl(1.08849299, 0), control2: bl(0.86840701, 0))
    p.addLine(to: bl(0.63149399, 0.07491111))
    p.addCurve(to: bl(0.07491111, 0.63149399), control1: bl(0.37282401, 0.16905883), control2: bl(0.16906001, 0.37282392))
    p.addCurve(to: bl(0, 1.52866471), control1: bl(0, 0.86840689), control2: bl(0, 1.08849323))
    p.addLine(to: tl(0, 1.52866483))
    p.addCurve(to: tl(0.06549600, 0.66993397), control1: tl(0, 1.08849299), control2: tl(0, 0.86840701))
    p.addLine(to: tl(0.07491100, 0.63149399))
    p.addCurve(to: tl(0.63149399, 0.07491100), control1: tl(0.16906001, 0.37282401), control2: tl(0.37282401, 0.16906001))
    p.addCurve(to: tl(1.52866483, 0), control1: tl(0.86840701, 0), control2: tl(1.08849299, 0))
    p.closeSubpath()
    return p
}

func pill(_ r: CGRect) -> CGPath {
    CGPath(roundedRect: r, cornerWidth: r.height / 2, cornerHeight: r.height / 2, transform: nil)
}

/// Shadow cast inward from the edge of `path`.
func innerShadow(_ ctx: CGContext, _ path: CGPath, offset: CGSize, blur: CGFloat, color: CGColor) {
    ctx.saveGState()
    ctx.addPath(path)
    ctx.clip()
    let ring = CGMutablePath()
    ring.addRect(path.boundingBox.insetBy(dx: -blur * 4, dy: -blur * 4))
    ring.addPath(path)
    ctx.setShadow(offset: offset, blur: blur, color: color)
    ctx.setFillColor(black(1))
    ctx.addPath(ring)
    ctx.fillPath(using: .evenOdd)
    ctx.restoreGState()
}

func linear(_ ctx: CGContext, _ clip: CGPath, _ g: CGGradient, from: CGPoint, to: CGPoint) {
    ctx.saveGState()
    ctx.addPath(clip)
    ctx.clip()
    ctx.drawLinearGradient(g, start: from, end: to, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    ctx.restoreGState()
}

func radial(_ ctx: CGContext, _ clip: CGPath, _ g: CGGradient, center: CGPoint, radius: CGFloat) {
    ctx.saveGState()
    ctx.addPath(clip)
    ctx.clip()
    ctx.drawRadialGradient(g, startCenter: center, startRadius: 0, endCenter: center, endRadius: radius,
                           options: [.drawsAfterEndLocation])
    ctx.restoreGState()
}

// MARK: - App icon

func appIcon() {
    let S: CGFloat = 1024
    let ctx = canvas(Int(S), Int(S))
    let body = continuousRect(CGRect(x: 100, y: 100, width: 824, height: 824), radius: 185.4)
    let coralHi: UInt32 = 0xF6A585, coral: UInt32 = 0xE07B57, coralLo: UInt32 = 0xB9482B

    // Drop shadow under the body (two layers: ambient + contact).
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -14), blur: 34, color: black(0.34))
    ctx.addPath(body); ctx.setFillColor(rgb(0x1a1918)); ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -3), blur: 6, color: black(0.22))
    ctx.addPath(body); ctx.setFillColor(rgb(0x1a1918)); ctx.fillPath()
    ctx.restoreGState()

    // Graphite body, lit from the top, with a warm glow behind the switch.
    linear(ctx, body, gradient([(0, rgb(0x3E3B39)), (0.5, rgb(0x232120)), (1, rgb(0x121111))]),
           from: CGPoint(x: 512, y: 924), to: CGPoint(x: 512, y: 100))
    radial(ctx, body, gradient([(0, rgb(coral, 0.26)), (0.6, rgb(coral, 0.06)), (1, rgb(coral, 0))]),
           center: CGPoint(x: 512, y: 500), radius: 470)
    radial(ctx, body, gradient([(0, white(0.10)), (1, white(0))]),
           center: CGPoint(x: 512, y: 980), radius: 620)

    // Bevel: light rim on top, darker rim at the bottom.
    ctx.saveGState()
    ctx.addPath(body); ctx.clip()
    ctx.addPath(body.copy(strokingWithWidth: 5, lineCap: .round, lineJoin: .round, miterLimit: 1))
    ctx.clip()
    ctx.drawLinearGradient(gradient([(0, white(0.30)), (0.35, white(0.05)), (0.7, white(0)), (1, black(0.35))]),
                           start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])
    ctx.restoreGState()

    // Track.
    let track = CGRect(x: 214, y: 352, width: 596, height: 312)
    let trackPath = pill(track)
    ctx.saveGState()   // luminous glow
    ctx.setShadow(offset: .zero, blur: 110, color: rgb(coral, 0.65))
    ctx.addPath(trackPath); ctx.setFillColor(rgb(coral)); ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()   // grounding shadow
    ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 24, color: black(0.45))
    ctx.addPath(trackPath); ctx.setFillColor(rgb(coral)); ctx.fillPath()
    ctx.restoreGState()
    linear(ctx, trackPath, gradient([(0, rgb(coralHi)), (0.5, rgb(coral)), (1, rgb(coralLo))]),
           from: CGPoint(x: 512, y: track.maxY), to: CGPoint(x: 512, y: track.minY))
    // Soft light from above, gentle shade below: a lit glass capsule.
    radial(ctx, trackPath, gradient([(0, white(0.22)), (1, white(0))]),
           center: CGPoint(x: track.midX - 40, y: track.maxY + 40), radius: 330)
    innerShadow(ctx, trackPath, offset: CGSize(width: 0, height: -7), blur: 14, color: white(0.42))
    innerShadow(ctx, trackPath, offset: CGSize(width: 0, height: 12), blur: 26, color: rgb(0x6a2410, 0.45))
    // Fine edge highlight.
    ctx.saveGState()
    ctx.addPath(trackPath); ctx.clip()
    ctx.addPath(trackPath.copy(strokingWithWidth: 4, lineCap: .round, lineJoin: .round, miterLimit: 1)); ctx.clip()
    ctx.drawLinearGradient(gradient([(0, white(0.30)), (0.5, white(0.04)), (1, white(0.12))]),
                           start: CGPoint(x: 512, y: track.maxY), end: CGPoint(x: 512, y: track.minY), options: [])
    ctx.restoreGState()

    // The other account: a small recessed dot.
    let dot = CGPath(ellipseIn: CGRect(x: track.minX + 156 - 34, y: track.midY - 34, width: 68, height: 68), transform: nil)
    ctx.saveGState()
    ctx.addPath(dot); ctx.setFillColor(white(0.42)); ctx.fillPath()
    ctx.restoreGState()
    innerShadow(ctx, dot, offset: CGSize(width: 0, height: -4), blur: 8, color: rgb(0x5a1a08, 0.45))

    // Knob.
    let r: CGFloat = 128
    let kc = CGPoint(x: track.maxX - track.height / 2, y: track.midY)
    let knob = CGPath(ellipseIn: CGRect(x: kc.x - r, y: kc.y - r, width: 2 * r, height: 2 * r), transform: nil)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -22), blur: 44, color: black(0.42))
    ctx.addPath(knob); ctx.setFillColor(white(1)); ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -4), blur: 8, color: rgb(0x3a0f04, 0.35))
    ctx.addPath(knob); ctx.setFillColor(white(1)); ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()
    ctx.addPath(knob); ctx.clip()
    ctx.drawLinearGradient(gradient([(0, rgb(0xFFFFFF)), (0.6, rgb(0xF6F4F1)), (1, rgb(0xE4DFD9))]),
                           start: CGPoint(x: kc.x, y: kc.y + r), end: CGPoint(x: kc.x, y: kc.y - r), options: [])
    ctx.restoreGState()
    innerShadow(ctx, knob, offset: CGSize(width: 0, height: 10), blur: 18, color: rgb(0x8a6f60, 0.18))
    ctx.saveGState()
    ctx.addPath(knob); ctx.setStrokeColor(black(0.07)); ctx.setLineWidth(2); ctx.strokePath()
    ctx.restoreGState()

    save(ctx, "app-icon.png")
}

// MARK: - Tray icons

/// macOS template glyph: drawn at 2x for an 18pt-tall menu bar slot, in black
/// with alpha so the system tints it for light, dark and highlighted states.
func trayTemplate() {
    let w = 52, h = 36
    let ctx = canvas(w, h)
    let stroke: CGFloat = 3
    let track = CGRect(x: 3, y: 6, width: 46, height: 24)
    ctx.setStrokeColor(black(1))
    ctx.setFillColor(black(1))
    ctx.setLineWidth(stroke)
    ctx.addPath(pill(track.insetBy(dx: stroke / 2, dy: stroke / 2)))
    ctx.strokePath()
    let kc = CGPoint(x: track.maxX - track.height / 2, y: track.midY)
    ctx.fillEllipse(in: CGRect(x: kc.x - 7.5, y: kc.y - 7.5, width: 15, height: 15))
    ctx.fillEllipse(in: CGRect(x: track.minX + 12 - 2.75, y: track.midY - 2.75, width: 5.5, height: 5.5))
    save(ctx, "tray-template.png")
}

/// Coloured tray icon for Linux panels, readable on light and dark bars.
func trayColor() {
    let S = 64
    let ctx = canvas(S, S)
    let track = CGRect(x: 3, y: 17, width: 58, height: 30)
    let path = pill(track)
    linear(ctx, path, gradient([(0, rgb(0xF29C7B)), (1, rgb(0xC85B3B))]),
           from: CGPoint(x: 32, y: track.maxY), to: CGPoint(x: 32, y: track.minY))
    let kc = CGPoint(x: track.maxX - 15, y: track.midY)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -1), blur: 2, color: black(0.3))
    ctx.setFillColor(white(1))
    ctx.fillEllipse(in: CGRect(x: kc.x - 11, y: kc.y - 11, width: 22, height: 22))
    ctx.restoreGState()
    ctx.setFillColor(white(0.6))
    ctx.fillEllipse(in: CGRect(x: track.minX + 15 - 3.5, y: track.midY - 3.5, width: 7, height: 7))
    save(ctx, "tray-color.png")
}

try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
appIcon()
trayTemplate()
trayColor()
