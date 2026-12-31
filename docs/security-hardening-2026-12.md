# Security hardening — 2026-12

A bug-hunt round over `nemo-wire`, `nemo-core`, `nemo-ffi` and `nemo-server`,
and the fixes landed for it. Companion to [`security-review.md`](security-review.md)
(the playbook) — this file records *what was found and what shipped*. Finding
numbers (#1..#6) are local to this round.

## Threat model recap

The home server is untrusted for confidentiality and for membership truth; TLS
is transport, not identity (ADR-0033). Federated peers and group members may be
malicious. High/Maximum privacy modes route to the home over Tor and must fail
closed (ADR-0021).

## Fixes landed

### #1 — CBOR decode recursion limit (`nemo-wire`)

Untrusted CBOR could recurse without bound and overflow the stack. `cbor.rs`
now caps nesting at `MAX_DEPTH = 16`; input at or past the limit is a decode
error, not a crash. Covered by `deeply_nested_input_is_error_not_stack_overflow`,
`nesting_within_the_limit_still_decodes`, and `nesting_at_the_limit_is_rejected`.

### #4 — Group admit requires a verified invitee proof (`nemo-ffi`)

`admit_join` no longer has a path that admits without checking the invitee's
`InviteeProof`. The proof is now unconditionally required and verified against
the KeyPackage credential identity (group/pending ids and salt binding checked).

### #5 — Persist the ratchet before posting (`nemo-core`, `nemo-ffi`)

The 1:1 Double Ratchet advances on encrypt, and the MLS group ratchet advances
on `Group::encrypt`. If the ciphertext reached the network before the advanced
state was durable, a crash between *post* and *persist* would, on restart,
re-use a ratchet step — a message-key / nonce reuse (catastrophic for an AEAD).
The ratchet is shared per contact/group, so a single unsafe send poisons every
later send to that peer.

Landed:

- A core **dirty-ratchet guard**: `dr_dirty`/`dr_persisted` on `Installation`
  (bumped on each DR encrypt) and `mls_dirty`/`mls_persisted` on `Group`
  (bumped on each MLS application encrypt), both `AtomicU64`, not serialized.
  `mark_persisted()` is called from the FFI `persist()` right after the vault
  write. A `debug_assert` tripwire fires in `post_one_envelope` (1:1) and at the
  top of `Group::encrypt` (MLS) if a post/re-encrypt happens while dirty.
- The fused core send primitives were split into `prepare_*` (checks + encrypt,
  no post) + post, so every FFI send site can do **encrypt → persist → post**.
- All 1:1 and group application-message send sites were reordered to that shape:
  text, file, read-receipts, reactions/delete/disappear (`transmit_app`), the
  contact-capability/binding-gossip piggybacks, calls (invite/answer/ICE/ringing),
  the fetch ack + gossip fan-out, group-name on admit, and the rehome re-announce.
  Fan-out sites persist the advanced ratchet (`persist_home`) before posting.

The guard ships as a `debug_assert` first; promote it to a hard `Err` once CI is
green across the full suite (see Deferred).

### #6 — Group removal authorization (`nemo-server`)

A `RemoveBundle` marks the named member's server-side fan-out `live = false`.
Previously any live member could do that to any other member — a delivery-level
censorship primitive. The server now records the founder's **member**
`credential_id` (`GroupState::founder_cred`, a `NOT NULL` column in the
consolidated base schema, distinct from `creator`, the owner mailbox / quota key) and only honors the not-live
flip when the appender is the founder or is removing itself. The MLS commit is
always relayed opaquely so crypto state stays consistent; only the fan-out flag
is gated. `founder_cred` is recorded at group creation, so there is no legacy
any-member path. Trade-off, by design: when a *non-founder* evicts a member
via an MLS commit, the server-side `live` flag stays set until the founder
re-issues the removal — see Deferred.

### High-mode calls fail closed (`nemo-core`)

`privacy::calls_allowed` now rejects calls in **High** as well as Maximum.
Real-time call media runs off-Tor (TURN), so a High-mode call would hand the
user's real IP to the untrusted home's relay and to the peer — defeating the
anonymity the mode promises. Normal and Private still allow calls.

### #3 — Non-contact revocations: client mitigation (`nemo-core`, `nemo-ffi`)

**Escalated.** A malicious home can forge a revocation answer for a *non-contact*
group member (discovery responses are not cryptographically bound to the queried
identity). Honest clients would then evict that member — and the eviction is a
commit, so every honest client issues it, which can freeze the group's sends.

Mitigated client-side now: `idle_maintenance` no longer evicts a non-contact on
an unverifiable revocation, and `refresh_mls_identities` no longer fail-closes
group operations on one. Only pin-verified *contact* revocations are still acted
on. The root fix (binding the discovery response to the queried `identity_id`)
is deferred.

### #2 — Registration is always clear-text (no code change)

Initial registration runs in Normal mode: the first contact with the chosen home
is direct, so the home always learns the registering IP. Registering over Tor is
not supported yet. Documented here as a known limitation.

## Second audit round — three-agent re-analysis

After the #1–#6 fixes above, three independent auditors (server/wire/federation,
crypto core, FFI/client) re-swept the workspace. No CRITICAL. The findings and
fixes below use the IDs the auditors assigned. The confirmed-sound properties —
persist-before-post at every send site, #6 founder-only removal, Tor fail-closed,
relay-only fingerprint-bound call media, federation Ed25519 key-pinning (not
Web-PKI), sealed-sender, and the no-libsignal dependency firewall — were
re-verified and are unchanged.

