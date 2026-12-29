#!/usr/bin/env bash
# For a Mac in CI that is thrown away afterwards: gives cua-driver without a person what `zack screen on` asks one for,
# then lets the test type into TextEdit. Never run it on a Mac that somebody uses. It writes into the lists of rights.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "Only for CI." >&2; exit 1; }
cd "$(dirname "$0")/.."
# .cargo/config.toml lets no test reach the network. This one gets cua-driver.
export HTTPS_PROXY=
run() { cargo test --locked -p zack-cli --lib -- --ignored --nocapture the_real_one_types; }
program=$(ZACK_TEST_ONLY_INSTALL=1 run | sed -n 's/^.*program: //p')
app=${program%/Contents/MacOS/*}
codesign --verify --deep --strict "$app"
spctl --assess --type execute -v "$app" || true
wanted=$(codesign -d -r- "$app" 2>&1 | sed -n 's/^.*designated => //p')
place=$(mktemp -d)
printf '%s\n' "$wanted" > "$place/wanted"
csreq -r "$place/wanted" -b "$place/bytes"
bytes=$(od -An -tx1 -v "$place/bytes" | tr -d ' \n')
rm -rf "$place"
for right in Accessibility ScreenCapture; do
  sudo sqlite3 -cmd '.timeout 30000' '/Library/Application Support/com.apple.TCC/TCC.db' "INSERT OR REPLACE INTO access
    (service,client,client_type,auth_value,auth_reason,auth_version,csreq,flags,indirect_object_identifier_type,indirect_object_identifier,last_modified)
    VALUES ('kTCCService$right','com.trycua.driver',0,2,2,1,X'$bytes',0,0,'UNUSED',strftime('%s','now'));"
done
sudo killall tccd || true
# The third yes: since macOS 15, a program needs one before its first picture. A person presses Allow, here nobody can.
python3 -c '
import datetime, pathlib, plistlib
file = pathlib.Path.home() / "Library/Group Containers/group.com.apple.replayd/ScreenCaptureApprovals.plist"
said = plistlib.loads(file.read_bytes()) if file.exists() else {}
later = datetime.datetime(3024, 1, 1)
said["com.trycua.driver"] = {"kScreenCaptureAlertableUsageCount": 0, "kScreenCapturePrivacyHintPolicy": 2592000,
    "kScreenCaptureApprovalLastAlerted": later, "kScreenCaptureApprovalLastUsed": later,
    "kScreenCapturePrivacyHintDate": later}
file.parent.mkdir(parents=True, exist_ok=True)
file.write_bytes(plistlib.dumps(said, fmt=plistlib.FMT_BINARY))
print("may take pictures:", *said)'
killall replayd || true
: > /tmp/zack-screen.txt
run
