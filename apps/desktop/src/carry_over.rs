//! Takes over what earlier builds kept under another identifier: the sign-in in the system
//! keyring and, on Linux, the launcher entry and its icon. Which identifier that was is set at
//! build time (`ZACK_CARRY_OVER_APP_ID`) by the release build of a line of builds that has such
//! installations. Without it there is nothing to take over and nothing here runs. This module
//! stays as long as a release build sets the variable.
#[cfg(target_os = "linux")]
use std::path::Path;

/// The identifier earlier builds used for the keyring service, the desktop entry and the icon.
const OLD_ID: Option<&str> = match option_env!("ZACK_CARRY_OVER_APP_ID") {
    Some(id) if !id.is_empty() => Some(id),
    _ => None,
};

// A mistyped value fails the build instead of quietly carrying nothing over.
const _: () = assert!(
    match OLD_ID {
        Some(id) => valid_id(id),
        None => true,
    },
    "ZACK_CARRY_OVER_APP_ID must be a reverse-DNS identifier (letters, digits, '-', '_' in dot-separated parts) other than APP_ID"
);

/// Reverse-DNS: two or more non-empty parts of ASCII letters, digits, `-` and `_`, joined by
/// dots, and not the app's own identifier.
const fn valid_id(id: &str) -> bool {
    let (bytes, own) = (id.as_bytes(), crate::APP_ID.as_bytes());
    let mut same = bytes.len() == own.len();
    let (mut i, mut dots, mut part) = (0, 0, 0);
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'.' {
            if part == 0 {
                return false;
            }
            dots += 1;
            part = 0;
        } else if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            part += 1;
        } else {
            return false;
        }
        if same && byte != own[i] {
            same = false;
        }
        i += 1;
    }
    dots > 0 && part > 0 && bytes.len() <= 255 && !same
}

/// Where earlier builds kept the desktop session, when this build knows their identifier.
pub fn old_session() -> Option<keyring::Entry> {
    old_session_for(OLD_ID)
}

fn old_session_for(old_id: Option<&str>) -> Option<keyring::Entry> {
    keyring::Entry::new(old_id?, "desktop-session").ok()
}

/// The session in `new`, or the one an earlier build left in `old`, moved to `new`. A session
/// in `new` wins and `old` is not touched. The old entry goes only once `new` holds the same
/// session and reads it back. If the copy can't be made or checked, the old session still
/// signs this start in and the next start tries again. An old entry that can't be read
/// (a locked or refused keyring) is an error, like an unreadable new one, and stays where it is.
pub fn session(new: &keyring::Entry, old: &keyring::Entry) -> Result<Option<String>, keyring::Error> {
    match new.get_password() {
        Err(keyring::Error::NoEntry) => {}
        found => return found.map(Some),
    }
    let data = match old.get_password() {
        Ok(data) => data,
        Err(keyring::Error::NoEntry) => return Ok(None),
        Err(error) => return Err(error),
    };
    if new.set_password(&data).is_ok() && new.get_password().is_ok_and(|copy| copy == data) {
        let _ = old.delete_credential();
    } else {
        // A copy that didn't read back would hide the old entry from the next start.
        let _ = new.delete_credential();
    }
    Ok(Some(data))
}

/// Renames a launcher entry and icon installed under the earlier identifier in `data`
/// (`$XDG_DATA_HOME`) to the new one, and points the `zack://` handler choices in `config`
/// (`$XDG_CONFIG_HOME/mimeapps.list`) and the entry cache at the new name. Earlier builds named
/// the entry for their id; the notification server now looks the icon up under the new one.
/// Nothing outside these user folders is touched. Running it again does nothing.
#[cfg(target_os = "linux")]
pub fn launcher(data: &Path, config: &Path) {
    launcher_for(OLD_ID, data, config);
}

