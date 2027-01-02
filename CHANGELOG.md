# Changelog

All notable changes to Nemo Messenger are documented here.

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
versioning follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

> All code in this project was written by AI, using
> Fable 5.1, Opus 4.8 / 5.6, Sol 5.6, Muse Spark 1.3, Grok 4.6 / 4.7 and Composer 2.5.

## [0.16.4] - 2027-01-02

Works together with 0.16.3, 0.16.2, 0.16.1, 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0,
0.12.0, 0.11.0 and 0.10.0. The server does not have to be updated after 0.16.3.

### Added

- Android: during a call the screen is off while the phone is at your ear, so that your cheek
  presses nothing. With the sound on the speaker or a headset it stays on.

### Fixed

- Android: an incoming call rings and vibrates until you answer, also when a message from
  another app arrives meanwhile. What you have set for Nemo's calls in the settings of the phone
  stays.
- An incoming call is quiet as soon as you press **Answer** or **Decline**.
- Android: a new message pops up on the screen, also above other apps. What you have set for
  Nemo's messages in the settings of the phone stays.

### Known limits

- Android: wireless earbuds cannot be only the microphone while the sound is on the phone.
  Sound on the earbuds with the phone's microphone works.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- Windows: no camera yet. **Scan QR** opens a picture there.
- Android: installs over 0.16.3, 0.16.2, 0.16.1, 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1,
  0.13.0, 0.12.0, 0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.16.3] - 2027-01-02

Works together with 0.16.2, 0.16.1, 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0,
0.11.0 and 0.10.0. Update the server as well: calls in several networks need it.

### Added

- Android: **Bottom row** in the settings of Nemo's keyboard shows or hides the arrow and the
  globe below the keys.

### Changed

- Server: `NEMO_TURN_URL` is no longer needed when the call relay runs on the same machine.
  In it, `{host}` stands for the address that the device uses for the server.
- Server: the relay of `deploy/compose.server.yml` listens on all addresses. `NEMO_TURN_IP` is
  only needed together with `NEMO_TURN_PUBLIC_IP`.

### Fixed

- Calls work when the server is in several networks, for example at home and in ZeroTier. Every
  device now gets the relay address of the network that it reached the server in, and the two
  sides of a call may be in different ones.

### Known limits

- Android: wireless earbuds cannot be only the microphone while the sound is on the phone.
  Sound on the earbuds with the phone's microphone works.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- Windows: no camera yet. **Scan QR** opens a picture there.
- Android: installs over 0.16.2, 0.16.1, 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0,
  0.12.0, 0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.16.2] - 2027-01-02

Works together with 0.16.1, 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0
and 0.10.0. The server does not have to be updated after 0.16.0.

### Fixed

- Android: the screen no longer stops for a moment when you choose another device in a call.
- The buttons for the sound of a call change smoothly from one device to the other.

### Known limits

- Android: wireless earbuds cannot be only the microphone while the sound is on the phone.
  Sound on the earbuds with the phone's microphone works.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- Windows: no camera yet. **Scan QR** opens a picture there.
- Android: installs over 0.16.1, 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0,
  0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.16.1] - 2027-01-02

Works together with 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0 and
0.10.0. The server does not have to be updated after 0.16.0.

### Changed

- The sound of a call is chosen with round buttons, like the ones of the call itself. The one
  that is used stands out.
- Android: the microphone of wireless earbuds can always be picked. It works only while the
  call is also heard on them, so the sound moves to them, too.
- Android: **Loudspeaker** is now called **Speaker**.
- Android: emoji are on the comma key, as in Gboard. Hold it for them and for the settings of the
  keyboard, which open above the chat and lead back to it.

### Known limits

- Android: wireless earbuds cannot be only the microphone while the sound is on the phone.
  Sound on the earbuds with the phone's microphone works.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- Windows: no camera yet. **Scan QR** opens a picture there.
- Android: installs over 0.16.0, 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0,
  0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.16.0] - 2027-01-01

Works together with 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0 and 0.10.0.
Update the server as well: one of the fixes needs it.

### Added

- Mac and Linux: **Scan QR** looks through the camera and reads the code as soon as it is in
  view. **Open a picture** is still there.
- Android: Nemo's keyboard is in every text field, also for names, links and server addresses.
  The setting is now called **Use everywhere**.
- Android: room below the keys as in Gboard, with an arrow that closes the keyboard and a
  globe that changes the language. Phones with three buttons at the bottom have them there.
- Linux: cameras that only give compressed pictures work.

### Changed

- Android: the camera goes on in a call when you leave Nemo. It pauses while the screen is
  dark.
- Android: the space bar has the same width everywhere.
- Android: **Vibration** in Settings → Keyboard says when vibration is off for the whole phone,
  and opens the setting of the phone.
- **Other…** for messages that delete themselves is on the page, not in a window.
- Linux: the package installs `pulseaudio-utils` too, which lists wireless devices.

### Fixed

- A call on a bad connection no longer connects and stays silent.
- When two people call each other at the same moment, they get one call. Both sides need this
  version.
- Mail that arrives while you move to another server comes along. What comes in the very last
  moment needs this version on the old server too.

### Known limits

- Android: the microphone of wireless earbuds works only while the call is also heard on them.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- Windows: no camera yet. **Scan QR** opens a picture there.
- Android: installs over 0.15.0, 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0, 0.10.0
  and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.15.0] - 2027-01-01

Works together with 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0 and 0.10.0. The
server does not have to be updated after 0.13.3.

### Added

- Video calls between two people. **Camera** turns yours on and off during a call. Every call
  starts without. The other side needs this version too; with an older one it stays a voice
  call.
