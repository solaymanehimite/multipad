#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
out="$root/dist"
rm -rf "$out"
mkdir -p "$out"

cd "$root"
zip -q -r "$out/multipad_krita.zip" multipad_krita.desktop multipad_krita \
    -x '*/__pycache__/*' '*.pyc'
printf '%s\n' "$out/multipad_krita.zip"
