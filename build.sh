#!/usr/bin/env bash
# Builds the desktop app and the CLI, and drops the native codec beside them.
#
# The DLL copy is the easy step to forget: without it the app builds fine and
# then fails on the first save it opens.
set -euo pipefail
cd "$(dirname "$0")"

DLL=third_party/oodle/nanachi_ooz.dll
OUT=build/bin

if [ ! -f "$DLL" ]; then
    echo "native codec missing; building it first..."
    bash third_party/oodle/build.sh
fi

echo "building frontend..."
( cd frontend && npm run build )

# The GUI embeds frontend/dist at compile time, so it is built after it.
echo "building desktop app + cli..."
cargo build --release --workspace

TARGET="${CARGO_TARGET_DIR:-target}/release"
mkdir -p "$OUT"
cp "$TARGET/NanachiPalSaveEditor.exe" "$TARGET/palsave.exe" "$DLL" "$OUT/"

# Artwork goes beside the executable, the first place src/icons.rs looks.
# Copied rather than linked so the folder can be zipped and shipped as-is.
if [ -d assets/icons ]; then
    echo "copying artwork beside the executable..."
    mkdir -p "$OUT/assets/icons"
    cp -ru assets/icons/. "$OUT/assets/icons/"
else
    echo "no assets/icons to copy; the app will fall back to text names."
    echo "  run scripts/fetch-icons.sh to populate it."
fi