- Mac and Linux: a sound for new messages while Nemo is not in front. Not during a call.

### Changed

- Mac and Linux: a call is heard on a connected Bluetooth device at first, also when it is
  connected during the call, and whatever was picked in an earlier call. **Audio** changes it.
- Android: the keyboard for the passphrase has a number row only when **Number row** is on in
  Settings → Keyboard. It is off at first. Digits are also behind **?123**, or hold a key of
  the first row.
- Android: **Vibration** of Nemo's keyboard is a switch. The levels felt the same on some
  phones. Whoever had it off keeps it off.

### Fixed

- Android: new messages vibrate. What was set for them in the phone's settings stays, except
  for the vibration.

### Known limits

- Android: the camera pauses while Nemo is not in view.
- Linux: cameras that only give compressed pictures do not work.
- On a bad connection a call can, rarely, connect and stay silent. Hang up and call again.
- Android: the microphone of wireless earbuds works only while the call is also heard on them.
- Linux: wireless devices are listed only with `pactl`, from the package `pulseaudio-utils`.
- When two people call each other at the same moment, neither of them rings.
- Mail that arrives in the seconds of moving to another server can be lost.
- Android: if vibration is off for the whole phone, Nemo's keyboard does not vibrate either.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- **Scan QR** on Mac and Linux still opens a picture of the code.
- Android: installs over 0.14.0, 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0, 0.10.0 and
  0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.14.0] - 2027-01-01

Works together with 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0 and 0.10.0. The server does
not have to be updated after 0.13.3.

### Added

- Calls with earbuds and headsets, with and without a cable. Android: a connected one is used
  at once, also when it is connected during the call.
- **Audio** in a call: choose the speaker and the microphone, each on its own, for example the
  sound on the earbuds and the microphone of the phone. Mac and Linux remember the choice.

### Known limits

- Android: the microphone of wireless earbuds works only while the call is also heard on them.
- Linux: wireless devices are listed only with `pactl`, from the package `pulseaudio-utils`.
- When two people call each other at the same moment, neither of them rings.
- Mail that arrives in the seconds of moving to another server can be lost.
- Android: if vibration is off for the whole phone, Nemo's keyboard does not vibrate either.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- **Scan QR** on Mac and Linux still opens a picture of the code.
- Android: installs over 0.13.3, 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0, 0.10.0 and 0.6.0, but
  not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.13.3] - 2027-01-01

Works together with 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0 and 0.10.0. Update the server as
well: one of the fixes is there.

### Fixed

- Mac and Linux: the voice in calls is no longer cut up. Since 0.11.0 the sound of the
  microphone came in lumps, and the other side heard silence between them.
- **Create a new identity** cannot be tapped any more while Nemo unlocks. Doing so deleted the
  account, and after that no account could be created on the device. Devices that are stuck
  like this can create one again.
- Messages sent quickly one after the other arrive in the order they were sent.
- Deleting a message no longer deletes another person's message as well when both have the
  same number. For **Delete for everyone**, the other side needs 0.13.3 too.
- A deleted message does not come back.
- Hanging up turns the microphone off at once, also on a bad network.
- Calls: connection data that arrives while the phone still rings is used.
- A draft stays in the chat it was written in.
- A second reaction or deletion right after the first one is no longer lost.
- Writing many messages no longer uses up the places for new contacts on the server.
- A message that was sent is in the chat also when Nemo is closed right after it.
- Mac and Linux: two starts at the same moment open one Nemo.
- Android: a call that ends right after it started no longer closes Nemo.
- Android: unlocking again after Nemo was swiped away no longer connects a second time.
- Server: changes are saved also when a client disconnects while they are written.

### Known limits

- When two people call each other at the same moment, neither of them rings.
- Mail that arrives in the seconds of moving to another server can be lost.
- Android: if vibration is off for the whole phone, Nemo's keyboard does not vibrate either.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- **Scan QR** on Mac and Linux still opens a picture of the code.
- Android: installs over 0.13.2, 0.13.1, 0.13.0, 0.12.0, 0.11.0, 0.10.0 and 0.6.0, but not
  over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.13.2] - 2027-01-01

Works together with 0.13.1, 0.13.0, 0.12.0, 0.11.0 and 0.10.0. The server does not have to be
updated.

### Fixed

- Android: Nemo's keyboard vibrates as set in Settings → Keyboard, also when touch vibration
  is off on the phone.

### Known limits

- Android: if vibration is off for the whole phone, Nemo's keyboard does not vibrate either.
- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- **Scan QR** on Mac, Linux and Windows still opens a picture of the code.
- Android: installs over 0.13.1, 0.13.0, 0.12.0, 0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3
  and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.13.1] - 2027-01-01

Works together with 0.13.0, 0.12.0, 0.11.0 and 0.10.0. The server does not have to be updated.

### Changed

- Android: the passphrase can only be typed with Nemo's own keyboard. It no longer has a key
  that opens the phone's keyboard, and it always has all three languages.
- Android: the keys of the passphrase light up when they are touched, as in chats.

### Fixed

- Settings → Keyboard shows the keyboard of the chats, also right after unlocking.

### Known limits

- Android: a passphrase with emoji, or with letters that Nemo's keyboard does not have,
  cannot be typed any more.
- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- **Scan QR** on Mac, Linux and Windows still opens a picture of the code.
- Android: installs over 0.13.0, 0.12.0, 0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3 and
  earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.13.0] - 2027-01-01

Works together with 0.12.0, 0.11.0 and 0.10.0. The server does not have to be updated.

### Added

- Android: Nemo has its own keyboard, so what you write does not pass through another
  keyboard app. It always opens for the passphrase, and in chats unless you turn it off in
  Settings → Keyboard. Other text fields keep the phone's keyboard.
