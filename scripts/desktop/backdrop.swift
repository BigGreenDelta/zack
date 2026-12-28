// A window behind everything else that shows one colour or picture. For pictures of glass.
//   backdrop            reads lines from stdin: `#rrggbb` or a path to a picture
import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let screen = NSScreen.screens[0].frame
let window = NSWindow(contentRect: screen, styleMask: .borderless, backing: .buffered, defer: false)
window.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
window.ignoresMouseEvents = true
let view = NSImageView(frame: NSRect(origin: .zero, size: screen.size))
view.imageScaling = .scaleAxesIndependently
view.wantsLayer = true
window.contentView = view
window.orderFront(nil)
func show(_ line: String) {
    guard line.hasPrefix("#"), let n = Int(line.dropFirst(), radix: 16) else {
        view.image = NSImage(contentsOfFile: line)
        return
    }
    view.image = nil
    view.layer?.backgroundColor = CGColor(srgbRed: CGFloat(n >> 16 & 255) / 255, green: CGFloat(n >> 8 & 255) / 255, blue: CGFloat(n & 255) / 255, alpha: 1)
}
Thread.detachNewThread {
    while let line = readLine() { DispatchQueue.main.async { show(line) } }
    DispatchQueue.main.async { app.terminate(nil) }
}
app.run()
