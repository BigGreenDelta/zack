// A window behind everything else that shows one colour or picture. For pictures of glass.
//   backdrop            reads lines from stdin: `#rrggbb`, `split #rrggbb #rrggbb` or a path to a picture
import AppKit

func color(_ s: Substring) -> NSColor {
    let n = Int(s.dropFirst(), radix: 16)!
    return NSColor(srgbRed: CGFloat(n >> 16 & 255) / 255, green: CGFloat(n >> 8 & 255) / 255, blue: CGFloat(n & 255) / 255, alpha: 1)
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let screen = NSScreen.screens[0].frame
let window = NSWindow(contentRect: screen, styleMask: .borderless, backing: .buffered, defer: false)
window.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
window.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle]
window.ignoresMouseEvents = true
let view = NSImageView(frame: NSRect(origin: .zero, size: screen.size))
view.imageScaling = .scaleAxesIndependently
window.contentView = view
window.orderFront(nil)
func show(_ line: String) {
    if !line.hasPrefix("#") && !line.hasPrefix("split") { view.image = NSImage(contentsOfFile: line); return }
    let colors = line.split(separator: " ").filter { $0.hasPrefix("#") }.map(color)
    view.image = NSImage(size: screen.size, flipped: false) { r in
        for (i, c) in colors.enumerated() {
            c.setFill()
            NSRect(x: r.width * CGFloat(i) / CGFloat(colors.count), y: 0, width: r.width / CGFloat(colors.count), height: r.height).fill()
        }
        return true
    }
}
Thread.detachNewThread {
    while let line = readLine() { DispatchQueue.main.async { show(line) } }
    DispatchQueue.main.async { app.terminate(nil) }
}
app.run()
