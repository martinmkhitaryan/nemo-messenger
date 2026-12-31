#!/usr/bin/env bash
# Put a finished Nemo.app into a .dmg, next to a shortcut to Applications.
# Usage: ./scripts/package-mac-dmg.sh <Nemo.app> <out.dmg>   (called by ./gradlew packageDmg)
set -euo pipefail

APP="$1"
OUT="$2"

"$(dirname "$0")/check-mac-app.sh" "${APP}"

STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT
ditto "${APP}" "${STAGE}/Nemo.app"
ln -s /Applications "${STAGE}/Applications"

mkdir -p "$(dirname "${OUT}")"
hdiutil create -quiet -ov -volname Nemo -srcfolder "${STAGE}" -format UDZO "${OUT}"
echo "created ${OUT}"
