# ADR-0036: Android in-app keyboard

- **Status:** Accepted (see [Amendment 1](#amendment-1-what-was-built) for what differs from the proposal)
- **Date:** 2026-10-04
- **Affects:** README.md section 0; ADR-0026, ADR-0028; `apps/compose`

## Context

Request for a built-in keyboard in the app, scoped to Android + Gboard, as a nice-to-have change. Concern is third-party keyboard exposure (learning, history, network exfil) for message text and secrets.

Current state: the app uses the system IME everywhere. Composer uses default `KeyboardOptions` (`Session.kt:2377`, soft Enter = newline, hardware Enter = send); only the passphrase/secret field opts out of learning (`Session.kt:3839`, `KeyboardType.Password`, no autocorrect). There is no prior decision about a custom keyboard; ADR-0028 chose Compose partly because it supports accessibility and IME.

## Decision

If built, it is an Android-only, in-app Compose keyboard, opt-in, with the system IME remaining the default:

- **In-app view only.** A Composable keyboard inside Nemo. NOT an `InputMethodService` / system IME registration. No Settings enable step, no effect on other apps.
- **Opt-in, default OFF.** System keyboard (Gboard or other) stays the default on all platforms. A setting toggles the in-app keyboard; the user can always fall back.
- **Minimal v1 scope.** One layout set: QWERTY + numbers/symbols, plus delete/space/enter. No swipe, no prediction, no voice, no multi-language layouts in v1.
- **Covers message composer first**, then passphrase/secret fields. All other text fields keep system IME until the keyboard proves usable.
- **No learning, no network, no keystroke persistence** beyond the current text field contents.
- **Desktop unchanged.** Linux/Windows keep system keyboard (ADR-0026 single-UI rule is explicitly diverged for this feature only).
- **Accessibility gate:** TalkBack support and a system-keyboard fallback are required before this can move from Proposed to Accepted.

No change to Rust core, wire format, server, or federation.

## Amendment 1: what was built

Where this differs from the decision above, this part counts.

- **Always on for the passphrase, and on by default in chats.** Settings → Keyboard turns it off in chats. The passphrase field always opens it.
- **The system keyboard stays in reach in chats**, in the menu of the language key. All other text fields use it. The passphrase had a key for it too, until [Amendment 2](#amendment-2-the-passphrase-has-no-other-keyboard).
- **English, Armenian and Russian**, with the key order of Android's own keyboard (`qwerty`, `armenian_phonetic`, `east_slavic`).
- **Three styles** (Tiles, Flat, Floating), a size from 80 to 130 %, an optional number row and vibration, with four levels until [Amendment 3](#amendment-3-vibration-is-on-or-off).
- **Emoji are text.** The phone draws them with its own font. No pictures, stickers or animations.
- **Still out:** suggestions, autocorrect, swipe typing, voice, learning, any storage of what was typed. Only the settings are stored, in a file outside the vault, because the passphrase is typed before the vault is open.
- **Accessibility:** every key has a name and an action for TalkBack.
- **Shared code.** The keyboard is in `sharedJvm`, so it is tested without a phone. Only the connection to the text field and the vibration are Android code. Computers do not show it.

## Amendment 2: the passphrase has no other keyboard

- **No way to the system keyboard from the passphrase.** 0.13.0 had a key for it, and whoever used it showed the passphrase to another keyboard app.
- **The price:** a passphrase with signs that Nemo's keyboard does not have (emoji, other alphabets) cannot be typed on the phone. All printable ASCII signs and all letters of the three languages can, and tests check that.
- **All three languages are always there for the passphrase**, also those turned off in Settings, because Settings are behind it. The language used for it is not stored.
- **Touched keys light up** as in chats. In 0.13.0 they did not, to hide the passphrase from people who watch. Typing without an answer felt wrong.
- **The vibration follows Nemo's own setting only.** In 0.13.0 and 0.13.1 it was marked as a touch. Android drops those when touch vibration is off for the whole phone, and on some phones in battery saver. The main switch for vibration still counts.

## Amendment 3: vibration is on or off

- **A switch in place of the levels.** Phones without the effects that Android names got the same strength for all of them, only 15, 25 or 40 ms long, and that is hard to feel. On is the former Medium.
- **Off stays off.** All other levels that a phone has stored count as on.

## Amendment 4: one setting for the number row

- **The passphrase follows the setting**, which is off at first. English and Russian always had the row there before. Without it, digits are behind `?123`, or a key of the first row is held.

## Amendment 5: every text field

- **All text fields open Nemo's keyboard**: names, links, server addresses and numbers as well as chats. The setting is called **Use everywhere** and is still on at first. What was chosen for chats counts for all. Turned off, the passphrase is the only field left.
- **Each field gets the keys it needs.** Links have `/` and `.` next to the space bar and always English letters, numbers open the page with the digits.
- **The room below the keys is that of Gboard**, with an arrow that closes the keyboard and a globe for the language. It is left out where the phone has its own three buttons there, and on a low screen. The space bar is as wide as four letters in every field.
- **The switch for vibration shows the truth.** It is off while the phone does not vibrate at all, and then opens the setting of the phone.

## Amendment 6: emoji on the comma key

- **No key of its own for emoji.** They are on the comma key, where Gboard has them: a small sign above the comma, and holding the key offers them. The last row has the widths of Gboard again in every field.
- **The settings of the keyboard are offered there too.** They open above the page with the field, which stays as it is, and the keyboard comes back after them.
- **Only where text is written:** messages and names. The passphrase has no way to the settings, and links and numbers have no emoji.
- **For TalkBack** both are actions of the comma key, because holding and sliding is not possible with it.

## Amendment 7: the bottom row can be hidden

- **Bottom row** in the settings of the keyboard hides the arrow and the globe below the keys. It is on at first. Without it the keys are at the lower edge, and the chat has that much more room.
- **Nothing is lost:** the globe next to the space bar changes the language, and the back gesture closes the keyboard.
- **The picture of the keyboard shows the row** as it is. With the three buttons of a phone there is no such row, and no switch for it.

## Pros

- Removes one exposure vector: Gboard (or any third-party IME) no longer sees plaintext when the built-in is enabled.
- Works offline with no IME dependency; predictable behavior for privacy-conscious users.
- Small blast radius: `androidMain` only, no protocol/server change.

## Cons

- Large UX cost for parity: languages, emoji, autocorrect, swipe, voice, and accessibility all have to be rebuilt or are lost in v1.
- False sense of security: the OS, screenshots, and accessibility services still see input. Compromised-device plaintext remains out of scope (README 0.1).
- Android-only divergence from the single Compose UI across Android/Linux/Windows (ADR-0026).
- Maintenance burden: keyboard bugs become messenger bugs.

## Alternatives considered

### System-wide IME (`InputMethodService`)

Ship Nemo as a full Android keyboard the user enables in Settings.

Rejected for this scope: requires OS enable flow, affects every other app, invites Play-review and security scrutiny, and is far larger than a nice-to-have in-app view.

### Harden system-IME usage only

Set `flagNoPersonalizedLearning` / incognito hints and disable autocorrect/learning for the composer as well as secrets, without building any keyboard.

Rejected as the sole answer: reduces Gboard retention but Gboard still receives plaintext key events. Kept as a sensible interim step regardless of whether ADR-0036 is built.

### Status quo (system IME everywhere)

Do nothing.

Rejected as the long-term-only answer by the proposer, but retained as the default path in this record: even if the built-in ships, system IME stays default.

## Consequences

- Implementation lives in `apps/compose/composeApp/src/androidMain/kotlin/org/nemo/`; no `nemo-core`, `nemo-wire`, or `nemo-server` change.
- Needs a user-visible setting (default OFF), per-field wiring (composer first), and QA on Android 15+ with Gboard installed.
- README sections 0, 48, and 51 stay unchanged while Proposed. If accepted, add a row to README section 0 and a note in sections 48/51 that Android offers an opt-in in-app keyboard.
- ADR-0028 consequence (Compose IME/accessibility rationale) and ADR-0026 (single UI) need an explicit exception note on acceptance.

## History

- 2026-10-04 — Proposed.
- 2027-01-01 — Accepted with Amendment 1.
- 2027-01-01 — Amendment 2: the passphrase has no other keyboard, and its keys light up.
- 2027-01-01 — Amendment 3: the vibration is a switch.
- 2027-01-01 — Amendment 4: one setting for the number row.
- 2027-01-01 — Amendment 5: every text field.
- 2027-01-02 — Amendment 6: emoji on the comma key.
- 2027-01-02 — Amendment 7: the bottom row can be hidden.