### Crypto H-1 — member-side identity binding (`nemo-core`)

An MLS leaf's `credential.identity` was never proof-checked by non-admitting
members and not pinned across Updates, so a malicious member could seat or
relabel a leaf bearing another identity's public key with a signing key it
controls, then send messages honest members attribute to that identity.

Each leaf now carries extension **`0xF003`**: an Ed25519 signature by the leaf's
long-term identity key over its per-group signing key (`0xF002`), context
`"leaf-identity-binding"`. `check_new_leaf` verifies it on every Add, Update and
Welcome-tree leaf; because `0xF002` equals the MLS-self-signed leaf signature key,
a valid binding chains identity → signing key → leaf, so forging it needs the
victim's identity key (and seating the victim's real signing key is useless
without the victim's private key, which signs the leaf). `check_leaf_update` also
pins `credential.identity` immutable across Updates. A plain Update re-emits the
binding already in the leaf (the signing key is unchanged); `rotate_signing_key`
takes the identity signer to mint a fresh one. `PendingJoin` carries the binding
so a resumed join re-emits the same one.

### Server H-1 — group stream retention (`nemo-server`)

The group stream was never trimmed, so once a member filled it to the 2 GiB cap
the group was permanently `Denied` (bricked) and pinned ~2 GiB of RAM (ADR-0031
says drop oldest at 2 GiB / 30 days). `fanout_copy` now prunes rows older than the
age cap and the oldest rows until an incoming row fits the byte cap (decrementing
the byte total, with a matching `DELETE`); a maintenance tick ages idle groups. A
single row larger than the whole cap is still rejected.

### Wire M-2 — bounded CBOR allocation (`nemo-wire`)

A definite array/map length could make the pre-auth decoder allocate ~32× the
body (an 18 MB body → ~576 MB), because each `Value` is ~32 bytes. The decoder now
caps total decoded values at `MAX_VALUES` and caps the per-container
pre-allocation, so a header length can no longer amplify input into memory.

### FFI H-1 — fetch persists rows before advancing the cursor (`nemo-ffi`)

The #5 send-ordering work left the read-cursor advanced ahead of the durable
write of the fetched rows: the ack/gossip sends, and the in-loop call-ringing
reply, snapshot the home cursor via `persist_home`, so a crash between them and
the full `persist` dropped the received batch while the durable cursor skipped
past it. `fetch_now` now advances the cursor only after the decrypt loop and
stores the rows and advanced cursor together in one `persist`, then sends
acks/gossip after it (those re-snapshot a cursor already durable with its rows).

