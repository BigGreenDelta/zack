// What the shell cannot do on a Mac: look up windows and move the mouse. For capture-macos.sh.
import AppKit

let args = Array(CommandLine.arguments.dropFirst())
func number(_ i: Int) -> Double { Double(args[i])! }
func post(_ type: CGEventType, _ x: Double, _ y: Double, _ clicks: Int = 1, _ button: CGMouseButton = .left) {
    let e = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: CGPoint(x: x, y: y), mouseButton: button)!
    e.setIntegerValueField(.mouseEventClickState, value: Int64(clicks))
    e.post(tap: .cghidEventTap)
    usleep(40_000)
}
switch args.first {
case "window":
    // id x y width height of the frontmost normal window of a process id
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
    for w in list where w[kCGWindowOwnerPID as String] as? Int == Int(args[1]) && w[kCGWindowLayer as String] as? Int == 0 {
        let r = CGRect(dictionaryRepresentation: w[kCGWindowBounds as String] as! CFDictionary)!
        print(w[kCGWindowNumber as String]!, Int(r.minX), Int(r.minY), Int(r.width), Int(r.height))
        break
    }
case "click":
    post(.mouseMoved, number(1), number(2))
    for n in 1...(args.count > 3 ? Int(args[3])! : 1) {
        post(.leftMouseDown, number(1), number(2), n)
        post(.leftMouseUp, number(1), number(2), n)
    }
case "right":
    post(.mouseMoved, number(1), number(2))
    post(.rightMouseDown, number(1), number(2), 1, .right)
    post(.rightMouseUp, number(1), number(2), 1, .right)
case "move":
    post(.mouseMoved, number(1), number(2))
case "drag":
    let (x, y, dx, dy) = (number(1), number(2), number(3) - number(1), number(4) - number(2))
    post(.mouseMoved, x, y)
    post(.leftMouseDown, x, y)
    for i in 1...20 { post(.leftMouseDragged, x + dx * Double(i) / 20, y + dy * Double(i) / 20) }
    usleep(200_000)
    post(.leftMouseUp, x + dx, y + dy)
case "screen":
    for s in NSScreen.screens { print(Int(s.frame.width), Int(s.frame.height), s.backingScaleFactor) }
    print("screen capture allowed:", CGPreflightScreenCaptureAccess(), "control allowed:", AXIsProcessTrusted())
case "modes", "mode":
    // The largest desktop up to 1920 wide, with doubled pixels if there is a choice.
    let main = CGMainDisplayID()
    let all = CGDisplayCopyAllDisplayModes(main, [kCGDisplayShowDuplicateLowResolutionModes: true] as CFDictionary) as! [CGDisplayMode]
    if args[0] == "modes" { for m in all { print(m.width, m.height, m.pixelWidth / m.width) } }
    let fits = all.filter { $0.width <= 1920 && $0.isUsableForDesktopGUI() }
    if let m = fits.max(by: { ($0.width * $0.height, $0.pixelWidth) < ($1.width * $1.height, $1.pixelWidth) }) {
        CGDisplaySetDisplayMode(main, m, nil)
        sleep(2)
        print("desktop \(m.width) x \(m.height), \(m.pixelWidth / m.width) pixels per point")
        // The mode belongs to this process. Stay until somebody ends it.
        if args[0] == "mode" { fflush(stdout); pause() }
    }
default:
    fatalError("window <pid> | click x y [n] | right x y | move x y | drag x y x y | screen | mode")
}
