#!/bin/sh
# Sign the Mac engine program with an Apple Developer ID and have Apple
# notarize it, for the Release workflow.
#
#   scripts/sign-macos.sh <binary>
#
# Reads these from the environment (GitHub secrets, see docs/releasing.md):
#   MACOS_CERTIFICATE            the certificate and key (.p12), base64
#   MACOS_CERTIFICATE_PASSWORD   the password chosen when exporting it
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD   for notarization
#
# With none of them set it leaves the program as it is and succeeds; with
# only some of them set it fails. A bare program cannot carry the
# notarization ticket (only apps can be stapled): Macs look it up online.
set -eu

if [ $# -ne 1 ]; then
    echo "usage: $0 <binary>" >&2
    exit 64
fi
binary=$1
[ -f "$binary" ] || { echo "error: binary not found: $binary" >&2; exit 1; }

set_names=""
missing=""
for n in MACOS_CERTIFICATE MACOS_CERTIFICATE_PASSWORD APPLE_ID APPLE_TEAM_ID APPLE_APP_PASSWORD; do
    eval "v=\${$n:-}"
    if [ -n "$v" ]; then set_names="$set_names $n"; else missing="$missing $n"; fi
done
if [ -z "$set_names" ]; then
    echo "::warning::No signing secrets: the Mac engine stays unsigned. See docs/releasing.md."
    exit 0
fi
if [ -n "$missing" ]; then
    echo "error: these signing secrets are not set:$missing" >&2
    exit 1
fi

tmp=$(mktemp -d)
keychain="$tmp/sign.keychain-db"
old_keychains=$(security list-keychains -d user | tr -d '"')
cleanup() {
    # shellcheck disable=SC2086
    security list-keychains -d user -s $old_keychains || true
    security delete-keychain "$keychain" 2>/dev/null || true
    rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

# A keychain of its own, thrown away at the end.
keychain_password=$(uuidgen)
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -t 3600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
printf '%s' "$MACOS_CERTIFICATE" | base64 -D > "$tmp/cert.p12"
security import "$tmp/cert.p12" -k "$keychain" -f pkcs12 -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
rm -f "$tmp/cert.p12"
security set-key-partition-list -S apple-tool:,apple: -s -k "$keychain_password" "$keychain" >/dev/null
# shellcheck disable=SC2086
security list-keychains -d user -s "$keychain" $old_keychains

identity=$(security find-identity -v -p codesigning "$keychain" |
    sed -n 's/^ *[0-9]*) \([0-9A-F]\{40\}\) "Developer ID Application: .*/\1/p' | head -n 1)
[ -n "$identity" ] || { echo "error: MACOS_CERTIFICATE holds no valid Developer ID Application certificate" >&2; exit 1; }

codesign --force --options runtime --timestamp --identifier games.voxel.engine \
    --keychain "$keychain" --sign "$identity" "$binary"
codesign --verify --strict --verbose=2 "$binary"

ditto -c -k "$binary" "$tmp/voxel.zip"
notary() {
    cmd=$1
    shift
    xcrun notarytool "$cmd" "$@" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD"
}
# A rejected program can still exit 0, so the status decides.
notary submit "$tmp/voxel.zip" --wait --timeout 30m --output-format json > "$tmp/result.json" ||
    { cat "$tmp/result.json" >&2; echo "error: notarytool failed" >&2; exit 1; }
status=$(plutil -extract status raw -o - "$tmp/result.json")
if [ "$status" != Accepted ]; then
    notary log "$(plutil -extract id raw -o - "$tmp/result.json")" >&2 || true
    echo "error: Apple did not accept the program: $status" >&2
    exit 1
fi
echo "Signed and notarized $binary"
