# ADR-0038: Video in 1:1 calls

- **Status:** Accepted
- **Date:** 2027-01-01
- **Affects:** README.md sections 0, 64; amends [ADR-0024](0024-voice-call-architecture.md)

## Context

ADR-0024 has voice only and left video for v1.2, after group calls. A 1:1 call needs no SFU, so its video does not have to wait for them. The Camera button was already on the call screen, inactive.

## Decision

- A 1:1 call can carry pictures in both directions. Group calls stay as planned.
- Every call starts with the cameras off. Each side turns its own on and off during the call.
- The pictures are a second track of the same connection: always through TURN, encrypted with DTLS-SRTP like the voice. There is no new message and no new server component.
- The codec is **VP8**, in Rust (`vp8-encoder`, `vp8-decoder`), on every platform. There is no second one to agree on.
- At most 640 pixels on the longer side and about 20 pictures a second.
- The voice comes first. The rate of the pictures follows the line, from 120 kbit/s to 1.3 Mbit/s, by the delay, the loss and the amount that arrives. A packet is asked for again at most twice. What is still missing after 350 ms is given up, and a whole picture is asked for.
- Camera off is said with an empty picture of three bytes, not by silence: the other side then shows the page with the name again.
- A side without the video track in its offer or answer gets a voice call. This is how versions up to 0.14.0 and newer ones call each other.
- Android films through CameraX, macOS through AVFoundation, Linux through V4L2. Windows has no camera yet, and shows the other side's.
- On Android the service of the call films, so that the camera goes on when someone leaves Nemo. A dark screen is a pause.
- A webcam on Linux may give one JPEG after the other. Nemo reads them itself (`jpeg.rs`), and only the kind that webcams make. Plain pictures (YUYV) come first, they are less work.

## Pros

- VP8 is free to use, and the library is small and has no C code of its own.
- One codec in one language behaves the same everywhere, and can be tested without a camera.

## Cons

- The processor does all the work. Codecs in the hardware would use less battery.
- The relay carries up to 1.3 Mbit/s more for each camera that is on.
- The sizes of the packets follow what is filmed, unlike the voice with its constant rate.

## Alternatives considered

### H.264

Rejected: patents. A free licence covers only the files that Cisco itself builds and each user downloads.

### VP9 and AV1

Rejected for now: smaller pictures for far more work, too much for a phone without hardware.

### The codecs of each platform

Rejected: three interfaces with different limits, and a call between two of them can only be tested with both devices.

## History

- 2027-01-01 — Accepted.
- 2027-01-01 — The camera goes on outside Nemo on Android, and compressed cameras work on Linux.