### FFI M-1 — terminal MLS failures are not retried (`nemo-core`)

`CoreError::mls_retryable` classified deterministic policy violations (leaf and
credential violations, external-join, reinit, bad/unframed removes, wrong
ciphersuite, unannounced-signer) as retryable, so a malicious member could make a
victim retry one bad mailbox row `MAILBOX_MLS_RETRIES` times and stall the whole
mailbox, 1:1 delivery included. Only the two genuinely transient conditions
(wrong epoch, our own pending commit) stay retryable; the rest are terminal and
the row is dropped at once.

### FFI M-2 / L-1 — a mode switch never leaks the real IP (`nemo-ffi`)

`set_privacy_mode` now tears down a call in progress when switching to High or
Maximum — media flowed over off-Tor TURN until then — and `answer_call` re-checks
`calls_allowed` after its unlocked TURN setup (the mode can switch during it),
matching `start_call`.

### Core L-3 — a forged revocation can't DoS a 1:1 channel (`nemo-core`)

`refresh_contact` hard-errored when the home returned a revocation signed by a
non-pinned key — which a malicious home can mint for any identity — blocking every
refresh and so every send to that contact. It now ignores a revocation not signed
by the *pinned* revocation key and refreshes the pinned binding normally; a real
(pinned) revocation is still honored.

### Lower-severity

- **Core L-2.** A Welcome join now rejects a ratchet tree with duplicate
  credential ids (`0xF001`), not just individually malformed leaves.
- **Server L-1/L-2/L-4 + INFO.** Group appends are idempotent on a 503 retry
  (bounded per-group token window); the identity secret file is created `0600`
  under a random temp name with `O_EXCL` (no world-readable window, no symlink
  follow); expired group stream and file rows are evicted; an all-zero revocation
  key is never recorded as trusted.
- **Server L-3.** Registration is throttled by a coarse global rolling-window cap
  (no per-IP plumbing at that layer; returns a generic `Denied`).
- **Crypto M-1 (guard).** A vault-loaded group now arms the dirty-ratchet tripwire
  from its first post-reload encrypt, not only after the first persist.

### Documented, not code-fixed

- **Server M-1 — same-server social-graph exposure.** On a same-server delivery
  the home authenticates the sender and resolves the recipient capability in the
  same request, so it can link sender↔recipient, which ADR-0009 says it must not.
  Delivery is already capability-gated; routing local delivery onto an
  unauthenticated capability path (as S2S ingest does) is broad rework that would
  break the synchronous local-delivery contract and its tests, so it is tracked
  and the leak point is commented, not changed.

## Third audit round — two-agent max-effort re-analysis + validation

Two Opus-4.8 reviewers at max effort (split by crate boundary) re-audited the
branch, then ran an adversarial validation pass: each was asked to argue against
its own findings, and every finding was independently re-checked against the code
before any change. Two findings were withdrawn in validation (see *Validated as
non-issues*). The server resource-exhaustion fixes were implemented in `nemo-server`
and the rest in `nemo-core` / `nemo-ffi` / `nemo-wire`; the whole workspace is
green (228 tests, no warnings).

### Fixed

- **FFI B1 — atomic persist (`nemo-core`, `nemo-ffi`).** `persist()` wrote the home
  snapshot (receive cursor + Double Ratchet) and the decrypted inbox rows as
  separate SQLite autocommits, with `mark_persisted` called between them. A crash
  in that gap advanced the cursor and consumed ratchet keys while the plaintext
  batch was lost for good (the next fetch filters `seq > cursor`). `persist()` now
  runs every vault write inside one transaction (`Vault::in_transaction`, built on
  `unchecked_transaction`) and defers every `mark_persisted` to after the commit —
  both the Registered and Local branches. Completes FFI H-1, whose cursor-order fix
  was necessary but not sufficient without atomicity.
