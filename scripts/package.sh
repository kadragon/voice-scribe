#!/bin/bash
set -euo pipefail
# Build into .build and target concurrently, then join both before staging.
swift build -c release --product VoiceScribe &
swift_pid=$!
rust_status=0
bash scripts/cargo.sh build --release --locked || rust_status=$?
wait "$swift_pid"
if (( rust_status != 0 )); then exit "$rust_status"; fi
python3 scripts/notices.py
bin=$(swift build -c release --show-bin-path)
sparkle=.build/artifacts/sparkle/Sparkle
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/Voice Scribe.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Frameworks,Helpers,Resources} dist
cp Resources/Info.plist "$contents/"
if [[ -f Resources/VoiceScribe.icns ]]; then
    cp Resources/VoiceScribe.icns "$contents/Resources/"
fi
if [[ -n "${SPARKLE_PUBLIC_KEY:-}" ]]; then
    test "$(printf '%s' "$SPARKLE_PUBLIC_KEY" | base64 -D | wc -c)" -eq 32
    plutil -insert SUPublicEDKey -string "$SPARKLE_PUBLIC_KEY" "$contents/Info.plist"
fi
version=$(plutil -extract CFBundleShortVersionString raw "$contents/Info.plist")
cp target/release/voice-scribe "$contents/MacOS/VoiceScribe"
cp "$bin/libVoiceScribe.dylib" "$contents/Frameworks/"
cp .build/engine/bin/whisper-cli "$contents/Helpers/"
ditto "$sparkle/Sparkle.xcframework/macos-arm64_x86_64/Sparkle.framework" "$contents/Frameworks/Sparkle.framework"
# Upstream notices for unsafe-libyaml's source (yaml/libyaml@2c891fc7) and
# the arm64 binary in ort-sys 2.0.0-rc.12 (microsoft/onnxruntime@v1.24.2).
cp LICENSE Resources/{libyaml-LICENSE,onnxruntime-LICENSE,onnxruntime-ThirdPartyNotices.txt} "$contents/Resources/"
sed -n '/^Copyright (c) 2017 Sean Barrett/,/^SOFTWARE\.$/p' .build/whisper.cpp/examples/stb_vorbis.c > "$contents/Resources/stb-LICENSE"
sed -n '/^Copyright 2025 David Reid/,/^SOFTWARE\.$/p' .build/whisper.cpp/examples/miniaudio.h > "$contents/Resources/miniaudio-LICENSE"
test -s "$contents/Resources/stb-LICENSE"
test -s "$contents/Resources/miniaudio-LICENSE"
cp .build/whisper.cpp/LICENSE "$contents/Resources/whisper-LICENSE"
cp .build/ThirdParty.txt "$contents/Resources/"
cp "$sparkle/LICENSE" "$contents/Resources/Sparkle-LICENSE"
exe="$contents/MacOS/VoiceScribe"
bridge="$contents/Frameworks/libVoiceScribe.dylib"
while read -r path; do
    install_name_tool -delete_rpath "$path" "$bridge"
done < <(otool -l "$bridge" | awk '/cmd LC_RPATH/{getline;getline;sub(/^ *path /,"");sub(/ \(offset [0-9]+\)$/,"");if (/^\// && !/^\/usr\/lib\/swift$/) print}')
strip -S "$bridge"
strip -S "$exe"
strip -S "$contents/Helpers/whisper-cli"
identity=${SIGN_IDENTITY:--}
opts=(--force --sign "$identity")
if [[ "$identity" != "-" ]]; then
    opts+=(--timestamp --options runtime)
    framework="$contents/Frameworks/Sparkle.framework"
    for part in "$framework"/Versions/B/XPCServices/*.xpc "$framework"/Versions/B/{Autoupdate,Updater.app} "$framework"; do
        codesign "${opts[@]}" "$part"
    done
fi
codesign "${opts[@]}" "$bridge"
codesign "${opts[@]}" "$contents/Helpers/whisper-cli"
codesign "${opts[@]}" --entitlements Resources/VoiceScribe.entitlements "$app"
codesign --verify --deep --strict "$app"
if [[ "$identity" != "-" ]]; then
    codesign -dv --verbose=2 "$app" 2>&1 | grep '^Authority=Developer ID Application:'
fi
python3 - "$app" <<'PY'
from pathlib import Path
import plistlib
import subprocess
import sys

app = Path(sys.argv[1])
entitlements = subprocess.check_output(["codesign", "-d", "--entitlements", "-", "--xml", str(app)])
if plistlib.loads(entitlements).get("com.apple.security.device.audio-input") is not True:
    sys.exit("Missing audio input entitlement in signed app")
private = (b"/Users/", b"/var/folders/", bytes(Path.home()) + b"/", bytes(Path.cwd()) + b"/")
for path in app.rglob("*"):
    if not path.is_file():
        continue
    data = path.read_bytes()
    # The upstream ONNX Runtime binary embeds its public CI source paths.
    if path == app / "Contents/MacOS/VoiceScribe":
        data = data.replace(b"/Users/runner/work/ort-artifacts/ort-artifacts/onnxruntime/", b"")
    if any(prefix in data for prefix in private) or path.suffix.lower() in {
        ".bin", ".onnx", ".wav", ".pcm", ".m4a", ".caf", ".json", ".p12", ".p8", ".pem"
    }:
        sys.exit(f"Private path or unexpected data in {path.relative_to(app)}")
PY
ln -s /Applications "$stage/Applications"
dmg="dist/VoiceScribe-$version.dmg"
hdiutil create -ov -volname "Voice Scribe" -srcfolder "$stage" -format UDZO "$dmg"
if [[ "$identity" != "-" ]]; then
    codesign --timestamp --sign "$identity" "$dmg"
    codesign --verify --strict "$dmg"
    if [[ -n "${NOTARY_PROFILE:-}" ]]; then
        xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait
        xcrun stapler staple "$dmg"
        xcrun stapler validate "$dmg"
        echo "Developer ID signed and notarized."
    else echo "Developer ID signed. Not notarized."; fi
else echo "Ad hoc signed. Not notarized."; fi
hdiutil verify "$dmg"
