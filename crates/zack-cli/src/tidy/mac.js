// What only macOS can tell or do about apps. `tidy.rs` runs it with `osascript -l JavaScript` and a
// verb. It answers in JSON.
ObjC.import('AppKit')
const js = ObjC.deepUnwrap

const verbs = {
  // Apps that the system starts for this identifier, wherever they are.
  known(id) {
    return js($.NSWorkspace.sharedWorkspace.URLsForApplicationsWithBundleIdentifier(id).valueForKey('path')) || []
  },
  // Which of these the person allowed before. Anything but a clear yes is a no, so nobody is asked.
  allowed(...services) {
    const tcc = $.NSBundle.bundleWithPath('/System/Library/PrivateFrameworks/TCC.framework')
    if (!tcc.load) return services.map(() => false)
    ObjC.bindFunction('TCCAccessPreflight', ['int', ['id', 'id']])
    return services.map(s => $.TCCAccessPreflight($(s), $()) === 0)
  },
  // Says where it is then, or why it stays. It looks again whether it is the same thing, because a
  // script takes a moment to start.
  trash(path, inode) {
    const [to, why] = [Ref(), Ref()]
    const files = $.NSFileManager.defaultManager
    const now = files.attributesOfItemAtPathError(path, null)
    if (now.isNil() || String(js(now.objectForKey('NSFileSystemFileNumber'))) !== inode) return { why: 'somebody changed it just now' }
    if (files.trashItemAtURLResultingItemURLError($.NSURL.fileURLWithPath(path), to, why)) return { to: js(to[0].path) }
    return { why: js(why[0].localizedDescription) || 'macOS refused' }
  },
}
function run([verb, ...args]) {
  return JSON.stringify(verbs[verb](...args))
}
