#!/bin/bash
# Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
# Build and sign a release that Pis can install from the dashboard's Update button.
#
#   bash release.sh keygen            Once, ever: make the signing key. The private half stays
#                                     in ~/.config/gneh3 on this computer; back it up offline.
#   bash release.sh notices           Rewrite THIRD-PARTY-NOTICES.txt after changing dependencies.
#   bash release.sh "what changed"    Bump the version in Cargo.toml first. Rewrites the notices,
#                                     builds dist/, then writes and signs dist/gneh3-update.json.
#
# Then put the files in dist/ on a GitHub release (the command is printed at the end).
# Every build carries THIRD-PARTY-NOTICES.txt (`gneh3 licenses` prints it), because the
# licenses of the crates compiled into it ask for that.
#
# Pis only install a release whose manifest is signed with this key and is newer than what
# they run, so a hacked GitHub account or a nosy network can't push code to them.
set -euo pipefail
cd "$(dirname "$0")"
KEY="${GNEH3_RELEASE_KEY:-$HOME/.config/gneh3/release-key.pk8}"
PUB=src/release-key.pub
NOTICES=THIRD-PARTY-NOTICES.txt

if [ "${1:-}" = keygen ]; then
    cargo run -q --release --example release -- keygen "$KEY" "$PUB"
    echo "Commit $PUB, then rebuild. Builds made before this can't check releases signed with it."
    exit 0
fi

if [ "${1:-}" = notices ]; then
    cargo run -q --release --example release -- notices "$NOTICES"
    exit 0
fi

[ -f "$KEY" ] || { echo "No signing key at $KEY. Make one with: bash release.sh keygen"; exit 1; }
VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
cargo run -q --release --example release -- notices "$NOTICES"
if ! git diff --quiet -- "$NOTICES"; then
    echo "$NOTICES changed. Commit it, so the source matches what this release carries."
fi
bash build.sh
cp "$NOTICES" dist/
rm -f dist/gneh3-update.json dist/gneh3-update.json.sig
cargo run -q --release --example release -- sign "$KEY" "$PUB" dist "${1:-}"
echo
echo "Publish it:"
echo "  gh release create v$VERSION dist/gneh3-aarch64 dist/gneh3-armv7 dist/gneh3-update.json dist/gneh3-update.json.sig dist/$NOTICES --title \"gneh3 $VERSION\" --notes \"${1:-}\""
