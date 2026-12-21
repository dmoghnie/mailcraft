#!/usr/bin/env bash
# Builds the Chrome Web Store package of MailCraft's Chrome extension, for the owner to upload
# by hand if they decide to publish it (publishing.md). Nothing is uploaded, no account is used.
#
#   packaging/chrome-tab-store/package.sh [output folder]   (default: dist/chrome-store)
#
# The package is the extension as it ships in MailCraft.app (packaging/chrome-tab/), with two
# changes the store needs: no `key` in its manifest (the store gives the extension its own ID),
# and MailCraft's own icon at 16, 48 and 128 pixels. listing.md and publishing.md go beside it.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SRC="$ROOT/packaging/chrome-tab"
OUT="${1:-$ROOT/dist/chrome-store}"
VERSION="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$SRC/manifest.json")"
[ -n "$VERSION" ] || { echo "no version in $SRC/manifest.json" >&2; exit 1; }
NAME="mailcraft-chrome-control-$VERSION"
STAGE="$OUT/$NAME"

rm -rf "$STAGE" "$OUT/$NAME.zip"
mkdir -p "$STAGE/icons"
for file in "$SRC"/*.js "$SRC"/*.html; do cp "$file" "$STAGE/"; done
for size in 16 48 128; do
  cp "$ROOT/assets/app-icon/hicolor/${size}x${size}/apps/io.github.zidan44.MailCraft.png" "$STAGE/icons/$size.png"
done
awk '
  /^  "key": / { next }
  /^  "permissions": \[/ { print "  \"icons\": {\"16\": \"icons/16.png\", \"48\": \"icons/48.png\", \"128\": \"icons/128.png\"}," }
  { print }
' "$SRC/manifest.json" > "$STAGE/manifest.json"

# The store refuses a package with a key; a manifest that isn't JSON any more is a broken build.
if grep -q '"key"' "$STAGE/manifest.json"; then echo "the manifest still has a key" >&2; exit 1; fi
grep -q '"icons"' "$STAGE/manifest.json" || { echo "the icons weren't added to the manifest" >&2; exit 1; }
if command -v node >/dev/null; then
  node -e 'JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"))' "$STAGE/manifest.json"
elif command -v python3 >/dev/null; then
  python3 -c 'import json, sys; json.load(open(sys.argv[1]))' "$STAGE/manifest.json"
fi

(cd "$STAGE" && zip -q -r -X "../$NAME.zip" .)
cp "$ROOT/packaging/chrome-tab-store/listing.md" "$ROOT/packaging/chrome-tab-store/publishing.md" "$OUT/"
echo "$OUT/$NAME.zip"
