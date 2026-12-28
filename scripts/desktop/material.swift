// PROBE, removed before review. Every candidate material side by side over what stdin names.
import AppKit
if CommandLine.arguments.contains("reduced") {
    print(NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency); exit(0)
}
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 160, y: 150, width: 1440, height: 820), styleMask: [.titled, .closable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
window.titlebarAppearsTransparent = true
window.isOpaque = false
window.backgroundColor = .clear
let all: [(String, NSVisualEffectView.Material?)] = [("sidebar", .sidebar), ("under", .underWindowBackground), ("hud", .hudWindow), ("popover", .popover), ("menu", .menu), ("fullscreen", .fullScreenUI), ("glass", nil), ("glass-clear", nil)]
let root = NSView(frame: NSRect(x: 0, y: 0, width: 1440, height: 820))
window.contentView = root
for (i, (name, material)) in all.enumerated() {
    let frame = NSRect(x: CGFloat(i % 4) * 360, y: CGFloat(1 - i / 4) * 410, width: 360, height: 410)
    if let material {
        let v = NSVisualEffectView(frame: frame)
        v.material = material; v.blendingMode = .behindWindow; v.state = .followsWindowActiveState
        root.addSubview(v)
    } else if #available(macOS 26.0, *) {
        let v = NSGlassEffectView(frame: frame)
        v.style = name == "glass" ? .regular : .clear; v.cornerRadius = 0
        root.addSubview(v)
    }
    let label = NSTextField(labelWithString: name)
    label.frame = NSRect(x: frame.minX + 20, y: frame.minY + 10, width: 200, height: 20)
    root.addSubview(label)
}
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
Thread.detachNewThread {
    while let line = readLine() {
        DispatchQueue.main.async { window.appearance = NSAppearance(named: line == "light" ? .aqua : .darkAqua) }
    }
    DispatchQueue.main.async { app.terminate(nil) }
}
app.run()
