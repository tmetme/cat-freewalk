// Scale the tray artwork with nearest-neighbour sampling to preserve pixel edges.
import Foundation
import CoreGraphics
import ImageIO

let input = URL(fileURLWithPath: CommandLine.arguments[1])
let folder = URL(fileURLWithPath: CommandLine.arguments[2])
guard let source = CGImageSourceCreateWithURL(input as CFURL, nil),
      let cat = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
    fatalError("Could not load CC icon")
}
for size in [16, 32, 128, 256, 512] {
    for density in [1, 2] {
        let side = size * density
        let suffix = density == 1 ? "" : "@2x"
        let file = folder.appendingPathComponent("icon_\(size)x\(size)\(suffix).png")
        let context = CGContext(data: nil, width: side, height: side,
            bitsPerComponent: 8, bytesPerRow: side * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.interpolationQuality = .none
        context.draw(cat, in: CGRect(x: 0, y: 0, width: side, height: side))
        let destination = CGImageDestinationCreateWithURL(file as CFURL, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(destination, context.makeImage()!, nil)
        guard CGImageDestinationFinalize(destination) else { fatalError("Icon generation failed") }
    }
}