- The keyboard has English, Armenian and Russian, emoji, three styles, a size, a number row
  and four levels of vibration. Hold a key for more signs, slide on the space bar to move
  the cursor, and hold the globe to choose a language or the phone's keyboard.
- Passphrase fields have a button that shows what you typed.

### Fixed

- Linux: starting Nemo right after quitting it could do nothing, in rare cases.

### Known limits

- Nemo's keyboard has no suggestions, autocorrect or swipe typing.
- **Scan QR** on Mac, Linux and Windows still opens a picture of the code.
- Android: installs over 0.12.0, 0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.12.0] - 2027-01-01

Works together with 0.11.0 and 0.10.0. The server does not have to be updated.

### Added

- Mac and Linux: Nemo keeps running when you close its window, so calls and messages still
  reach you. An icon in the menu bar or the tray opens it again or quits it, and has a dot
  when something new is waiting. On a desktop without a tray, Nemo stays in the taskbar
  instead. Ctrl+Q quits it on Linux.
- Mac and Linux: new messages and missed calls appear as a card in a corner of the screen
  while you are using another app. A card never shows what was written.

### Changed

- Mac and Linux: messages count as read only while Nemo is in front.
- Starting Nemo a second time brings back the one that is already running.
- People you pick for a group get a tick on their picture instead of a checkbox.

### Fixed

- Someone who was removed from a group can come back with a new invite. Before, they were
  shown as a member again but got no messages. The fix is needed on the side of the
  person who comes back.

### Known limits

- **Scan QR** on Mac, Linux and Windows still opens a picture of the code.
- Android: installs over 0.11.0, 0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.11.0] - 2027-01-01

Works together with 0.10.0. The server does not have to be updated.

### Added

- A call shows on the locked phone, with **Answer** and **Decline**. It can be taken
  without unlocking. When it ends only the call page closes, and the phone stays locked.
- **Speaker** in a call on the phone, to switch from the earpiece to the loudspeaker.
- **Camera** in a call. It cannot be pressed yet: calls have no picture so far.
- `deploy/compose.server.yml` for a Linux server with many calls at a time. The call
  relay has 16,384 ports there instead of 49, and a call takes two.

### Changed

- **Scan QR** on the phone reads the code live, as soon as the camera sees it.
  Before, a photo had to be taken first.
- **Mute** can be pressed while the other person has not answered yet.
- **Copy my link** is now **Copy one-time link**. Every press makes a new link, and
  each link adds one person.
- A lost piece of a call is restored from the next packet, or replaced by similar sound.

### Fixed

- Calls were a second late after a few seconds, with short gaps all the time. The delay is
  now about 0.15 seconds on a good network. It grows only as far as an uneven network
  needs, and gets short again by itself. Both sides need the new version for it.
- After **Answer** it took almost three seconds until both sides heard each other. Now it
  is less than one.
- Entering the passphrase while a call was ringing or on lost the call.
- On the phone, the keyboard closed when a message was tapped to react to it.
  It stays open now.
- **Accept** or **Admit** could come back on a group card that was already answered,
  when the app was closed just while saving it.

### Known limits

- **Scan QR** on Mac, Linux and Windows still opens a picture of the code.
- Android: installs over 0.10.0 and 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.

## [0.10.0] - 2026-12-31

**Not compatible with 0.6.0 and earlier.**

- The server needs an empty database. It does not start on an older one.
- On a server that was emptied, accounts have to be created again.
- An older account still opens and shows its messages. It can connect to a server
  at another address, where its contacts have to be added again.
- Groups have to be made again, and everyone in a group needs 0.10.0.

### Changed

- The time and the check marks are inside every message again.
- **Paste a link** on the New chat page is now **Add by link**. It opens a page with
  a field for the link and a **Paste** button. Before, the button took what was in
  the clipboard without asking.
- After a link or a QR code, the person's picture and fingerprint show at once,
  above the name. The fingerprint was behind a button.
- A join request to one of your groups is let in with **Admit**. Pasting or scanning
  it was enough before.
- **Copy my link** is also under the QR code on the New chat page.
- No calls in **High** privacy any more, as in Maximum. The sound of a call does
  not go through Tor, so the server's relay would see the IP address.
- In High and Maximum privacy the app asks for new messages every 2 seconds, or
  every 15 in the background. The connection on which the server announces them
  did not go through Tor.
- A message to someone on a server that yours does not know fails at once. Before,
  it waited on the server for good.
- Old group messages and expired group files also leave the server when nobody
  writes in the group, once a day.
- Limits on the server: 1024 members, 256 open invites and 256 waiting requests
  for a group, 256 open links for an account, 256 new accounts a minute, and
  100,000 waiting messages to other servers.
- The containers in `deploy/compose.yml` start again after a crash or a reboot.
- The server's database migrations are one file.

### Fixed

- The chat shook with every message that was sent or received: it moved up, fell
  back and moved up again.
- In a chat that was scrolled up a little, a new message made everything jump. The
  "Unread messages" line jumped as well.
- Calls did not connect in the Mac, Linux and Windows apps when the server was on
  another computer.
- The server could not save any more when more than about 10,000 messages were
  waiting for other servers.
- A server at `[::1]` was treated as a remote one, and needed Tor in High and
  Maximum privacy.

### Security

The details are in `docs/security-hardening-2026-12.md`.

Privacy:

- After unlocking in High or Maximum privacy, and when moving to another server,
  requests went out without Tor until the mode was chosen again.
- Changing to High or Maximum privacy during a call ends the call. Answering checks
  the mode once more before any sound is sent.
