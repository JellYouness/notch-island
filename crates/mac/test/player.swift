// A pretend music app: plays silence and says what is playing, for trying the music part.
import AppKit
import AVFoundation
import MediaPlayer

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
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
