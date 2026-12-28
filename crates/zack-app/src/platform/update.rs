//! Signed updates, through rune-update. The app checks a small signed file on GitHub, downloads a
//! newer version in the background, verifies it and offers one button: Restart to update. Nothing
//! restarts by itself. A copy that cannot replace itself, such as one in a folder of the system or
//! one that was only unpacked, looks too and offers the page of the new version in the same place.
//!
//! A build without a public key never checks. That is every build outside the release workflow.
use crate::state::{State, ToastAct};
use rune::{AppHandle, QuitReason, Tx};
use rune_update::apply::ApplyHostConfig;
use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::feed::{FeedOutcome, StaticJsonFeed, compare_semver};
use rune_update::hooks::{DefaultHooks, UpdateHooks};
use rune_update::machine::{Target, View};
use rune_update::model::{
    InstallKind, LinuxPkgKind, TargetArch, TargetOs, TargetPlatform, UpdateError,
};
use rune_update::platform::{Platform, Report};
use rune_update::service::{Answer, QuitDecision, QuitRequester, Ticket, UpdaterService};
use rune_update::store::{FileUpdateStore, StoreData, UpdateStore};
use rune_update::transport::UreqTransport;
use rune_update::trust::{TrustPolicy, check_monotonic_sequence};
use std::cmp::Ordering;
use std::fs::File;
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