- A call told the other person the address your device has in its own network, on
  Android. It does not leave the device any more.

Messages and groups:

- The app saves its keys before a message goes out. After a crash in between, the
  same key could have been used for two messages.
- Every member of a group proves that their identity is their own. A member could
  put someone into the group under another person's identity.
- Joining a group always needs that proof. A request without it was let in.
- One change to a group cannot add two people with the same number. Nobody could
  have joined the group after that.
- A broken group message from a member is skipped at once. It could hold up all
  other messages for a while.
- The app believes that a contact was revoked only if the contact's own key says
  so. A server could cut off a contact, or have someone removed from a group.
- The key that can revoke a contact's identity is now tied to their card and shown
  in the fingerprint. A server could have swapped it, so that revoking a stolen
  identity would not reach you.
- Only the founder of a group, or the member itself, can end the delivery to a
  member. Any member could do that.

Server and libraries:

- Requests that are nested too deeply or claim to be huge are refused. They could
  stop the server without an account.
- The limits above keep one account from filling the server's memory.
- The file with the server's keys is private from the first moment. For an instant
  other users of the machine could read it.
- Signatures have to be in their one exact form.
- The app reliably wipes the key of the vault from memory after use.
- `curve25519-dalek` 4.1.4 carries the fix for RUSTSEC-2026-0620. The released
  apps were not affected: the fault needs a nightly Rust compiler.

### Known limits

- If someone other than the founder removes a member, the server keeps sending
  that person the group's messages until the founder removes them too. They cannot
  read them.
- Someone who revoked their identity leaves a group only when a member has them as
  a contact.
- Android: installs over 0.6.0, but not over 0.5.3 and earlier.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.
- Someone who was removed from a group cannot come back to it. Adding them again
  shows them as a member, but they get no messages.
- Everyone in a new group must use the same server.
- Replies, reactions and deletes address a bare sequence number, so they stay
  ambiguous when two people used the same one. A fix needs a wire change.

## [0.6.0] - 2026-12-31

Opens accounts made with 0.5.3, and works together with 0.5.3 apps and servers.

### Added

- macOS app for Apple silicon (ADR-0037). CI builds a `.dmg` on every push, and
  the release workflow publishes it.
- Calls ring on a desktop. While Nemo is behind another window, a small card with
  **Decline** and **Answer** shows above the other apps.
- **Mute** during a call.
- Chat settings: click the name above a chat to rename the contact, choose when
  messages are deleted, or compare fingerprints. For a group it lists the
  members, and is the place to invite and remove people.
- CI runs the PostgreSQL persistence tests. They skipped themselves before,
  because no database was available.
- Android releases are signed with one permanent key (docs/testing.md), so later
  versions install over this one and keep the account.

### Changed

- New Settings. They open on your QR code, with the Nemo logo in the middle, and
  everything else is behind a tile. On a desktop they sit beside the open chat.
- "Copy my link" makes a link of its own, and the code on screen is renewed
  before it expires and after someone new has written.
- New chat is a page with your own QR code, **Paste a link** and **Scan QR**. A
  copied link is read at once, also out of a whole message, and only the name is
  left to type.
- New group picks its people and invites them in one step.
- Join group is gone from the **+** menu. New chat recognizes a group invite,
  asks who sent it and sends them the join request. A pasted join request lets
  that person into your group.
- Messages of one person that follow each other share one time below them, and in
  a group one name and picture. A file shows its size, and a changed message
  timer is a line in the middle instead of a message.
- Calls have a page of their own, with a circle that moves with the other side's
  voice. The arrow puts it away into a bar, and the chats can be used. In a wide
  window a call is a card in the corner. A call you make shows at once, and can
  be cancelled before the other side rings.
- A call is one line in the chat, such as "Call, 2 min" or "Missed call",
  instead of one message for each step. Only missed calls count as unread.
- Chats open and close over the list, a chat with a new message glides to the
  top, reactions jump from the menu onto the message, and a deleted message fades
  while the others close the gap.
- Sending or receiving a message moves the whole chat up in one smooth movement,
  and the new message comes out from behind the message bar. It is the same on a
  phone and on a desktop. The card of a reply opens and closes the same way.
- Connecting to a server is a page after the revocation phrase instead of a part
  of Settings, and can be skipped.
- The menu of a message offers all eight reactions, so the separate window for
  them is gone. Deleting, "Seen by" and "Reactions" slide up from the bottom on
  a phone and are a small card on a desktop.
- The top of a chat shows a clock with the message timer. The **⋮** menu is gone:
  clicking the name opens the chat settings.
- Settings and chats no longer explain themselves in small print.
- Messages such as "Invite sent" are a small bar above the message field instead
  of a wide one across the chat name, and a new one replaces the last at once.
- Mono Dark: every contact picture stands out from the background.
- An installed desktop app shows one account. The two-pane window is only for
  `./gradlew run`.
- The contact QR code contains the whole contact link. On Android it is read
  from a full picture instead of a thumbnail.
- The Android background service uses the `specialUse` type. Android stops
  `dataSync` services after 6 hours in the background. If the system stops or
  refuses the service anyway, the app checks for messages periodically.
- Slow connections: a request fails when nothing arrives for 30 seconds, not
  when the whole transfer takes longer than that.

### Fixed

Accounts and servers:

- Contacts could no longer reach an account 30 days after it registered or
  last moved. The app now renews its home-server binding in time.
- An interrupted first registration left the account unable to register. It
  can be repeated now.
- A plain `http://` server address left the app reporting "busy" until a
  restart.
- After moving to another server, new people could not add the account, and
  messages waiting on the old server were lost.
