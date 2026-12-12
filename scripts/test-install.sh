#!/bin/bash
set -euo pipefail

candidate=${1:?Pass the candidate DMG}
test "$#" -eq 1
dir=$(mktemp -d)
mounted=false
cleanup() {
    if $mounted; then hdiutil detach -quiet "$dir/mount" || return 1; fi
    rm -rf "$dir"
}
trap cleanup EXIT

# The first public build has no Sparkle key. Its first replacement must be manual.
curl -fsSL --retry 3 -o "$dir/public.dmg" \
    https://github.com/kadragon/voice-scribe/releases/download/1.0.0/VoiceScribe-1.0.0.dmg
(cd "$dir" && echo '76289d744b566e92383e4f2d296d01ccc269b3145b3918fba738c808e1c4a131  public.dmg' | shasum -a 256 -c -)

mkdir "$dir"/{mount,Applications}
source_app="$dir/mount/Voice Scribe.app"
installed="$dir/Applications/Voice Scribe.app"
install_image() {
    hdiutil attach -quiet -readonly -nobrowse -mountpoint "$dir/mount" "$1"
    mounted=true
    ditto "$source_app" "$installed"
    python3 - "$source_app" "$installed" <<'CHECK'
import hashlib
import os
from pathlib import Path
import sys

def snapshot(root):
    files = {}
    for path in root.rglob("*"):
        name = path.relative_to(root)
        if path.is_symlink():
            files[name] = os.readlink(path)
        elif path.is_file():
            files[name] = hashlib.sha256(path.read_bytes()).digest()
    return files

if snapshot(Path(sys.argv[1])) != snapshot(Path(sys.argv[2])):
    sys.exit("Installed files differ from the mounted app")
CHECK
    hdiutil detach -quiet "$dir/mount"
    mounted=false
    codesign --verify --deep --strict "$installed"
    test -x "$installed/Contents/MacOS/VoiceScribe"
    test "$(plutil -extract CFBundleIdentifier raw "$installed/Contents/Info.plist")" = com.kadragon.VoiceScribe
    echo "Verified installed build $(plutil -extract CFBundleVersion raw "$installed/Contents/Info.plist")"
}

install_image "$dir/public.dmg"
# Replace the whole bundle so obsolete files cannot survive an overlay copy.
mv "$installed" "$dir/previous.app"
install_image "$candidate"
