# ADR-0037: macOS desktop app

- **Status:** Accepted
- **Date:** 2026-12-31
- **Affects:** README.md sections 0, 33, 51, 52; amends [ADR-0026](0026-target-platforms.md)

## Context

ADR-0026 left macOS out of scope and asks for a new record before any such shell. Development has moved to a Mac, and the desktop shell is already a Compose Multiplatform JVM application (ADR-0028). The Rust core, its tests and a relayed call run natively on Apple silicon without changes to the protocol or the core.

## Decision

- The product targets **Android, Linux, Windows and macOS**. iOS and web stay out of scope; each still needs its own ADR.
- The Mac app is the existing desktop shell. There is no separate Mac user interface.
- Apple silicon only, macOS 12 or later.
- It is published as a `.dmg` on the GitHub Release, built by the release workflow. Not in the Mac App Store.
- Until the project has an Apple Developer account, the `.dmg` is not notarized, and each user confirms the first start in System Settings.
- Delivery works as on Linux and Windows: a connection while the app runs, nothing while it is closed. APNs is not used.

## Pros

- One more platform for packaging work only: same core, same shell, same tests.
- The app can be developed and tried on the machine it is written on.

## Cons

- Without notarization the first start takes extra steps, which some users will not get through.
- macOS CI runners add build time to every push.
- macOS refuses versions that start with 0. The bundle of release 0.13.2 says 1.13.2; the file name has the real version.

## Alternatives considered

### Docker or a Linux virtual machine on the Mac

Rejected for the app: no window, microphone or notifications without extra software. It remains fine for the server.

### Native Swift app

Rejected: a second user interface to maintain, against ADR-0026's single core with thin shells.

### Intel Macs too

Rejected for now: needs a second build and a second runner, and new macOS versions no longer support them.

## Consequences

- The installer carries the engine library (`nemo_ffi`) and an installed app shows one account. The two-pane window is only for `./gradlew run`. Both apply to the Linux `.deb` too.
- Mac data lives in `~/Library/Application Support/nemo`.
- The engine must link only to libraries that macOS ships. `scripts/check-mac-app.sh` fails the build otherwise, because a Homebrew library would work only on the machine that built it.
- Notarization can be added to the release workflow later without a new ADR.

## History

- 2026-12-31 — Accepted.
