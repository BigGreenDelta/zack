//! The light icon, for whoever finds the dark one lost on their desk. The files of an installed app
//! are signed or belong to the system, so nothing of them changes: a Mac and Windows show it while
//! Zack is open, a Linux desktop always, because the icons it reads are on Zack's own list.

/// Shows the light icon from now on, or the usual one again. Called where the window lives.
pub fn show(light: bool) {
    if !super::still() && !cfg!(test) {
        system::show(light);
    }
}
/// At the start. The usual icon is there without us.
pub(super) fn start(light: bool) {
    if light {
        show(true);
    }
}

#[cfg(target_os = "linux")]
pub(super) use system::chosen;

#[cfg(target_os = "linux")]
mod system {
    use std::sync::atomic::{AtomicBool, Ordering};

    static LIGHT: AtomicBool = AtomicBool::new(false);

    pub fn show(light: bool) {
        LIGHT.store(light, Ordering::Release);
        // Only an installed Zack has icons in the menu. It compares them, so this is cheap.
        std::thread::spawn(|| super::super::install::refresh(true));
    }
    /// The icon that goes where `name`, such as `48x48`, is asked for, if it is not the usual one.
    pub fn chosen(name: &str) -> Option<&'static [u8]> {
        LIGHT.load(Ordering::Acquire).then(|| of(name)).flatten()
    }
    fn of(name: &str) -> Option<&'static [u8]> {
        Some(match name {
            "16x16" => include_bytes!("../../assets/icon/light/16.png"),
            "24x24" => include_bytes!("../../assets/icon/light/24.png"),
            "32x32" => include_bytes!("../../assets/icon/light/32.png"),
            "48x48" => include_bytes!("../../assets/icon/light/48.png"),
            "64x64" => include_bytes!("../../assets/icon/light/64.png"),
            "128x128" => include_bytes!("../../assets/icon/light/128.png"),
            "256x256" => include_bytes!("../../assets/icon/light/256.png"),
            "512x512" => include_bytes!("../../assets/icon/light/512.png"),
            _ => return None,
        })
    }

    #[cfg(test)]
    mod tests {
        /// A size without a light picture would leave half of the desktop dark.
        #[test]
        fn every_size_has_a_light_one() {
            let sizes = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/hicolor");
            for size in std::fs::read_dir(sizes).unwrap().flatten() {
                let name = size.file_name().into_string().unwrap();
                assert!(name == "scalable" || super::of(&name).is_some(), "{name}");
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use std::sync::Mutex;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(
            thread: u32,
            each: unsafe extern "system" fn(isize, isize) -> i32,
            with: isize,
        ) -> i32;
        fn CreateIconFromResourceEx(
            bits: *const u8,
            size: u32,
            icon: i32,
            version: u32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> isize;
        fn SendMessageW(window: isize, message: u32, w: usize, l: isize) -> isize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    const SET_ICON: u32 = 0x80;
    /// `ICON_SMALL` is in the title bar, `ICON_BIG` in the taskbar.
    static PICTURES: [&[u8]; 2] = [
        include_bytes!("../../assets/icon/light/32.png"),
        include_bytes!("../../assets/icon/light/256.png"),
    ];
    /// Made once and kept, because windows go on using them.
    static ICONS: Mutex<Option<[isize; 2]>> = Mutex::new(None);

    pub fn show(light: bool) {
        let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
        let made = *icons.get_or_insert_with(|| {
            PICTURES.map(|png| {
                // SAFETY: the bytes are a whole PNG in this program. The call copies them.
                unsafe {
                    CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, 0, 0, 0)
                }
            })
        });
        // Without an icon of its own a window shows the one of its program.
        let shown = if light { made } else { [0, 0] };
        // SAFETY: `each` runs during this call only, so what `with` points to is still there.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), each, (&raw const shown) as isize);
        }
    }
    unsafe extern "system" fn each(window: isize, with: isize) -> i32 {
        // SAFETY: `show` passes the address of two icons and waits.
        let icons = unsafe { *(with as *const [isize; 2]) };
        for (slot, icon) in icons.into_iter().enumerate() {
            // SAFETY: a window of this very thread, so the message is handled right here.
            unsafe { SendMessageW(window, SET_ICON, slot, icon) };
        }
        1
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{CStr, c_char, c_void};

    type Id = *mut c_void;
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
        fn pthread_main_np() -> i32;
    }
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    static PICTURE: &[u8] = include_bytes!("../../assets/icon/light/mac.png");

    fn class(name: &CStr) -> Id {
        // SAFETY: the name ends with a zero.
        unsafe { objc_getClass(name.as_ptr()) }
    }
    fn word(name: &CStr) -> Id {
        // SAFETY: the name ends with a zero.
        unsafe { sel_registerName(name.as_ptr()) }
    }

    pub fn show(light: bool) {
        // SAFETY: takes nothing and only answers.
        if unsafe { pthread_main_np() } != 1 {
            return;
        }
        // SAFETY: each call has the types that AppKit declares for this method, on the main thread.
        // The picture is in the program for good, and what `alloc` made is released once.
        unsafe {
            let send = objc_msgSend as unsafe extern "C" fn();
            let ask: unsafe extern "C" fn(Id, Id) -> Id = std::mem::transmute(send);
            let give: unsafe extern "C" fn(Id, Id, Id) -> Id = std::mem::transmute(send);
            let bytes: unsafe extern "C" fn(Id, Id, *const u8, usize) -> Id =
                std::mem::transmute(send);
            let app = ask(class(c"NSApplication"), word(c"sharedApplication"));
            let set = word(c"setApplicationIconImage:");
            if !light {
                // Nothing means the icon of the app itself.
                give(app, set, std::ptr::null_mut());
                return;
            }
            let data = bytes(
                class(c"NSData"),
                word(c"dataWithBytes:length:"),
                PICTURE.as_ptr(),
                PICTURE.len(),
            );
            let made = ask(class(c"NSImage"), word(c"alloc"));
            let image = give(made, word(c"initWithData:"), data);
            if !image.is_null() {
                give(app, set, image);
                ask(image, word(c"release"));
            }
        }
    }
}
