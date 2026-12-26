// A pretend music app: plays silence and says what is playing, for trying the music part.
import AppKit
import AVFoundation
import MediaPlayer

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

// "player stage": only a colourful window behind the island that says what reaches it.
final class Stage: NSView, NSDraggingSource {
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func draw(_ r: NSRect) {
        NSGradient(colors: [.systemTeal, .systemPink, .systemYellow])!.draw(in: bounds, angle: 30)
        for i in 0..<40 {
            let line = "Some text behind the island, to see how much of it shows through the glass. Line \(i)."
            line.draw(at: NSPoint(x: 60 + i * 9, y: Int(bounds.height) - 24 * i - 20), withAttributes: [.font: NSFont.systemFont(ofSize: 17)])
        }
    }
    func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor c: NSDraggingContext) -> NSDragOperation { .copy }
    override func mouseDragged(with e: NSEvent) {
        let item = NSDraggingItem(pasteboardWriter: NSURL(fileURLWithPath: "/etc/hosts"))
        item.setDraggingFrame(NSRect(x: e.locationInWindow.x, y: e.locationInWindow.y, width: 40, height: 40), contents: NSImage(size: NSSize(width: 40, height: 40)))
        beginDraggingSession(with: [item], event: e, source: self)
    }
    override func draggingEntered(_ i: NSDraggingInfo) -> NSDragOperation { .copy }
    override func performDragOperation(_ i: NSDraggingInfo) -> Bool {
        say("got " + (i.draggingPasteboard.string(forType: .fileURL) ?? "nothing"))
        return true
    }
    func say(_ s: String) { print("stage:", s); fflush(stdout) }
    override func mouseDown(with e: NSEvent) { say("clicked at \(Int(e.locationInWindow.x)) \(Int(bounds.height - e.locationInWindow.y))") }
    override func keyDown(with e: NSEvent) { say("typed \(e.characters ?? "?")") }
}
if CommandLine.arguments.contains("stage") {
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: NSScreen.main!.frame, styleMask: .borderless, backing: .buffered, defer: false)
    final class Key: NSWindow { override var canBecomeKey: Bool { true } }
    let key = Key(contentRect: window.frame, styleMask: .borderless, backing: .buffered, defer: false)
    key.contentView = Stage()
    key.contentView?.registerForDraggedTypes([.fileURL])
    key.makeKeyAndOrderFront(nil)
    key.makeFirstResponder(key.contentView)
    app.activate(ignoringOtherApps: true)
    app.run()
}
// "player empty": the least that a window needs, to compare memory with.
if CommandLine.arguments.contains("empty") {
    let panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 80, height: 20), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    panel.orderFrontRegardless()
    app.run()
}
let engine = AVAudioEngine()
let node = AVAudioPlayerNode()
engine.attach(node)
let format = AVAudioFormat(standardFormatWithSampleRate: 44100, channels: 2)!
engine.connect(node, to: engine.mainMixerNode, format: format)
let silence = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44100)!
silence.frameLength = 44100
do { try engine.start() } catch { print("player: no sound,", error.localizedDescription) }
node.scheduleBuffer(silence, at: nil, options: .loops)
node.play()

let cover = NSImage(size: NSSize(width: 300, height: 300), flipped: false) { r in
    NSGradient(starting: .systemOrange, ending: .systemPurple)!.draw(in: r, angle: 60)
    return true
}
let center = MPNowPlayingInfoCenter.default()
center.nowPlayingInfo = [
    MPMediaItemPropertyTitle: "Desert Wind",
    MPMediaItemPropertyArtist: "Test Player",
    MPMediaItemPropertyPlaybackDuration: 200.0,
    MPNowPlayingInfoPropertyElapsedPlaybackTime: 50.0,
    MPNowPlayingInfoPropertyPlaybackRate: 1.0,
    MPMediaItemPropertyArtwork: MPMediaItemArtwork(boundsSize: cover.size) { _ in cover },
]
center.playbackState = .playing
let remote = MPRemoteCommandCenter.shared()
func on(_ command: MPRemoteCommand, _ name: String) {
    command.addTarget { _ in
        print("player was told:", name)
        fflush(stdout)
        return .success
    }
}
on(remote.playCommand, "play"); on(remote.pauseCommand, "pause"); on(remote.togglePlayPauseCommand, "play/pause")
on(remote.nextTrackCommand, "next"); on(remote.previousTrackCommand, "previous")
print("player: started")
fflush(stdout)
app.run()
