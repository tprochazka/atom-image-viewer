#!/usr/bin/env bash
# Called only by the tagged workflow on a disposable GitHub-hosted macOS runner.
set -euo pipefail

umask 077
scratch="$(mktemp -d "$RUNNER_TEMP/atomviewer-macos-signing.XXXXXX")"
certificate="$scratch/developer-id.p12"
keychain="$scratch/atomviewer.keychain-db"
trap 'rm -f -- "$certificate"' EXIT

printf '%s' "${MACOS_SIGNING_CERTIFICATE:?Missing Developer ID certificate}" | base64 -D > "$certificate"
keychain_password="$(openssl rand -hex 24)"
echo "::add-mask::$keychain_password"
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security import "$certificate" -f pkcs12 -T /usr/bin/codesign -P "$MACOS_SIGNING_PASSWORD" -k "$keychain"
security set-key-partition-list -S apple-tool:,apple: -s -k "$keychain_password" "$keychain"
security list-keychains -d user -s "$keychain"

if [[ -n "${MACOS_NOTARY_CREDENTIALS:-}" ]]; then
    # Keep the credentials in the process environment and store the profile
    # directly in the disposable keychain for the packaging step.
    python3 - "$keychain" <<'PYTHON'
import json
import os
import subprocess
import sys

credentials = json.loads(os.environ["MACOS_NOTARY_CREDENTIALS"])
for field in ("apple_id", "team_id", "password"):
    value = credentials.get(field)
    if not isinstance(value, str) or not value or "\n" in value or "\r" in value:
        raise SystemExit(f"Invalid notarization credential: {field}")
    print("::add-mask::" + value.replace("%", "%25"), flush=True)
subprocess.run(
    ["xcrun", "notarytool", "store-credentials", "atomviewer-notary",
     "--apple-id", credentials["apple_id"], "--team-id", credentials["team_id"],
     "--password", credentials["password"], "--keychain", sys.argv[1]],
    check=True,
)
PYTHON
    printf 'ATOM_MACOS_NOTARY_KEYCHAIN=%s\n' "$keychain" >> "$GITHUB_ENV"
fi