/// Where a person gets that version by hand.
fn page(version: &str) -> String {
    format!("https://github.com/duozokker/zack/releases/tag/v2-desktop-{version}")
}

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
/// The kind of package this copy is, as the feed names it. An AppImage and an unpacked folder on one
/// device are two things: other files, other digests, another state.
fn kind() -> &'static str {
    if std::env::var_os("APPIMAGE").is_some() {
        "linux-x86_64-appimage"
    } else if cfg!(target_os = "linux") {
        "linux-x86_64-zst"
    } else {
        here().map_or("unknown", TargetPlatform::target_key)
    }
}
fn here() -> Option<TargetPlatform> {
    let os = TargetOs::current()?;
    Some(TargetPlatform {
        os,
        arch: TargetArch::current()?,
        install: match os {
            TargetOs::Macos => InstallKind::MacosApp,
            TargetOs::Windows => InstallKind::WindowsBundle,
            TargetOs::Linux if std::env::var_os("APPIMAGE").is_some() => {
                InstallKind::Linux(LinuxPkgKind::AppImage)
            }
            TargetOs::Linux => InstallKind::Linux(LinuxPkgKind::Unpacked),
        },
    })
}
pub(super) fn dir() -> Option<PathBuf> {
    Some(crate::app::data_dir()?.join("updates").join(kind()))
}
fn config() -> UpdaterConfig {
    let mut c = UpdaterConfig::new(super::NAME, super::VERSION)
        .with_user_agent(concat!("zack-app/", env!("CARGO_PKG_VERSION")))
        .with_trust(TrustPolicy {
            ed25519_public_keys: key(KEY).into_iter().collect(),
            // A signed feed from last month is still signed. It must not count again.
            enforce_monotonic_sequence: true,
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
pub(super) fn linux() -> rune_update::linux::LinuxUpdateConfig {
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
pub(super) fn product() -> rune_update::win_install::ProductSpec {
    let spec = rune_update::win_install::ProductSpec::new(
        super::NAME,
        super::APP_ID,
        "zack-app.exe",
        super::VERSION,
    )
    .with_folder(r"Zack\app")
    // What stays after an uninstall is no reason to refuse the folder.
    .with_allowed_existing_exes(vec![super::owned::RECORD.into()])
    .with_app_artifact(APP, ARTIFACT)
    .with_channels(CHANNEL, CHANNEL)
    .with_publisher("Zack")
    .with_homepage("https://github.com/duozokker/zack")
    .with_protected_data_dirs(crate::app::data_dir().into_iter().collect());
    if scheme_is_ours(&spec) {
        spec.with_scheme(super::SCHEME)
    } else {
        spec
    }
}
/// Whether a `zack:` link leads to an installed Zack.
pub(super) fn answers_links() -> bool {
    #[cfg(windows)]
    {
        use rune_update::win_install::{installed_root, registry};
        let spec = product();
        return !spec.scheme.is_empty()
            && registry::scheme_command(super::SCHEME).is_some()
            && installed_root(&spec).is_some();
    }
    #[cfg(not(windows))]
    true
}
/// False if another program answers `zack:` links. It keeps them.
#[cfg(windows)]
fn scheme_is_ours(spec: &rune_update::win_install::ProductSpec) -> bool {
    use rune_update::win_install::{command_points_inside, default_root, installed_root, registry};
    let root = installed_root(spec).or_else(|| default_root(spec));
    let has = registry::scheme_command(super::SCHEME);
    has.is_none_or(|c| root.is_some_and(|r| command_points_inside(&c, &r)))
}

/// Steps of an installer or a running update, which are this same binary with a flag. They exit.
pub(super) fn boot() {
    super::install::boot();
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

/// The highest release this device has seen, for this kind of package. Reading, comparing and
/// writing are one step, also between two copies of Zack that check at the same moment.
struct Seen {
    file: FileUpdateStore,
    lock: PathBuf,
}
impl Seen {
    fn new(dir: &Path) -> Self {
        Self {
            file: FileUpdateStore::new(dir.join("store.json")),
            lock: dir.join("store.lock"),
        }
    }
    fn alone<T>(&self, act: impl FnOnce() -> Result<T, UpdateError>) -> Result<T, UpdateError> {
        let held = || {
            std::fs::create_dir_all(self.lock.parent().unwrap_or(Path::new("")))?;
            let file = File::create(&self.lock)?;
            file.lock()?;
            Ok(file)
        };
        let _held = held().map_err(|e: std::io::Error| UpdateError::io(e.to_string()))?;
        act()
    }
    /// False for a version below one this device was offered before, whatever number its feed has.
    fn newest(&self, version: &str) -> bool {
        let at = self.lock.with_file_name("newest");
        let done = self.alone(|| {
            // A file that holds no version is like none.
            let old = std::fs::read_to_string(&at).unwrap_or_default();
            let old = if compare_semver(&old, &old).is_some() {
                &old
            } else {
                "0.0.0-0"
            };
            let order = compare_semver(version, old);
            if order == Some(Ordering::Greater) {
                std::fs::write(&at, version).map_err(|e| UpdateError::io(e.to_string()))?;
            }
            Ok(order.is_some_and(Ordering::is_ge))
        });
        done.unwrap_or_else(|e| {
            tracing::warn!("no update, the newest version cannot be noted: {e}");
            false
        })
    }
}
impl UpdateStore for Seen {
    fn load(&self) -> Result<StoreData, UpdateError> {
        self.alone(|| self.file.load())
    }
    fn save(&self, data: &StoreData) -> Result<(), UpdateError> {
        self.modify(&mut |now| {
            *now = data.clone();
            true
        })
        .map(drop)
    }
    fn modify(&self, f: &mut dyn FnMut(&mut StoreData) -> bool) -> Result<bool, UpdateError> {
        self.alone(|| {
            let mut back = Ok(());
            let done = self.file.modify(&mut |data| {
                let before = data.sequences_by_channel.clone();
                let changed = f(data);
                back = before.iter().try_for_each(|(channel, old)| {
                    let new = data.sequences_by_channel.get(channel);
                    let (n, digest) = new.map_or((0, ""), |s| (s.last_sequence, &*s.last_digest));
                    check_monotonic_sequence(Some(old), n, digest).map(drop)
                });
                changed && back.is_ok()
            })?;
            back.map(|()| done)
        })
    }
}

/// Looks for a new version and leaves the rest to the person.
struct ByHand(Arc<UpdateEngine>);
impl Platform for ByHand {
    fn version(&self) -> &str {
        super::VERSION
    }
    fn check(&self) -> Result<Option<Target>, String> {
        let here = here().ok_or("there are no packages for this system")?;
        let found = self.0.check_feed_required(here, &[kind()]);
        Ok(match found.map_err(|e| e.to_string())? {
            FeedOutcome::Available(c) => Some(Target::External {
                url: page(&c.offer.version),
                version: c.offer.version,
            }),
            _ => None,
        })
    }
    fn stage(&self, _: Report<'_>) -> Result<(), String> {
        Err("this copy does not replace itself".into())
    }
    fn install(&self) -> Result<(), String> {
        self.stage(&|_, _, _| {})
    }
    fn external(&self) -> bool {
        true
    }
}

/// The updater for how this copy was installed.
fn platform(exe: &Path, config: &UpdaterConfig) -> Option<Arc<dyn Platform>> {
    let dir = config.updates_dir.as_ref()?;
    super::owned::sign(dir);
    let feed = StaticJsonFeed::new(feed()).with_expected_identity(APP, ARTIFACT, CHANNEL);
    let engine = Arc::new(UpdateEngine::new(
        config.clone(),
        Arc::new(feed),
        Arc::new(UreqTransport::new()),
        Arc::new(Seen::new(dir)),
    ));
    let in_place = if may_replace(exe, dir) {
        in_place(exe, config, engine.clone())
    } else {
        None
    };
    Some(in_place.unwrap_or_else(|| Arc::new(ByHand(engine))))
}
/// Only a copy whose files we can prove to be ours is replaced.
fn may_replace(exe: &Path, dir: &Path) -> bool {
    let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let whole = if cfg!(target_os = "macos") {
        exe.ancestors().nth(3).map(Path::to_path_buf)
    } else {
        image
    };
    let Some(app) = whole else {
        return super::install::root(exe).is_some();
    };
    let other = super::owned::stranger_beside(&app, dir);
    if let Some(p) = &other {
        tracing::warn!("no update in place, {} is not ours", p.display());
    }
    other.is_none()
}
fn in_place(
    exe: &Path,
    config: &UpdaterConfig,
    engine: Arc<UpdateEngine>,
) -> Option<Arc<dyn Platform>> {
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
    {
        let _ = config;
        let linux = rune_update::linux::Linux::with_engine(exe, linux(), engine, hooks)?;
        Some(Arc::new(linux))
    }
    #[cfg(windows)]
    {
        let _ = config;
        let options = rune_update::windows::WindowsOptions {
            product: Some(product()),
            ..Default::default()
        };
        Some(rune_update::windows::WindowsPlatform::with_engine(
            exe,
            engine,
            Some(hooks),
            options,
        )?)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (exe, config, engine, hooks);
        None
    }
}

/// A newer version, and what the button does about it.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    /// It is here and checked. Restart into it.
    Restart(String),
    /// This copy cannot replace itself. Open the page to download it.
    Download(String),
}
impl Offer {
    pub fn version(&self) -> &str {
        let (Self::Restart(v) | Self::Download(v)) = self;
        v
    }
}

#[derive(Default)]
pub struct Update {
    service: Option<UpdaterService>,
    /// A check somebody asked for. It says how it ended; the others are silent.
    asked: Option<Ticket>,
    install: Option<Ticket>,
    offer: Option<Offer>,
    /// The last version that came up, and whether it may be offered.
    judged: Option<(String, bool)>,
    /// Somebody asked from the search, which cannot start a check itself.
    pub(crate) wanted: bool,
}
impl Update {
    pub fn offer(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }
    /// For pictures and tests.
    pub fn pretend(&mut self, offer: Offer) {
        self.offer = Some(offer);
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

/// Check for Updates, in the menu bar and in the search.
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
/// The button: restarts into the version that waits, or opens its page.
pub fn take(s: &mut State, tx: &mut Tx) {
    match s.shell.update.offer.clone() {
        Some(Offer::Restart(_)) => restart(s, tx),
        Some(Offer::Download(v)) => {
            if tx.open_url(&page(&v)).is_err() {
                say(s, tx, format!("Zack {v} is on github.com/duozokker/zack"));
            }
        }
        None => {}
    }
}
fn restart(s: &mut State, tx: &mut Tx) {
    if s.shell.update.service.is_some()
        && let Err(why) = s.shell.leave.alone()
    {
        return say(s, tx, why);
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
        View::DownloadRequired(v) => format!("Zack {v} is ready, download it"),
        View::Disabled => "This copy of Zack cannot look for updates".into(),
        View::Error(e) => {
            tracing::warn!("update check: {e}");
            "Could not check for updates. Try again later".into()
        }
        View::Starting | View::Checking | View::Installing(_) => return None,
    })
}

/// Takes the worker's news. True if the screen changed.
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if std::mem::take(&mut s.shell.update.wanted) {
        check(s, tx);
    }
    let spoke = super::leave::spoke(s);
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
            if !spoke {
                words = Some("The update could not be installed. Zack keeps running".into());
            }
        }
    }
    let fresh = proof() && up.install.is_none() && matches!(u.snapshot().state, View::Ready(_));
    if fresh {
        up.install = Some(u.install());
    }
    let offer = match &u.snapshot().state {
        View::Ready(v) | View::Installing(v) => Some(Offer::Restart(v.clone())),
        View::DownloadRequired(v) => Some(Offer::Download(v.clone())),
        _ => None,
    };
    let offer = offer.filter(|o| {
        let known = up.judged.as_ref().filter(|(v, _)| v == o.version());
        let good = match known {
            Some((_, good)) => *good,
            None => dir().is_some_and(|d| Seen::new(&d).newest(o.version())),
        };
        up.judged = Some((o.version().to_string(), good));
        good
    });
    let changed = offer != up.offer;
    up.offer = offer;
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
    /// The engine asks the store. The store must remember over a restart, for each kind of package,
    /// and must not be talked down by a second copy that read it earlier.
    #[test]
    fn an_older_release_never_counts_again() {
        use rune_update::trust::SequenceState;
        assert!(config().trust.enforce_monotonic_sequence);
        let dir = std::env::temp_dir().join(format!("zack-seen-{}", uuid::Uuid::new_v4()));
        let see = |n: u64, digest: &str| {
            let state = SequenceState {
                last_sequence: n,
                last_digest: digest.into(),
            };
            // A new store each time, as after a restart.
            Seen::new(&dir)
                .modify(&mut |d| d.record_channel_sequence(CHANNEL, CHANNEL, state.clone()))
        };
        let last = || {
            let all = Seen::new(&dir).load().unwrap().sequences_by_channel;
            all[CHANNEL].last_sequence
        };
        see(7, "aa").unwrap();
        let early = Seen::new(&dir).load().unwrap();
        // Once more is fine, higher is news.
        see(7, "aa").unwrap();
        see(9, "bb").unwrap();
        assert!(see(8, "cc").is_err(), "a lower sequence");
        assert!(see(9, "cc").is_err(), "the same sequence, another file");
        assert!(Seen::new(&dir).save(&early).is_err(), "an old copy");
        assert_eq!(last(), 9);
        // The rest of the state still moves.
        Seen::new(&dir).write_ready("2.0.0").unwrap();
        assert_eq!(last(), 9);
        // Many at once: whoever is late does not win.
        std::thread::scope(|all| {
            for n in 10..30 {
                all.spawn(move || see(n, "dd"));
            }
        });
        assert_eq!(last(), 29);
        // 0.3.0 was there. 0.2.0 is no news, not even with a higher number in a signed feed.
        let newest = |v: &str| Seen::new(&dir).newest(v);
        assert!(newest("0.3.0") && !newest("0.2.0") && newest("0.3.0"));
        assert!(newest("0.10.0") && !newest("0.9.0") && !newest("words"));
        // Another kind of package keeps its own count.
        let other = dir.join("other");
        assert!(Seen::new(&other).newest("0.2.0"));
        assert!(
            Seen::new(&other)
                .load()
                .unwrap()
                .sequences_by_channel
                .is_empty()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_copy_that_was_not_installed_is_not_replaced() {
        let exe = std::env::current_exe().unwrap();
        assert!(!may_replace(&exe, Path::new("/nowhere")));
        assert!(page("0.3.0").ends_with("/releases/tag/v2-desktop-0.3.0"));
    }
    #[test]
    fn a_check_ends_in_plain_words() {
        for v in [
            View::UpToDate,
            View::DownloadRequired("2.0.0".into()),
            View::Ready("2.0.0".into()),
            View::Error("dns: 0x7f".into()),
        ] {
            let text = outcome(&v).unwrap();
            assert!(!text.contains("0x7f") && text.len() < 60, "{text}");
        }
        assert!(outcome(&View::Checking).is_none());
    }
}