- **Core A1 — intra-commit credential-id uniqueness (`nemo-core`).** The whole-tree
  `0xF001` uniqueness guard existed at Welcome time (`join`, Core L-2) but
  `validate_commit` checked an Add's cid only against *existing* members, not the
  other Adds in the same commit. A malicious member could hand-craft one commit
  seating two leaves under one cid (each with a valid, distinct `0xF003` binding);
  honest members accept it, then reject every subsequent joiner, locking the group.
  `validate_commit` now dedups cids within the commit too. Tested by
  `commit_with_two_same_cid_adds_is_rejected`.
- **Core A3 — non-contact revocations at admit (`nemo-core`).** `check_discovery_not_revoked`
  ignored a home-reported revocation for a *pinned contact* unless it was signed by
  the pinned revocation key (Core L-3 style), but still acted on one for a
  *non-contact* — which the untrusted home can forge, choosing both the revocation
  key and the signature, there being no pin to check against. It now skips
  non-contacts, matching `refresh_mls_identities`. Removes a join-time DoS; the real
  fix (identity-signed revocation-key material) stays deferred under #3.
- **Server B2 — group resource exhaustion (`nemo-server`).** Outstanding invites,
  pending joins and members per group were uncapped, and `accept` reserved a
  non-live credential that `gc_pending` never reclaimed if the join expired
  un-admitted — so an authenticated member (founder of their own group suffices)
  could grow server memory without bound. Added per-group caps (`MEMBERS_PER_GROUP
  = 1024`, `INVITES_PER_GROUP = 256`, `PENDING_PER_GROUP = 256`, checked before the
  insert and before any invite is consumed) and orphan-cred reclamation in
  `gc_pending` that never touches a `live` cred or the founder. (The companion
  "unbounded invite TTL" claim was a false positive: `GroupInvite::verify` already
  restricts the TTL to 5m/30m/1h.)
- **Server B3 — unbounded outbound federation queue (`nemo-server`).** `enqueue`
  pushed any client-chosen `destination_server_id` onto the outbound queue, but the
  pump dials only *pinned* peers, so rows to unknown destinations were never dialed,
  never purged, and accumulated forever. `enqueue` now rejects a non-pinned
  destination (fail-closed; a client posting to one gets `Denied` instead of a
  silent black-hole) and bounds the queue length.
- **Server B5 — unbounded capability-token minting (`nemo-server`).** Per-mailbox
  token minting was uncapped while every delivery scans the whole token set in a
  constant-time compare; a rapid minter grew it without bound. Capped per mailbox
  (`TOKENS_PER_MAILBOX = 256`, measured after the opportunistic sweep).
- **Server B8 — oversized persistence batches (`nemo-server`).** A single
  `push_values` insert over ~10.9k rows exceeds PostgreSQL's 65 535 bind-parameter
  limit, failing the persist cycle (which then merges the journal back → permanent
  503). Reachable without an outage via a large local group fan-out. All nine
  batchers now chunk at 8 000 rows.
- **Wire B7 — strict Ed25519 verification (`nemo-wire`).** `verify` now uses
  `verify_strict`, rejecting malleable / non-canonically-encoded signatures.
  Defense in depth: no signature was used as a dedup or identity key, so this was
  not exploitable, but strict verification removes the malleability outright.
- **Core A5 — IPv6 loopback classification (`nemo-core`).** `origin_host` parsed a
  bracketed IPv6 authority (`[::1]:8443`) as host `[`, misclassifying an IPv6
  loopback home as remote. Fails closed (such a home was pushed onto Tor and
  cleartext refused), so this is a usability fix, not a leak; corrected to keep the
  brackets.

### Validated as non-issues