- Contacts on another server became unreachable after 12 hours if they had
  added us, not the other way round.
- The server came up without its accounts after its key file was restored next
  to a database without the matching identity row.
- A server that stopped answering could hold up delivery to all others.
- After an outage between two servers, newer messages could arrive before older
  ones. For a group member on the other server, that could split the group.
- Groups went silent after a move to a server that the group's server did not
  know yet. The app keeps asking, so it works once an operator adds the server.

Messages and groups:

- Busy groups lost messages to the per-contact rate limit.
- Group messages from two members with the same number were shown as one.
- Two members changing a group at the same time could split it. Changes now
  take effect when the group's server confirms them, and are repeated if they
  never reached it.
- An add or removal that failed halfway blocked further changes to the group.
- A new member missed messages sent before their welcome arrived.
- A group file was lost if its first download failed. It is tried again.
- Names of group members disappeared after reopening the app.
- Turning on disappearing messages also deleted earlier messages. A setting
  or delete request could expire before an offline contact received it.
- With disappearing messages set to more than an hour, a message was dropped
  after one hour if the contact was offline. It now waits as long as its timer.
- Messages could be lost if the app was closed while saving.
- A message that crossed one of ours, or another member's, could arrive
  without a notification or unread badge.

Calls:

- A call that could not be set up showed nothing for 15 seconds and then blamed
  the server address.
- The caller sent no audio when the other side took longer than about 20
  seconds to answer.
- In the two-pane window only the caller had a microphone and a speaker, so a
  call between the panes was silent.
- A finished call kept a processor core busy, and the next call could freeze the
  app. A broken connection kept showing as a live call. A short interruption no
  longer ends the call.
- Call audio stuttered while the app was waiting for the server.

App:

- Every second new message stayed hidden behind the message field until the next
  one arrived.
- The Linux installer did not contain the engine library, so the installed app
  could not create or open an account.
- The sign-in form stretched over the whole width of a desktop window.
- After a restart, Settings showed the default server address instead of the
  one in use. Pressing Connect then moved the account to that server.
- The contact QR code never appeared.
- The chat list showed a changed message timer as a bare number.
- **Accept** and **Admit** came back after a restart, although they had been used.
  An invite now also says when you are in the group.
- Whoever accepted two invites to the same group could only be let in with the
  second request, and was in the group twice after both.
- After letting someone into a group, the next **Admit** did nothing for four
  seconds.
- Without a connection, some errors showed the address of a request.
- A local package kept the old engine when nothing but the engine had changed.
- `./scripts/desktop-run.sh`: a rebuild no longer crashes the open window.
- Rotating the phone locked the app and ended the call.

### Security

- `zbus` 5.19.2 and `zvariant` 5.15.2 carry the fixes for the current RustSec
  advisories. Only the Linux app uses them, for the system keyring.

### Known limits

- Android: every release up to 0.5.3 was signed with a key of its own, so 0.6.0
  does not install over it. Uninstalling the old app deletes the account on that
  phone.
- macOS: the app is not notarized. On the first start, choose **Open Anyway** in
  **System Settings → Privacy & Security**.
- Someone who was removed from a group cannot come back to it. Adding them again
  shows them as a member, but they get no messages.
- Everyone in a new group must use the same server.
- Replies, reactions and deletes address a bare sequence number, so they stay
  ambiguous when two people used the same one. A fix needs a wire change.

## [0.5.3] - 2026-12-12

### Added

- Call controls follow the current call. An incoming call shows the caller
  with Answer and Decline, a dialing call shows Cancel, and a connected call
  shows Hang up in a call bar. These replaced the always-visible menu items.
- Android call notifications. A ringing call has Decline and Answer actions,
  and an active call has a Hang up action backed by a microphone foreground
  service. Answer opens a private activity to request microphone access.

### Changed

- The core reports the current call (peer, call ID, phase and invite
  deadline), and ends an unanswered outgoing call at expiry. A late cancel
  from a different call no longer closes the current one.
- Disappearing-message timers start when this device receives a message, as
  protocol/07 section 4 specifies, not at the sender's claimed time.
- ADR-0028 now states the CBOR wire encoding and the shipped WebRTC 0.21 and
  audio stack.

### Fixed

- Server-to-server transfers that are interrupted or unconfirmed stay queued
  and retry with backoff. Only an explicit refusal drops a queued message.
- A mailbox fetch returns as many rows as fit under the signed-response
  limit, so several large attachments no longer block later mail.
- Fetched mail is saved to the vault before the server is told to delete it.
- A PostgreSQL commit failure returns 503 instead of confirming the write.
- The wakeup connection sends the saved fetch cursor, so already-fetched mail
  no longer wakes the client.
- Android periodic sync and the foreground service share one notification
  watermark, so a message fetched by the app still alerts.
- Incoming files alert and count toward unread badges.
- Two messages sent at the same time with the same sequence both stay
  visible, and an expired message replaces its original row.

### Security

- `curve25519-dalek` 5.1.0, `serde_json` 1.0.157 and `url` 2.5.9 carry the
  fixes for the current RustSec advisories. `serde` 1.0.230, `async-executor`
  1.14.1 and `pin-project-lite` 0.2.19 replace yanked releases.
- RUSTSEC-2026-0620 stays ignored for the `curve25519-dalek` 4.1.3 copy that
  OpenMLS requires: it is affected only on nightly with AVX-512, and no 4.x
  release has a fix.
- `rusqlite` 0.42 brings SQLCipher 4.20 with SQLite 3.54.1, which fixes
  RUSTSEC-2026-0459. Vaults created with the previous SQLCipher still open.

### Known limits

- Replies, reactions and deletes address a bare sequence number, so they stay
  ambiguous when both sides used the same one. A fix needs a wire change.

