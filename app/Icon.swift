import AppKit

// Original vector artwork. Render each icon size with its native pixel grid.
func render(_ size: Int) throws -> Data {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )!
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)!
    let ctx = NSGraphicsContext.current!.cgContext
    ctx.scaleBy(x: CGFloat(size) / 1024, y: CGFloat(size) / 1024)
    let rect = NSRect(x: 101, y: 101, width: 822, height: 822)
    let tile = NSBezierPath(roundedRect: rect, xRadius: 184, yRadius: 184)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -11), blur: 23,
                  color: NSColor.black.withAlphaComponent(0.31).cgColor)
    NSColor.black.setFill()
    tile.fill()
    ctx.restoreGState()
    tile.addClip()
    let teal = NSColor(srgbRed: 0.05, green: 0.58, blue: 0.59, alpha: 1)
    let midnight = NSColor(srgbRed: 0.018, green: 0.12, blue: 0.205, alpha: 1)
    NSGradient(starting: teal, ending: midnight)!.draw(in: rect, angle: -66)
    NSColor.white.withAlphaComponent(0.21).setStroke()
    tile.lineWidth = 10
    tile.stroke()
    let mint = NSColor(srgbRed: 0.27, green: 0.98, blue: 0.86, alpha: 1)
    let origin = NSPoint(x: 512, y: 575)
    ctx.saveGState()
    ctx.setShadow(offset: .zero, blur: 35, color: mint.withAlphaComponent(0.33).cgColor)
    for radius in [CGFloat(173), 295] {
        for theta in [CGFloat(0), 180] {
            let wave = NSBezierPath()
            wave.appendArc(withCenter: origin, radius: radius,
                           startAngle: theta - 42, endAngle: theta + 42)
            wave.lineCapStyle = .round
            wave.lineWidth = size < 64 ? 73 : 59
            (radius > 200 ? mint : NSColor.white).setStroke()
            wave.stroke()
        }
    }
    ctx.restoreGState()
    NSColor.white.setFill()
    NSColor.white.setStroke()
    let stem = NSBezierPath()
    stem.move(to: origin)
    stem.line(to: NSPoint(x: 512, y: 291))
    stem.move(to: NSPoint(x: 405, y: 290))
    stem.line(to: NSPoint(x: 619, y: 290))
    stem.lineCapStyle = .round
    stem.lineWidth = size < 64 ? 76 : 64
    stem.stroke()
    NSBezierPath(ovalIn: NSRect(x: 430, y: 493, width: 164, height: 164)).fill()
    if size >= 64 {
        teal.setFill()
        NSBezierPath(ovalIn: NSRect(x: 483, y: 546, width: 58, height: 58)).fill()
    }
    return bitmap.representation(using: .png, properties: [:])!
}

let folder = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    for factor in [1, 2] {
        let scale = factor == 2 ? "@2x" : ""
        try render(points * factor)
            .write(to: folder.appendingPathComponent("icon_\(points)x\(points)\(scale).png"))
    }
}
