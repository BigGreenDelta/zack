//! Signed updates, through rune-update. The app checks a small signed file on GitHub, downloads a
//! newer version in the background, verifies it and offers one button: Restart to update. Nothing
//! restarts by itself.
//!
//! A build without a public key never checks. That is every build outside the release workflow.
use crate::state::{State, ToastAct};
use rune::{AppHandle, QuitReason, Tx};
use rune_update::apply::ApplyHostConfig;
use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::feed::StaticJsonFeed;
use rune_update::hooks::{DefaultHooks, UpdateHooks};
use rune_update::machine::View;
use rune_update::platform::Platform;
use rune_update::service::{Answer, QuitDecision, QuitRequester, Ticket, UpdaterService};
use rune_update::store::{FileUpdateStore, UpdateStore};
use rune_update::transport::UreqTransport;
use rune_update::trust::TrustPolicy;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The Ed25519 key that signs releases, base64. The release workflow takes it from
/// `scripts/desktop/update-key.pub`, and only if it holds the other half too.
const KEY: Option<&str> = option_env!("ZACK_UPDATE_PUBLIC_KEY");
/// One release of its own that is no version. Its only file is replaced by every published one, see
/// `scripts/desktop/publish-feed.py`. An installed app keeps this address for good, so it must not
/// depend on which release GitHub calls "Latest": other things in this repository are released too.
const FEED: &str = "https://github.com/duozokker/zack/releases/download/app-updates/latest.json";
/// Where this build looks. Only `scripts/desktop/prove-update.py` builds with another address.
fn feed() -> &'static str {
    option_env!("ZACK_UPDATE_FEED").unwrap_or(FEED)
}
/// Names in the signed file. Another app's release never fits.
pub const APP: &str = "zack";
pub const ARTIFACT: &str = "desktop";
pub const CHANNEL: &str = "stable";
const EVERY: Duration = Duration::from_secs(4 * 60 * 60);

/// `zack-app --version`. The updater runs a new version with it before it trusts it.
pub fn version() -> String {
    format!("{APP} {} ({CHANNEL})", super::VERSION)
}

/// `scripts/desktop/prove-update.py`: check at once, and restart as soon as a version is ready.
/// Development builds only.
fn proof() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ZACK_UPDATE_PROOF").is_some()
}

fn key(text: Option<&str>) -> Option<[u8; 32]> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text?.trim())
        .ok()?;
    bytes.try_into().ok()
}
fn dir() -> Option<PathBuf> {
    Some(crate::app::data_dir()?.join("updates"))
}
fn config() -> UpdaterConfig {
    let mut c = UpdaterConfig::new(super::NAME, super::VERSION)
        .with_user_agent(concat!("zack-app/", env!("CARGO_PKG_VERSION")))
        .with_trust(TrustPolicy {
            ed25519_public_keys: key(KEY).into_iter().collect(),
            ..TrustPolicy::default()
        });
    c.app_slug = APP.into();
    c.bundle_id = super::APP_ID.into();
    c.updates_dir = dir();
    c.gui_exe_names = vec!["zack-app".into(), "zack-app.exe".into()];
    // The CLI ships next to the app and keeps running through an update.
    c.excluded_sibling_binaries = vec!["zack".into(), "zack.exe".into()];
    c.initial_delay = Duration::from_secs(if proof() { 1 } else { 20 });
    c.check_interval = EVERY;
    c
}
#[cfg(target_os = "linux")]
fn linux() -> rune_update::linux::LinuxUpdateConfig {
    rune_update::linux::LinuxUpdateConfig::from_updater(&config())
        // The folder it installs to and the name of the binary inside.
        .with_package_name("zack-app")
        .with_version_banner_prefix(APP)
        .with_url_scheme(super::SCHEME)
        .with_wm_class(super::APP_ID)
        .with_appimage_inner_bin(Some("zack-app".into()))
}
/// What the Windows installer registers: Start menu, Apps & features, `zack://`.
#[cfg(windows)]
fn product() -> rune_update::win_install::ProductSpec {
    rune_update::win_install::ProductSpec::new(
        super::NAME,
        super::APP_ID,
        "zack-app.exe",
        super::VERSION,
    )
    .with_folder(super::NAME)
    .with_scheme(super::SCHEME)
    .with_app_artifact(APP, ARTIFACT)
    .with_channels(CHANNEL, CHANNEL)
    .with_publisher("Zack")
    .with_homepage("https://github.com/duozokker/zack")
    .with_protected_data_dirs(crate::app::data_dir().into_iter().collect())
}