- **Core A2 — signing-key-rotation reorder.** First reported as a regression from
  FFI M-1 (making `UnannouncedSignerChange` terminal could brick a member if the
  home reordered a rotation's `SigningKeyReplace` after its Commit). Withdrawn in
  validation: `rotate_signing_key` has **no caller** (rotation is unwired), so no
  honest commit ever changes a leaf signature key and the terminal path is never
  taken in normal operation; and the "retryable self-heals it" premise was false
  (the fetch retry breaks the batch before reaching the later row). FFI M-1 is
  sound as shipped. The order-independence hardening is recorded under Deferred for
  if/when rotation is wired.
- **Wire/Core A6 — non-minimal CBOR integer encodings.** Not exploitable: every
  signed structure re-encodes its parsed fields canonically before verifying, and
  the one hash-over-raw-bytes is over opaque MLS bytes, not this CBOR. Strict
  canonical decode is optional hygiene, not a boundary fix.
- **FFI A4 — persist tripwire is `debug_assert`-only.** Confirmed no live misuse
  path: every production send persists before posting; the two convenience senders
  that post without an interleaved persist are test-only. Promoting the tripwire to
  a release `Err` stays the open item under #5 guard promotion.

## Fourth audit round — from-scratch re-review

A whole-codebase re-review (no prior findings assumed) plus a dependency-upgrade
audit re-confirmed the properties above and surfaced one new client-side gap,
CARD-1, fixed below on the consensus of two further reviewers.

### CARD-1 — authenticate a contact's revocation key (`nemo-wire`, `nemo-core`, `nemo-ffi`)

A `ContactCard` carried the contact's identity public key (self-authenticating —
`identity_id = SHA-256(identity_pk)` is the routing address) and, unauthenticated
beside it, their revocation public key, whose offline secret can retire a stolen
identity. The home-server binding signs neither key, so a malicious home server or
a card MITM could keep the identity key (routing unchanged) but swap the revocation
key for one it controls. The victim pins the attacker's key; if the real identity
is later stolen and its owner revokes it, the genuine `RevocationStatement` no
longer matches the pinned key, so the victim keeps trusting the compromised
identity. `identity_id` and the online capability-intro already bind the revocation
key, but neither the printed fingerprint nor a card-only exchange did.

Fixed on three independent paths, all landed together (none is complete alone — the
signature does not survive identity-key compromise, and the fingerprint change only
helps people who compare out of band):

1. **Card self-signature** (`nemo-wire`): a `ContactCard` now carries `identity_sig`,
   an Ed25519 signature by the identity key over `(identity_pk, revocation_pk)`,
   context `"card-identity"`; `ContactCard::verify` checks it, so swapping the
   revocation key without the identity secret fails verification. (Card cap 400 →
   480 for the 64-byte signature; a worst-case card is ~401 bytes.)
2. **Fingerprint fold** (`nemo-wire`, `nemo-ffi`): the safety number is now
   `SHA-256("nemo-fingerprint-v2" || identity_id || revocation_pk)`, grouped as
   before, so an out-of-band comparison authenticates the revocation key even under
   identity-key compromise. A new `contact_fingerprint` FFI method derives a
   contact's number from the key pinned for them, so chat-details matches their own
   number only when the pin is genuine. Taken at 0.10.0's clean-database reset — the
   one moment the number can change with no forced re-verification.
3. **Intro cross-check** (`nemo-core`): `apply_contact_capability` now rejects
   (`IdentityMismatch`) a verified capability-intro whose revocation key disagrees
   with the pinned one (there is no rotation) — defense-in-depth against a pin
   poisoned on a path that skipped card verification.

`identity_id` and the MLS group credential (derived from the identity key alone)
are unchanged: the revocation key is folded only into the human-compared
fingerprint. This closes the contact-card half of the deferred #3 gap (carry the
revocation key in identity-signed material); discovery-response binding for
*non-contact* revocations remains the open part.

## Test/CI coverage gap closed

