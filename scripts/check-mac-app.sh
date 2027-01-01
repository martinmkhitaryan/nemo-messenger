#!/usr/bin/env bash
# Check the built Nemo.app: the engine is inside and needs only libraries that
# every Mac has, and the signature is intact.
# Usage: ./scripts/check-mac-app.sh   (after ./gradlew packageDmg)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${1:-${ROOT}/apps/compose/composeApp/build/compose/binaries/main/app/Nemo.app}"
LIB="${APP}/Contents/app/resources/libnemo_ffi.dylib"

if [[ ! -f "${LIB}" ]]; then
  echo "engine missing: ${LIB}" >&2
  exit 1
fi

# The first line names the file, the second the library itself.
foreign="$(otool -L "${LIB}" | tail -n +3 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/)' || true)"
if [[ -n "${foreign}" ]]; then
  echo "the engine needs libraries that other Macs do not have:" >&2
  echo "${foreign}" >&2
  exit 1
fi

codesign --verify --deep --strict "${APP}"
for device in audio-input camera; do
  if ! codesign -d --entitlements - "${APP}" 2>/dev/null | grep "device.${device}" >/dev/null; then
    echo "the app may not use the microphone and the camera (packaging/entitlements.plist)" >&2
    exit 1
  fi
done
echo "ok: ${APP}"
