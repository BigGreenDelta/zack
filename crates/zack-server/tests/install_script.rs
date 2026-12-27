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