/// Steps of an installer or a running update, which are this same binary with a flag. They exit.
pub(super) fn boot() {
    #[cfg(windows)]
    rune_update::win_install::cli::run_if_asked_with_product(
        || Some(product()),
        crate::app::data_dir,
    );
    let host = ApplyHostConfig::new(crate::app::data_dir);
    #[cfg(target_os = "linux")]
    let host = host.with_linux(linux);
    #[cfg(windows)]
    let host = host.with_windows(|| rune_update::windows::supervisor::SupervisorConfig {
        product: Some(product()),
        ..Default::default()
    });
    rune_update::apply::run_if_asked_with(host);
}

/// The updater for how this copy was installed. `None` for a plain binary.
fn platform(exe: &Path, config: &UpdaterConfig) -> Option<Arc<dyn Platform>> {
    let store: Arc<dyn UpdateStore> = Arc::new(FileUpdateStore::new(
        config.updates_dir.as_ref()?.join("store.json"),
    ));
    let feed = StaticJsonFeed::new(feed()).with_expected_identity(APP, ARTIFACT, CHANNEL);
    let engine = Arc::new(UpdateEngine::new(
        config.clone(),
        Arc::new(feed),
        Arc::new(UreqTransport::new()),
        store,
    ));
    let hooks: Arc<dyn UpdateHooks> = Arc::new(DefaultHooks);
    #[cfg(target_os = "macos")]
    return Some(Arc::new(rune_update::macos::MacPlatform::with_engine(
        exe,
        config.clone(),
        rune_update::macos::MacUpdateConfig::default(),
        engine,
        hooks,
    )?));
    #[cfg(target_os = "linux")]
    return Some(Arc::new(rune_update::linux::Linux::with_engine(
        exe,
        linux(),
        engine,
        hooks,
    )?));
    #[cfg(windows)]
    return Some(rune_update::windows::WindowsPlatform::with_engine(
        exe,
        engine,
        Some(hooks),
        rune_update::windows::WindowsOptions {
            product: Some(product()),
            ..Default::default()
        },
    )?);
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (exe, engine, hooks);
        None
    }
}

#[derive(Default)]
pub struct Update {
    service: Option<UpdaterService>,
    /// A check somebody asked for. It says how it ended; the others are silent.
    asked: Option<Ticket>,
    install: Option<Ticket>,
    /// The version that waits for a restart.
    ready: Option<String>,
}
impl Update {
    pub fn ready(&self) -> Option<&str> {
        self.ready.as_deref()
    }
    /// For pictures and tests.
    pub fn pretend_ready(&mut self, version: &str) {
        self.ready = Some(version.into());
    }
    pub(super) fn start(&mut self, app: AppHandle<State>) {
        if self.service.is_some() || key(KEY).is_none() {
            return;
        }
        let config = config();
        let wake = app.clone();
        let quit: QuitRequester = Arc::new(move |_, reply| {
            let reply = Mutex::new(Some(reply));
            let wake = app.clone();
            app.request_quit_then(QuitReason::Update, move |yes| {
                let reply = reply.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(reply) = reply {
                    reply(if yes {
                        QuitDecision::Approved
                    } else {
                        QuitDecision::Cancelled
                    });
                }
                wake.update(|s: &mut State, tx: &mut Tx| {
                    poll(s, tx);
                });
            });
        });
        let made = config.clone();
        self.service = Some(UpdaterService::start(
            &config,
            Box::new(move || platform(&std::env::current_exe().ok()?, &made)),
            None,
            None,
            Some(quit),
            Some(Arc::new(move || {
                wake.update(|s: &mut State, tx: &mut Tx| {
                    poll(s, tx);
                });
            })),
        ));
    }
    pub(super) fn focused(&mut self, yes: bool) {
        if let Some(u) = &mut self.service {
            u.set_app_focused(yes);
        }
    }
    pub(super) fn quitting(&mut self) {
        if let Some(u) = &mut self.service {
            u.quitting();
        }
    }
}

