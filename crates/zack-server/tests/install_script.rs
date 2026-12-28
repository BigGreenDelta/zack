//! Runs the real install.sh against a signed release in a folder. Only the programs that belong to
//! another system or to the network are replaced: `curl` copies files, a Mac's `ditto`, `open`,
//! `sysctl` and `uname` do as much as the script needs. HOME is always a temporary folder.
#![cfg(unix)]
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

struct Lab {
    dir: PathBuf,
    script: PathBuf,
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn program(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn sh(dir: &Path, line: &str) -> String {
    let out = Command::new("sh")
        .arg("-ec")
        .arg(line)
        .current_dir(dir)
        .output();
    let out = out.unwrap();
    assert!(
        out.status.success(),
        "{line}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
impl Lab {
    /// A release whose programs write down how they were started.
    fn new(system: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("zack-install-{}", uuid::Uuid::new_v4()));
        for d in ["home", "bin", "release", "apps"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        let log = dir.join("log");
        let note = |name: &str| format!("echo \"{name} $*\" >>'{}'", log.display());
        let app = format!(
            "{}\ncase $1 in\n--install-linux) mkdir -p \"$HOME/.local/bin\"; cp \"$0\" \"$HOME/.local/bin/zack-app\";;\n--uninstall-linux) rm -f \"$HOME/.local/bin/zack-app\";;\n--unsent) cat \"$2\";;\nesac",
            note("zack-app")
        );
        let release = dir.join("release");
        program(
            &release.join("zack-x86_64-unknown-linux-gnu"),
            &note("zack"),
        );
        program(&release.join("Zack/bin/zack"), &note("zack"));
        program(&release.join("Zack/bin/zack-app"), &app);
        let bundle = release.join("mac/Zack.app/Contents");
        program(&bundle.join("MacOS/zack-app"), &app);
        program(&bundle.join("Resources/bin/zack"), &note("zack"));
        fs::write(bundle.join("Info.plist"), "io.github.duozokker.zack").unwrap();
        sh(
            &release,
            "tar -czf Zack-linux-x64.tar.gz Zack; tar -cf Zack-macos.zip -C mac Zack.app",
        );
        sh(
            &release,
            "openssl genpkey -algorithm ed25519 -out ../key.pem 2>/dev/null",
        );
        let lab = Self {
            script: dir.join("install.sh"),
            dir,
        };
        lab.sign();

        let bin = lab.dir.join("bin");
        program(
            &bin.join("curl"),
            &format!(
                "while [ $# -gt 0 ]; do case $1 in -o) out=$2; shift;; https://*) url=$1;; esac; shift; done\ncp '{}'/\"${{url##*/}}\" \"$out\"",
                release.display()
            ),
        );
        program(
            &bin.join("uname"),
            &format!("case $1 in -s) echo {system};; *) echo x86_64;; esac"),
        );
        program(
            &bin.join("ditto"),
            "mkdir -p \"$4\"; tar -xf \"$3\" -C \"$4\"",
        );
        program(&bin.join("open"), &note("open"));
        program(&bin.join("nohup"), &note("nohup"));
        program(&bin.join("sysctl"), "exit 1");
        program(&bin.join("pgrep"), "exit 1");
        let pem = sh(&lab.dir, "openssl pkey -in key.pem -pubout");
        let ssh = sh(
            &lab.dir,
            r"{ printf '\0\0\0\013ssh-ed25519\0\0\0\040'; openssl pkey -in key.pem -pubout -outform DER | tail -c 32; } | base64 -w0",
        );
        let text = include_str!("../src/install.sh")
            .replace("@BASE@", "https://release.example")
            .replace("@KEY@", pem.trim_end())
            .replace("@SSH_KEY@", &format!("ssh-ed25519 {ssh}"))
            .replace("@ORIGIN@", "https://zack.example");
        fs::write(&lab.script, text).unwrap();
        lab
    }
    fn sign(&self) {
        let script = format!("{ROOT}/scripts/sshsig.sh");
        sh(
            &self.dir.join("release"),
            &format!(
                "sha256sum zack-* Zack-* >SHA256SUMS
                 openssl pkeyutl -sign -inkey ../key.pem -rawin -in SHA256SUMS -out SHA256SUMS.sig
                 '{script}' ../key.pem SHA256SUMS"
            ),
        );
    }
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.dir.join("bin").display());
        Command::new("sh")
            .arg(&self.script)
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .env("HOME", self.dir.join("home"))
            .env("PATH", path)
            .env("ZACK_APPS_DIR", self.dir.join("apps"))
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let out = self.run(args, env);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        text
    }
    fn log(&self) -> Vec<String> {
        let log = self.dir.join("log");
        // The app starts in the background.
        std::thread::sleep(std::time::Duration::from_millis(300));
        let text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(log);
        text.lines().map(str::to_owned).collect()
    }
    /// Every file and link below the home and the apps folder.
    fn left(&self) -> String {
        sh(&self.dir, "find home apps ! -type d | sort")
    }
}
const SCREEN: [(&str, &str); 1] = [("DISPLAY", ":0")];
const CONNECT: &str = "zack connect --url https://zack.example";

#[test]
fn linux_gets_the_app_and_the_command_and_gives_them_back() {
    let lab = Lab::new("Linux");
    let home = lab.dir.join("home");
    fs::write(home.join(".profile"), "umask 077\n").unwrap();
    let text = lab.ok(&[], &SCREEN);
    assert!(
        text.starts_with("Zack is in your applications\nNew terminals know"),
        "{text}"
    );
    let app = home.join(".local/bin/zack-app");
    let started = format!("nohup {}", app.display());
    assert_eq!(lab.log(), ["zack-app --install-linux", CONNECT, &started]);
    let profile = fs::read_to_string(home.join(".profile")).unwrap();
    assert!(profile.starts_with("umask 077\n") && profile.contains(".local/bin:$PATH"));

    // Again: an update in place, and no second line in the profile.
    lab.ok(&[], &SCREEN);
    assert_eq!(fs::read_to_string(home.join(".profile")).unwrap(), profile);
    lab.log();

    // Edits that never left this computer stay, and the script says where they are.
    let data = home.join(".local/share/zack-app");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("sent.sqlite3"), "[]").unwrap();
    fs::write(data.join("unsent.sqlite3"), "[{\"op\":1}]").unwrap();
    let text = lab.ok(&["--uninstall"], &SCREEN);
    assert!(
        text.contains("unsent.sqlite3") && text.ends_with("Zack is removed\n"),
        "{text}"
    );
    assert!(lab.log().contains(&"zack disconnect".to_string()));
    assert_eq!(
        lab.left(),
        "home/.local/share/zack-app/unsent.sqlite3\nhome/.profile\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".profile")).unwrap(),
        "umask 077\n"
    );
}
#[test]
fn a_server_without_a_screen_gets_only_the_command() {
    let lab = Lab::new("Linux");
    let ssh = [("DISPLAY", ":0"), ("SSH_CONNECTION", "1 2 3 4")];
    lab.ok(&[], &ssh);
    assert_eq!(lab.log(), [CONNECT]);
    // The command and the app sign in at the server they came from.
    let server = lab.dir.join("home/.config/zack/server");
    assert_eq!(
        fs::read_to_string(&server).unwrap(),
        "https://zack.example\n"
    );
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (mode(&server), mode(server.parent().unwrap())),
        (0o600, 0o700)
    );
    assert_eq!(
        lab.left(),
        "home/.config/zack/server\nhome/.local/bin/zack\nhome/.profile\n"
    );
    lab.ok(&["--uninstall"], &ssh);
    assert_eq!(lab.left(), "");
}
#[test]
fn a_mac_gets_the_app_and_a_link_to_its_command() {
    let lab = Lab::new("Darwin");
    // A stock Mac: its openssl cannot check Ed25519, ssh-keygen can.
    program(&lab.dir.join("bin/openssl"), "exit 1");
    let text = lab.ok(&[], &[]);
    let app = lab.dir.join("apps/Zack.app");
    assert!(
        text.starts_with(&format!("Zack is in {}\n", lab.dir.join("apps").display())),
        "{text}"
    );
    let link = fs::read_link(lab.dir.join("home/.local/bin/zack")).unwrap();
    assert_eq!(link, app.join("Contents/Resources/bin/zack"));
    assert_eq!(lab.log(), [CONNECT, &format!("open -a {}", app.display())]);
    lab.ok(&[], &[]);
    assert!(!lab.left().contains(".zack-new"), "{}", lab.left());
    lab.ok(&["--uninstall"], &[]);
    assert_eq!(lab.left(), "");

    // Somebody else's Zack.app is not ours to replace.
    fs::create_dir_all(app.join("Contents")).unwrap();
    fs::write(app.join("Contents/Info.plist"), "org.example.other").unwrap();
    let out = lab.run(&[], &[]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("another app"));
    assert_eq!(lab.left(), "apps/Zack.app/Contents/Info.plist\n");
}
#[test]
fn nothing_is_installed_without_a_valid_signature_and_checksum() {
    for (system, no_openssl) in [("Linux", false), ("Linux", true), ("Darwin", true)] {
        for (damage, why) in [
            ("echo x >>SHA256SUMS", "signature"),
            (
                "echo x >>Zack-linux-x64.tar.gz; echo x >>Zack-macos.zip",
                "damaged",
            ),
            ("rm SHA256SUMS.sig", "could not be downloaded"),
        ] {
            let lab = Lab::new(system);
            if no_openssl {
                program(&lab.dir.join("bin/openssl"), "exit 1");
            }
            sh(&lab.dir.join("release"), damage);
            let out = lab.run(&[], &SCREEN);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success() && err.contains(why),
                "{system} {damage}: {err}"
            );
            assert_eq!(lab.left(), "");
            assert!(lab.log().is_empty());
        }
    }
}
/// The second of two installs says so. Without a lock it put its app inside the other one.
#[test]
fn two_installs_at_once_leave_one_whole_app() {
    let lab = Lab::new("Darwin");
    program(&lab.dir.join("bin/openssl"), "exit 1");
    lab.ok(&[], &[]);
    lab.log();
    // Stops the first install where the old app is away and the new one is not there yet.
    let (there, go) = (lab.dir.join("there"), lab.dir.join("go"));
    program(
        &lab.dir.join("bin/mv"),
        &format!(
            "/bin/mv \"$@\" || exit 1\ncase $2 in */old.app) if mkdir '{}' 2>/dev/null; then n=0; while [ ! -e '{}' ] && [ $n -lt 200 ]; do sleep 0.05; n=$((n+1)); done; fi;; esac",
            there.display(),
            go.display()
        ),
    );
    std::thread::scope(|scope| {
        let first = scope.spawn(|| lab.run(&[], &[]));
        while !there.exists() {
            assert!(!first.is_finished(), "the first install ended early");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let second = lab.run(&[], &[]);
        fs::write(&go, "").unwrap();
        let first = first.join().unwrap();
        assert!(
            first.status.success(),
            "{}",
            String::from_utf8_lossy(&first.stderr)
        );
        let why = String::from_utf8_lossy(&second.stderr);
        assert!(
            !second.status.success() && why.contains("another install is running"),
            "{why}"
        );
    });
    let whole = "apps/Zack.app/Contents/Info.plist\napps/Zack.app/Contents/MacOS/zack-app\napps/Zack.app/Contents/Resources/bin/zack\n";
    assert!(lab.left().starts_with(whole), "{}", lab.left());
    assert!(!lab.left().contains(".zack-"), "{}", lab.left());
    assert!(!lab.dir.join("apps/Zack.app/Zack.app").exists());

    // An install that died half way blocks nobody, and the app it had put aside comes back.
    let apps = lab.dir.join("apps");
    let mut dead = Command::new("true").spawn().unwrap();
    dead.wait().unwrap();
    let aside = apps.join(format!(".zack-new.{}", dead.id()));
    fs::create_dir(&aside).unwrap();
    fs::rename(apps.join("Zack.app"), aside.join("old.app")).unwrap();
    std::os::unix::fs::symlink(dead.id().to_string(), apps.join(".zack-install.lock")).unwrap();
    lab.ok(&[], &[]);
    assert!(lab.left().starts_with(whole), "{}", lab.left());
    assert!(!lab.left().contains(".zack-"), "{}", lab.left());
    // Neither does one whose number now belongs to another program.
    let lock = apps.join(".zack-install.lock");
    std::os::unix::fs::symlink(std::process::id().to_string(), &lock).unwrap();
    assert!(!lab.run(&[], &[]).status.success());
    sh(&apps, "touch -h -d '31 minutes ago' .zack-install.lock");
    lab.ok(&[], &[]);
    assert!(!lab.left().contains(".zack-"), "{}", lab.left());
}
#[test]
fn what_cannot_be_written_is_named_and_stops_nothing_else() {
    let mode = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode));
    // A read-only shell profile. The install goes on without it.
    let lab = Lab::new("Linux");
    let home = lab.dir.join("home");
    let profile = home.join(".profile");
    fs::write(&profile, "umask 077\n").unwrap();
    mode(&profile, 0o444).unwrap();
    let text = lab.ok(&[], &SCREEN);
    assert!(
        text.contains(&format!("{} cannot be written", profile.display())),
        "{text}"
    );
    assert!(lab.log().contains(&CONNECT.to_string()));
    assert_eq!(fs::read_to_string(&profile).unwrap(), "umask 077\n");

    // It became read-only later. All the rest goes, and the script says what is left.
    mode(&profile, 0o644).unwrap();
    lab.ok(&[], &SCREEN);
    mode(&profile, 0o444).unwrap();
    let out = lab.run(&["--uninstall"], &SCREEN);
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{why}");
    assert!(why.contains(&profile.display().to_string()), "{why}");
    assert_eq!(lab.left(), "home/.profile\n");
    // Once it can be written, the same command finishes.
    mode(&profile, 0o644).unwrap();
    lab.ok(&["--uninstall"], &SCREEN);
    assert_eq!(fs::read_to_string(&profile).unwrap(), "umask 077\n");

    // An app in a folder of somebody else stays whole. The one in the home folder goes.
    let lab = Lab::new("Darwin");
    program(&lab.dir.join("bin/openssl"), "exit 1");
    lab.ok(&[], &[]);
    let (apps, own) = (lab.dir.join("apps"), lab.dir.join("home/Applications"));
    fs::create_dir(&own).unwrap();
    sh(&lab.dir, "cp -R apps/Zack.app home/Applications/Zack.app");
    mode(&apps, 0o555).unwrap();
    let out = lab.run(&["--uninstall"], &[]);
    let left = lab.left();
    mode(&apps, 0o755).unwrap();
    let why = String::from_utf8_lossy(&out.stderr);
    let app = apps.join("Zack.app");
    assert!(
        !out.status.success() && why.contains(&app.display().to_string()),
        "{why}"
    );
    assert_eq!(left.lines().count(), 3, "{left}");
    assert!(
        left.lines().all(|l| l.starts_with("apps/Zack.app/")),
        "{left}"
    );
}

