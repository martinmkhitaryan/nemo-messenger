# Manual product tests

v1 automated tests run in CI (`cargo test`, `desktopTest`, Android emulator instrumented tests). This file is the **live audible 1:1** you still run by hand, plus how to point a phone at a local home.

Two vaults in one desktop window count as two identities. Headphones on at least one side, or you hear yourself twice.

Follow-on: [`v1.1.md`](v1.1.md) (group calls), then [`v1.2.md`](v1.2.md).

---

## What CI already covers

From the repo root:

```text
cargo test --workspace
cd apps/compose && ./gradlew desktopTest
cd apps/compose && ./gradlew assembleDebug
```

`desktopTest` registers two vaults on a local `nemo-server`, exchanges text and a file, and joins a group.

Android instrumented tests run on an Android 36 emulator image in CI (`connectedDebugAndroidTest`), minSdk 35 (Android 15), target 36. They cover create-screen copy, QR, vault, 1:1 text/file, group join and call notification actions. The default tests do not listen to a microphone. A live audible call is still a manual check.

```text
# host server the emulator reaches as 10.0.2.2
NEMO_LISTEN=0.0.0.0:18787 NEMO_S2S_LISTEN=127.0.0.1:19443 cargo run -p nemo-server
cd apps/compose && ./gradlew connectedDebugAndroidTest
```

The three call tests need a disposable emulator and a test home configured with a
working TURN relay on the same host (the emulator reaches it as `turn:10.0.2.2:3478`). CI has one. Without `nemoCallHome` they are skipped. They grant
the test APK notification, microphone and camera access. One dispatches Decline, Answer and
Hang up from posted notifications. The other locks the phone with a PIN and takes a
call over the lock screen. The third turns the camera on and off. Run from `apps/compose`:

```sh
./gradlew :composeApp:connectedAndroidDeviceTest \
  -Pandroid.testInstrumentationRunnerArguments.class=org.nemo.CallNotificationTest \
  -Pandroid.testInstrumentationRunnerArguments.nemoCallHome=http://10.0.2.2:18787
```

An ADB MCP can drive extra taps in a Cursor chat. CI uses Gradle, not MCP.

---

## Run the same checks as GitHub before pushing

These are the `test` and `android` jobs in [`.github/workflows/ci.yml`](../.github/workflows/ci.yml). They are not the live-mic freeze.

```text
# licences + libsignal ban (needs: cargo install cargo-deny --locked)
cargo deny check

cargo test --workspace
cargo test -p nemo-wire -p nemo-server --test no_libsignal

# desktop Compose (needs a JDK 21 + scripts/dev-env.sh on Linux)
source scripts/dev-env.sh
cd apps/compose && ./gradlew --no-daemon desktopTest

# APK (needs Android SDK 37 / target 36, minSdk 35 + NDK 27.2.12479018 + cargo-ndk)
cd apps/compose && ./gradlew --no-daemon assembleDebug
```

`cargo-deny` must parse `deny.toml`. The `allow` list is SPDX identifiers only (`MIT`, `ISC`, `OpenSSL`, …), not `ISC AND MIT AND OpenSSL`.

The Android GitHub job also installs SDK packages with `android-actions/setup-android`. Do not request the old `tools` package; Google removed it. Local SDK manager:

```text
sdkmanager "platform-tools" "platforms;android-37.0" "build-tools;36.0.0" "emulator"
```

Emulator instrumented tests still need a running `nemo-server` on `0.0.0.0:18787` (see below). The Windows job is `cargo build -p nemo-ffi` and only runs on Windows or in GitHub. Linux `cargo build -p nemo-ffi` does not catch this. On a Windows machine, use an “x64 Native Tools” prompt so `cl` is `CC`/`CXX` (sqlcipher’s OpenSSL nmake is `VC-WIN64A`; GNU `clang` rejects `/Zi`). Keep Strawberry Perl’s `c++` off `PATH`, but leave Strawberry `perl` on `PATH` (Git’s MSYS perl cannot run `Configure`). Use a short `CARGO_TARGET_DIR` (`MAX_PATH`). MSVC needs C++20 for APM designated initializers; GitHub shims `meson.exe` (Cargo ignores `meson.cmd`) so `setup` gets `-Dcpp_std=c++20`. Do not shim `cl.exe` — that breaks openssl-src `OPENSSLDIR` under nmake:

```text
pip install meson ninja
set CARGO_TARGET_DIR=C:\t
cargo build -p nemo-ffi
```

GitHub’s default `cc` is Strawberry MinGW, which cannot compile `webrtc-audio-processing` (abseil).

