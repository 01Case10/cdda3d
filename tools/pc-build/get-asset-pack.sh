#!/usr/bin/env bash
# get-asset-pack.sh -- download the generated UltiCa asset pack
# (assets/ultica_run1) from the pinned GitHub Release asset in
# asset-pack.json, verify its SHA-256, and extract it into assets/.
#
# The pack is gitignored (48k generated files; materials.json alone
# is 239 MB), so it is published as a Release asset instead of
# living in git history. launch-sim.sh calls this automatically
# when the pack is missing; run it by hand to fetch or refresh:
#
#   tools/pc-build/get-asset-pack.sh [--force]
#
# Without --force it is a no-op when
# assets/ultica_run1/materials.json already exists. Set
# CDDA_VOXEL_NO_ASSET_PACK=1 to skip the automatic download in the
# launcher (coarse-colour fallback).
set -u
cd "$(dirname "$0")/../.."

FORCE=0
[ "${1:-}" = "--force" ] && FORCE=1

MANIFEST="tools/pc-build/asset-pack.json"
[ -f "$MANIFEST" ] || { echo "get-asset-pack.sh: manifest not found: $MANIFEST" >&2; exit 1; }

# Tiny field extractor for the flat manifest (no jq dependency).
field() {
  sed -n "s/.*\"$1\"[[:space:]]*:[[:space:]]*\"\([^\"]*\)\".*/\1/p" "$MANIFEST" | head -1
}
TAG="$(field tag)"
ASSET="$(field asset)"
URL="$(field url)"
SHA256="$(field sha256)"
[ -n "$URL" ] && [ -n "$SHA256" ] || { echo "get-asset-pack.sh: manifest missing url/sha256" >&2; exit 1; }

if [ -f assets/ultica_run1/materials.json ] && [ "$FORCE" -eq 0 ]; then
  echo "   asset pack present: assets/ultica_run1 (pinned release $TAG; --force to re-download)"
  exit 0
fi

echo "== downloading asset pack $ASSET ($TAG) =="
echo "   $URL"
mkdir -p assets
ZIP="assets/$ASSET"
if command -v curl >/dev/null 2>&1; then
  curl -fL --progress-bar "$URL" -o "$ZIP" || { rm -f "$ZIP"; echo "get-asset-pack.sh: download failed; fetch $URL by hand and extract into assets/" >&2; exit 1; }
elif command -v wget >/dev/null 2>&1; then
  wget -O "$ZIP" "$URL" || { rm -f "$ZIP"; echo "get-asset-pack.sh: download failed; fetch $URL by hand and extract into assets/" >&2; exit 1; }
else
  echo "get-asset-pack.sh: need curl or wget" >&2; exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "$ZIP" | cut -d' ' -f1)"
else
  ACTUAL="$(shasum -a 256 "$ZIP" | cut -d' ' -f1)"
fi
if [ "$ACTUAL" != "$SHA256" ]; then
  rm -f "$ZIP"
  echo "get-asset-pack.sh: SHA-256 mismatch: got $ACTUAL, manifest pins $SHA256; download discarded" >&2
  exit 1
fi
echo "   SHA-256 verified: $ACTUAL"

# The archive contains a top-level ultica_run1/ folder.
if command -v unzip >/dev/null 2>&1; then
  unzip -q -o "$ZIP" -d assets </dev/null || { echo "get-asset-pack.sh: unzip failed" >&2; exit 1; }
else
  python3 -m zipfile -e "$ZIP" assets || { echo "get-asset-pack.sh: extraction failed (need unzip or python3)" >&2; exit 1; }
fi
rm -f "$ZIP"
[ -f assets/ultica_run1/materials.json ] || { echo "get-asset-pack.sh: extraction did not produce assets/ultica_run1/materials.json" >&2; exit 1; }
echo "   asset pack installed: assets/ultica_run1"