## [0.5.2] - 2026-10-24

### Security

- `webpki-roots` and `webpki-root-certs` 1.0.11, `rustls-webpki` 0.103.16,
  `ctutils` 0.4.5, and `tokio` 1.54.1, so the current RustSec advisories
  no longer fail the dependency check.
- `crypto-bigint` 0.5.5 stays. OpenMLS's `elliptic-curve` 0.13 cannot take
  0.7, and that is the only release that fixes RUSTSEC-2026-0387. The
  advisory is ignored until that stack can move.

## [0.5.1] - 2026-10-24

### Fixed

- Opening a chat on Android while the home server is unreachable no longer
  freezes the app. Clearing that chat's notification reads the in-memory
  roster instead of taking the engine lock, which a background fetch holds
  for the whole connection attempt.

## [0.5.0] - 2026-10-17

### Added

- Group read receipts: each member sends an encrypted `read { upto }`
  watermark inside MLS while the group chat is open and read receipts are
  on. An outgoing group message shows one check until every other current
  member has viewed it, then two. Tap the message and choose Seen by for
  the names.

### Fixed

- A group's own already-merged Commit echo (a past MLS epoch) no longer
  stalls the mailbox, so later rows, including group read marks, are applied.
- `rustls` 0.23.46, so the key-share prediction advisory no longer fails
  the dependency check.

## [0.4.7] - 2026-10-12

### Security

- MLS groups: own Commits stay staged until the host sequences them;
  leaf `0xF001`/`0xF002` are enforced on Updates; Welcome joiners rebuild
  credential ids from the ratchet tree; admit checks the host-reserved id.
- Client→home HTTP is signed under the stored ServerBundle; owner auth is
  scoped, nonced, and replay-checked; cleartext is loopback-only.
- CapabilityIntro is signed to the libsignal session key. Bound invites
  use the host-stored salt. Group create requires owner auth. Credential
  secrets are hashed at rest.
- Mailbox ack stops at retryable MLS failures (wrong epoch / policy)
  instead of deleting them. Server HPKE and signing secrets live in a
  0600 identity file (`NEMO_IDENTITY_FILE`), not Postgres.

### Added

- Signed prekey rotation every 48h. Client-side `SigningKeyReplace`.
- Security-review playbook in `docs/security-review.md`.

### Fixed