/// Whatever goes wrong while the line is taken out, the shell profile is never empty or cut.
#[test]
fn an_error_during_uninstall_leaves_the_shell_profile_whole() {
    let mine = "export EDITOR=vi\n\nexport COLOR=blue";
    // Each program stops the way a full disk stops it: some output, then an error.
    let full = "head -c 9; echo 'write error: No space left on device' >&2; exit 2";
    for (program_, text) in [
        (
            "grep",
            "case $1 in -*v*) exit 2;; esac; exec /usr/bin/grep \"$@\"",
        ),
        ("grep", "exit 2"),
        ("awk", full),
        ("awk", "head -c 0; exit 0"),
        ("cat", full),
        ("cp", "exit 1"),
        (
            "mktemp",
            "case $* in *.zack.*) exit 1;; esac; exec /usr/bin/mktemp \"$@\"",
        ),
        ("diff", "exit 2"),
        ("mv", "exit 1"),
    ] {
        let lab = Lab::new("Linux");
        let profile = lab.dir.join("home/.profile");
        fs::write(&profile, mine).unwrap();
        lab.ok(&[], &SCREEN);
        let with = fs::read_to_string(&profile).unwrap();
        assert!(with.starts_with(mine) && with.contains("# added by the Zack installer"));
        program(&lab.dir.join("bin").join(program_), text);
        let out = lab.run(&["--uninstall"], &SCREEN);
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        let now = fs::read_to_string(&profile).unwrap_or_default();
        if out.status.success() {
            // This program was not needed.
            assert_eq!(now, format!("{mine}\n"), "{program_} {text}: {said}");
        } else {
            assert_eq!(now, with, "{program_} {text}: {said}");
            assert!(said.contains(&*profile.to_string_lossy()), "{said}");
            assert!(!said.contains("Zack is removed"), "{said}");
        }
        assert_eq!(
            lab.left(),
            "home/.profile\n",
            "{program_}: nothing beside it"
        );
        // Without the error the same command finishes.
        fs::remove_file(lab.dir.join("bin").join(program_)).unwrap();
        lab.ok(&["--uninstall"], &SCREEN);
        assert_eq!(fs::read_to_string(&profile).unwrap(), format!("{mine}\n"));
    }

    // What the person wrote around our line stays, and so do the link and the mode of the file.
    let lab = Lab::new("Linux");
    let (profile, real) = (
        lab.dir.join("home/.profile"),
        lab.dir.join("home/dot/profile"),
    );
    fs::create_dir(lab.dir.join("home/dot")).unwrap();
    fs::write(&real, "a\n\n").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink("dot/profile", &profile).unwrap();
    lab.ok(&[], &SCREEN);
    let more = "\nexport X=1 # added by the Zack installer, says my note\nlast";
    let with = fs::read_to_string(&real).unwrap() + more;
    fs::write(&real, with).unwrap();
    lab.ok(&["--uninstall"], &SCREEN);
    assert_eq!(fs::read_to_string(&real).unwrap(), format!("a\n\n{more}"));
    assert_eq!(fs::read_link(&profile).unwrap(), Path::new("dot/profile"));
    assert_eq!(
        fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o640
    );
}
/// A folder where the command should be is somebody else's.
#[test]
fn a_folder_with_the_name_of_the_command_stops_the_install() {
    for (system, folder) in [
        ("Linux", ".local/bin/zack"),
        ("Linux", ".local/bin/zack-app"),
        ("Darwin", ".local/bin/zack"),
    ] {
        for link in [false, true] {
            let lab = Lab::new(system);
            if system == "Darwin" {
                program(&lab.dir.join("bin/openssl"), "exit 1");
            }
            let place = lab.dir.join("home").join(folder);
            let real = if link {
                lab.dir.join("home/mine")
            } else {
                place.clone()
            };
            fs::create_dir_all(&real).unwrap();
            fs::write(real.join("notes"), "keep").unwrap();
            if link {
                fs::create_dir_all(place.parent().unwrap()).unwrap();
                std::os::unix::fs::symlink(&real, &place).unwrap();
            }
            let before = lab.left();
            let out = lab.run(&[], &SCREEN);
            let why = String::from_utf8(out.stderr).unwrap();
            assert!(!out.status.success(), "{why}");
            assert!(
                why.contains(&format!(
                    "{} is a folder, so nothing was installed",
                    place.display()
                )),
                "{why}"
            );
            assert_eq!(lab.left(), before);
            // Removing Zack does not remove the folder either.
            let out = lab.run(&["--uninstall"], &SCREEN);
            assert_eq!(fs::read_to_string(real.join("notes")).unwrap(), "keep");
            assert_eq!(out.status.success(), link, "a folder that stays is named");
        }
    }
}
/// The command can finish later only if it is still there.
#[test]
fn uninstall_keeps_the_command_until_everything_is_disconnected() {
    for system in ["Linux", "Darwin"] {
        let lab = Lab::new(system);
        if system == "Darwin" {
            program(&lab.dir.join("bin/openssl"), "exit 1");
        }
        let busy = lab.dir.join("busy");
        let zack = format!(
            "if [ \"$1\" = disconnect ] && [ -e '{}' ]; then echo 'Cursor still has its Zack entry. /x/mcp.json'; exit 2; fi",
            busy.display()
        );
        for path in ["Zack/bin/zack", "mac/Zack.app/Contents/Resources/bin/zack"] {
            program(&lab.dir.join("release").join(path), &zack);
        }
        sh(
            &lab.dir.join("release"),
            "tar -czf Zack-linux-x64.tar.gz Zack; tar -cf Zack-macos.zip -C mac Zack.app",
        );
        lab.sign();
        lab.ok(&[], &SCREEN);
        let installed = lab.left();
        fs::write(&busy, "").unwrap();
        let out = lab.run(&["--uninstall"], &SCREEN);
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(!out.status.success(), "{said}");
        assert!(
            said.contains("/x/mcp.json") && said.contains("run this again"),
            "{said}"
        );
        assert!(!said.contains("Zack is removed"), "{said}");
        assert_eq!(lab.left(), installed);
        fs::remove_file(&busy).unwrap();
        assert!(
            lab.ok(&["--uninstall"], &SCREEN)
                .ends_with("Zack is removed\n")
        );
        assert_eq!(lab.left(), "");
    }

    // The command is gone already. Nobody else can take these back, so they are named.
    for (system, file) in [
        (
            "Darwin",
            "Library/LaunchAgents/io.github.duozokker.zack.listener.test-00000001.plist",
        ),
        ("Linux", ".config/systemd/user/zack-test-00000001.service"),
        ("Linux", ".config/zack/installed-clients.json"),
    ] {
        let lab = Lab::new(system);
        let path = lab.dir.join("home").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x").unwrap();
        let out = lab.run(&["--uninstall"], &[]);
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(
            !out.status.success() && !said.contains("Zack is removed"),
            "{said}"
        );
        assert!(
            said.contains(file) && said.contains("Install Zack again"),
            "{said}"
        );
        assert!(path.exists());
    }
}
