# Releases

How a version of Zack is built, signed and published. For people who work on Zack.

A tag `v2-desktop-<version>` that matches the workspace version runs [desktop-release.yml](../.github/workflows/desktop-release.yml) and opens a **draft** release on GitHub. A person publishes it, and that makes it the latest one. A release that is not signed is a prerelease and never becomes the latest.

| File | Content |
|---|---|
| `Zack.dmg` | macOS 13 or newer, Apple silicon and Intel. `Zack.app` and a link to Applications |
| `Zack-macos.zip` | The same `Zack.app`, for `/install.sh` and for updates |
| `Zack-linux-x64.tar.gz` | `Zack/bin`, `Zack/share`. `Zack/bin/zack-app --install-linux` installs it for one person in `~/.local/lib/zack-app/app`, `--uninstall-linux` removes it. `/install.sh` uses this archive |
| `Zack-linux-x64.AppImage` | The app in one file. When it connects the agents it puts its command into `~/.local/bin/zack`, as `/install.sh` does, unless one is there that is as new |
| `Zack-windows-x64-setup.exe` | Windows 10 and 11, 64 bit. Installs the app and the command for one person, without administrator. `/install.ps1` uses it |
| `Zack-windows-x64.zip` | The same files, for updates |
| `Zack-linux-x64.tar.zst`, `latest.json` | For the updater only |
| `zack-<target>` | The bare command, which `/install.sh` uses on a Linux machine without a screen. For Windows it ends in `.exe` |
| `install.sh`, `install.ps1` | The scripts that a server gives out, without the address of one. The app asks for it on its first screen. Only in a release that is signed |
| `SHA256SUMS` | Checksums of all of them |
| `SHA256SUMS.sig`, `SHA256SUMS.sshsig` | Their Ed25519 signature when the key is set, for OpenSSL 3 and for `ssh-keygen`, because a stock Mac and Windows have no OpenSSL that knows Ed25519 |

Publish a release with these files before you deploy a server whose pages name them.

The names carry no version, so links and scripts stay the same. Every push that touches the app also runs [desktop.yml](../.github/workflows/desktop.yml): it installs and uses the packages on a real Mac and a real Windows, and keeps pictures of both.

## Secrets of the release workflow

Settings › Secrets and variables › Actions. Each one is optional. What is missing is named as a warning in the run.

| Name | Kind | What it is |
|---|---|---|
| `ZACK_V2_RELEASE_PRIVATE_KEY` | secret | Ed25519 key in PEM. Signs `SHA256SUMS` for `/install.sh` and `/install.ps1` |
| `ZACK_V2_UPDATE_PRIVATE_KEY` | secret | Ed25519 seed, base64. Signs `latest.json`. Its public half is [update-key.pub](../scripts/desktop/update-key.pub) in the repository |
| `ZACK_DEFAULT_ORIGIN` | **variable** | Address of the server a fresh app offers |
| `APPLE_CERTIFICATE_P12` | secret | "Developer ID Application" certificate with its private key, exported as `.p12`, then base64 |
| `APPLE_CERTIFICATE_PASSWORD` | secret | The password of that `.p12` |
| `APPLE_SIGN_IDENTITY` | secret | `Developer ID Application: <name> (<team id>)` |
| `APPLE_NOTARY_KEY_P8` | secret | App Store Connect API key, the text of the `.p8` file. Role: Developer |
| `APPLE_NOTARY_KEY_ID` | secret | Its key id |
| `APPLE_NOTARY_ISSUER_ID` | secret | The issuer id shown above the list of keys |

```sh
cargo install --locked --git https://github.com/anomalyco/rune --rev <rev in Cargo.toml> rune-update --bin rune-update-sign --features manifest-sign
rune-update-sign keygen --out update.seed      # prints the public key, for update-key.pub
base64 -i certificate.p12 | tr -d '\n'         # APPLE_CERTIFICATE_P12
```

- **Keep the update key.** An installed app trusts only the key it was built with. Lose it, and every person has to install Zack again by hand. So the public half is a line in `scripts/desktop/update-key.pub`, and that line never changes once an app with it is out. Before anything is built the workflow compares the secret with it and stops if they do not belong together. If one of the two is missing, updates are off in that build, the app says so when asked, and the release notes say it too.
- **To turn updates on, once:** run `rune-update-sign keygen --out update.seed`, commit the printed key as the line in `update-key.pub`, store the content of `update.seed` as `ZACK_V2_UPDATE_PRIVATE_KEY`, and keep a copy where you keep the vault key.
- **Publishing is the whole release.** [desktop-publish.yml](../.github/workflows/desktop-publish.yml) then checks `latest.json`: all five targets, their signatures against `update-key.pub`, and every download byte for byte. It refuses a version or a sequence that is not higher than the one before, and changes nothing if it cannot read that one. Then it switches the file in the release `app-updates`, reads it back from the address the app is built with, and fails if that does not name Zack and the new version. It makes no difference whether the release is marked as a prerelease or as the latest one. Installed apps look every four hours. If the workflow is red, they have not heard of the version: run it again with the tag.
- **Never delete, rename or publish anything else in the release `app-updates`.** Installed apps look there and cannot be told another address. The first publication creates it. If you turn on [immutable releases](https://docs.github.com/en/code-security/supply-chain-security/understanding-your-software-supply-chain/immutable-releases), do it after that: only releases published later are frozen, and a frozen channel can never carry an update. The workflow says so if it happens.
- **Zack updates, replaces and removes only what it brought.** On Linux an installation keeps a list of its files with their digests, `zack-files.json`. On macOS that list is the signature of `Zack.app`. A copy with a file that is not on the list, or with one that somebody changed, does not update itself: it says "Download update" and names the first such file. An uninstall takes the files on the list and nothing else.
- **A copy that cannot replace itself**, such as the AppImage, a portable folder or a place without write access, says "Download update" and opens the release instead.
- **A draft that broke off** while its files were uploaded is never continued. Delete the draft, keep the tag, and run the failed job again.
- Without the Apple secrets the app is signed ad hoc. macOS then blocks the first start of a copy that a browser downloaded, and offers System Settings › Privacy & Security › Open Anyway.

- `/download` shows two ways, the line for the terminal first and the file of the app below it. The line leads to no question of the system. What a system asks about the file is folded under its button. A file knows no server, so the page has the link `zack://connect?url=…`, which fills the address into the app, and the address to copy. It offers exactly what the workflow builds: the app for Mac, Linux and Windows, and the command for Linux and Mac on both kinds of processor and for Windows x86-64. There is no app for Linux on ARM. A test compares the page with the workflow.
- **Windows programs have no certificate.** A setup that a browser downloaded leads to "Windows protected your PC", and the person presses More info, then Run anyway. The line for PowerShell does not lead there, because only a browser marks its downloads. Smart App Control of Windows 11, where it is on, refuses unsigned programs that Microsoft does not know, whichever way they came, and [has no exception for one program](https://support.microsoft.com/windows/smart-app-control-faq-285ea03d-fa88-4d56-882e-6698afdb7003). The page says both, folded under the button. Only a certificate changes that.
- For `/install.sh` and `/install.ps1`, create an Ed25519 key of its own. Store the private half as the GitHub secret `ZACK_V2_RELEASE_PRIVATE_KEY` and set `ZACK_RELEASE_PUBLIC_KEY` on the server. `ZACK_RELEASE_BASE_URL` is the download address of one release. The files have to be public: release files of a private repository need a login.
- On Linux the app needs glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40) and, on X11, `libxkbcommon-x11`.