The `postgres_incremental_persist` driver (the only test gated on
`NEMO_TEST_DATABASE_URL`) exercises the real Postgres schema, `sqlx::migrate!`,
the persist/reload round-trip and the B8 chunked-insert path. CI ran
`cargo test --workspace` with no Postgres service, so the driver self-skipped —
long enough to carry a stale assertion: `flow_token_gc` expected the final
`sweep_dead_tokens()` to reclaim ≥4 tokens, but the correct count is 3. Two bare
share tokens (1-day fuse) are reclaimed earlier by the opportunistic prune when
the newest contact capability is minted at base+48h; only `s_res` (7-day reserved
fuse) and the two idle contacts remain for the final sweep. The sweep is correct;
the expectation was wrong. Fixed to `assert_eq!(swept, 3)` and added a Postgres
service to the `test` job so the gated driver (B8 included) runs on every push.
Verified green against Postgres 16 — the same run that validated the migration
consolidation into a single `0001` baseline.

## Deferred / tracked (follow-up PRs)

- **#5 MLS-commit robustness.** Commits (`RemoveBundle`, `flush_mls_update`, the
  `admit_join` merge) still post → merge → persist and are intentionally exempt
  from persist-before-post (a naive reorder would wedge the epoch). A crash
  mid-commit can desync the epoch; `admit_join` has a merge → network-I/O →
  persist gap. Needs its own commit-robustness design.
- **#5 guard promotion.** The dirty-ratchet `debug_assert`s are gated on a
  `persist_tracked` flag (set once the vault calls `mark_persisted`), so they
  fire only for vault-backed installations/groups — core-only and ephemeral
  vault-less clients never trip them. A vault-loaded group now arms the tracker
  from its first post-reload encrypt (Crypto M-1 above), closing the one-send
  blind spot after unlock. Still to do: promote the `debug_assert`s to a hard
  `Err` once CI is green on the full suite.
- **#3 root fix.** Bind discovery responses to the queried `identity_id` so a
  non-contact revocation can be *verified* rather than ignored. Core A3 closed the
  join-time DoS (`admit_join` now ignores an unverifiable non-contact revocation
  instead of fail-closing on it), but the deeper gap remains: a genuine revocation
  of a non-contact still cannot be acted on until the revocation key is carried in
  identity-signed material.
- **#6 member-removal authorization.** Server-side removal is founder-only, so a
  member evicted by a *non-founder* keeps its server capabilities (stream/file
  append, `admit`, `fetch_file`) until the founder re-removes it — an abuse
  surface inside the malicious-member model. A multi-admin authorization model
  (rather than a single founder) is the real fix.
- **#2 register-over-Tor.**
- **Call-media anonymization** so calls can run under High/Maximum without an IP
  leak, instead of being disabled there.
- **Signing-key rotation (Core A2).** `rotate_signing_key` still has no caller:
  signing-key rotation is unwired, so the Core A2 reorder-brick is not reachable
  today. When rotation ships, wire its `identity_signer` argument to a real caller
  and make batch processing order-independent — apply every `SigningKeyReplace`
  row before the handshake rows in a batch, or buffer a Commit whose announcement
  has not yet arrived — so the untrusted home cannot brick a member by delivering
  a rotation's two rows out of order. (The `0xF003` binding itself now has
  adversarial negative tests — `identity_binding_tests` — so that earlier gap is
  closed.)
- **At-rest capability-token hashing (Server B6).** Bearer tokens, group-invite
  nonces and file fetch-tokens are stored verbatim while `credential_secret` is
  hashed. Hashing them at rest only helps the stolen-DB-backup-without-keys threat,
  and is non-trivial because a nonce is a *lookup key* (reloaded into an in-memory
  map), not just a compared secret — it needs per-type design (hash-on-lookup for
  compared tokens; a separate scheme for lookup keys). Deferred as hardening.
- **Server M-1 social-graph decoupling.** Route same-server local delivery onto
  an unauthenticated recipient-capability path (as S2S ingest already is) so the
  home cannot observe sender↔recipient in one authenticated request. This is the
  broad async rework noted above; until then local delivery stays synchronous and
  capability-gated.