- Android emulator instrumented tests: allow cleartext HTTP to `10.0.2.2`
  (the emulator's host loopback), matching `network_security_config.xml`.

## [0.4.6] - 2026-10-03

### Fixed

- Sync docs with code: dual server keys + host, `/v1/envelopes`,
  retention budgets, MLS/refresh intervals, wake coalesce.
- Verify `/v1/bundle` signature and server_id on register/rehome.

## [0.4.5] - 2026-10-03

### Added

- Server token-capability GC: share tokens expire with 1d / 7d
  (reserved) buffers, idle contact capabilities are pruned after 30d
  keeping the newest per mailbox, with opportunistic prune on mint
  and a 24h periodic sweeper.

## [0.4.4] - 2026-10-03

### Fixed

- Reaction-pill bubbles hug their content again: the pills row no
  longer fills the bubble width, which had stretched incoming bubbles
  with reactions full-width.

## [0.4.3] - 2026-10-03

### Fixed

- Reply quote accent is stable per user: own quotes always share one
  color instead of changing per message (seq-qualified fallback keys
  removed in bubble and composer preview).
- Reply bubble timestamp pins to the bubble corner when the quote is
  wider than the reply: the width probe now includes the quote author
  plus header chrome, and pill rows fill the bubble width.

## [0.4.2] - 2026-10-03

### Fixed

- Reaction pills live inside the bubble on the timestamp line (emoji +
  count only, no avatar dots); same-meaning emoji variants aggregate.
- Bubble timestamp can no longer overlap text: measured and rendered
  widths match by construction.
- Unreachable home servers fail fast with bounded connect/request
  timeouts instead of freezing sends and fetches.

### Fixed

- Unreachable home servers fail fast instead of freezing sends/fetches:
  bounded connect/request timeouts, so the UI reports "couldn't reach
  the home server" within seconds.

## [0.4.1] - 2026-10-03

### Fixed

- Invite/join cards no longer resurrect Accept/Admit after restart:
  taken actions persist per vault.
- Copy buttons removed from invite/join cards.
- Soft keyboard keeps Enter for newlines; hardware Enter still sends.
- Bubble timestamp floats in the last line's tail instead of guttering
  the whole text block.
- Bubbles flatter (14dp), emoji-only messages render large with no
  bubble, group sender names colored, pills float below bubbles.
- Reply quotes have no filled box; attach moved inside the composer pill.
- Composer rebuilt as a floating dock with glass tint and docked reply
  card; menu cards more opaque with a proper expand chevron.

## [0.4.0] - 2026-10-02

### Added

- Message replies: quote any bubble, reply header with peer accent color
  and quoted preview, quotes hide when the original is deleted.
- Multi-emoji reactions with author list: tap a pill to toggle, long-press
  for who reacted, quick picker in the message menu.
- Fluid message menu anchored near the bubble (flips above/below on edges)
  with reaction bar, Reply / Copy / Save / Delete actions.
- Delete scope choice: delete for everyone or only for you.

### Changed

- Deletes are hard deletes: the message and its reactions are completely
  removed, never tombstoned, and no deleted bubble is fetched back.

## [0.3.6] - 2026-10-02

### Fixed

- Composer cursor no longer jumps onto the text after ~13 characters.
  The `decorationBox` wrapper sized to content and capped the paragraph
  at ~119px regardless of field width; the placeholder overlay now only
  wraps an empty field.

## [0.3.5] - 2026-10-02

### Fixed

- Background arrivals no longer mark messages seen: viewport read
  tracking is gated on foreground, so an open-but-backgrounded chat
  keeps messages unread until actually viewed.
- Notification taps no longer force a passphrase prompt: MainActivity is
  `singleTask`, so taps resume the live unlocked instance instead of
  recreating it. Genuine process-death taps still correctly lock.

## [0.3.4] - 2026-10-02

### Added

- Composer shows a progress ring around the send button filling toward
  the 8192-byte single-message cap (red at the limit, send disabled).
  Overlong drafts are rejected up front with a clear warning instead of
  a backend error.

## [0.3.3] - 2026-10-02

### Added

- Group display names sync to joiners: admitting auto-sends the name
  over E2EE 1:1 when the joiner is a contact; it applies silently
  (stashed if the Welcome lands later). Renames will sync the same way.
- Group messages show their author: incoming group bubbles carry a sender
  header (contact nickname, else short id), sourced from the MLS leaf.

## [0.3.2] - 2026-10-02

### Changed

- Your own sent join-request card no longer shows a Copy button — just
  the sent state. Incoming cards are unchanged.

## [0.3.1] - 2026-10-02

### Added

- Accepting a group invite card now automatically sends the join request
  back to the inviter — no contact picker step. Invite cards flip to
  `Request sent` and join cards to `Admitted ✓` once tapped, so the same
  invite or request can't be submitted twice. Group-thread/clipboard
  invites still fall back to the manual Join sheet.

### Fixed

- Group names survive app restart. They were kept only in memory and reset
  to `Group` on every unlock; now they persist in the vault display store
  (old vaults load unchanged).

## [0.3.0] - 2026-10-01

### Added

- Group invites and join requests can be sent directly to a 1:1 contact
  instead of copy-paste. Incoming invites render as a card with
  Accept/Copy; incoming join requests render as a card with Admit/Copy.
  Accept opens the Join sheet with the request ready to send.
  Manual copy-paste stays as fallback at every step. Consent is unchanged:
  joining still needs the invitee's Accept tap and the member's Admit tap,
  never silent auto-add.

### Fixed

- S2S dialer now drops 14-day-expired outbound rows and counts them as
  expired, like the in-process pump. Previously expired rows were skipped
  but left queued forever.

## [0.2.0] - 2026-10-01

### Added

- Human read receipts: new `read { upto }` message type (the documented
  `user_receipt`), sent only when a chat is open and in the foreground —
  never from background fetch. Tracked per conversation, persisted in the
  vault, exposed as `NemoClient.mark_read()` / `read_upto()`. Ticks are now
  three-tier and theme-adaptive: single ✓ on send, faded ✓✓ on delivery,
  full-emphasis ✓✓ on viewed. 1:1 chats only; group read receipts are
  future work (see README). Per-device setting, on by default; turning it
  off hides sending and display both ways.
- Real delivery receipts: inbound `protocol_ack` messages are now recorded
  per conversation, persisted in the vault across unlocks, and exposed to
  the shell as `NemoClient.acked_upto()`. Outgoing bubbles show single ✓ on
  network accept and ✓✓ only when the peer confirms decryption.

### Changed

- Binding gossip is sent only when `(binding_seq, server_id)` actually
  changed for a peer (cached, self-healing after restart) instead of on
  every message. Steady-state 1:1 traffic drops ~2 POSTs per message; the
  ADR-0006 anti-equivocation tripwire still fires immediately on rehome
  (covered by a federated rehome test with S2S pump).
- Prekey restock no longer blocks register/unlock: a small synchronous
  stock (5) publishes inline and the remainder tops up on a background
  thread.

### Fixed

- Delivery ticks refresh on every fetch cycle, not just on new rows:
  ack-only fetches previously updated FFI state invisibly, so double ticks
  appeared only after the peer replied.
- Initial viewport is reported once marking enables, so single-message
  chats mark viewed on open without scrolling.
- Floating date pill shows only for finger scrolling, never for
  programmatic pin-to-bottom animations on send/receive.

## [0.1.1] - 2026-09-30

### Fixed

- Home-server Postgres persistence is incremental instead of rewriting all
  tables on every request. Each mutating request previously ran a full
  `TRUNCATE` + row-by-row re-`INSERT` (~350 ms with a few thousand rows),
  and a chat message costs ~10 such requests, so receives took ~2 s against
  a live server. Endpoints now journal what they changed in memory and the
  write-through persist issues only the affected statements (single-row
  upserts/deletes, batched multi-row inserts), with a no-op fast path when
  nothing changed. Measured on the reference deploy: `fetch_now` ~2.1 s to
  ~85 ms, `send_text` ~750 ms to ~40 ms, `register` ~8.5 s to ~0.35 s.
  No wire or schema change; crash-reload semantics unchanged
  (`crates/nemo-server/tests/persist.rs` covers multi-round reloads).

## [0.1.0] - 2026-09-28

First release. Rust core + self-hostable home server + Compose clients
for Desktop (Linux, Windows via JVM) and Android (minSdk 35 / Android 15+).

### Manually tested in 0.1.0

Tested by hand on desktop two-pane (two vaults), Android emulator,
and a physical device:

- Identity / contacts: create, unlock, Home URL connect, contact-card
  add with fingerprint confirm, local nicknames.
- 1:1 text: send/receive both directions, persistence across unlock.
- 1:1 file attachments: send/receive and save to disk.
- Notifications: foreground `SyncService` wake + `PollWorker`
  fallback, generic-text alerts. No FCM by design.

Manual testing status (tested, untested, and the must-test list before
1.0.0) now lives in [`docs/manual-testing.md`](docs/manual-testing.md).

### Identity and vault

- One installation = one identity (`id = H(pubkey)`): no accounts, no registry, no device linking.
- Passphrase-protected (min 8 chars) SQLCipher vault in `nemo-core`, device-bound secret (Android Keystore / OS credential store). Lost passphrase or device secret is a lost identity.
- Revocation keypair per identity, shown once as 24-word phrase + QR. Revocation kills the identity; no recovery, no successor.
- Invite-first discovery: contact cards (`nemo:1:` URI, QR, link, file) mint a fresh one-time short-TTL share token per share. Fingerprint verification (Verified / Unverified / Revoked states).
- Local editable contact nicknames, persisted across unlock.
- Identity portability: move same identity to a new home via signed `seq`-monotonic home-server binding; old server drops tokens/prekeys and disables mailbox.

### 1:1 messaging

- E2EE 1:1 via PQXDH + Double Ratchet (audited libsignal-class primitives, no custom crypto). One-time prekeys only; new sessions wait when stock is empty.
- Sealed sender, padded fixed-size buckets, per-container sequence numbers, bounded mailbox (14 d / 500 MiB default) with offline backlog, out-of-order/duplicate handling.
- Contact capabilities exchanged in-session, rotated in-band; first sender burns the share token.
- Cooperating-client reactions, delete, and disappearing messages.
- Inbox history and outgoing authorship persisted across vault unlock/restart.
- Periodic discovery refresh + MLS healing while online; gossip of home-server binding `seq` with conflict alert.

### Groups (MLS) — implemented, not manually tested

- Server-hosted MLS groups (suite 0x0003): ordered opaque stream, fan-out to member mailboxes, signed invite -> pending join -> signed admit flow.
- Bound invites (`H(identity_public_key || salt)`), in-band KeyPackage/proof delivery, member credentials bound to MLS leaf, `RemoveBundle` handling for revocation.
- MLS state persisted in vault; periodic Update commits for PCS/healing in quiet groups.
- Group file/attachment objects fetched with write-once token + member credential.

### Attachments

- 1:1 attachments as padded E2EE envelopes (up to 16 MiB), manually tested including save-to-disk from bubble menu on desktop and Android. No public CDN/blob store.
- Group attachments share the same envelope format; implemented but not manually tested.

### Voice calls (1:1) — implemented, no live-audio check passed

- In-conversation E2EE signaling (ringing / reject / cancel), WebRTC media always relayed through self-hosted TURN (`iceTransportPolicy=relay`); no host/srflx exposure.
- Trickle ICE via `call_ice`, Opus CBR with DTX/VAD off in Private mode, ephemeral per-call TURN credentials (`POST /v1/turn`).
- Optional coturn sidecar in `deploy/compose.yml --profile calls`.

### Privacy modes — High/Maximum not manually tested

- Normal / Private / High / Maximum. Padding buckets always on; calls always-relay.
- Private adds batching/jitter; High adds client-generated dummy cover + optional Tor SOCKS5 (non-loopback homes); Maximum uses ~2 s constant-rate slots, no calls.

### Server, federation, deploy

- Self-hostable Axum home: blind delivery (mailboxes + group streams), discovery, federation S2S over TLS 1.3 pinned Ed25519 mTLS (`nemo-s2s/1`) with HPKE inner envelopes, Caddy TLS-termination + Postgres (frozen DDL, write-through) or in-memory engine.
- Transports: localhost HTTP client-to-home (`0.0.0.0:8787` default for LAN), HTTPS via Caddy `:8443`, WebSocket `GET /v1/wakeup` push wakes (empty frame) plus poll fallback.
- Data minimisation: no plaintext/keys/sender/nicknames/receipts/typing/presence/analytics; capability- and peer-scoped rate limits; operator logs hardened against secret leak/replay.
- `deploy/compose.yml` reference stack (Caddy + Postgres + nemo-server + optional coturn). MIT-licensed server/wire/deploy.

### Apps (Compose Multiplatform + UniFFI)

- Single Gradle project: Desktop JVM + Android. UI never holds ratchet keys; `nemo-ffi` (UniFFI over `nemo-core`, AGPL) exposes create/unlock/register/share-card/send/fetch.
- Onboarding: branded create/unlock, revocation-phrase chips with copy, Home URL connect, QR scan/generate, New chat sheet with verify-contact card.
- Telegram-style thread: optimistic send with delivery ticks, bubble entrance + mobile composer-to-bubble morph, Enter-to-send, day separators + floating date pill with collision push, unread badge + in-thread marker + jump-to-unread / new-message button, pinned bottom-right timestamps, floating translucent header pills, top fade mask, screen-space outgoing gradients.
- Themes: System / Light / Dark / Mono Light / Mono Dark, persisted by name.
- Notifications: foreground `SyncService` (default, manually tested) holding `/v1/wakeup` + `PollWorker` fallback (manually tested), generic-text alerts with per-conversation seen marks, Nemo logo icons. No FCM by design.
- Single `VaultStore` fetch owner (poll + wake under mutex); UI/notifier collect deltas; bounded wake waits with stale-wake drop on identity switch.
- Chat list chrome + empty-state CTA, animated phase/chat/settings transitions, attachment save dialogs, friendly backend errors + not-connected banner with Connect action.

### Deliberately out of scope (v1)

- No history backup/export, no crypto-state recovery, no multi-device linking, no iOS/macOS/web, no group calls/video, no FCM push, no key transparency, no group migration. See `docs/v1.1.md`, `docs/v1.2.md`, and ADR-0023.
