import AppKit
import Foundation

guard CommandLine.arguments.count == 2 || CommandLine.arguments.count == 3 else {
    fatalError("Expected a unique pasteboard name and optionally the original filename")
}

let board = NSPasteboard(name: NSPasteboard.Name(CommandLine.arguments[1]))
guard board.pasteboardItems?.count == 1,
      let png = board.data(forType: .png),
      let bitmap = NSBitmapImageRep(data: png),
      bitmap.pixelsWide == 2,
      bitmap.pixelsHigh == 1,
      let color = bitmap.colorAt(x: 1, y: 0),
      abs(color.alphaComponent - (128.0 / 255.0)) < 0.01,
      let image = NSImage(pasteboard: board), image.isValid else {
    fatalError("Could not read the PNG and its straight alpha through AppKit")
}

let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
    as? [URL] ?? []
if CommandLine.arguments.count == 3 {
    let source = URL(fileURLWithPath: CommandLine.arguments[2]).standardizedFileURL
    guard urls.count == 1, urls[0].standardizedFileURL.path == source.path else {
        fatalError("Could not read the original Unicode file URL through AppKit")
    }
} else if !urls.isEmpty || board.string(forType: .fileURL) != nil {
    fatalError("The edited image still exposed the original file URL")
}