/// The menu bar's Check for Updates.
pub fn check(s: &mut State, tx: &mut Tx) {
    match &mut s.shell.update.service {
        Some(u) => {
            s.shell.update.asked = Some(u.check());
            say(s, tx, "Checking for updates");
        }
        None => {
            let text = format!("Zack {}. This build does not update itself", super::VERSION);
            say(s, tx, text);
        }
    }
}
/// Restart into the version that waits.
pub fn restart(s: &mut State, tx: &mut Tx) {
    if s.shell.update.service.is_some() && !s.shell.leave.alone() {
        let text = "Another Zack window is open. Close it, then restart to update";
        return say(s, tx, text);
    }
    if let Some(u) = &mut s.shell.update.service {
        s.shell.update.install = Some(u.install());
        poll(s, tx);
    }
}
fn say(s: &mut State, tx: &mut Tx, text: impl Into<String>) {
    s.say(text, ToastAct::None);
    s.arm(tx);
}
/// What a check somebody asked for ended with, in words.
fn outcome(v: &View) -> Option<String> {
    Some(match v {
        View::UpToDate | View::Idle => format!("Zack {} is the newest version", super::VERSION),
        View::Downloading(v) => format!("Downloading Zack {v}"),
        View::Ready(v) | View::Installed(v) => format!("Zack {v} is ready. Restart to update"),
        View::DownloadRequired(v) => format!("Zack {v} is out. Download it from GitHub"),
        View::Disabled => "This copy of Zack cannot update itself. Download the new one".into(),
        View::Error(e) => {
            tracing::warn!("update check: {e}");
            "Could not check for updates. Try again later".into()
        }
        View::Starting | View::Checking | View::Installing(_) => return None,
    })
}

/// Takes the worker's news. True if the screen changed.
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let up = &mut s.shell.update;
    let Some(u) = &mut up.service else {
        return false;
    };
    u.poll();
    if proof() {
        println!("update: {:?}", u.snapshot().state);
    }
    let mut words = None;
    if let Some(Answer::Checked(v)) = up.asked.and_then(|t| u.take_answer(t)) {
        up.asked = None;
        words = outcome(&v);
    }
    if let Some(Answer::Installed(done)) = up.install.and_then(|t| u.take_answer(t)) {
        up.install = None;
        if let Err(e) = done {
            tracing::warn!("update not installed: {e}");
            tx.cancel_quit();
            s.shell.leave.share();
            // Unsent text is the reason, and the window just said so.
            if !s.shell.leave.warned() {
                words = Some("The update could not be installed. Zack keeps running".into());
            }
        }
    }
    let fresh = proof() && up.install.is_none() && matches!(u.snapshot().state, View::Ready(_));
    if fresh {
        up.install = Some(u.install());
    }
    let ready = match &u.snapshot().state {
        View::Ready(v) | View::Installing(v) => Some(v.clone()),
        _ => None,
    };
    let changed = ready != up.ready;
    up.ready = ready;
    if u.take_handoff_quit() {
        if u.relaunches() {
            tx.relaunch();
        } else {
            tx.quit();
        }
    }
    let spoke = words.is_some();
    if let Some(words) = words {
        say(s, tx, words);
    }
    changed | spoke
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_32_bytes_or_none() {
        assert!(key(None).is_none() && key(Some("")).is_none() && key(Some("AAAA")).is_none());
        assert_eq!(
            key(Some(" BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=\n")),
            Some([7; 32])
        );
    }
    /// An installed app can never be told another address.
    #[test]
    fn the_feed_belongs_to_no_version() {
        assert_eq!(
            FEED,
            "https://github.com/duozokker/zack/releases/download/app-updates/latest.json"
        );
    }
    #[test]
    fn a_build_without_a_key_says_so() {
        let mut s = State::mock();
        check(&mut s, &mut Tx::default());
        assert!(s.toast.unwrap().text.contains("does not update itself"));
        config().validate().unwrap();
    }
    #[test]
    fn a_check_ends_in_plain_words() {
        for v in [
            View::UpToDate,
            View::Ready("2.0.0".into()),
            View::Error("dns: 0x7f".into()),
        ] {
            let text = outcome(&v).unwrap();
            assert!(!text.contains("0x7f") && text.len() < 60, "{text}");
        }
        assert!(outcome(&View::Checking).is_none());
    }
}
