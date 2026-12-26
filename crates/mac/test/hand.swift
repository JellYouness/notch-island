// A pretend hand for trying the island on a Mac that nobody sits at.
// Each argument is one step: "move 700 5", "down", "up", "click", "right", "drag 700 300",
// "scroll -3", "key 36", "type hello", "wait 0.5", "shot name", "crop x y w h", "front", "copy text".
import AppKit

var at = CGEvent(source: nil)?.location ?? .zero
var crop = CGRect(x: 0, y: 0, width: 900, height: 420)
func post(_ kind: CGEventType, _ button: CGMouseButton = .left) {
    CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: button)?.post(tap: .cghidEventTap)
    usleep(30_000)
}
func glide(to: CGPoint, _ kind: CGEventType) {
    let from = at
    for i in 1...12 {
        let t = CGFloat(i) / 12
        at = CGPoint(x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t)
        post(kind)
    }
}
func key(_ code: CGKeyCode, _ flags: CGEventFlags = [], _ text: String? = nil) {
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        e?.flags = flags
        if let text { e?.keyboardSetUnicodeString(stringLength: text.utf16.count, unicodeString: Array(text.utf16)) }
        e?.post(tap: .cghidEventTap)
        usleep(30_000)
    }
}
let folder = ProcessInfo.processInfo.environment["SHOTS"] ?? "/tmp"
for step in CommandLine.arguments.dropFirst() {
    let p = step.split(separator: " ").map(String.init)
    let n = p.dropFirst().compactMap(Double.init)
    let rest = p.dropFirst().joined(separator: " ")
    switch p[0] {
    case "move": glide(to: CGPoint(x: n[0], y: n[1]), .mouseMoved)
    case "down": post(.leftMouseDown)
    case "up": post(.leftMouseUp)
    case "click": post(.leftMouseDown); post(.leftMouseUp)
    case "right": post(.rightMouseDown, .right); post(.rightMouseUp, .right)
    case "drag": glide(to: CGPoint(x: n[0], y: n[1]), .leftMouseDragged)
    case "scroll":
        CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: Int32(n[0]), wheel2: 0, wheel3: 0)?.post(tap: .cghidEventTap)
    case "key": key(CGKeyCode(n[0]), n.count > 1 ? CGEventFlags(rawValue: UInt64(n[1])) : [])
    case "type": for c in rest { key(0, [], String(c)) }
    case "wait": usleep(UInt32(n[0] * 1_000_000))
    case "crop": crop = CGRect(x: n[0], y: n[1], width: n[2], height: n[3])
    case "shot":
        let r = "\(Int(crop.minX)),\(Int(crop.minY)),\(Int(crop.width)),\(Int(crop.height))"
        let t = Process.launchedProcess(launchPath: "/usr/sbin/screencapture", arguments: ["-x", "-R", r, "\(folder)/\(rest).png"])
        t.waitUntilExit()
    case "front":
        let plain = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
        print("in front:", NSWorkspace.shared.frontmostApplication?.localizedName ?? "nobody", plain ? "(no transparency)" : "")
    case "copy":
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(rest, forType: .string)
    default: print("unknown step", step)
    }
}
