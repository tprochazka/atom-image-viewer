import AppKit
import ImageIO
import UniformTypeIdentifiers

let readers = Set(CGImageSourceCopyTypeIdentifiers() as! [String])
let writers = Set(CGImageDestinationCopyTypeIdentifiers() as! [String])
for identifier in readers.union(writers).sorted() {
    let tags = UTType(identifier)?.tags[.filenameExtension] ?? []
    print("\(identifier) .\(tags.joined(separator: ",.")) read=\(readers.contains(identifier)) write=\(writers.contains(identifier))")
}

for path in CommandLine.arguments.dropFirst() {
    let url = URL(fileURLWithPath: path)
    let result: String
    if let source = CGImageSourceCreateWithURL(url as CFURL, nil),
       let image = CGImageSourceCreateImageAtIndex(source, CGImageSourceGetPrimaryImageIndex(source), nil),
       let context = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
                              bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) {
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        result = "\(image.width)x\(image.height)"
    } else {
        result = "FAILED"
    }
    print("Decode \(url.lastPathComponent): \(result)")
}
