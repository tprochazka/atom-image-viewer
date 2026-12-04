@preconcurrency import AppKit
import Foundation

private struct RGB: Equatable, CustomStringConvertible, Sendable {
    let red: Int
    let green: Int
    let blue: Int

    var description: String { "\(red):\(green):\(blue)" }
}

private func readAccent() -> RGB? {
    guard let color = NSColor.controlAccentColor.usingColorSpace(.sRGB) else { return nil }
    return RGB(
        red: Int((color.redComponent * 255).rounded()),
        green: Int((color.greenComponent * 255).rounded()),
        blue: Int((color.blueComponent * 255).rounded())
    )
}

private func scopedRead(_ appearance: NSAppearance?) -> RGB? {
    guard let appearance else { return readAccent() }
    var result: RGB?
    appearance.performAsCurrentDrawingAppearance { result = readAccent() }
    return result
}

// The result is only read after the semaphore synchronizes with the worker.
private final class WorkerSample: @unchecked Sendable {
    let appearance: NSAppearance
    let complete = DispatchSemaphore(value: 0)
    var background = false
    var unscoped: RGB?
    var explicit: RGB?

    init(appearance: NSAppearance) { self.appearance = appearance }

    func capture() {
        autoreleasepool {
            background = !Thread.isMainThread
            unscoped = scopedRead(nil)
            explicit = scopedRead(appearance)
        }
        complete.signal()
    }
}

@main
struct AccentProbe {
    @MainActor
    static func main() throws {
        NSApplication.shared.setActivationPolicy(.accessory)
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 40, height: 40),
            styleMask: [.borderless], backing: .buffered, defer: true
        )
        defer { window.close() }

        let preference = UserDefaults.standard.object(forKey: "AppleAccentColor")
        print("PROBE=macos_dynamic_accent_thread_appearance preference=\(String(describing: preference))")
        print("appearance,window_effective_rgb,app_effective_rgb,worker_unscoped_rgb,worker_explicit_rgb,unscoped_matches_window,explicit_matches_window")
        var mismatches = 0
        var samples = 0
        for (label, name) in [("Aqua", NSAppearance.Name.aqua), ("DarkAqua", .darkAqua)] {
            guard let appearance = NSAppearance(named: name) else { continue }
            window.appearance = appearance
            let sample = WorkerSample(appearance: window.effectiveAppearance)
            let effective = scopedRead(window.effectiveAppearance)
            let appRGB = scopedRead(NSApplication.shared.effectiveAppearance)
            Thread.detachNewThread { sample.capture() }
            guard sample.complete.wait(timeout: .now() + 10) == .success,
                  sample.background, let effective, let appRGB,
                  let unscoped = sample.unscoped, let explicit = sample.explicit else { continue }
            samples += 1
            if unscoped != effective { mismatches += 1 }
            print("\(label),\(effective),\(appRGB),\(unscoped),\(explicit),\(unscoped == effective),\(explicit == effective)")
        }
        guard samples == 2 else {
            print("RESULT=INCOMPLETE samples=\(samples)_of_2")
            throw NSError(domain: "AccentProbe", code: 2)
        }
        if mismatches > 0 {
            print("RESULT=OBSERVED_UNSCOPED_MISMATCH count=\(mismatches)")
        } else {
            print("RESULT=NO_UNSCOPED_MISMATCH_OBSERVED")
        }
    }
}
