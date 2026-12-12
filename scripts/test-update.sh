#!/bin/bash
set -euo pipefail
umask 077
dir=$(mktemp -d)
mounted=false
cleanup() {
    rm -f "$dir/seed"
    if $mounted; then hdiutil detach -quiet "$dir/mount" || return 1; fi
    rm -rf "$dir"
}
trap cleanup EXIT
if [[ ${2:-} == --release ]]; then
    cat > "$dir/seed"
    test -s "$dir/seed"
elif [[ $# != 1 ]]; then
    echo "Usage: bash scripts/test-update.sh path.dmg [--release < signing-key]" >&2
    exit 1
fi
tools=.build/artifacts/sparkle/Sparkle/bin
mkdir "$dir"/{mount,archives}
hdiutil attach -quiet -readonly -nobrowse -mountpoint "$dir/mount" "$1"
mounted=true
app="$dir/mount/Voice Scribe.app"
codesign --verify --deep --strict "$app"
plist="$app/Contents/Info.plist"
version=$(plutil -extract CFBundleShortVersionString raw "$plist")
build=$(plutil -extract CFBundleVersion raw "$plist")
feed=$(plutil -extract SUFeedURL raw "$plist")
base=${feed%/releases/latest/download/appcast.xml}
prefix="$base/releases/download/v$version/"
archive="$dir/archives/$(basename "$1")"
if [[ ${2:-} == --release ]]; then
    test "$base" = "https://github.com/$GITHUB_REPOSITORY"
    test "$GITHUB_REF_NAME" = "v$version"
    public=$(plutil -extract SUPublicEDKey raw "$plist")
    test "$public" = "${SPARKLE_PUBLIC_KEY:?Missing Sparkle public key}"
    cp "$1" "$archive"
else
    # Exercise the same publishing tools with a disposable key and a copy of the app.
    mkdir "$dir/stage"
    ditto "$app" "$dir/stage/Voice Scribe.app"
    app="$dir/stage/Voice Scribe.app"
    public=$(swift -e '
        import CryptoKit
        import Foundation
        let key = Curve25519.Signing.PrivateKey()
        try key.rawRepresentation.base64EncodedData().write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
        print(key.publicKey.rawRepresentation.base64EncodedString())
    ' "$dir/seed")
    plutil -replace SUPublicEDKey -string "$public" "$app/Contents/Info.plist"
    codesign --force --sign - --preserve-metadata=entitlements "$app"
    hdiutil create -quiet -volname "Voice Scribe" -srcfolder "$dir/stage" -format UDZO "$archive"
fi
hdiutil detach -quiet "$dir/mount"
mounted=false
"$tools/generate_appcast" --ed-key-file "$dir/seed" --download-url-prefix "$prefix" "$dir/archives"
xml="$dir/archives/appcast.xml"
verify() {
    "$tools/sign_update" --ed-key-file "$dir/seed" --verify "$@"
}
verify "$xml"
signature=$(python3 - "$xml" "$archive" "$prefix" "$build" <<'PY'
import sys
from pathlib import Path
from xml.etree import ElementTree

xml, archive, prefix, build = sys.argv[1:]
namespace = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
item, = ElementTree.parse(xml).findall("channel/item")
enclosure = item.find("enclosure")
if (item.findtext(namespace + "version") != build
        or enclosure.get("url") != prefix + Path(archive).name
        or int(enclosure.get("length")) != Path(archive).stat().st_size):
    sys.exit("The signed feed does not match the packaged release")
signature = enclosure.get(namespace + "edSignature")
if not signature:
    sys.exit("Missing update signature. Check that the Sparkle key pair matches.")
print(signature)
PY
)
verify "$archive" "$signature"
# Verify against the app's public key independently of the publisher's signing tool.
swift -e '
    import CryptoKit
    import Foundation
    let args = CommandLine.arguments
    let key = try Curve25519.Signing.PublicKey(rawRepresentation: Data(base64Encoded: args[1])!)
    let data = try Data(contentsOf: URL(fileURLWithPath: args[3]))
    guard key.isValidSignature(Data(base64Encoded: args[2])!, for: data) else { exit(1) }
' "$public" "$signature" "$archive"
sed 's|https://|httpx://|' "$xml" > "$dir/modified.xml"
printf x >> "$archive"
expect_rejection() {
    if verify "$@" > "$dir/rejection" 2>&1; then
        echo "Tampered update accepted" >&2
        exit 1
    fi
    grep -q 'failed to pass signing verification' "$dir/rejection" || {
        cat "$dir/rejection" >&2
        exit 1
    }
}
expect_rejection "$dir/modified.xml"
expect_rejection "$archive" "$signature"
echo "Signed feed and archive verified. Both modifications rejected."
if [[ ${2:-} == --release ]]; then
    cp "$xml" "$(dirname "$1")/appcast.xml"
fi
