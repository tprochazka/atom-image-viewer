import AppKit
import Foundation

private struct SmokeFailure: LocalizedError {
    let errorDescription: String?
    init(_ explanation: String) {
        errorDescription = explanation
    }
}

private struct ViewCount: Decodable {
    let total: Int
}

private struct Trace: Decodable {
    struct Event: Decodable {
        let name: String
    }
    let pid: Int32
    let events: [Event]
}

@main
struct BundleSmoke {
    @MainActor
    static func main() async throws {
        guard CommandLine.arguments.count == 3 else {
            throw SmokeFailure("Usage: smoke <ATomImageViewer.app> <fresh scratch directory>")
        }

        let bundle = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
            .resolvingSymlinksInPath()
        guard bundle.pathExtension == "app",
              let application = Bundle(url: bundle),
              let identifier = application.bundleIdentifier,
              application.executableURL?.lastPathComponent == "ATomImageViewer" else {
            throw SmokeFailure("Expected an ATomImageViewer application bundle")
        }
        guard NSRunningApplication.runningApplications(withBundleIdentifier: identifier).isEmpty else {
            throw SmokeFailure("Close the running viewer before testing document delivery")
        }

        let scratch = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
            .resolvingSymlinksInPath()
            .appendingPathComponent("launch-services", isDirectory: true)
        // Keep all writes under a new directory and refuse to reuse a previous
        // test profile, even when running next to an installed viewer.
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: false)
        let profile = scratch.appendingPathComponent("profile", isDirectory: true)
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: false)
        let statistics = profile.appendingPathComponent("view-statistics.json")
        let startupTrace = scratch.appendingPathComponent("startup.json")
        let first = scratch.appendingPathComponent("01-Žlutá fotka.png")
        let second = scratch.appendingPathComponent("02-druhá fotka.png")
        try fixture(color: .red, at: first)
        try fixture(color: .blue, at: second)

        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = false
        configuration.addsToRecentItems = false
        configuration.allowsRunningApplicationSubstitution = false
        configuration.createsNewApplicationInstance = true
        configuration.promptsUserIfNeeded = false
        configuration.environment = [
            "ATOMIMAGEVIEWER_CONFIG_DIR": profile.path,
            "ATOMIMAGEVIEWER_STARTUP_TRACE": startupTrace.path,
        ]

        let workspace = NSWorkspace.shared
        let existingDefault = workspace.urlForApplication(toOpen: first)?.resolvingSymlinksInPath().path
        let app = try await workspace.open([first], withApplicationAt: bundle, configuration: configuration)
        guard app.bundleURL?.resolvingSymlinksInPath().path == bundle.path else {
            throw SmokeFailure("Launch Services returned a different application bundle")
        }
        let pid = app.processIdentifier
        defer {
            if !app.isTerminated {
                _ = app.terminate()
            }
        }

        try await wait("the first document was not displayed") {
            try displayedCount(in: statistics) >= 1
        }
        configuration.createsNewApplicationInstance = false
        let reused = try await workspace.open([second], withApplicationAt: bundle, configuration: configuration)
        guard reused.processIdentifier == pid else {
            throw SmokeFailure("the second document did not reach the running instance")
        }
        try await wait("the second document was not displayed") {
            try displayedCount(in: statistics) >= 2
        }
        guard app.terminate() else {
            throw SmokeFailure("the viewer refused normal termination")
        }
        try await wait("the viewer did not terminate") { app.isTerminated }

        try await wait("Launch Services did not register the bundle as a PNG viewer") {
            workspace.urlsForApplications(toOpen: first).contains {
                $0.resolvingSymlinksInPath().path == bundle.path
            }
        }
        if let existingDefault,
           workspace.urlForApplication(toOpen: first)?.resolvingSymlinksInPath().path != existingDefault {
            throw SmokeFailure("Opening the bundled viewer changed the existing default PNG application")
        }
        let trace = try JSONDecoder().decode(Trace.self, from: Data(contentsOf: startupTrace))
        let events = trace.events.map(\.name)
        guard trace.pid == pid,
              events.filter({ $0 == "finder_document_received" }).count == 2,
              events.contains("first_photo_paint_enqueued") else {
            throw SmokeFailure("the startup trace does not contain both document opens")
        }
        print("Launch Services recognized the PNG viewer, preserved the existing default, and delivered both photos")
    }

    private static func fixture(color: NSColor, at url: URL) throws {
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 16, pixelsHigh: 16,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ) else {
            throw SmokeFailure("could not create fixture bitmap")
        }
        for y in 0..<bitmap.pixelsHigh {
            for x in 0..<bitmap.pixelsWide {
                bitmap.setColor(color, atX: x, y: y)
            }
        }
        guard let bytes = bitmap.representation(using: .png, properties: [:]) else {
            throw SmokeFailure("could not encode fixture bitmap")
        }
        try bytes.write(to: url)
    }

    private static func displayedCount(in statistics: URL) throws -> Int {
        guard FileManager.default.fileExists(atPath: statistics.path) else {
            return 0
        }
        return try JSONDecoder().decode(ViewCount.self, from: Data(contentsOf: statistics)).total
    }

    @MainActor
    private static func wait(_ reason: String, until check: () throws -> Bool) async throws {
        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(25)
        while clock.now < deadline {
            if try check() { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw SmokeFailure(reason)
    }
}