#[cfg(target_os = "linux")]
fn launcher_for(old_id: Option<&str>, data: &Path, config: &Path) {
    let Some(old_id) = old_id else {
        return;
    };
    let applications = data.join("applications");
    let old_entry = applications.join(format!("{old_id}.desktop"));
    let new_entry = applications.join(format!("{}.desktop", crate::APP_ID));
    if old_entry.symlink_metadata().is_err() {
        return;
    }
    if new_entry.symlink_metadata().is_err() {
        let Ok(content) = std::fs::read_to_string(&old_entry) else {
            return;
        };
        let icon = data.join(format!("icons/hicolor/512x512/apps/{}.png", crate::APP_ID));
        let content: String = content
            .lines()
            .map(|line| {
                // i18n-ignore: desktop entry key
                if line.starts_with("Icon=") {
                    format!("Icon={}\n", crate::APP_ID) // i18n-ignore: desktop entry key
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        if (!icon.exists() && write(&icon, crate::theme::ICON_PNG).is_err())
            || write(&new_entry, content.as_bytes()).is_err()
        {
            return;
        }
    }
    let old_name = format!("{old_id}.desktop");
    let new_name = format!("{}.desktop", crate::APP_ID);
    for list in [
        config.join("mimeapps.list"),
        applications.join("mimeapps.list"),
        applications.join("mimeinfo.cache"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&list)
            && text.contains(&old_name)
            && write(&list, text.replace(&old_name, &new_name).as_bytes()).is_err()
        {
            return;
        }
    }
    if std::fs::remove_file(&old_entry).is_err() {
        return;
    }
    let icons = data.join("icons");
    let mut old_icons = vec![icons.join(format!("{old_id}.png"))];
    if let Ok(sizes) = std::fs::read_dir(icons.join("hicolor")) {
        for size in sizes.flatten() {
            for extension in ["png", "svg"] {
                old_icons.push(size.path().join(format!("apps/{old_id}.{extension}")));
            }
        }
    }
    for icon in old_icons {
        let _ = std::fs::remove_file(icon);
    }
}

/// Replaces `path` whole, readable by everyone as desktop entries and icons are.
#[cfg(target_os = "linux")]
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::PermissionsExt};
    let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.as_file().set_permissions(std::fs::Permissions::from_mode(0o644))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        any::Any,
        sync::{Arc, Mutex},
    };

    /// A keyring entry in memory. `fail` makes the named operations answer a refused keyring.
    #[derive(Clone, Default)]
    struct Stand {
        value: Arc<Mutex<Option<String>>>,
        fail: &'static [&'static str],
        /// What a write stores instead of what it was given (a store that mangles it).
        stores: Option<&'static str>,
    }

    impl Stand {
        fn with(value: &str) -> Self {
            Self { value: Arc::new(Mutex::new(Some(value.into()))), ..Self::default() }
        }
        fn entry(&self) -> keyring::Entry {
            keyring::Entry::new_with_credential(Box::new(self.clone()))
        }
        fn value(&self) -> Option<String> {
            self.value.lock().unwrap().clone()
        }
        fn check(&self, operation: &str) -> keyring::Result<()> {
            if self.fail.contains(&operation) {
                return Err(keyring::Error::NoStorageAccess(Box::new(std::io::Error::from(
                    std::io::ErrorKind::PermissionDenied,
                ))));
            }
            Ok(())
        }
    }

    impl keyring::credential::CredentialApi for Stand {
        fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
            self.check("set")?;
            let stored = self.stores.map_or_else(|| String::from_utf8(secret.to_vec()).unwrap(), str::to_owned);
            *self.value.lock().unwrap() = Some(stored);
            Ok(())
        }
        fn get_secret(&self) -> keyring::Result<Vec<u8>> {
            self.check("get")?;
            self.value().map(String::into_bytes).ok_or(keyring::Error::NoEntry)
        }
        fn delete_credential(&self) -> keyring::Result<()> {
            self.check("delete")?;
            self.value.lock().unwrap().take().map(drop).ok_or(keyring::Error::NoEntry)
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    /// An invented earlier identifier; a release build sets the real one.
    const OLD: &str = "de.farnquadrat.zack";

    #[test]
    fn only_a_reverse_dns_identifier_other_than_the_own_is_taken() {
        for good in [OLD, "org.example.zack-desktop", "a.b", "com.example.Zack_2"] {
            assert!(valid_id(good), "{good}");
        }
        for bad in ["", "zack", ".de.x", "de..x", "de.x.", "de.x zack", "de.x';rm", "de/x.y", "dé.x", crate::APP_ID] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn without_an_earlier_identifier_no_old_entry_is_read() {
        assert!(old_session_for(None).is_none());
        assert!(old_session_for(Some(OLD)).is_some());
    }

    const SIGN_IN: &str = r#"{"url":"https://zack.example","token":"zk_old","id":"i","app":true}"#;

    #[test]
    fn an_old_session_moves_to_the_new_entry() {
        let (new, old) = (Stand::default(), Stand::with(SIGN_IN));
        assert_eq!(session(&new.entry(), &old.entry()).unwrap().as_deref(), Some(SIGN_IN));
        assert_eq!(new.value().as_deref(), Some(SIGN_IN));
        assert_eq!(old.value(), None);
        // The next start finds it in the new entry and leaves everything as it is.
        assert_eq!(session(&new.entry(), &old.entry()).unwrap().as_deref(), Some(SIGN_IN));
        assert_eq!(new.value().as_deref(), Some(SIGN_IN));
    }

    #[test]
    fn a_new_session_wins_and_the_old_entry_is_not_touched() {
        let new = Stand::with("new");
        assert_eq!(session(&new.entry(), &Stand::default().entry()).unwrap().as_deref(), Some("new"));
        let old = Stand { fail: &["get", "set", "delete"], ..Stand::with(SIGN_IN) };
        assert_eq!(session(&new.entry(), &old.entry()).unwrap().as_deref(), Some("new"));
        assert_eq!(old.value().as_deref(), Some(SIGN_IN));
    }

    #[test]
    fn neither_entry_means_signed_out() {
        assert_eq!(session(&Stand::default().entry(), &Stand::default().entry()).unwrap(), None);
    }

    #[test]
    fn an_unreadable_old_entry_is_an_error_and_stays() {
        let (new, old) = (Stand::default(), Stand { fail: &["get"], ..Stand::with(SIGN_IN) });
        assert!(matches!(session(&new.entry(), &old.entry()), Err(keyring::Error::NoStorageAccess(_))));
        assert_eq!(old.value().as_deref(), Some(SIGN_IN));
        assert_eq!(new.value(), None);
    }

    #[test]
    fn an_unreadable_new_entry_is_an_error_and_the_old_one_is_not_read() {
        let new = Stand { fail: &["get"], ..Stand::default() };
        let old = Stand { fail: &["get", "delete"], ..Stand::with(SIGN_IN) };
        assert!(matches!(session(&new.entry(), &old.entry()), Err(keyring::Error::NoStorageAccess(_))));
        assert_eq!(old.value().as_deref(), Some(SIGN_IN));
    }

    #[test]
    fn a_failed_write_keeps_the_old_entry_and_still_signs_in() {
        let (new, old) = (Stand { fail: &["set"], ..Stand::default() }, Stand::with(SIGN_IN));
        assert_eq!(session(&new.entry(), &old.entry()).unwrap().as_deref(), Some(SIGN_IN));
        assert_eq!(old.value().as_deref(), Some(SIGN_IN));
        assert_eq!(new.value(), None);
    }

    #[test]
    fn a_copy_that_reads_back_wrong_is_removed_and_the_old_entry_kept() {
        let (new, old) = (Stand { stores: Some("garbled"), ..Stand::default() }, Stand::with(SIGN_IN));
        assert_eq!(session(&new.entry(), &old.entry()).unwrap().as_deref(), Some(SIGN_IN));
        assert_eq!(new.value(), None);
        assert_eq!(old.value().as_deref(), Some(SIGN_IN));
    }

    #[test]
    fn an_old_entry_that_cannot_be_removed_leaves_both_and_the_new_one_wins() {
        let (new, old) = (Stand::default(), Stand { fail: &["delete"], ..Stand::with(SIGN_IN) });
        assert_eq!(session(&new.entry(), &old.entry()).unwrap().as_deref(), Some(SIGN_IN));
        assert_eq!(new.value().as_deref(), Some(SIGN_IN));
        assert_eq!(old.value().as_deref(), Some(SIGN_IN));
    }

    /// The system keyring itself (CI runs it in a throwaway Secret Service session).
    #[test]
    fn native_credential_store_carry_over() {
        if std::env::var("ZACK_TEST_KEYRING").as_deref() != Ok("1") {
            return;
        }
        let account = format!("carry-over-test-{}", std::process::id());
        let old = keyring::Entry::new(OLD, &account).unwrap();
        let new = keyring::Entry::new(crate::APP_ID, &account).unwrap();
        old.set_password("local-test").unwrap();
        let taken = session(&new, &old);
        let copy = new.get_password();
        let left = old.get_password();
        let _ = new.delete_credential();
        let _ = old.delete_credential();
        assert_eq!(taken.unwrap().as_deref(), Some("local-test"));
        assert_eq!(copy.unwrap(), "local-test");
        assert!(matches!(left, Err(keyring::Error::NoEntry)));
    }

    #[cfg(target_os = "linux")]
    mod launcher {
        use super::super::*;
        use super::OLD;
        use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

        fn entry(icon: &str) -> String {
            format!(
                "[Desktop Entry]\nType=Application\nName=Zack\nExec=/opt/zack/zack-desktop %u\nIcon={icon}\n\
                 MimeType=x-scheme-handler/zack;\n"
            )
        }

        struct Home {
            _dir: tempfile::TempDir,
            data: PathBuf,
            config: PathBuf,
        }

        fn home() -> Home {
            let dir = tempfile::tempdir().unwrap();
            let (data, config) = (dir.path().join("share"), dir.path().join("config"));
            fs::create_dir_all(data.join("applications")).unwrap();
            fs::create_dir_all(&config).unwrap();
            Home { _dir: dir, data, config }
        }

        fn names(dir: &Path) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(dir)
                .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            names.sort();
            names
        }

        fn old_install(home: &Home) {
            let old = |path: &str| home.data.join(path.replace("OLD", OLD));
            fs::write(old("applications/OLD.desktop"), entry(OLD)).unwrap();
            fs::create_dir_all(old("icons/hicolor/512x512/apps")).unwrap();
            fs::write(old("icons/hicolor/512x512/apps/OLD.png"), b"png").unwrap();
            fs::write(old("applications/mimeinfo.cache"), "[MIME Cache]\nx-scheme-handler/zack=OLD.desktop;\n".replace("OLD", OLD)).unwrap();
            fs::write(
                home.config.join("mimeapps.list"),
                "[Default Applications]\nx-scheme-handler/zack=OLD.desktop\ntext/plain=gedit.desktop\n".replace("OLD", OLD),
            )
            .unwrap();
        }

        #[test]
        fn renames_the_entry_and_icon_and_points_the_link_handler_at_it() {
            let home = home();
            old_install(&home);
            launcher_for(Some(OLD), &home.data, &home.config);
            launcher_for(Some(OLD), &home.data, &home.config);
            let new_name = format!("{}.desktop", crate::APP_ID);
            assert_eq!(names(&home.data.join("applications")), [new_name.clone(), "mimeinfo.cache".into()]);
            let written = fs::read_to_string(home.data.join("applications").join(&new_name)).unwrap();
            assert_eq!(written, entry(crate::APP_ID));
            let mode = fs::metadata(home.data.join("applications").join(&new_name)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o644);
            let icons = home.data.join("icons/hicolor/512x512/apps");
            assert_eq!(names(&icons), [format!("{}.png", crate::APP_ID)]);
            assert_eq!(fs::read(icons.join(format!("{}.png", crate::APP_ID))).unwrap(), crate::theme::ICON_PNG);
            let list = fs::read_to_string(home.config.join("mimeapps.list")).unwrap();
            assert_eq!(list, format!("[Default Applications]\nx-scheme-handler/zack={new_name}\ntext/plain=gedit.desktop\n"));
            let cache = fs::read_to_string(home.data.join("applications/mimeinfo.cache")).unwrap();
            assert!(cache.contains(&new_name) && !cache.contains(OLD));
        }

        #[test]
        fn an_entry_already_under_the_new_name_stays_and_the_old_one_goes() {
            let home = home();
            old_install(&home);
            let new_entry = home.data.join(format!("applications/{}.desktop", crate::APP_ID));
            fs::write(&new_entry, "mine").unwrap();
            launcher_for(Some(OLD), &home.data, &home.config);
            assert_eq!(fs::read_to_string(&new_entry).unwrap(), "mine");
            assert!(!home.data.join(format!("applications/{OLD}.desktop")).exists());
            assert!(!home.data.join(format!("icons/hicolor/512x512/apps/{OLD}.png")).exists());
        }

        #[test]
        fn a_linked_entry_becomes_a_file_and_its_target_stays() {
            let home = home();
            let unpacked = home.data.parent().unwrap().join("Zack");
            fs::create_dir_all(&unpacked).unwrap();
            fs::write(unpacked.join(format!("{OLD}.desktop")), entry(OLD)).unwrap();
            std::os::unix::fs::symlink(
                unpacked.join(format!("{OLD}.desktop")),
                home.data.join(format!("applications/{OLD}.desktop")),
            )
            .unwrap();
            launcher_for(Some(OLD), &home.data, &home.config);
            assert_eq!(names(&home.data.join("applications")), [format!("{}.desktop", crate::APP_ID)]);
            assert!(unpacked.join(format!("{OLD}.desktop")).exists());
        }

        #[test]
        fn without_an_earlier_identifier_nothing_is_renamed() {
            let home = home();
            old_install(&home);
            let before = (names(&home.data.join("applications")), fs::read_to_string(home.config.join("mimeapps.list")).unwrap());
            launcher_for(None, &home.data, &home.config);
            assert_eq!(names(&home.data.join("applications")), before.0);
            assert_eq!(fs::read_to_string(home.config.join("mimeapps.list")).unwrap(), before.1);
            assert_eq!(names(&home.data.join("icons/hicolor/512x512/apps")), [format!("{OLD}.png")]);
        }

        #[test]
        fn without_an_old_entry_nothing_is_written() {
            let home = home();
            launcher_for(Some(OLD), &home.data, &home.config);
            assert!(names(&home.data.join("applications")).is_empty());
            assert!(!home.data.join("icons").exists());
            // A dangling link can't be read: it stays for the person to see, nothing is half done.
            let dangling = home.data.join(format!("applications/{OLD}.desktop"));
            std::os::unix::fs::symlink(home.data.join("gone"), &dangling).unwrap();
            launcher_for(Some(OLD), &home.data, &home.config);
            assert_eq!(names(&home.data.join("applications")), [format!("{OLD}.desktop")]);
        }
    }
}