---

## Shared home (desktop and Android)

Android 15+ (`minSdk` 35). The debug APK talks to the same home as desktop.

```text
# same secret on nemo-server and coturn (ADR-0035)
export NEMO_TURN_SECRET=nemo-dev-turn
docker compose -f deploy/compose.yml --profile calls up --build
curl -k https://localhost:8443/v1/bundle
```

Caddy uses a local CA (`tls internal`). The Nemo client treats that as transport, not identity.

A phone cannot use `localhost` or `10.0.2.2`. Use the computer’s LAN address instead:

```text
# example: this machine is 192.168.1.20
https://192.168.1.20:8443
```

Open host firewall TCP **8443**, UDP/TCP **3478**, and UDP **49152–49200**. A server for many calls uses more relay ports: [`deploy/README.md`](../deploy/README.md).

---

## Desktop freeze (you still need to do this)

One window, two panes (`Left` and `Right`). Vaults: `~/.local/share/nemo/left` and `…/right`
(on macOS `~/Library/Application Support/nemo/`).

Linux: install native deps once (`./scripts/install-linux-deps.sh`), then `source scripts/dev-env.sh` in each shell so bindgen can find `stddef.h` (see [`deploy/README.md`](../deploy/README.md)).
macOS: see [`deploy/README.md`](../deploy/README.md#macos).

```text
source scripts/dev-env.sh
./scripts/desktop-run.sh          # debug
# ./scripts/desktop-run.sh release
# equivalent: cd apps/compose && ./gradlew run
```

On **each** pane:

1. **Create identity** — passphrase at least 8 characters. Copy says the identity cannot be recovered or exported.
2. Write down the revocation phrase, then **I wrote it down**.
3. **Connect to a server** comes next: `https://localhost:8443` → **Connect**. **Not now** skips it; the bar above the chat list and Settings lead back to it.
4. **+** → **New chat** → **Copy one-time link** (or show the QR). Settings has the same button.

Add the other pane: **+** → **New chat** → **Add by link** → **Paste** with the copied `nemo:1:…` URI (or **Scan QR**: hold the code of a phone in front of the camera, or **Open a picture** with a screenshot of the QR). Compare the fingerprint, set a name, **Add**.

Only the initiator needs the link. It adds one person and works for 30 minutes. After they send, the other pane can reply in the same chat (in-session contact capability). You do **not** need to add Left on Right for text to work both ways.

To wipe a pane and create a fresh identity: on the unlock screen choose **Create a new identity** and confirm the delete, or from a shell:

```text
rm -rf ~/.local/share/nemo/left ~/.local/share/nemo/right
# macOS
rm -rf ~/Library/Application\ Support/nemo/{left,right}
```

Then:

| Check | How |
| --- | --- |
| 1:1 text | Send from Left, see it on Right (and back). Quit and unlock both; send again. |
| File | Paperclip on a 1:1 chat. |
| Group | **+** → **New group**, name it, tick the other pane's contact, **Create**. Other pane: **Accept** in the chat. First pane: **Admit** in the chat. Both send in the group. |
| Group by link | Click the group's name above the chat → **Invite someone** → **Copy invite link**. Other pane: **+** → **New chat** → **Add by link** → **Paste** → **Someone else** → **Join**, which copies a `nemo-j:1:…` join request. First pane: **+** → **New chat** → **Add by link** → **Paste** → **Admit**. |
| Chat settings | Click the name above a 1:1 chat → **Delete messages** → **After 1 hour**. Both sides show the time under the name. |
| Live call | Open the 1:1 chat, grant the OS microphone if asked, press **Call**, which rings, and answer there. Speak; you must hear the other side through coturn, and nothing while they are muted. The arrow at the top left turns the page into a bar with the call time. Hang up: the chat shows one line, such as "Call, 2 min". |

Pass only if the call is audible with a real mic, not silence frames in a unit test.

---

## Android (emulator)

Emulator default home URL is `https://10.0.2.2:8443` (the host). The relay is then `turn:10.0.2.2:3478`.

One-time SDK/NDK/AVD setup is in [`deploy/README.md`](../deploy/README.md). Then:

```text
source scripts/dev-env.sh
./scripts/android-install.sh
# or: ./scripts/android-install.sh release
# or: ./scripts/android-emulator.sh   # other terminal
#     cd apps/compose && ./gradlew installDebug
```

`android-install.sh` starts the `nemo` AVD if `adb devices` is empty. `No connected devices!` means nothing was booted yet. Pass `release` for the release APK (debug-signed for local sideload).

Create / unlock / **Connect** like desktop. Pair with the desktop **Right** pane (or a second emulator).

- **+** → **New chat** → **Add by link** → **Paste**, or **Scan QR**: allow camera, point the phone at the desktop QR. It is read without a photo.
- Compare the fingerprint before **Add**.
- Allow **Microphone** when calling.
- Call the locked phone: the call page shows over the lock screen. After **Hang up** the phone is still locked.
- Let it ring, and send the phone a message from another app meanwhile: it goes on ringing and vibrating
  until somebody answers, and is quiet as soon as **Answer** or **Decline** is pressed.
- In the call, hold the phone to the ear: the screen is off, and on again when it is away from the ear. On
  **Speaker** the screen stays on.
- In the call, **Speaker** switches between the earpiece and the loudspeaker.
- With a headset or earbuds, and on a computer, **Audio** is there instead. Connect them during the
  call: a phone moves to them at once. Choose the phone's microphone with the sound on the earbuds,
  then put the earbuds away: the call goes on, on the phone.
- On a phone with wireless earbuds, choose **Speaker** in **Audio**: the microphone changes to the
  phone's. Choose the microphone of the earbuds: the sound is on them again.
- **Camera** works once the other side has answered, if it has 0.15.0 or later. Turn it on and off on
  both sides, also alone: the picture comes within a second, stands upright when the phone is turned,
  and the name is back when it is off. The sound moves to the loudspeaker, unless there is a headset.
- Put Nemo in the background with the camera on: the other side goes on seeing you. Turn the screen
  off: it sees the name, and the picture again when the screen is on.
- On a wide window, press the picture on the card: it covers the window. The arrow puts it back.

Wipe the vault: uninstall the app, or `adb uninstall org.nemo`.

---

## Android (physical device)

USB debugging, Android 15+, debug APK.

```text
source scripts/dev-env.sh
adb devices   # must show 'device'
./scripts/android-install.sh
# or: ./scripts/android-install.sh release
```

On the phone, Settings → **Server address** `https://<LAN-IP>:8443` → **Connect**. Do not leave `10.0.2.2` (that is emulator-only).

ICE UDP on Android binds `0.0.0.0`; desktop binds the address it reaches the relay from (`NEMO_ICE_BIND` overrides both). The relay has the same address as the server address in the app, unless `NEMO_TURN_URL` says otherwise.

Walk the same checklist as desktop: register, 1:1 text, group invite→accept→admit, then a live call with the mic.

### Release signing

Android updates an app only from an APK signed with the same key. The release workflow takes the key from four repository secrets:

| Secret | Value |
| --- | --- |
| `ANDROID_KEYSTORE_BASE64` | the keystore file, base64 |
| `ANDROID_KEYSTORE_PASSWORD` | its password |
| `ANDROID_KEY_ALIAS` | the key's name, `nemo` below |
| `ANDROID_KEY_PASSWORD` | the key's password (the same one, with the command below) |

Create the keystore once, outside the repository, and back it up. A lost key means that everyone has to uninstall the app, and with it their vault, to get the next version.

```text
keytool -genkeypair -v -keystore nemo-release.jks -alias nemo -keyalg RSA -keysize 4096 -validity 10000
base64 < nemo-release.jks | tr -d '\n'
```

Without the secrets the release stops. Releases up to 0.5.3 were each signed with a new debug key, so the first release with the real key needs one reinstall.

For a local build, set `NEMO_ANDROID_KEYSTORE` (path), `NEMO_ANDROID_KEYSTORE_PASSWORD`, `NEMO_ANDROID_KEY_ALIAS`, and `NEMO_ANDROID_KEY_PASSWORD`.

---

## Failures that are setup, not product bugs

| Symptom | Usual cause |
| --- | --- |
| `stddef.h` / bindgen failure building `webrtc-audio-processing-sys` | Missing `clang`/`libclang-dev`, or forgot `source scripts/dev-env.sh` |
| `No connected devices!` on `installDebug` | Emulator not running / phone not authorized; use `./scripts/android-install.sh` or `adb devices` |
| Connect fails from a phone | Server address still `localhost` / `10.0.2.2`, or port 8443 not reachable on LAN |
| Call rings, no audio | Coturn profile not up; UDP 3478 is closed; `NEMO_TURN_URL` is set to an address that the phone cannot reach |
| Calls never connect with Docker in Colima | Its default `portForwarder: ssh` passes only TCP, and calls need UDP |
| TURN 401 | `NEMO_TURN_SECRET` missing on `nemo-server` or not the same as coturn `--static-auth-secret` |
| App will not install | Device below Android 15 (minSdk 35) |
