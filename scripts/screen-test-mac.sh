#!/usr/bin/env bash
# For a Mac in CI that is thrown away afterwards: switches the two rights of cua-driver on without a person, then lets
# the test type into TextEdit. Never run it on a Mac that somebody uses. It writes into the list of rights.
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
: > /tmp/zack-screen.txt
run
