//! UniFFI surface for the Compose shell (ADR-0028). No keys cross this boundary
//! except identifiers, fingerprints, and the one-time revocation mnemonic.

uniffi::setup_scaffolding!("nemo");

mod camera;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod jpeg;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use nemo_core::video::CameraFrame;
use nemo_core::{
    classify_binding_gossip, decode, encode, invite_ttl_bucket, mailbox,
    messages_lost, open_group_file, seal_group_file, AppBody, AppHeader, AppMessage,
    BindingGossipCheck, Call, CoreError, FileMeta, Group, GroupOp, GroupOutbox,
    HomeSession, HostAccept, HostGroup, HttpHome, InboxRow, Installation, Joining, LocalSignal,
    PendingFile, PendingJoin, PrivacyMode, TimerLog, TurnConfig, Vault, DISCOVERY_REFRESH_SECS,
    PREKEY_RESTOCK_BELOW,
};
use nemo_wire::cbor::{self, Value};
use nemo_wire::envelope::{MessageType, OuterEnvelope, TtlBucket};
use nemo_wire::hostframe::AttachmentReserve;
use nemo_wire::ids::{self, KEY_LEN};
use nemo_wire::{
    invitee_binding, parse_identity_id, ContactCard, GroupInvite, InviteeProof, VerifyingKey,
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum FfiError {
    #[error("{0}")]
    Core(String),
}

impl From<nemo_core::CoreError> for FfiError {
    fn from(err: nemo_core::CoreError) -> Self {
        Self::Core(err.to_string())
    }
}

impl From<nemo_wire::WireError> for FfiError {
    fn from(err: nemo_wire::WireError) -> Self {
        Self::Core(err.to_string())
    }
}

/// Decrypted 1:1 or group text/file for the shell. Never includes ratchet or MLS keys.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct DisplayRow {
    pub conv_id: String,
    pub conv_seq: u64,
    pub text: String,
    pub sent_at: u64,
    pub file_name: String,
    pub file_mime: String,
    pub file_bytes: Vec<u8>,
    pub fetch_token: String,
    pub kind: String,
    pub emoji: String,
    pub target: u64,
    pub hidden: bool,
    pub displayed_at: u64,
    /// True if this installation authored the row (survives vault reload).
    pub outgoing: bool,
    /// Hex `identity_id` of a group message author. Empty for 1:1 and own rows.
    pub sender_id: String,
    /// Contact nickname of the author at receive time, if known. Else empty.
    pub sender_name: String,
    /// Quoted message seq for replies. 0 = none. Hidden when the quoted
    /// message no longer exists (hard-delete), never tombstoned.
    pub reply_to: u64,
}

/// Hosted MLS group the shell can list. No signing keys.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct GroupRow {
    pub group_id: String,
    pub nickname: String,
    pub member_count: u64,
    /// False once we were removed. A new invite brings us back.
    pub is_member: bool,
}

/// One other member's viewed watermark. `name` is the local nickname, or empty.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct GroupViewer {
    pub identity_id: String,
    pub name: String,
    pub upto: u64,
}

/// Who has viewed a group, excluding this installation.
/// `others` counts the other current members. A message is seen by everyone
/// when each of them has `upto` at or above that message's `conv_seq`.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct GroupView {
    pub others: u64,
    pub viewers: Vec<GroupViewer>,
}

/// One current member of a group. `name` is the local nickname, or empty.
/// `credential_id` is what [`NemoClient::remove_group_member`] takes.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct GroupMember {
    pub identity_id: String,
    pub credential_id: String,
    pub name: String,
    pub is_self: bool,
}

/// Local nickname for a 1:1 contact. No keys.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ContactRow {
    pub identity_id: String,
    pub nickname: String,
}

/// Identity shown before adding a contact. No keys besides the public fingerprint.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ContactPreview {
    pub identity_id_hex: String,
    pub fingerprint: String,
}

const GROUP_INVITE_PREFIX: &str = "nemo-g:1:";
const JOIN_REQUEST_PREFIX: &str = "nemo-j:1:";

struct LiveGroup {
    host: HostGroup,
    mls: Group,
    nickname: String,
    outbox: GroupOutbox,
    refusal: Refusal,
}

/// The host refused a Commit we made on our own account, most likely because we
/// are no longer in the group. Wait before the next, or every poll makes one.
/// In-memory only: a restart tries once more.
#[derive(Default)]
struct Refusal {
    tries: u64,
    retry_at: u64,
}

/// Author of an incoming row. Empty for 1:1 and own rows.
#[derive(Clone, Default)]
struct Sender {
    id: String,
    name: String,
}

fn group_names(groups: &[LiveGroup]) -> std::collections::HashMap<String, String> {
    groups
        .iter()
        .filter(|g| !g.nickname.is_empty())
        .map(|g| (ids::to_hex(&g.host.group_id), g.nickname.clone()))
        .collect()
}

struct PendingEntry {
    pending: PendingJoin,
    host: HostAccept,
}

/// Joins that wait to be admitted, by group id and credential id. Whoever
/// accepts two invites to a group has two, and either can be the admitted one.
type PendingJoins = HashMap<([u8; KEY_LEN], [u8; KEY_LEN]), PendingEntry>;

/// Only current, actionable calls are exposed to the UI, never historical rows.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct CallView {
    pub call_id: String,
    pub peer_id: String,
    pub phase: String,
    pub expires_at: u64,
    /// The other side can show pictures, and the camera can go on.
    pub video: bool,
}

/// What a camera gives: brightness and two planes of colour with half the width and height, all
/// from 0 to 255. A stride is the way from one row to the next, a step from one colour to the
/// next, and `turn` says by how many degrees clockwise it has to be turned to stand upright.
#[derive(uniffi::Record, Clone)]
pub struct CameraPicture {
    pub width: u32,
    pub height: u32,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub y_stride: u32,
    pub uv_stride: u32,
    pub uv_step: u32,
    pub turn: u32,
}

/// One picture to draw, four bytes for every pixel. Without any, that camera is off.
#[derive(uniffi::Record, Clone)]
pub struct VideoPicture {
    /// Ask for what comes after this one.
    pub number: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Far more than a caller has.
const LATE_ICE_MAX: usize = 64;

#[derive(Clone)]
struct PendingInvite {
    peer: String,
    signal: LocalSignal,
    expires_at: u64,
}

/// Two people called each other at once, and the other side's call is the one that stays.
#[derive(Clone)]
struct Crossed {
    ours: String,
    theirs: String,
    answer: CrossedAnswer,
}

/// What [`NemoClient::answer_crossed_call`] has done. Only after that it may ring.
#[derive(Clone, Copy, PartialEq)]
enum CrossedAnswer {
    Due,
    UnderWay,
    Done,
}

enum ClientState {
    Local(Installation),
    Registered(HomeSession<HttpHome>),
}

struct Inner {
    state: Option<ClientState>,
    vault: Option<Vault>,
    revocation_mnemonic: Option<String>,
    inbox: Vec<DisplayRow>,
    nicknames: HashMap<String, String>,
    next_seq: HashMap<String, u64>,
    /// Per-conversation read-receipt high-water mark from inbound
    /// `protocol_ack` (clamped to what exists locally). Powers ✓✓.
    acked: HashMap<String, u64>,
    /// Per-conversation human-read high-water mark from inbound `read`
    /// (clamped like `acked`). Powers the full-emphasis ✓✓ in 1:1.
    read: HashMap<String, u64>,
    /// Group human-read marks: group id → viewer identity id → `upto`.
    /// Each member sends one `read` inside MLS. Not a bubble.
    group_read: HashMap<String, HashMap<String, u64>>,
    groups: Vec<LiveGroup>,
    pending: PendingJoins,
    minted: HashMap<[u8; KEY_LEN], GroupInvite>,
    /// Names and messages of groups whose Welcome is still on its way.
    joining: Joining,
    disappear: HashMap<String, TimerLog>,
    /// Group files still to be downloaded.
    files: Vec<PendingFile>,
    /// Rows that arrived while waiting for the group host. The next
    /// `fetch_now` returns them; they are in `inbox` already.
    fresh: Vec<DisplayRow>,
    /// Revoked group members that are not contacts, until they are removed.
    revoked_members: std::collections::HashSet<[u8; KEY_LEN]>,
    pending_invites: HashMap<String, PendingInvite>,
    live_call: Option<Arc<Call>>,
    call_peer: Option<String>,
    call_connected: bool,
    dial_deadline: u64,
    crossed: Option<Crossed>,
    /// A call that crossed ours and gave way to it. That it is taken back is no missed call.
    passed_over: Option<String>,
    group_discovery_at: HashMap<[u8; KEY_LEN], u64>,
    /// Peers we already sent a capability intro to (avoid minting a token every send).
    intro_sent: std::collections::HashSet<[u8; KEY_LEN]>,
    /// Last `(binding_seq, server_id)` gossiped per peer. Binding state only
    /// changes on rehome and renewal, and the transport is reliable, so
    /// repeats carry no new information; the ADR-0006 tripwire still fires on
    /// every change.
    /// Deliberately not persisted: after a restart each peer gets one extra
    /// gossip on next contact (self-healing).
    gossip_sent: HashMap<ids::IdentityId, (u64, ids::ServerId)>,
    /// Fetch attempts of a mailbox seq that failed as retryable MLS.
    /// In-memory only; a restart resets the budget.
    mailbox_retries: HashMap<u64, u8>,
}

/// One installation. The shell must not persist ratchet or MLS keys.
#[derive(uniffi::Object)]
pub struct NemoClient {
    inner: Arc<Mutex<Inner>>,
    /// The current call, for audio. `inner` stays locked during network
    /// requests, and sound cannot wait for those.
    audio: Mutex<Weak<Call>>,
    /// Only one can use the camera at a time.
    filming: Mutex<()>,
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => runtime().block_on(fut),
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs()
}

fn lock_err() -> FfiError {
    FfiError::Core("lock".into())
}

/// Send our audio until the call ends. Start it once both sides have signaled:
/// connecting is given only a limited time.
fn pump_call(call: Arc<Call>) {
    runtime().spawn(async move {
        if call.wait_connected().await.is_err() {
            // Never got through. `expire_now` reports the end.
            let _ = call.close().await;
            return;
        }
        call.forget_capture();
        let pictures = Arc::clone(&call);
        runtime().spawn(async move { pictures.send_pictures().await });
        while !call.is_closed() {
            // A frame can fail while the network is switching.
            if call.send_capture_frames(5).await.is_err() {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    });
}

/// End a call whose connection is gone, so that a new one can start.
fn release_dead_call(inner: &mut Inner) {
    if inner.live_call.as_ref().is_some_and(|c| c.is_closed()) {
        if let Ok(end) = end_active_call(inner, now_unix()) {
            inner.fresh.push(end);
        }
    }
}

/// On a thread of its own. It waits for `inner`, which whoever holds it may keep until a reply
/// has come in over the two threads of the runtime.
fn pump_trickle(inner: Arc<Mutex<Inner>>, call: Arc<Call>, peer_hex: String) {
    std::thread::spawn(move || {
        loop {
            if call.is_closed() {
                break;
            }
            let extra = match call.take_unsent_ice() {
                Ok(ice) if !ice.is_empty() => ice,
                Ok(_) => {
                    if call.ice_gathering_done() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    continue;
                }
                Err(_) => break,
            };
            let now = now_unix();
            let mut guard = match inner.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            let live_id = guard.live_call.as_ref().map(|c| c.call_id());
            if live_id != Some(call.call_id()) {
                break;
            }
            let Inner {
                state,
                inbox,
                next_seq,
                vault,
                ..
            } = &mut *guard;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                _ => break,
            };
            let _ = emit_call(
                session,
                inbox,
                next_seq,
                peer_hex.clone(),
                AppBody::CallIce {
                    call_id: call.call_id(),
                    ice: extra,
                },
                "call_ice",
                now,
                vault.as_ref(),
                false,
            );
        }
    });
}

/// Synchronous prekey stock published on register/unlock: enough for
/// immediate contact adds. The remainder tops up via [`spawn_restock`].
const SYNC_PREKEY_STOCK: usize = 5;

/// Top up one-time prekeys without blocking the caller. Runs on its own
/// short-lived thread (same blocking pattern as every other FFI call): it
/// takes the same `Inner` lock as everything else, so it cannot race other
/// calls; it exits immediately when there is nothing to do (unregistered,
/// stock full, or vault gone) and holds no reference to `NemoClient` itself.
fn spawn_restock(inner: Arc<Mutex<Inner>>) {
    std::thread::spawn(move || {
        let mut guard = match inner.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let _ = restock(&mut guard, PREKEY_RESTOCK_BELOW);
    });
}

/// Bring the one-time prekey stock on the home server to `target`. They are
/// saved before they are published, so a crash cannot leave the server handing
/// out prekeys we no longer have.
fn restock(inner: &mut Inner, target: usize) -> Result<(), FfiError> {
    let blobs = block_on(inner.registered()?.mint_restock(target))?;
    if blobs.is_empty() {
        return Ok(());
    }
    persist(inner)?;
    let published = block_on(inner.registered()?.publish_prekeys(&blobs));
    persist(inner)?;
    Ok(published?)
}

fn parse_card(card_or_uri: &str) -> Result<ContactCard, FfiError> {
    let uri = card_or_uri
        .split_once('#')
        .map(|(u, _)| u)
        .unwrap_or(card_or_uri);
    if uri.starts_with(nemo_wire::card::URI_PREFIX) {
        return Ok(ContactCard::from_uri(uri)?);
    }
    if let Ok(card) = ContactCard::from_uri(uri) {
        return Ok(card);
    }
    let bytes = ids::from_hex(uri)?;
    Ok(ContactCard::decode(&bytes)?)
}

fn parse_delivery_cap(card_or_uri: &str, card: &ContactCard) -> Result<[u8; 32], FfiError> {
    match card_or_uri.split_once('#') {
        Some((_, hex)) if !hex.is_empty() => Ok(ids::copy_fixed(&ids::from_hex(hex)?)?),
        _ => Ok(card.share_token),
    }
}

fn bump_seq(map: &mut HashMap<String, u64>, peer: &str) -> u64 {
    let e = map.entry(peer.to_owned()).or_insert(0);
    *e += 1;
    *e
}

fn emit_call(
    session: &mut HomeSession<HttpHome>,
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    peer_hex: String,
    body: AppBody,
    kind: &str,
    now: u64,
    vault: Option<&Vault>,
    echo: bool,
) -> Result<DisplayRow, FfiError> {
    let seq = bump_seq(next_seq, &peer_hex);
    let id_hex = match &body {
        AppBody::CallRinging { call_id }
        | AppBody::CallReject { call_id }
        | AppBody::CallCancel { call_id }
        | AppBody::CallEnd { call_id }
        | AppBody::CallIce { call_id, .. } => ids::to_hex(call_id),
        _ => String::new(),
    };
    let ptext = encode(&AppMessage {
        header: AppHeader {
            conv_seq: seq,
            sent_at: now,
            reply_to: None,
        },
        body,
    })?;
    let peer = parse_identity_id(&peer_hex)?;
    send_to_now_safe(session, &peer, invite_ttl_bucket(), &ptext, now, vault)?;
    if echo {
        Ok(push_control(
            inbox, next_seq, peer_hex, seq, now, kind, id_hex, 0, true
        ))
    } else {
        Ok(DisplayRow {
            conv_id: peer_hex,
            conv_seq: seq,
            text: id_hex,
            sent_at: now,
            file_name: String::new(),
            file_mime: String::new(),
            file_bytes: Vec::new(),
            fetch_token: String::new(),
            kind: kind.into(),
            emoji: String::new(),
            target: 0,
            hidden: false,
            displayed_at: now,
            outgoing: true,
            sender_id: String::new(),
            sender_name: String::new(),
            reply_to: 0,
        })
    }
}

fn end_active_call(inner: &mut Inner, now: u64) -> Result<DisplayRow, FfiError> {
    let call = inner
        .live_call
        .take()
        .ok_or_else(|| FfiError::Core("no live call".into()))?;
    let _ = block_on(call.close());
    let peer_hex = inner
        .call_peer
        .take()
        .ok_or_else(|| FfiError::Core("no live call".into()))?;
    let call_id = call.call_id();
    let (body, kind) = if std::mem::take(&mut inner.call_connected) {
        (AppBody::CallEnd { call_id }, "call_end")
    } else {
        (AppBody::CallCancel { call_id }, "call_cancel")
    };
    send_call_body(inner, peer_hex, body, kind, now)
}

fn finish_matching_call(
    peer: &str,
    call_id: &[u8],
    pending: &mut HashMap<String, PendingInvite>,
    live_call: &mut Option<Arc<Call>>,
    call_peer: &mut Option<String>,
    call_connected: &mut bool,
) {
    let id = ids::to_hex(call_id);
    if pending.get(&id).is_some_and(|invite| invite.peer == peer) {
        pending.remove(&id);
    }
    if call_peer.as_deref() != Some(peer)
        || !live_call.as_ref().is_some_and(|call| call.call_id() == call_id)
    {
        return;
    }
    if let Some(call) = live_call.take() {
        let _ = block_on(call.close());
    }
    *call_peer = None;
    *call_connected = false;
}

fn send_call_body(
    inner: &mut Inner,
    peer_hex: String,
    body: AppBody,
    kind: &str,
    now: u64,
) -> Result<DisplayRow, FfiError> {
    let Inner {
        state,
        inbox,
        next_seq,
        vault,
        ..
    } = inner;
    let session = match state {
        Some(ClientState::Registered(session)) => session,
        Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
        None => return Err(FfiError::Core("busy".into())),
    };
    emit_call(session, inbox, next_seq, peer_hex, body, kind, now, vault.as_ref(), true)
}

fn send_own_contact_capability(
    session: &mut HomeSession<HttpHome>,
    peer: nemo_wire::ids::IdentityId,
    now: u64,
    vault: Option<&Vault>,
) -> Result<(), FfiError> {
    let cap = block_on(session.mint_contact())?;
    let mut intro = session
        .install
        .sign_capability_intro(peer, cap, session.hpke_public())?;
    intro.home_host = Some(session.bundle.host.clone());
    let ptext = encode(&AppMessage {
        header: AppHeader {
            conv_seq: 0,
            sent_at: now,
            reply_to: None,
        },
        body: AppBody::Capability {
            contact_capability: cap,
            intro: Some(intro),
        },
    })?;
    send_to_safe(session, &peer, TtlBucket::DEFAULT, &ptext, now, vault)
}

fn ensure_intro_sent(
    session: &mut HomeSession<HttpHome>,
    intro_sent: &mut std::collections::HashSet<[u8; KEY_LEN]>,
    peer: nemo_wire::ids::IdentityId,
    now: u64,
    vault: Option<&Vault>,
) -> Result<(), FfiError> {
    if intro_sent.contains(&peer) {
        return Ok(());
    }
    send_own_contact_capability(session, peer, now, vault)?;
    intro_sent.insert(peer);
    Ok(())
}

/// Send our home-server binding gossip unless this exact `(binding_seq,
/// server_id)` was already sent to this peer. Binding state only changes on
/// rehome and renewal, and delivery is reliable, so a repeat carries no new information —
/// but every change is still broadcast immediately, preserving the
/// anti-equivocation tripwire (ADR-0006). Returns whether a message was sent.
fn send_cached_binding_gossip(
    session: &mut HomeSession<HttpHome>,
    gossip_sent: &mut HashMap<ids::IdentityId, (u64, ids::ServerId)>,
    peer: ids::IdentityId,
    now: u64,
    vault: Option<&Vault>,
) -> Result<bool, FfiError> {
    let binding = (session.install.binding_seq(), session.bundle.server_id);
    if gossip_sent.get(&peer) == Some(&binding) {
        return Ok(false);
    }
    send_own_binding_gossip(session, peer, now, vault)?;
    gossip_sent.insert(peer, binding);
    Ok(true)
}

fn remap_conv_id(
    inbox: &mut [DisplayRow],
    next_seq: &mut HashMap<String, u64>,
    nicknames: &mut HashMap<String, String>,
    disappear: &mut HashMap<String, TimerLog>,
    from: &str,
    to: &str,
) {
    if from == to {
        return;
    }
    for row in inbox.iter_mut() {
        if row.conv_id == from {
            row.conv_id = to.to_string();
        }
    }
    if let Some(seq) = next_seq.remove(from) {
        let entry = next_seq.entry(to.to_string()).or_insert(0);
        *entry = (*entry).max(seq);
    }
    if let Some(nick) = nicknames.remove(from) {
        nicknames.entry(to.to_string()).or_insert(nick);
    }
    if let Some(log) = disappear.remove(from) {
        disappear.entry(to.to_string()).or_insert(log);
    }
}

fn send_own_binding_gossip(
    session: &mut HomeSession<HttpHome>,
    peer: nemo_wire::ids::IdentityId,
    now: u64,
    vault: Option<&Vault>,
) -> Result<(), FfiError> {
    let ptext = encode(&AppMessage {
        header: AppHeader {
            conv_seq: 0,
            sent_at: now,
            reply_to: None,
        },
        body: AppBody::BindingGossip {
            identity_id: session.identity_id(),
            seq: session.install.binding_seq(),
            server_id: session.bundle.server_id,
        },
    })?;
    send_to_safe(session, &peer, TtlBucket::DEFAULT, &ptext, now, vault)
}

fn apply_binding_gossip(
    session: &mut HomeSession<HttpHome>,
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    from_peer: [u8; KEY_LEN],
    identity_id: [u8; KEY_LEN],
    seq: u64,
    server_id: [u8; KEY_LEN],
    conv_seq: u64,
    sent_at: u64,
) -> Option<DisplayRow> {
    let (pin_seq, pin_server) = {
        let contact = session.contacts.get(&identity_id)?;
        (contact.pin.seq, ids::server_id(&contact.dest_hpke))
    };
    let check = classify_binding_gossip(pin_seq, pin_server, seq, server_id);
    let conflict = match check {
        BindingGossipCheck::Match => false,
        BindingGossipCheck::Ahead => {
            match block_on(session.refresh_contact(&identity_id, now_unix())) {
                Ok(()) | Err(CoreError::BindingDowngrade | CoreError::IdentityMismatch) => {}
                // Lookup failed, so there is nothing to compare. The next
                // refresh or gossip settles it; do not alarm the user.
                Err(_) => return None,
            }
            match session.contacts.get(&identity_id) {
                Some(contact)
                    if classify_binding_gossip(
                        contact.pin.seq,
                        ids::server_id(&contact.dest_hpke),
                        seq,
                        server_id,
                    ) == BindingGossipCheck::Match =>
                {
                    false
                }
                _ => true,
            }
        }
        BindingGossipCheck::Conflict => true,
    };
    if !conflict {
        return None;
    }
    Some(push_control(
        inbox,
        next_seq,
        ids::to_hex(&from_peer),
        conv_seq,
        sent_at,
        "binding_conflict",
        ids::to_hex(&identity_id),
        0, false
    ))
}

fn persist(inner: &Inner) -> Result<(), FfiError> {
    let Some(vault) = inner.vault.as_ref() else {
        return Ok(());
    };
    save_all(inner, vault)
}

fn save_all(inner: &Inner, vault: &Vault) -> Result<(), FfiError> {
    match inner.state.as_ref() {
        Some(ClientState::Registered(session)) => {
            // SECURITY (B1): persist the whole snapshot in ONE SQLite
            // transaction so the receive cursor + Double Ratchet (save_home)
            // and the decrypted rows (save_inbox) are durable together or not
            // at all. Without this, a crash between the two autocommits
            // advanced the cursor and consumed ratchet keys while the plaintext
            // batch was lost permanently (next fetch filters seq>cursor).
            vault.in_transaction(|v| {
                v.save_home(&session.install, &session.snapshot())?;
                v.save_groups(&session.install, inner.groups.iter().map(|g| &g.mls))?;
                v.save_display(&inner.nicknames, &inner.disappear, &group_names(&inner.groups))?;
                v.save_inbox(
                    &inner.inbox.iter().map(to_inbox_row).collect::<Vec<_>>(),
                    &inner.next_seq,
                    &inner.acked,
                    &inner.read,
                    &inner.group_read,
                )?;
                let pending: Vec<_> = inner
                    .pending
                    .iter()
                    .map(|((gid, _), e)| (*gid, &e.pending, &e.host))
                    .collect();
                v.save_pending(&pending)?;
                let invites: Vec<_> = inner.minted.values().cloned().collect();
                v.save_invites(&invites)?;
                // 0.6.0 state that must commit atomically with the ratchet,
                // cursor and inbox above — inside the same B1 transaction, so a
                // crash can never save an outbox/joining snapshot that disagrees
                // with the persisted ratchet.
                v.save_group_outboxes(
                    inner.groups.iter().map(|g| (&g.host.group_id, &g.outbox)),
                )?;
                v.save_pending_files(&inner.files)?;
                v.save_joining(&inner.joining)?;
                Ok(())
            })?;
            // Only AFTER the commit is durable do we mark state persisted, so a
            // rollback can never leave us treating unwritten ratchet/app state
            // as safe to advance past.
            session.install.mark_persisted();
            for g in &inner.groups {
                g.mls.mark_persisted();
            }
        }
        Some(ClientState::Local(install)) => {
            // SECURITY (B1): same atomicity for the pre-registration path.
            vault.in_transaction(|v| {
                v.save(install)?;
                v.save_display(
                    &inner.nicknames,
                    &inner.disappear,
                    &std::collections::HashMap::new(),
                )?;
                v.save_inbox(
                    &inner.inbox.iter().map(to_inbox_row).collect::<Vec<_>>(),
                    &inner.next_seq,
                    &inner.acked,
                    &inner.read,
                    &inner.group_read,
                )?;
                Ok(())
            })?;
            install.mark_persisted();
        }
        None => return Err(FfiError::Core("busy".into())),
    }
    Ok(())
}

/// Partial vault write that captures only the home/ratchet state, used by the
/// `*_safe` send wrappers to make a Double Ratchet advance durable before the
/// ciphertext is posted. A crash after the post but before the next full
/// `persist` can then never roll the ratchet back (message-key / nonce reuse).
fn persist_home(vault: Option<&Vault>, session: &HomeSession<HttpHome>) -> Result<(), FfiError> {
    if let Some(v) = vault {
        v.save_home(&session.install, &session.snapshot())?;
        session.install.mark_persisted();
    }
    // No vault: a genuinely ephemeral client has no durable ratchet to roll
    // back, so there is nothing to persist. `mark_persisted` is never called,
    // which also leaves the post tripwire disabled for such a client.
    Ok(())
}

/// 1:1 send that persists the advanced ratchet before the ciphertext leaves.
/// What a contact needs to write back, once. After the message itself is saved: these are
/// requests of their own, and a message must not be gone when the app is closed meanwhile.
fn introduce(inner: &mut Inner, peer: ids::IdentityId, now: u64) {
    let Inner {
        state, intro_sent, gossip_sent, vault, ..
    } = inner;
    let Some(ClientState::Registered(session)) = state else {
        return;
    };
    let _ = ensure_intro_sent(session, intro_sent, peer, now, vault.as_ref());
    let _ = send_cached_binding_gossip(session, gossip_sent, peer, now, vault.as_ref());
}

fn send_to_safe(
    session: &mut HomeSession<HttpHome>,
    peer: &nemo_wire::ids::IdentityId,
    ttl: TtlBucket,
    ptext: &[u8],
    now: u64,
    vault: Option<&Vault>,
) -> Result<(), FfiError> {
    let outer = block_on(session.prepare_send(peer, ttl, ptext, now))?;
    persist_home(vault, session)?;
    block_on(session.post_envelope(&outer))?;
    Ok(())
}

/// Like [`send_to_safe`] but never holds the batch window (calls, acks).
fn send_to_now_safe(
    session: &mut HomeSession<HttpHome>,
    peer: &nemo_wire::ids::IdentityId,
    ttl: TtlBucket,
    ptext: &[u8],
    now: u64,
    vault: Option<&Vault>,
) -> Result<(), FfiError> {
    let outer = block_on(session.prepare_send_now(peer, ttl, ptext, now))?;
    persist_home(vault, session)?;
    block_on(session.post_envelope_now(&outer))?;
    Ok(())
}

/// 1:1 attachment send that persists the advanced ratchet before posting.
fn send_attachment_safe(
    session: &mut HomeSession<HttpHome>,
    peer: &nemo_wire::ids::IdentityId,
    ttl: TtlBucket,
    ptext: &[u8],
    now: u64,
    vault: Option<&Vault>,
) -> Result<(), FfiError> {
    let outer = block_on(session.prepare_attachment(peer, ttl, ptext, now))?;
    persist_home(vault, session)?;
    block_on(session.post_envelope(&outer))?;
    Ok(())
}

fn to_inbox_row(row: &DisplayRow) -> InboxRow {
    InboxRow {
        conv_id: row.conv_id.clone(),
        conv_seq: row.conv_seq,
        text: row.text.clone(),
        sent_at: row.sent_at,
        file_name: row.file_name.clone(),
        file_mime: row.file_mime.clone(),
        file_bytes: row.file_bytes.clone(),
        fetch_token: row.fetch_token.clone(),
        kind: row.kind.clone(),
        emoji: row.emoji.clone(),
        target: row.target,
        hidden: row.hidden,
        displayed_at: row.displayed_at,
        outgoing: row.outgoing,
        sender_id: row.sender_id.clone(),
        sender_name: row.sender_name.clone(),
        reply_to: row.reply_to,
    }
}

fn from_inbox_row(row: InboxRow) -> DisplayRow {
    DisplayRow {
        conv_id: row.conv_id,
        conv_seq: row.conv_seq,
        text: row.text,
        sent_at: row.sent_at,
        file_name: row.file_name,
        file_mime: row.file_mime,
        file_bytes: row.file_bytes,
        fetch_token: row.fetch_token,
        kind: row.kind,
        emoji: row.emoji,
        target: row.target,
        hidden: row.hidden,
        displayed_at: row.displayed_at,
        outgoing: row.outgoing,
        sender_id: row.sender_id,
        sender_name: row.sender_name,
        reply_to: row.reply_to,
    }
}

/// Record a change of the disappearing-message setting. It applies to messages
/// after `seq`; earlier ones keep the setting they were sent with.
fn set_timer(timers: &mut HashMap<String, TimerLog>, conv: &str, seq: u64, seconds: u64) {
    let log = timers.entry(conv.to_owned()).or_default();
    log.retain(|(s, _)| *s != seq);
    let at = log.partition_point(|(s, _)| *s < seq);
    log.insert(at, (seq, seconds));
}

/// Setting for new messages, in seconds. 0 = off.
fn current_timer(timers: &HashMap<String, TimerLog>, conv: &str) -> u64 {
    timers
        .get(conv)
        .and_then(|log| log.last())
        .map_or(0, |(_, secs)| *secs)
}

/// Setting that was in force for the message `seq`.
fn timer_of(timers: &HashMap<String, TimerLog>, conv: &str, seq: u64) -> u64 {
    timers
        .get(conv)
        .and_then(|log| log.iter().rev().find(|(s, _)| *s < seq))
        .map_or(0, |(_, secs)| *secs)
}

/// Blank the rows whose time is up and return them.
fn expire_rows(inner: &mut Inner) -> Vec<DisplayRow> {
    let now = now_unix();
    let mut expired = Vec::new();
    for row in inner.inbox.iter_mut() {
        // A reaction goes together with the message it belongs to.
        if row.hidden || row.kind == "reaction" {
            continue;
        }
        let secs = timer_of(&inner.disappear, &row.conv_id, row.conv_seq);
        if secs > 0 && now.saturating_sub(row.displayed_at) >= secs {
            row.hidden = true;
            row.kind = "expired".into();
            row.text.clear();
            row.file_bytes.clear();
            expired.push(row.clone());
        }
    }
    if !expired.is_empty() {
        inner.inbox.retain(|r| {
            r.kind != "reaction"
                || !expired
                    .iter()
                    .any(|e| e.conv_id == r.conv_id && e.conv_seq == r.target)
        });
    }
    expired
}

fn empty_inner(
    state: Option<ClientState>,
    vault: Option<Vault>,
    mnemonic: Option<String>,
) -> Inner {
    Inner {
        state,
        vault,
        revocation_mnemonic: mnemonic,
        inbox: Vec::new(),
        nicknames: HashMap::new(),
        next_seq: HashMap::new(),
        acked: HashMap::new(),
        read: HashMap::new(),
        group_read: HashMap::new(),
        groups: Vec::new(),
        pending: HashMap::new(),
        minted: HashMap::new(),
        joining: Joining::default(),
        disappear: HashMap::new(),
        files: Vec::new(),
        fresh: Vec::new(),
        revoked_members: std::collections::HashSet::new(),
        pending_invites: HashMap::new(),
        live_call: None,
        call_peer: None,
        call_connected: false,
        dial_deadline: 0,
        crossed: None,
        passed_over: None,
        group_discovery_at: HashMap::new(),
        intro_sent: std::collections::HashSet::new(),
        gossip_sent: HashMap::new(),
        mailbox_retries: HashMap::new(),
    }
}

fn load_live_groups(vault: &Vault, install: &Installation, hosts: &[HostGroup]) -> Vec<LiveGroup> {
    let mls = vault.load_groups(install).unwrap_or_default();
    let mut outboxes = vault.load_group_outboxes().unwrap_or_default();
    hosts
        .iter()
        .cloned()
        .zip(mls)
        .map(|(host, mls)| LiveGroup {
            outbox: outboxes.remove(&host.group_id).unwrap_or_default(),
            host,
            mls,
            nickname: String::new(),
            refusal: Refusal::default(),
        })
        .collect()
}

fn find_group_mut<'a>(
    groups: &'a mut [LiveGroup],
    group_id_hex: &str,
) -> Result<&'a mut LiveGroup, FfiError> {
    let id = parse_identity_id(group_id_hex)?;
    groups
        .iter_mut()
        .find(|g| g.host.group_id == id)
        .ok_or_else(|| FfiError::Core("unknown group".into()))
}

fn mint_invite(
    inner: &mut Inner,
    group_id_hex: String,
    bind_identity: Option<[u8; KEY_LEN]>,
) -> Result<String, FfiError> {
    let Inner {
        state,
        groups,
        minted,
        ..
    } = inner;
    let session = match state {
        Some(ClientState::Registered(session)) => session,
        Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
        None => return Err(FfiError::Core("busy".into())),
    };
    let bind_pk = match bind_identity {
        Some(id) => Some(
            session
                .contacts
                .get(&id)
                .ok_or(CoreError::UnknownContact)?
                .pin
                .identity_public_key,
        ),
        None => None,
    };
    let g = find_group_mut(groups, &group_id_hex)?;
    let invite = g.mls.sign_invite(
        g.host.group_id,
        Group::default_invite_ttl(),
        bind_pk.as_ref(),
    )?;
    block_on(session.store_invite(g.host.group_id, &g.host.cred, &invite))?;
    if invite.invitee_binding.is_some() {
        minted.insert(invite.nonce, invite.clone());
    }
    Ok(format!(
        "{GROUP_INVITE_PREFIX}{}",
        ids::to_hex(&invite.encode())
    ))
}

const MAILBOX_MLS_RETRIES: u8 = 8;
/// Bound on [`Joining::early`], for a join that is never answered.
const EARLY_ROWS_MAX: usize = 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MlsRowFate {
    Done,
    Retry,
}

fn apply_group_mailbox_row(
    session: &mut HomeSession<HttpHome>,
    groups: &mut Vec<LiveGroup>,
    pending: &mut PendingJoins,
    joining: &mut Joining,
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    nicknames: &HashMap<String, String>,
    disappear: &mut HashMap<String, TimerLog>,
    files: &mut Vec<PendingFile>,
    group_read: &mut HashMap<String, HashMap<String, u64>>,
    self_id: &str,
    new_rows: &mut Vec<DisplayRow>,
    row: &nemo_core::MailboxRow,
) -> MlsRowFate {
    let ty = row.inner.padded_message.type_;
    if ty == MessageType::MlsHandshake {
        if let Ok(body) = mailbox::expect_type(&row.inner, MessageType::MlsHandshake) {
            if PendingJoin::is_welcome(body) {
                let keys: Vec<_> = pending.keys().copied().collect();
                for key in keys {
                    let gid = key.0;
                    let matches = pending.get(&key).is_some_and(|e| {
                        e.pending
                            .welcome_matches(session.install.mls_provider(), body)
                    });
                    if !matches {
                        continue;
                    }
                    let Some(entry) = pending.remove(&key) else {
                        continue;
                    };
                    let backup = entry.pending.encode().ok();
                    match entry.pending.join(session.install.mls_provider(), body) {
                        Ok(mls) => {
                            pending.retain(|(other, _), _| *other != gid);
                            let live = HostGroup {
                                group_id: gid,
                                cred: entry.host.cred,
                                host_base: session.home_base.clone(),
                            };
                            session.remember_group(live.clone());
                            let known = groups.iter().position(|g| g.host.group_id == gid);
                            let nickname = joining
                                .names
                                .remove(&gid)
                                .or_else(|| known.map(|at| groups[at].nickname.clone()))
                                .unwrap_or_default();
                            let mls_id = mls.mls_group_id().to_vec();
                            let group = LiveGroup {
                                host: live,
                                mls,
                                nickname,
                                outbox: GroupOutbox::default(),
                                refusal: Refusal::default(),
                            };
                            match known {
                                Some(at) => groups[at] = group,
                                None => groups.push(group),
                            }
                            let (ours, rest) = std::mem::take(&mut joining.early)
                                .into_iter()
                                .partition::<Vec<_>, _>(|e| {
                                    Group::stream_position(e).is_ok_and(|(id, _)| id == mls_id)
                                });
                            if !pending.is_empty() {
                                joining.early = rest;
                            }
                            let mut lost = false;
                            for inner in ours {
                                let early = nemo_core::MailboxRow { seq: row.seq, inner };
                                lost |= apply_group_mailbox_row(
                                    session, groups, pending, joining, inbox, next_seq, nicknames,
                                    disappear, files, group_read, self_id, new_rows, &early,
                                ) == MlsRowFate::Retry;
                            }
                            if lost {
                                new_rows.push(lost_marker(inbox, next_seq));
                            }
                            return MlsRowFate::Done;
                        }
                        Err(_) => {
                            if let Some(bytes) = backup {
                                if let Ok(restored) =
                                    PendingJoin::decode(session.install.mls_provider(), &bytes)
                                {
                                    pending.insert(
                                        key,
                                        PendingEntry {
                                            pending: restored,
                                            host: entry.host,
                                        },
                                    );
                                }
                            }
                            return MlsRowFate::Retry;
                        }
                    }
                }
                return MlsRowFate::Done;
            }
        }
    }
    if ty == MessageType::SigningKeyReplace {
        if let Ok(body) = mailbox::expect_type(&row.inner, MessageType::SigningKeyReplace) {
            for g in groups.iter_mut() {
                let _ = g.mls.apply_signing_key_replace(body);
            }
        }
        return MlsRowFate::Done;
    }
    if !matches!(
        ty,
        MessageType::MlsHandshake | MessageType::RemoveBundle | MessageType::MlsApp
    ) {
        return MlsRowFate::Done;
    }
    let Ok((mls_id, epoch)) = Group::stream_position(&row.inner) else {
        return MlsRowFate::Done;
    };
    let Some(g) = groups
        .iter_mut()
        .find(|g| g.mls.mls_group_id() == mls_id && g.mls.is_member())
    else {
        // The host sends us copies as soon as we are admitted, but the Welcome
        // waits for the member who admits us. Keep them until it comes, also
        // when we were in the group before.
        if !pending.is_empty() {
            if joining.early.len() >= EARLY_ROWS_MAX {
                joining.early.remove(0);
            }
            joining.early.push(row.inner.clone());
        }
        return MlsRowFate::Done;
    };
    if ty != MessageType::MlsApp {
        // The first Commit of an epoch counts. This one came second, or it is
        // one of ours that was appended twice.
        if epoch < g.mls.epoch() {
            return MlsRowFate::Done;
        }
        let provider = session.install.mls_provider();
        let applied = if ty == MessageType::RemoveBundle {
            g.mls
                .apply_remove_from_mailbox(provider, &g.host.group_id, &row.inner)
        } else {
            g.mls.apply_handshake_from_mailbox(provider, &row.inner)
        };
        return match applied.and_then(|outcome| g.outbox.settle(outcome)) {
            Err(e) if e.mls_retryable() => MlsRowFate::Retry,
            _ => MlsRowFate::Done,
        };
    }
    {
        let (plaintext, sender) = match g
            .mls
            .decrypt_from_mailbox_with_sender(session.install.mls_provider(), &row.inner)
        {
            Ok(opened) => opened,
            Err(e) if e.mls_retryable() => return MlsRowFate::Retry,
            Err(_) => return MlsRowFate::Done,
        };
        let host = g.host.clone();
        let sender_hex = ids::to_hex(&sender);
        let sender_name = nicknames.get(&sender_hex).cloned().unwrap_or_default();
        match decode(&plaintext) {
            Ok(AppMessage {
                header,
                body: AppBody::Text { text },
            }) => {
                new_rows.push(push_text(
                    inbox,
                    next_seq,
                    ids::to_hex(&host.group_id),
                    header.conv_seq,
                    text,
                    header.sent_at,
                    header.reply_to.unwrap_or(0),
                    false,
                    Sender {
                        id: sender_hex,
                        name: sender_name,
                    },
                ));
            }
            Ok(AppMessage {
                header,
                body:
                    AppBody::Attachment {
                        enc_file,
                        meta,
                        fetch_token: Some(token),
                    },
            }) => {
                note_seq(next_seq, &ids::to_hex(&host.group_id), header.conv_seq);
                files.push(PendingFile {
                    group_id: host.group_id,
                    token,
                    key: enc_file,
                    meta,
                    conv_seq: header.conv_seq,
                    sent_at: header.sent_at,
                    reply_to: header.reply_to.unwrap_or(0),
                    sender_id: sender_hex,
                    since: now_unix(),
                    tries: 0,
                    retry_at: 0,
                });
                new_rows.extend(fetch_group_files(
                    session, groups, files, inbox, next_seq, nicknames,
                ));
            }
            Ok(AppMessage {
                header,
                body: AppBody::Reaction { target, emoji },
            }) => {
                let conv = ids::to_hex(&host.group_id);
                if take_matching_reaction(inbox, &conv, target, &emoji, false, &sender_hex) {
                    let seq = *next_seq.get(&conv).unwrap_or(&0);
                    if header.conv_seq > seq {
                        next_seq.insert(conv.clone(), header.conv_seq);
                    }
                    new_rows.push(reaction_removed_marker(
                        conv,
                        target,
                        emoji,
                        header.sent_at,
                        false,
                    ));
                } else {
                    let mut out = push_control(
                        inbox,
                        next_seq,
                        conv,
                        header.conv_seq,
                        header.sent_at,
                        "reaction",
                        emoji.clone(),
                        target,
                        false,
                    );
                    out.sender_id = sender_hex.clone();
                    out.sender_name = sender_name.clone();
                    // The last one: another member's reaction can have the same number.
                    if let Some(stored) = inbox.last_mut() {
                        stored.sender_id = out.sender_id.clone();
                        stored.sender_name = out.sender_name.clone();
                    }
                    new_rows.push(out);
                }
            }
            Ok(AppMessage {
                header,
                body: AppBody::Delete { target, author },
            }) => {
                let conv = ids::to_hex(&host.group_id);
                let own = session.install.identity_id();
                let author = Author::meant(author, &own, inbox, &conv, target, &sender_hex);
                files.retain(|f| {
                    f.group_id != host.group_id
                        || f.conv_seq != target
                        || Author::Other(f.sender_id.clone()) != author
                });
                remove_target(inbox, &conv, target, &author);
                let seq = *next_seq.get(&conv).unwrap_or(&0);
                if header.conv_seq > seq {
                    next_seq.insert(conv.clone(), header.conv_seq);
                }
                new_rows.push(removed_marker(conv, target, header.sent_at, &author));
            }
            Ok(AppMessage {
                header,
                body: AppBody::Disappear { seconds },
            }) => {
                let conv = ids::to_hex(&host.group_id);
                set_timer(disappear, &conv, header.conv_seq, seconds);
                new_rows.push(push_control(
                    inbox,
                    next_seq,
                    conv,
                    header.conv_seq,
                    header.sent_at,
                    "disappear",
                    seconds.to_string(),
                    0,
                    false,
                ));
            }
            Ok(AppMessage {
                body: AppBody::Read { upto },
                ..
            }) => {
                // Per-member watermark. No bubble, and conv_seq stays put:
                // a read is not a message. Own echoes are ignored.
                if sender_hex != self_id {
                    let conv = ids::to_hex(&host.group_id);
                    let known = *next_seq.get(&conv).unwrap_or(&0);
                    let mark = upto.min(known);
                    if mark > 0 {
                        group_read
                            .entry(conv)
                            .or_default()
                            .entry(sender_hex)
                            .and_modify(|u| *u = (*u).max(mark))
                            .or_insert(mark);
                    }
                }
            }
            Ok(AppMessage {
                header,
                body:
                    AppBody::BindingGossip {
                        identity_id,
                        seq,
                        server_id,
                    },
            }) => {
                if let Some(out) = apply_binding_gossip(
                    session,
                    inbox,
                    next_seq,
                    host.group_id,
                    identity_id,
                    seq,
                    server_id,
                    header.conv_seq,
                    header.sent_at,
                ) {
                    new_rows.push(out);
                }
            }
            _ => {}
        }
    }
    MlsRowFate::Done
}

/// A group file nobody could download for this long is not coming.
const FILE_GIVE_UP_SECS: u64 = 30 * 24 * 3600;

/// The server understood the request and said no. Asking again will not help.
fn refused(err: &CoreError) -> bool {
    match err {
        CoreError::Denied | CoreError::AlreadyRegistered => true,
        CoreError::HomeHttp(status) => {
            (400..500).contains(status) && !matches!(status, 408 | 425 | 429)
        }
        _ => false,
    }
}

/// Wait before attempt `tries + 1`: doubles from `first` up to an hour.
fn backoff_secs(first: u64, tries: u64) -> u64 {
    (first << tries.min(12)).min(3600)
}

/// Download the group files that are due. A file whose download fails is tried
/// again later; one that is gone for good is shown without its content.
fn fetch_group_files(
    session: &HomeSession<HttpHome>,
    groups: &[LiveGroup],
    files: &mut Vec<PendingFile>,
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    nicknames: &HashMap<String, String>,
) -> Vec<DisplayRow> {
    let mut rows = Vec::new();
    files.retain_mut(|f| {
        let now = now_unix();
        if now < f.retry_at {
            return true;
        }
        let host = groups
            .iter()
            .map(|g| &g.host)
            .find(|h| h.group_id == f.group_id);
        let bytes = match host {
            Some(h) => match block_on(session.fetch_file(h.group_id, &h.cred, f.token)) {
                Ok(blob) => open_group_file(&f.key, &blob).unwrap_or_default(),
                Err(e) if !refused(&e) && now.saturating_sub(f.since) < FILE_GIVE_UP_SECS => {
                    f.retry_at = now + backoff_secs(5, f.tries);
                    f.tries += 1;
                    return true;
                }
                Err(_) => Vec::new(),
            },
            None => Vec::new(),
        };
        rows.push(push_file(
            inbox,
            next_seq,
            ids::to_hex(&f.group_id),
            f.conv_seq,
            f.sent_at,
            f.meta.clone(),
            bytes,
            ids::to_hex(&f.token),
            f.reply_to,
            false,
            Sender {
                name: nicknames.get(&f.sender_id).cloned().unwrap_or_default(),
                id: f.sender_id.clone(),
            },
        ));
        false
    });
    rows
}

fn retry_group_files(inner: &mut Inner) -> Vec<DisplayRow> {
    let Inner {
        state,
        groups,
        files,
        inbox,
        next_seq,
        nicknames,
        ..
    } = inner;
    match state {
        Some(ClientState::Registered(session)) => {
            fetch_group_files(session, groups, files, inbox, next_seq, nicknames)
        }
        _ => Vec::new(),
    }
}

// Commits (ADR-0017). The host decides their order, so an own Commit takes
// effect only when it comes back in the stream. Until then `LiveGroup::outbox`
// remembers it: it can be appended again if it got lost on the way, and staged
// again if another member's Commit came first.

/// The Commit is in the stream, but did not come back.
const ECHO_OVERDUE_SECS: u64 = 600;

fn group_parts<'a>(
    inner: &'a mut Inner,
    group_id: &[u8; KEY_LEN],
) -> Result<(&'a mut HomeSession<HttpHome>, &'a mut LiveGroup), FfiError> {
    let Inner { state, groups, .. } = inner;
    let session = match state {
        Some(ClientState::Registered(session)) => session,
        Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
        None => return Err(FfiError::Core("busy".into())),
    };
    let g = groups
        .iter_mut()
        .find(|g| g.host.group_id == *group_id)
        .ok_or_else(|| FfiError::Core("unknown group".into()))?;
    Ok((session, g))
}

/// Tells the user that something could not be received.
fn lost_marker(inbox: &mut Vec<DisplayRow>, next_seq: &mut HashMap<String, u64>) -> DisplayRow {
    push_control(
        inbox,
        next_seq,
        "system".into(),
        0,
        now_unix(),
        "lost",
        String::new(),
        0,
        false,
    )
}

fn change_under_way(inner: &mut Inner, group_id: &[u8; KEY_LEN]) -> bool {
    group_parts(inner, group_id).is_ok_and(|(_, g)| g.outbox.change.is_some())
}

/// Stage a Commit, save it, and append it to the group stream. It is saved
/// first because the echo of a Commit this vault does not know cannot be
/// applied, which would cut us off from the group.
fn start_change(
    inner: &mut Inner,
    group_id: &[u8; KEY_LEN],
    op: GroupOp,
) -> Result<(), FfiError> {
    let (session, g) = group_parts(inner, group_id)?;
    if g.outbox.change.is_some() {
        return Err(CoreError::PendingCommit.into());
    }
    g.outbox.change = g
        .mls
        .stage(session.install.mls_provider(), *group_id, op)?;
    if let Err(e) = persist(inner) {
        drop_change(inner, group_id);
        return Err(e);
    }
    append_change(inner, group_id)
}

fn append_change(inner: &mut Inner, group_id: &[u8; KEY_LEN]) -> Result<(), FfiError> {
    let (session, g) = group_parts(inner, group_id)?;
    let Some(change) = g.outbox.change.as_mut() else {
        return Ok(());
    };
    let sent = block_on(session.group_append(
        *group_id,
        &g.host.cred,
        change.message_type(),
        change.body.clone(),
    ));
    let wait = match &sent {
        Ok(_) => ECHO_OVERDUE_SECS,
        // It may or may not be in the stream. Appending it twice is harmless:
        // everyone skips the second copy.
        Err(_) => backoff_secs(30, change.tries),
    };
    change.retry_at = now_unix() + wait;
    change.tries += 1;
    match sent {
        Ok(_) => {
            g.refusal = Refusal::default();
            Ok(())
        }
        Err(e) => {
            if refused(&e) {
                g.refusal.retry_at = now_unix() + backoff_secs(60, g.refusal.tries);
                g.refusal.tries += 1;
                drop_change(inner, group_id);
            }
            Err(e.into())
        }
    }
}

fn drop_change(inner: &mut Inner, group_id: &[u8; KEY_LEN]) {
    if let Ok((session, g)) = group_parts(inner, group_id) {
        let _ = g.mls.discard_pending(session.install.mls_provider());
        g.outbox.change = None;
    }
    let _ = persist(inner);
}

/// Take an unfinished change one step further.
fn advance_change(inner: &mut Inner, group_id: &[u8; KEY_LEN]) -> Result<(), FfiError> {
    let (_, g) = group_parts(inner, group_id)?;
    if let Some(change) = &g.outbox.change {
        if change.body.is_empty() {
            // Another member's Commit came first. A key update can wait for
            // the next one; the rest is staged again on top of it.
            let op = change.op.clone();
            g.outbox.change = None;
            if op != GroupOp::Update {
                start_change(inner, group_id, op)?;
            }
        } else if now_unix() >= change.retry_at {
            append_change(inner, group_id)?;
        }
    }
    send_welcomes(inner, group_id)
}

fn send_welcomes(inner: &mut Inner, group_id: &[u8; KEY_LEN]) -> Result<(), FfiError> {
    let (session, g) = group_parts(inner, group_id)?;
    g.outbox.welcomes.retain(|bytes| {
        let Ok(outer) = OuterEnvelope::decode(bytes) else {
            return false;
        };
        matches!(block_on(session.post_envelope(&outer)), Err(e) if !refused(&e))
    });
    Ok(())
}

/// Fetch until our Commit is back from the host, for about two seconds at most.
/// Usually the first fetch has it. If not, a later poll finishes the change.
fn await_change(inner: &mut Inner, group_id: &[u8; KEY_LEN]) {
    for pause_ms in [0, 50, 150, 300, 500, 1000] {
        if !change_under_way(inner, group_id) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        let Ok((rows, _)) = fetch_mailbox_rows(inner) else {
            return;
        };
        inner.fresh.extend(rows);
        let _ = advance_change(inner, group_id);
    }
}

/// Make room for a new Commit: there can be only one at a time.
fn finish_change(inner: &mut Inner, group_id: &[u8; KEY_LEN]) -> Result<(), FfiError> {
    await_change(inner, group_id);
    if change_under_way(inner, group_id) {
        return Err(CoreError::PendingCommit.into());
    }
    Ok(())
}

/// Commits staged by an earlier version that never reached the host. They
/// would block every later change. Call only when no echo is waiting.
fn discard_untracked_commits(inner: &mut Inner) {
    let Some(ClientState::Registered(session)) = inner.state.as_ref() else {
        return;
    };
    for g in inner.groups.iter_mut() {
        if g.outbox.change.is_none() && g.mls.has_pending_commit() {
            let _ = g.mls.discard_pending(session.install.mls_provider());
        }
    }
}

/// Start our periodic key update if it is due and nothing else is under way.
fn update_if_due(inner: &mut Inner, group_id: &[u8; KEY_LEN]) -> Result<(), FfiError> {
    let (_, g) = group_parts(inner, group_id)?;
    let now = SystemTime::now();
    let due = g.mls.needs_scheduled_update(now) || g.mls.needs_online_update(now);
    let refused = now_unix() < g.refusal.retry_at;
    if !due || refused || g.outbox.change.is_some() || g.mls.has_pending_commit() {
        return Ok(());
    }
    start_change(inner, group_id, GroupOp::Update)
}

/// Before a message goes out: check the members and update our keys if due.
/// This can fetch mail, so pick the message's `conv_seq` afterwards.
fn prepare_group_send(inner: &mut Inner, group_id_hex: &str) -> Result<(), FfiError> {
    let group_id = parse_identity_id(group_id_hex)?;
    let (session, g) = group_parts(inner, &group_id)?;
    refresh_group_members(session, &g.mls)?;
    update_if_due(inner, &group_id)?;
    await_change(inner, &group_id);
    Ok(())
}

/// Fetch and apply one batch of mailbox rows, save them, then acknowledge them.
/// The flag is true when the mailbox had nothing more.
fn fetch_mailbox_rows(inner: &mut Inner) -> Result<(Vec<DisplayRow>, bool), FfiError> {
    let session = inner.registered()?;
    let last_acked = session.cursor;
    let _ = block_on(session.pump_cover());
    let rows = block_on(session.fetch_mailbox())?;
    if rows.is_empty() {
        return Ok((Vec::new(), true));
    }
    let (new_rows, ack_upto) = take_mail(inner, &rows, last_acked, false)?;
    // The server deletes acknowledged rows, so the durable copy must exist
    // first. The saved cursor already skips these rows if the ack is lost,
    // and the next successful ack covers them.
    if ack_upto > last_acked {
        if let Some(ClientState::Registered(session)) = inner.state.as_ref() {
            let _ = block_on(session.ack());
        }
    }
    Ok((new_rows, false))
}

/// Mail that was still in a home that we left.
fn read_left_mail(inner: &mut Inner) -> Result<Vec<DisplayRow>, FfiError> {
    let mut shown = Vec::new();
    for mut left in inner.registered()?.take_left() {
        // The numbers of that home have nothing to do with those of this one.
        let retries = std::mem::take(&mut inner.mailbox_retries);
        let mut done = left.mail.first().map_or(0, |row| row.seq.saturating_sub(1));
        while !left.mail.is_empty() {
            let before = done;
            let (rows, upto) = take_mail(inner, &left.mail, done, true)?;
            shown.extend(rows);
            done = upto;
            left.mail.retain(|row| row.seq > done);
            if done == before {
                // A message that waits for another one, as in `drain_mailbox_before_move`.
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
        inner.mailbox_retries = retries;
        let _ = block_on(left.ack(&inner.registered()?.install));
    }
    Ok(shown)
}

/// Read `rows` and save what they say, with the cursor behind the last one that was read. Mail
/// of a home that we `left` leaves the cursor alone. Returns what is new, and that last one.
fn take_mail(
    inner: &mut Inner,
    rows: &[nemo_core::MailboxRow],
    last_acked: u64,
    left: bool,
) -> Result<(Vec<DisplayRow>, u64), FfiError> {
    let (new_rows, ack_upto, acks, gossip, replies) = {
        let Inner {
            state,
            groups,
            pending,
            inbox,
            next_seq,
            acked,
            read,
            group_read,
            nicknames,
            disappear,
            files,
            pending_invites,
            live_call,
            call_peer,
            call_connected,
            crossed,
            passed_over,
            joining,
            mailbox_retries,
            ..
        } = &mut *inner;
        let session = match state {
            Some(ClientState::Registered(session)) => session,
            Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
            None => return Err(FfiError::Core("busy".into())),
        };
        let self_hex = ids::to_hex(&session.identity_id());
        {
            let contacts: Vec<_> = session.contacts.keys().copied().collect();
            let mut new_rows = Vec::new();
            if let Some(first) = rows.first() {
                if !left && messages_lost(last_acked, first.seq) {
                    new_rows.push(lost_marker(inbox, next_seq));
                }
            }
            let mut ack_upto = last_acked;
            for row in rows {
                match apply_group_mailbox_row(
                    session,
                    groups,
                    pending,
                    joining,
                    inbox,
                    next_seq,
                    nicknames,
                    disappear,
                    files,
                    group_read,
                    &self_hex,
                    &mut new_rows,
                    row,
                ) {
                    MlsRowFate::Done => {
                        mailbox_retries.remove(&row.seq);
                        ack_upto = row.seq;
                    }
                    MlsRowFate::Retry => {
                        let n = mailbox_retries.entry(row.seq).or_insert(0);
                        *n = n.saturating_add(1);
                        if *n >= MAILBOX_MLS_RETRIES {
                            mailbox_retries.remove(&row.seq);
                            // It may have been read before we left.
                            if !left {
                                new_rows.push(lost_marker(inbox, next_seq));
                            }
                            ack_upto = row.seq;
                        } else {
                            break;
                        }
                    }
                }
            }
            // FFI H-1: collect acks/gossip and send them only AFTER the durable
            // persist below — each send snapshots the home cursor, which must not
            // outrun the inbox rows this fetch is saving.
            let mut gossip: Vec<[u8; KEY_LEN]> = Vec::new();
            let mut acks: HashMap<[u8; KEY_LEN], u64> = HashMap::new();
            // FFI-RING: replies to call invites are collected here and
            // sent only after the batch persist below (in send_acks_and_gossip),
            // like acks/gossip — a send's persist_home must not make the ratchet
            // durable ahead of inbox rows this fetch has not saved yet (B1).
            let mut replies: Vec<(String, AppBody)> = Vec::new();
            for row in rows {
                if row.seq > ack_upto {
                    continue;
                }
                match block_on(session.install.decrypt_incoming(&row.inner, &contacts)) {
                    Ok((peer, plaintext)) => match decode(&plaintext) {
                        Ok(AppMessage {
                            header,
                            body: AppBody::Text { text },
                        }) => {
                            gossip.push(peer);
                            let upto = header.conv_seq;
                            acks.entry(peer)
                                .and_modify(|u| {
                                    if upto > *u {
                                        *u = upto;
                                    }
                                })
                                .or_insert(upto);
                            new_rows.push(push_text(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                text,
                                header.sent_at,
                                header.reply_to.unwrap_or(0),
                                false,
                                Sender::default(),
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body:
                                AppBody::Attachment {
                                    enc_file,
                                    meta,
                                    fetch_token: None,
                                },
                        }) => {
                            new_rows.push(push_file(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                header.sent_at,
                                meta,
                                enc_file,
                                String::new(),
                                header.reply_to.unwrap_or(0),
                                false,
                                Sender::default(),
                            ));
                        }
                        Ok(AppMessage {
                            body: AppBody::Capability {
                                contact_capability,
                                intro,
                            },
                            ..
                        }) => {
                            let from_hex = ids::to_hex(&peer);
                            match session.apply_contact_capability(
                                peer,
                                contact_capability,
                                intro,
                                now_unix(),
                            ) {
                                Ok(real) => {
                                    let real_hex = ids::to_hex(&real);
                                    remap_conv_id(
                                        inbox,
                                        next_seq,
                                        nicknames,
                                        disappear,
                                        &from_hex,
                                        &real_hex,
                                    );
                                    for row in new_rows.iter_mut() {
                                        if row.conv_id == from_hex {
                                            row.conv_id = real_hex.clone();
                                        }
                                    }
                                }
                                Err(_) => {}
                            }
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::Reaction { target, emoji },
                        }) => {
                            let peer_hex = ids::to_hex(&peer);
                            let sender_name =
                                nicknames.get(&peer_hex).cloned().unwrap_or_default();
                            // Toggle-off: same author + emoji already present removes it.
                            if take_matching_reaction(
                                inbox,
                                &peer_hex,
                                target,
                                &emoji,
                                false,
                                &peer_hex,
                            ) {
                                // Advance the seq cursor so receipts stay correct,
                                // but return only a transient marker (never stored,
                                // never a bubble).
                                let seq = *next_seq.get(&peer_hex).unwrap_or(&0);
                                if header.conv_seq > seq {
                                    next_seq.insert(peer_hex.clone(), header.conv_seq);
                                }
                                new_rows.push(reaction_removed_marker(
                                    peer_hex,
                                    target,
                                    emoji,
                                    header.sent_at,
                                    false,
                                ));
                            } else {
                                let mut out = push_control(
                                    inbox,
                                    next_seq,
                                    peer_hex.clone(),
                                    header.conv_seq,
                                    header.sent_at,
                                    "reaction",
                                    emoji.clone(),
                                    target,
                                    false,
                                );
                                out.sender_id = peer_hex;
                                out.sender_name = sender_name;
                                // Patch the stored row too (push_control leaves it empty).
                                if let Some(stored) = inbox.iter_mut().find(|r| {
                                    r.conv_id == out.conv_id
                                        && r.conv_seq == out.conv_seq
                                        && r.kind == "reaction"
                                }) {
                                    stored.sender_id = out.sender_id.clone();
                                    stored.sender_name = out.sender_name.clone();
                                }
                                new_rows.push(out);
                            }
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::Delete { target, author },
                        }) => {
                            let peer_hex = ids::to_hex(&peer);
                            let own = session.install.identity_id();
                            let author =
                                Author::meant(author, &own, inbox, &peer_hex, target, &peer_hex);
                            remove_target(inbox, &peer_hex, target, &author);
                            // Advance cursor without storing a bubble: the
                            // deleted message is gone and must not be
                            // fetched back.
                            let seq = *next_seq.get(&peer_hex).unwrap_or(&0);
                            if header.conv_seq > seq {
                                next_seq.insert(peer_hex.clone(), header.conv_seq);
                            }
                            new_rows.push(removed_marker(
                                peer_hex,
                                target,
                                header.sent_at,
                                &author,
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::Disappear { seconds },
                        }) => {
                            let conv = ids::to_hex(&peer);
                            set_timer(disappear, &conv, header.conv_seq, seconds);
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                conv,
                                header.conv_seq,
                                header.sent_at,
                                "disappear",
                                seconds.to_string(),
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            body: AppBody::GroupName { group_id, name },
                            ..
                        }) => {
                            // Silent metadata sync (no bubble): name the
                            // group if already joined, else stash until
                            // the Welcome is processed below.
                            if !name.is_empty() {
                                if let Some(g) = groups
                                    .iter_mut()
                                    .find(|g| g.host.group_id == group_id)
                                {
                                    g.nickname = name;
                                } else {
                                    joining.names.insert(group_id, name);
                                }
                            }
                        }
                        Ok(AppMessage {
                            body: AppBody::ProtocolAck { upto },
                            ..
                        }) => {
                            // Read receipt: peer decrypted everything up to
                            // `upto` in this conversation. Clamp to what
                            // exists locally so a faulty peer cannot mark
                            // unsent messages delivered.
                            let peer_hex = ids::to_hex(&peer);
                            let known = *next_seq.get(&peer_hex).unwrap_or(&0);
                            let mark = upto.min(known);
                            acked
                                .entry(peer_hex)
                                .and_modify(|u| *u = (*u).max(mark))
                                .or_insert(mark);
                        }
                        Ok(AppMessage {
                            body: AppBody::Read { upto },
                            ..
                        }) => {
                            // Human-read receipt: peer viewed everything up
                            // to `upto`. Same clamp as protocol_ack.
                            // Group reads arrive on the MLS path above.
                            let peer_hex = ids::to_hex(&peer);
                            let known = *next_seq.get(&peer_hex).unwrap_or(&0);
                            let mark = upto.min(known);
                            read
                                .entry(peer_hex)
                                .and_modify(|u| *u = (*u).max(mark))
                                .or_insert(mark);
                        }
                        Ok(AppMessage {
                            header,
                            body:
                                AppBody::CallInvite {
                                    call_id,
                                    sdp,
                                    dtls_fp,
                                    ice,
                                    expires_at,
                                },
                        }) => {
                            let hex = ids::to_hex(&call_id);
                            let peer_hex = ids::to_hex(&peer);
                            let rings = expires_at > now_unix() && session.calls_allowed();
                            // Both called each other at once. Both sides keep the call with
                            // the lower id, and its callee answers it without ringing.
                            let ours = live_call
                                .as_ref()
                                .filter(|call| rings && !*call_connected && !call.is_closed())
                                .filter(|_| call_peer.as_ref() == Some(&peer_hex))
                                .map(|call| call.call_id());
                            if ours.is_some_and(|ours| ours < call_id) {
                                *passed_over = Some(hex);
                                continue;
                            }
                            if rings {
                                pending_invites.insert(
                                    hex.clone(),
                                    PendingInvite {
                                        peer: peer_hex.clone(),
                                        signal: LocalSignal {
                                            call_id,
                                            sdp,
                                            dtls_fp,
                                            ice,
                                        },
                                        expires_at,
                                    },
                                );
                                // FFI-RING: defer the reply past the
                                // batch persist (sent from send_acks_and_gossip),
                                // so a crash cannot leave the ratchet durable past
                                // inbox rows this fetch has not yet saved.
                                let reply = match ours {
                                    Some(ours) => AppBody::CallCancel { call_id: ours },
                                    None => AppBody::CallRinging { call_id },
                                };
                                replies.push((peer_hex.clone(), reply));
                            }
                            if let Some(ours) = ours {
                                if let Some(call) = live_call.take() {
                                    let _ = block_on(call.close());
                                }
                                *call_peer = None;
                                let ours = ids::to_hex(&ours);
                                // The chat has one line for the two calls: ours, which is theirs now.
                                let line = inbox.iter_mut().rev().find(|row| {
                                    row.kind == "call_invite" && row.emoji == ours
                                });
                                if let Some(row) = line {
                                    row.emoji.clone_from(&hex);
                                    row.text.clone_from(&hex);
                                    new_rows.push(row.clone());
                                }
                                *crossed = Some(Crossed {
                                    ours,
                                    theirs: hex,
                                    answer: CrossedAnswer::Due,
                                });
                                continue;
                            }
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                peer_hex,
                                header.conv_seq,
                                header.sent_at,
                                "call_invite",
                                hex,
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body:
                                AppBody::CallAnswer {
                                    call_id,
                                    sdp,
                                    dtls_fp,
                                    ice,
                                },
                        }) => {
                            if let Some(call) = live_call.as_ref().filter(|call| {
                                call.call_id() == call_id && *call_peer == Some(ids::to_hex(&peer))
                            }) {
                                let sig = LocalSignal {
                                    call_id,
                                    sdp,
                                    dtls_fp,
                                    ice,
                                };
                                if !*call_connected && block_on(call.apply_answer(&sig)).is_ok() {
                                    *call_connected = true;
                                    pump_call(Arc::clone(call));
                                }
                            }
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                header.sent_at,
                                "call_answer",
                                ids::to_hex(&call_id),
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            body: AppBody::CallIce { call_id, ice },
                            ..
                        }) => {
                            let live = live_call.as_ref().filter(|c| c.call_id() == call_id);
                            let ringing = pending_invites
                                .get_mut(&ids::to_hex(&call_id))
                                .filter(|invite| invite.peer == ids::to_hex(&peer));
                            if let Some(call) = live {
                                let _ = block_on(call.add_remote_ice(&ice));
                            } else if let Some(invite) = ringing {
                                // Nobody has answered yet. `answer_call` needs them.
                                let room = LATE_ICE_MAX.saturating_sub(invite.signal.ice.len());
                                invite.signal.ice.extend(ice.into_iter().take(room));
                            }
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::CallRinging { call_id },
                        }) => {
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                header.sent_at,
                                "call_ringing",
                                ids::to_hex(&call_id),
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::CallEnd { call_id },
                        }) => {
                            finish_matching_call(
                                &ids::to_hex(&peer), &call_id, pending_invites,
                                live_call, call_peer, call_connected,
                            );
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                header.sent_at,
                                "call_end",
                                ids::to_hex(&call_id),
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::CallReject { call_id },
                        }) => {
                            finish_matching_call(
                                &ids::to_hex(&peer), &call_id, pending_invites,
                                live_call, call_peer, call_connected,
                            );
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                header.sent_at,
                                "call_reject",
                                ids::to_hex(&call_id),
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body: AppBody::CallCancel { call_id },
                        }) => {
                            if passed_over.as_ref() == Some(&ids::to_hex(&call_id)) {
                                *passed_over = None;
                                continue;
                            }
                            finish_matching_call(
                                &ids::to_hex(&peer), &call_id, pending_invites,
                                live_call, call_peer, call_connected,
                            );
                            new_rows.push(push_control(
                                inbox,
                                next_seq,
                                ids::to_hex(&peer),
                                header.conv_seq,
                                header.sent_at,
                                "call_cancel",
                                ids::to_hex(&call_id),
                                0, false
                            ));
                        }
                        Ok(AppMessage {
                            header,
                            body:
                                AppBody::BindingGossip {
                                    identity_id,
                                    seq,
                                    server_id,
                                },
                        }) => {
                            if let Some(row) = apply_binding_gossip(
                                session,
                                inbox,
                                next_seq,
                                peer,
                                identity_id,
                                seq,
                                server_id,
                                header.conv_seq,
                                header.sent_at,
                            ) {
                                new_rows.push(row);
                            }
                        }
                        _ => {}
                    },
                    Err(CoreError::WrongMailboxType) => {}
                    Err(_) => {}
                }
            }

            // FFI H-1: advance the cursor only now; the next persist stores the
            // inbox rows and this advanced cursor together, atomically. No send
            // runs inside the decrypt loop any more — acks, gossip and ringing
            // replies are all deferred past the persist below.
            if !left {
                session.cursor = ack_upto;
            }
            (new_rows, ack_upto, acks, gossip, replies)
        }
    };
    persist(inner)?;
    // FFI H-1: inbox rows and the advanced cursor are durable now; only now
    // send acks/gossip — each snapshots the home cursor via persist_home, so
    // doing it before the persist above could store a cursor ahead of rows a
    // crash would then drop.
    send_acks_and_gossip(inner, acks, gossip, replies);
    Ok((new_rows, ack_upto))
}

/// Best-effort. Each send saves the advanced ratchet before it posts.
fn send_acks_and_gossip(
    inner: &mut Inner,
    acks: HashMap<[u8; KEY_LEN], u64>,
    gossip: Vec<[u8; KEY_LEN]>,
    replies: Vec<(String, AppBody)>,
) {
    let Inner {
        state,
        intro_sent,
        gossip_sent,
        vault,
        inbox,
        next_seq,
        ..
    } = inner;
    let Some(ClientState::Registered(session)) = state else {
        return;
    };
    let now = now_unix();
    // FFI-RING: replies to call invites, deferred here from the decrypt
    // loop so the batch's ratchet, cursor and inbox commit atomically first.
    // Calls are latency-sensitive, so send these before acks/gossip.
    for (peer_hex, body) in replies {
        let _ = emit_call(
            session,
            inbox,
            next_seq,
            peer_hex,
            body,
            "call_reply",
            now,
            vault.as_ref(),
            false,
        );
    }
    for (peer, upto) in acks {
        if !session.contacts.contains_key(&peer) {
            continue;
        }
        if let Ok(bytes) = encode(&AppMessage {
            header: AppHeader {
                conv_seq: 0,
                sent_at: now,
                reply_to: None,
            },
            body: AppBody::ProtocolAck { upto },
        }) {
            let _ = send_to_safe(session, &peer, TtlBucket::DEFAULT, &bytes, now, vault.as_ref());
        }
    }
    for peer in gossip {
        if !session.contacts.contains_key(&peer) {
            continue;
        }
        // Once, not for every message: each capability is a token on the server, and it keeps
        // only 256 for a mailbox. Without room for one more nobody could be added.
        let _ = ensure_intro_sent(session, intro_sent, peer, now, vault.as_ref());
        let _ = send_cached_binding_gossip(session, gossip_sent, peer, now, vault.as_ref());
    }
}

fn refresh_group_members(session: &mut HomeSession<HttpHome>, g: &Group) -> Result<(), FfiError> {
    let ids = g.member_identity_ids();
    block_on(session.refresh_mls_identities(&ids, now_unix()))?;
    Ok(())
}

/// Best-effort upkeep. Whatever fails is tried again on a later poll.
fn idle_maintenance(inner: &mut Inner) -> Vec<DisplayRow> {
    let now = now_unix();
    let (newly, revoked, group_ids) = {
        let Inner {
            state,
            groups,
            group_discovery_at,
            revoked_members,
            ..
        } = &mut *inner;
        let Some(ClientState::Registered(session)) = state else {
            return Vec::new();
        };
        let own = session.identity_id();
        let _ = block_on(session.maintain_home(now));
        let newly: Vec<_> = block_on(session.refresh_idle_discovery(now));

        let extras: Vec<_> = groups
            .iter()
            .flat_map(|g| g.mls.member_identity_ids())
            .filter(|id| *id != own && !session.contacts.contains_key(id))
            .collect();
        for id in extras {
            let stale = group_discovery_at
                .get(&id)
                .map(|t| now.saturating_sub(*t) >= DISCOVERY_REFRESH_SECS)
                .unwrap_or(true);
            if !stale {
                continue;
            }
            // #3 mitigation: discovery responses are not cryptographically bound
            // to the queried identity, so a malicious home can forge a "revoked"
            // answer for a non-contact group member. Acting on it would let the
            // home make honest clients evict any member and freeze the group's
            // fan-out. We no longer evict a non-contact on an unverifiable
            // revocation; only the pin-verified contact revocations gathered
            // below (revoked_contact_ids + refresh_idle_discovery) are acted on.
            // A verifiable revocation binding for non-contacts is tracked
            // separately via `revoked_members`.
            group_discovery_at.insert(id, now);
        }
        let mut revoked = session.revoked_contact_ids();
        revoked.extend(newly.iter().chain(revoked_members.iter()).copied());
        revoked.sort();
        revoked.dedup();
        let group_ids: Vec<_> = groups.iter().map(|g| g.host.group_id).collect();
        (newly, revoked, group_ids)
    };

    for group_id in group_ids {
        let _ = maintain_group(inner, &group_id, &revoked);
    }
    // A home that was down when we left it may be back, with mail.
    let mut rows = read_left_mail(inner).unwrap_or_default();
    rows.extend(newly.iter().map(|id| {
        push_control(
            &mut inner.inbox,
            &mut inner.next_seq,
            ids::to_hex(id),
            0,
            now,
            "revoked",
            String::new(),
            0,
            false,
        )
    }));
    rows
}

fn maintain_group(
    inner: &mut Inner,
    group_id: &[u8; KEY_LEN],
    revoked: &[ids::IdentityId],
) -> Result<(), FfiError> {
    advance_change(inner, group_id)?;
    for id in revoked {
        let (_, g) = group_parts(inner, group_id)?;
        let Some(credential_id) = g.mls.credential_id_for_identity(id) else {
            continue;
        };
        if credential_id == g.mls.credential_id() {
            continue;
        }
        if g.outbox.change.is_some() || now_unix() < g.refusal.retry_at {
            break;
        }
        start_change(inner, group_id, GroupOp::Remove { credential_id })?;
        await_change(inner, group_id);
    }
    update_if_due(inner, group_id)
}

fn turn_config(inner: &Inner) -> Result<TurnConfig, FfiError> {
    match inner.state.as_ref() {
        Some(ClientState::Registered(session)) => {
            Ok(block_on(session.issue_turn()).unwrap_or_else(|_| TurnConfig::from_env()))
        }
        _ => Ok(TurnConfig::from_env()),
    }
}

fn call_cbr(inner: &Inner) -> bool {
    matches!(
        inner.state.as_ref(),
        Some(ClientState::Registered(session))
            if matches!(session.privacy, PrivacyMode::Private | PrivacyMode::High)
    )
}

fn join_request_uri(
    group_id: [u8; KEY_LEN],
    pending_id: [u8; KEY_LEN],
    key_package: &[u8],
    signing_pk: [u8; KEY_LEN],
    cap: [u8; KEY_LEN],
    hpke: [u8; KEY_LEN],
    credential_id: [u8; KEY_LEN],
    nonce: [u8; KEY_LEN],
    proof: Option<&InviteeProof>,
    invitee_binding: Option<[u8; KEY_LEN]>,
) -> String {
    let mut pairs = vec![
        (0, Value::Bytes(group_id.to_vec())),
        (1, Value::Bytes(pending_id.to_vec())),
        (2, Value::Bytes(key_package.to_vec())),
        (3, Value::Bytes(signing_pk.to_vec())),
        (4, Value::Bytes(cap.to_vec())),
        (5, Value::Bytes(hpke.to_vec())),
        (6, Value::Bytes(credential_id.to_vec())),
        (7, Value::Bytes(nonce.to_vec())),
    ];
    if let Some(p) = proof {
        pairs.push((8, Value::Bytes(p.encode())));
    }
    if let Some(b) = invitee_binding {
        pairs.push((9, Value::Bytes(b.to_vec())));
    }
    let bytes = cbor::encode(&Value::Map(pairs));
    format!("{JOIN_REQUEST_PREFIX}{}", ids::to_hex(&bytes))
}

struct JoinRequest {
    group_id: [u8; KEY_LEN],
    pending_id: [u8; KEY_LEN],
    key_package: Vec<u8>,
    signing_pk: [u8; KEY_LEN],
    cap: [u8; KEY_LEN],
    hpke: [u8; KEY_LEN],
    credential_id: [u8; KEY_LEN],
    nonce: [u8; KEY_LEN],
    proof: Option<InviteeProof>,
    invitee_binding: Option<[u8; KEY_LEN]>,
}

fn parse_join_request(uri: &str) -> Result<JoinRequest, FfiError> {
    let hex = uri
        .strip_prefix(JOIN_REQUEST_PREFIX)
        .ok_or_else(|| FfiError::Core("join request must start with nemo-j:1:".into()))?;
    let Value::Map(m) = cbor::decode(&ids::from_hex(hex)?)? else {
        return Err(FfiError::Core("join request".into()));
    };
    let read = |k: u64| -> Result<[u8; KEY_LEN], FfiError> {
        Ok(ids::copy_fixed(cbor::expect_bytes(cbor::map_get(&m, k)?)?)?)
    };
    let nonce = match cbor::map_get_opt(&m, 7) {
        Some(v) => ids::copy_fixed(cbor::expect_bytes(v)?)?,
        None => [0u8; KEY_LEN],
    };
    let proof = match cbor::map_get_opt(&m, 8) {
        Some(v) => Some(InviteeProof::decode(cbor::expect_bytes(v)?)?),
        None => None,
    };
    let invitee_binding = match cbor::map_get_opt(&m, 9) {
        Some(v) => Some(ids::copy_fixed(cbor::expect_bytes(v)?)?),
        None => None,
    };
    Ok(JoinRequest {
        group_id: read(0)?,
        pending_id: read(1)?,
        key_package: cbor::expect_bytes(cbor::map_get(&m, 2)?)?.to_vec(),
        signing_pk: read(3)?,
        cap: read(4)?,
        hpke: read(5)?,
        credential_id: read(6)?,
        nonce,
        proof,
        invitee_binding,
    })
}

fn parse_group_invite(uri: &str) -> Result<GroupInvite, FfiError> {
    let hex = uri
        .strip_prefix(GROUP_INVITE_PREFIX)
        .ok_or_else(|| FfiError::Core("group invite must start with nemo-g:1:".into()))?;
    Ok(GroupInvite::decode(&ids::from_hex(hex)?)?)
}

impl Inner {
    fn install(&self) -> Result<&Installation, FfiError> {
        match self.state.as_ref() {
            Some(ClientState::Local(install)) => Ok(install),
            Some(ClientState::Registered(session)) => Ok(&session.install),
            None => Err(FfiError::Core("busy".into())),
        }
    }

    fn registered(&mut self) -> Result<&mut HomeSession<HttpHome>, FfiError> {
        match self.state.as_mut() {
            Some(ClientState::Registered(session)) => Ok(session),
            Some(ClientState::Local(_)) => Err(CoreError::NotRegistered.into()),
            None => Err(FfiError::Core("busy".into())),
        }
    }
}

impl NemoClient {
    fn set_audio_call(&self, call: &Arc<Call>) {
        if let Ok(mut slot) = self.audio.lock() {
            *slot = Arc::downgrade(call);
        }
    }

    fn audio_call(&self) -> Result<Option<Arc<Call>>, FfiError> {
        let slot = self.audio.lock().map_err(|_| lock_err())?;
        Ok(slot.upgrade().filter(|call| !call.is_closed()))
    }

    /// Collect waiting mail before moving to `new_base`: the old home deletes
    /// the mailbox as soon as it learns about the move.
    fn drain_mailbox_before_move(&self, new_base: &str) -> Result<(), FfiError> {
        let mut failures = 0;
        // A dead home may be the very reason for the move.
        while failures < 2 {
            let mut inner = self.inner.lock().map_err(|_| lock_err())?;
            let before = match inner.state.as_ref() {
                Some(ClientState::Registered(s))
                    if s.home_base.trim_end_matches('/') != new_base.trim_end_matches('/') =>
                {
                    s.cursor
                }
                _ => return Ok(()),
            };
            match fetch_mailbox_rows(&mut inner) {
                Ok((rows, drained)) => {
                    inner.fresh.extend(rows);
                    if drained {
                        return Ok(());
                    }
                    failures = 0;
                }
                Err(_) => failures += 1,
            }
            let stuck = inner.registered()?.cursor == before;
            drop(inner);
            if stuck {
                // A message that waits for another one. It is given up after
                // `MAILBOX_MLS_RETRIES`, so that the mail behind it is not lost.
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
        Ok(())
    }
}

/// Whether this passphrase unlocks the vault, for a shell that is connected already. A second
/// [`NemoClient`] would publish prekeys that the first one overwrites in the vault.
#[uniffi::export]
pub fn check_passphrase(
    dir: String,
    passphrase: String,
    device_secret: Vec<u8>,
) -> Result<(), FfiError> {
    let injected = (!device_secret.is_empty()).then_some(device_secret);
    Vault::open_bound(&dir, &passphrase, injected.as_deref())?;
    Ok(())
}

#[uniffi::export]
impl NemoClient {
    #[uniffi::constructor]
    pub fn create() -> Result<Arc<Self>, FfiError> {
        let (install, export) = Installation::create()?;
        Ok(Arc::new(Self {
            inner: Arc::new(Mutex::new(empty_inner(
                Some(ClientState::Local(install)),
                None,
                Some(export.mnemonic),
            ))),
            audio: Mutex::default(),
            filming: Mutex::default(),
        }))
    }

    /// Create an identity and lock it in `dir` (ADR-0034).
    ///
    /// `device_secret` is the Keystore-unwrapped 32-byte bind on Android. Empty
    /// means `nemo-core` loads the OS bind (desktop).
    #[uniffi::constructor]
    pub fn create_at(
        dir: String,
        passphrase: String,
        device_secret: Vec<u8>,
    ) -> Result<Arc<Self>, FfiError> {
        let (install, export) = Installation::create()?;
        let injected = if device_secret.is_empty() {
            None
        } else {
            Some(device_secret)
        };
        let vault = Vault::create_bound(&dir, &passphrase, &install, injected.as_deref())?;
        Ok(Arc::new(Self {
            inner: Arc::new(Mutex::new(empty_inner(
                Some(ClientState::Local(install)),
                Some(vault),
                Some(export.mnemonic),
            ))),
            audio: Mutex::default(),
            filming: Mutex::default(),
        }))
    }

    #[uniffi::constructor]
    pub fn open_at(
        dir: String,
        passphrase: String,
        device_secret: Vec<u8>,
    ) -> Result<Arc<Self>, FfiError> {
        let injected = if device_secret.is_empty() {
            None
        } else {
            Some(device_secret)
        };
        let (vault, install) = Vault::open_bound(&dir, &passphrase, injected.as_deref())?;
        let (state, groups) = match vault.load_home()? {
            Some(home) if !home.home_base.is_empty() => {
                let hosts = home.groups.clone();
                let groups = load_live_groups(&vault, &install, &hosts);
                let transport = HttpHome::new(home.home_base.clone())?;
                (
                    ClientState::Registered(HomeSession::resume(transport, install, home)),
                    groups,
                )
            }
            _ => (ClientState::Local(install), Vec::new()),
        };
        let mut inner = empty_inner(Some(state), Some(vault), None);
        inner.groups = groups;
        if let Ok((nicks, timers, gnames)) = inner.vault.as_ref().unwrap().load_display() {
            inner.nicknames = nicks;
            inner.disappear = timers;
            for g in inner.groups.iter_mut() {
                if let Some(name) = gnames.get(&ids::to_hex(&g.host.group_id)) {
                    g.nickname = name.clone();
                }
            }
        }
        if let Ok((rows, seqs, acked, read, group_read)) =
            inner.vault.as_ref().unwrap().load_inbox()
        {
            inner.inbox = rows.into_iter().map(from_inbox_row).collect();
            // Migrate legacy soft-delete tombstones to hard-delete.
            drop_legacy_tombstones(&mut inner.inbox);
            inner.next_seq = seqs;
            inner.acked = acked;
            inner.read = read;
            inner.group_read = group_read;
        }
        inner.files = inner
            .vault
            .as_ref()
            .and_then(|v| v.load_pending_files().ok())
            .unwrap_or_default();
        inner.joining = inner
            .vault
            .as_ref()
            .and_then(|v| v.load_joining().ok())
            .unwrap_or_default();
        let invites = inner
            .vault
            .as_ref()
            .and_then(|v| v.load_invites().ok())
            .unwrap_or_default();
        for inv in invites {
            inner.minted.insert(inv.nonce, inv);
        }
        let pending_rows = match (inner.vault.as_ref(), inner.state.as_ref()) {
            (Some(vault), Some(ClientState::Registered(session))) => {
                vault.load_pending(&session.install).unwrap_or_default()
            }
            (Some(vault), Some(ClientState::Local(install))) => {
                vault.load_pending(install).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        for (gid, pending, host) in pending_rows {
            let key = (gid, pending.credential_id);
            inner.pending.insert(key, PendingEntry { pending, host });
        }
        if !expire_rows(&mut inner).is_empty() {
            persist(&inner)?;
        }
        // Small synchronous stock so contact adds work immediately; the
        // remainder tops up in the background without blocking unlock.
        let _ = restock(&mut inner, SYNC_PREKEY_STOCK);
        let client = Arc::new(Self {
            inner: Arc::new(Mutex::new(inner)),
            audio: Mutex::default(),
            filming: Mutex::default(),
        });
        spawn_restock(Arc::clone(&client.inner));
        Ok(client)
    }

    pub fn identity_id_hex(&self) -> Result<String, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(ids::to_hex(&inner.install()?.identity_id()))
    }

    pub fn fingerprint(&self) -> Result<String, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner.install()?.fingerprint())
    }

    /// The safety number for a stored contact, computed from the revocation key
    /// pinned for them, so comparing it out of band authenticates that key
    /// (CARD-1). It matches the contact's own `fingerprint()` only when the
    /// pinned revocation key is genuine.
    pub fn contact_fingerprint(&self, peer_id_hex: String) -> Result<String, FfiError> {
        let peer = parse_identity_id(&peer_id_hex)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let session = inner.registered()?;
        let contact = session
            .contacts
            .get(&peer)
            .ok_or(CoreError::UnknownContact)?;
        Ok(nemo_wire::fingerprint(
            &peer,
            &contact.pin.revocation_public_key,
        ))
    }

    pub fn set_privacy_mode(&self, mode: String) -> Result<(), FfiError> {
        let parsed = match mode.to_ascii_lowercase().as_str() {
            "normal" => PrivacyMode::Normal,
            "private" => PrivacyMode::Private,
            "high" => PrivacyMode::High,
            "maximum" => PrivacyMode::Maximum,
            _ => return Err(FfiError::Core("privacy mode".into())),
        };
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        inner.registered()?.set_privacy(parsed)?;
        // M-2: High and Maximum must not expose the real IP; a call already in
        // progress keeps media flowing over (non-Tor) TURN until it is torn down,
        // so end it on the switch rather than leaving it live.
        if matches!(parsed, PrivacyMode::High | PrivacyMode::Maximum) && inner.live_call.is_some() {
            let _ = end_active_call(&mut inner, now_unix());
        }
        if parsed == PrivacyMode::Maximum {
            inner.pending_invites.clear();
        }
        persist(&inner)?;
        Ok(())
    }

    pub fn privacy_mode(&self) -> Result<String, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        let mode = match inner.state.as_ref() {
            Some(ClientState::Registered(session)) => session.privacy,
            Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
            None => return Err(FfiError::Core("busy".into())),
        };
        Ok(match mode {
            PrivacyMode::Normal => "normal".into(),
            PrivacyMode::Private => "private".into(),
            PrivacyMode::High => "high".into(),
            PrivacyMode::Maximum => "maximum".into(),
        })
    }

    /// The home server this account is registered on.
    pub fn home_url(&self) -> Result<String, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        match inner.state.as_ref() {
            Some(ClientState::Registered(session)) => Ok(session.home_base.clone()),
            Some(ClientState::Local(_)) => Err(CoreError::NotRegistered.into()),
            None => Err(FfiError::Core("busy".into())),
        }
    }

    /// Shown once at identity creation. Never stored in the vault.
    pub fn take_revocation_mnemonic(&self) -> Result<Option<String>, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner.revocation_mnemonic.take())
    }

    pub fn save(&self) -> Result<(), FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        if inner.vault.is_none() {
            return Err(CoreError::VaultDetached.into());
        }
        persist(&inner)
    }

    pub fn register(&self, home_https_base: String) -> Result<(), FfiError> {
        // A refused address must fail before the state is taken below.
        let transport = HttpHome::new(&home_https_base)?;
        self.drain_mailbox_before_move(&home_https_base)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        match inner.state.take() {
            Some(ClientState::Local(install)) => {
                match block_on(async {
                    let (mut session, _) = HomeSession::register(transport, install, now).await?;
                    session.set_home_base(&home_https_base);
                    Ok::<_, CoreError>(session)
                }) {
                    Ok(session) => {
                        inner.state = Some(ClientState::Registered(session));
                        persist(&inner)?;
                        // Small synchronous stock so contact adds work
                        // immediately; the rest follows in the background. The
                        // mailbox exists by now, so a dropped connection here
                        // must not undo it.
                        let _ = restock(&mut inner, SYNC_PREKEY_STOCK);
                        spawn_restock(Arc::clone(&self.inner));
                        Ok(())
                    }
                    Err(err) => {
                        // A failed first connect must leave the unregistered
                        // identity in place (reloaded from the attached vault)
                        // so the address can be fixed and register retried.
                        // Leaving state=None bricks every later call into "busy".
                        inner.state = inner
                            .vault
                            .as_ref()
                            .and_then(|v| v.load_installation().ok())
                            .map(ClientState::Local);
                        Err(err.into())
                    }
                }
            }
            Some(ClientState::Registered(mut session)) => {
                let new_base = home_https_base.trim_end_matches('/');
                if !session.home_base.is_empty()
                    && session.home_base.trim_end_matches('/') == new_base
                {
                    inner.state = Some(ClientState::Registered(session));
                    return Err(CoreError::AlreadyRegistered.into());
                }
                match block_on(session.rehome(transport, &home_https_base, now)) {
                    Ok(_) => {
                        // The move itself is done: save it before the slower
                        // round of telling contacts.
                        inner.intro_sent.clear();
                        for live in inner.groups.iter_mut() {
                            if let Some(h) = session
                                .groups
                                .iter()
                                .find(|g| g.group_id == live.host.group_id)
                            {
                                live.host = h.clone();
                            }
                        }
                        inner.state = Some(ClientState::Registered(session));
                        inner.mailbox_retries.clear();
                        persist(&inner)?;
                        // What came in while we moved.
                        let rows = read_left_mail(&mut inner)?;
                        inner.fresh.extend(rows);
                        let _ = restock(&mut inner, SYNC_PREKEY_STOCK);
                        {
                            let Inner {
                                state,
                                intro_sent,
                                gossip_sent,
                                vault,
                                ..
                            } = &mut *inner;
                            if let Some(ClientState::Registered(session)) = state {
                                let peers: Vec<_> = session.contacts.keys().copied().collect();
                                for peer in peers {
                                    // One that fails goes out with the next message.
                                    let _ = ensure_intro_sent(session, intro_sent, peer, now, vault.as_ref());
                                    let _ =
                                        send_cached_binding_gossip(session, gossip_sent, peer, now, vault.as_ref());
                                }
                            }
                        }
                        persist(&inner)?;
                        spawn_restock(Arc::clone(&self.inner));
                        Ok(())
                    }
                    Err(err) => {
                        inner.state = Some(ClientState::Registered(session));
                        Err(err.into())
                    }
                }
            }
            None => Err(FfiError::Core("busy".into())),
        }
    }

    pub fn mint_share_uri(&self) -> Result<String, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let session = inner.registered()?;
        let card = block_on(session.mint_share_card(now_unix()))?;
        let cap = block_on(session.mint_contact())?;
        persist(&inner)?;
        Ok(format!("{}#{}", card.to_uri()?, ids::to_hex(&cap)))
    }

    pub fn add_contact(&self, card_or_uri: String, nickname: String) -> Result<String, FfiError> {
        let card = parse_card(&card_or_uri)?;
        let cap = parse_delivery_cap(&card_or_uri, &card)?;
        let peer = ids::to_hex(&card.identity_id());
        let peer_id = card.identity_id();
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        {
            let Inner {
                state, intro_sent, vault, ..
            } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.add_contact(&card, cap, now))?;
            let _ = ensure_intro_sent(session, intro_sent, peer_id, now, vault.as_ref());
        }
        if !nickname.is_empty() {
            inner.nicknames.insert(peer.clone(), nickname);
        }
        persist(&inner)?;
        Ok(peer)
    }

    pub fn preview_contact(&self, card_or_uri: String) -> Result<ContactPreview, FfiError> {
        let card = parse_card(&card_or_uri)?;
        Ok(ContactPreview {
            identity_id_hex: ids::to_hex(&card.identity_id()),
            fingerprint: nemo_wire::fingerprint(&card.identity_id(), &card.revocation_public_key),
        })
    }

    pub fn send_text(&self, peer_id_hex: String, text: String) -> Result<DisplayRow, FfiError> {
        self.send_text_with_reply(peer_id_hex, text, 0)
    }

    pub fn send_text_with_reply(
        &self,
        peer_id_hex: String,
        text: String,
        reply_to: u64,
    ) -> Result<DisplayRow, FfiError> {
        let peer = parse_identity_id(&peer_id_hex)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        let seq = bump_seq(&mut inner.next_seq, &peer_id_hex);
        let reply_opt = if reply_to == 0 { None } else { Some(reply_to) };
        let ptext = encode(
            &AppMessage {
                header: AppHeader {
                    conv_seq: seq,
                    sent_at: now,
                    reply_to: reply_opt,
                },
                body: AppBody::Text { text: text.clone() },
            },
        )?;
        let ttl = ttl_for(&inner.disappear, &peer_id_hex);
        // Advance the ratchet and build the envelope, but do not post it yet.
        let outer = {
            let Inner { state, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.prepare_send(&peer, ttl, &ptext, now))?
        };
        // Persist the advanced ratchet before the ciphertext leaves the device,
        // so a crash between posting and persisting can never re-use a ratchet
        // step (message-key / nonce reuse).
        persist(&inner)?;
        {
            let session = match &mut inner.state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.post_envelope(&outer))?;
        }
        let row = DisplayRow {
            conv_id: peer_id_hex,
            conv_seq: seq,
            text,
            sent_at: now,
            file_name: String::new(),
            file_mime: String::new(),
            file_bytes: Vec::new(),
            fetch_token: String::new(),
            kind: String::new(),
            emoji: String::new(),
            target: 0,
            hidden: false,
            displayed_at: now,
            outgoing: true,
            sender_id: String::new(),
            sender_name: String::new(),
            reply_to,
        };
        inner.inbox.push(row.clone());
        persist(&inner)?;
        introduce(&mut inner, peer, now);
        Ok(row)
    }

    pub fn fetch_now(&self) -> Result<Vec<DisplayRow>, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let (mut rows, drained) = fetch_mailbox_rows(&mut inner)?;
        if drained {
            discard_untracked_commits(&mut inner);
        }
        rows.extend(retry_group_files(&mut inner));
        rows.extend(idle_maintenance(&mut inner));
        persist(&inner)?;
        let mut fresh = std::mem::take(&mut inner.fresh);
        fresh.extend(rows);
        Ok(fresh)
    }

    pub fn create_group(&self, nickname: String) -> Result<String, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let group_id = {
            let Inner { state, groups, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            let mls = session.install.create_group()?;
            let cap = block_on(session.mint_contact())?;
            let host = block_on(session.create_group(mls.group_signing_public(), cap))?;
            session.remember_group(host.clone());
            let id = ids::to_hex(&host.group_id);
            groups.push(LiveGroup {
                host,
                mls,
                nickname,
                outbox: GroupOutbox::default(),
                refusal: Refusal::default(),
            });
            id
        };
        persist(&inner)?;
        Ok(group_id)
    }

    pub fn mint_group_invite(&self, group_id_hex: String) -> Result<String, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let uri = mint_invite(&mut inner, group_id_hex, None)?;
        persist(&inner)?;
        Ok(uri)
    }

    pub fn mint_bound_group_invite(
        &self,
        group_id_hex: String,
        identity_id_hex: String,
    ) -> Result<String, FfiError> {
        let id = parse_identity_id(&identity_id_hex)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let uri = mint_invite(&mut inner, group_id_hex, Some(id))?;
        persist(&inner)?;
        Ok(uri)
    }

    pub fn accept_group_invite(&self, invite_uri: String) -> Result<String, FfiError> {
        let invite = parse_group_invite(&invite_uri)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let uri = {
            let Inner { state, pending, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            // First what may fail: an invite can be accepted only once.
            let cap = block_on(session.mint_contact())?;
            let acc = block_on(session.accept_invite(invite.group_id, invite.nonce))?;
            let pending_join = session.install.prepare_join(acc.cred.credential_id)?;
            let hpke = session.hpke_public();
            let signing_pk = pending_join.group_signing_public();
            // Always prove control of our identity key, bound to this group and
            // pending slot, so the admitter can reject an impersonated credential
            // even for unbound invites.
            let proof = Some(
                session
                    .install
                    .sign_invitee_proof(invite.group_id, acc.pending_id)?,
            );
            let uri = join_request_uri(
                invite.group_id,
                acc.pending_id,
                &pending_join.key_package,
                signing_pk,
                cap,
                hpke,
                acc.cred.credential_id,
                invite.nonce,
                proof.as_ref(),
                acc.invitee_binding,
            );
            pending.insert(
                (invite.group_id, pending_join.credential_id),
                PendingEntry {
                    pending: pending_join,
                    host: acc,
                },
            );
            uri
        };
        persist(&inner)?;
        Ok(uri)
    }

    pub fn admit_join(&self, join_request_uri: String) -> Result<String, FfiError> {
        let req = parse_join_request(&join_request_uri)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        finish_change(&mut inner, &req.group_id)?;
        let (session, g) = group_parts(&mut inner, &req.group_id)?;
        let invitee_pk =
            Group::key_package_identity_pk(session.install.mls_provider(), &req.key_package)?;
        let invitee_id = nemo_wire::identity_id(&invitee_pk);
        // Someone who was invited twice sends two requests. An identity is one
        // installation (ADR-0003), so a member never needs a second leaf.
        if let Some(present) = g.mls.credential_id_for_identity(&invitee_id) {
            persist(&inner)?;
            return Ok(ids::to_hex(&present));
        }
        let credential_id = {
            let Inner {
                state,
                groups,
                minted,
                ..
            } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.check_discovery_not_revoked(invitee_id, now_unix()))?;
            let host_cred = groups
                .iter()
                .find(|g| g.host.group_id == req.group_id)
                .ok_or_else(|| FfiError::Core("unknown group".into()))?
                .host
                .cred;
            let looked = block_on(session.lookup_pending(
                req.group_id,
                &host_cred,
                req.pending_id,
            ))?;
            if looked.credential_id != req.credential_id {
                return Err(CoreError::CredentialIdMismatch.into());
            }
            // Every join must prove control of the identity key carried in the
            // KeyPackage credential, bound to this group and pending slot. Without
            // this an *unbound* invite would let a joiner put anyone's identity in
            // the credential and have their group messages attributed to that
            // victim (impersonation). Bound invites additionally tie the proof to
            // the specific invitee via the salt.
            let vk = VerifyingKey::from_bytes(&invitee_pk)
                .map_err(|_| FfiError::Core("invitee key".into()))?;
            let proof = req.proof.as_ref().ok_or(CoreError::MissingInviteeProof)?;
            if proof.group_id != req.group_id || proof.pending_id != req.pending_id {
                return Err(CoreError::MissingInviteeProof.into());
            }
            proof.verify(&vk)?;
            if let Some(want) = looked.invitee_binding {
                let salt = looked.salt.ok_or(CoreError::BoundInvite)?;
                if invitee_binding(&invitee_pk, &salt) != want {
                    return Err(CoreError::BoundInvite.into());
                }
            }
            let _ = (minted, req.nonce, req.invitee_binding);
            looked.credential_id
        };
        {
            let (session, g) = group_parts(&mut inner, &req.group_id)?;
            // A key package that cannot be added must fail before the host
            // lets the member in.
            let provider = session.install.mls_provider();
            g.mls.admit(provider, &req.key_package, credential_id)?;
            g.mls.discard_pending(provider)?;
            let admit = g.mls.sign_admit(req.group_id, req.pending_id)?;
            block_on(session.admit(
                req.group_id,
                &g.host.cred,
                &admit,
                req.signing_pk,
                req.cap,
                req.hpke,
            ))?;
        }
        // The member is in. If the Commit does not get through now, it is
        // repeated in the background, and the Welcome follows it.
        let started = start_change(
            &mut inner,
            &req.group_id,
            GroupOp::Add {
                key_package: req.key_package.clone(),
                credential_id,
                hpke: req.hpke,
                cap: req.cap,
            },
        );
        if started.is_err() && !change_under_way(&mut inner, &req.group_id) {
            started?;
        }
        await_change(&mut inner, &req.group_id);
        {
            let Inner {
                state,
                groups,
                next_seq,
                disappear,
                vault,
                ..
            } = &mut *inner;
            let Some(ClientState::Registered(session)) = state else {
                return Err(CoreError::NotRegistered.into());
            };
            // Sync the group display name to the joiner over 1:1
            // (best-effort, silent on receipt). Strangers without a
            // contact entry are skipped by `send_to`.
            let peer_hex = ids::to_hex(&invitee_id);
            let name = groups
                .iter()
                .find(|x| x.host.group_id == req.group_id)
                .map(|x| x.nickname.clone())
                .unwrap_or_default();
            if !name.is_empty() {
                let seq = bump_seq(next_seq, &peer_hex);
                let ttl = ttl_for(disappear, &peer_hex);
                let msg = AppMessage {
                    header: AppHeader {
                        conv_seq: seq,
                        sent_at: now_unix(),
                        reply_to: None,
                    },
                    body: AppBody::GroupName {
                        group_id: req.group_id,
                        name,
                    },
                };
                if let Ok(ptext) = encode(&msg) {
                    let _ = send_to_safe(session, &invitee_id, ttl, &ptext, now_unix(), vault.as_ref());
                }
            }
        }
        persist(&inner)?;
        Ok(ids::to_hex(&req.credential_id))
    }

    pub fn send_group_text(
        &self,
        group_id_hex: String,
        text: String,
    ) -> Result<DisplayRow, FfiError> {
        self.send_group_text_with_reply(group_id_hex, text, 0)
    }

    pub fn send_group_text_with_reply(
        &self,
        group_id_hex: String,
        text: String,
        reply_to: u64,
    ) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        prepare_group_send(&mut inner, &group_id_hex)?;
        let now = now_unix();
        let (row, group_id, host_cred, body) = {
            let seq = bump_seq(&mut inner.next_seq, &group_id_hex);
            let reply_opt = if reply_to == 0 { None } else { Some(reply_to) };
            let ptext = encode(&AppMessage {
                header: AppHeader {
                    conv_seq: seq,
                    sent_at: now,
                    reply_to: reply_opt,
                },
                body: AppBody::Text { text: text.clone() },
            })?;
            let Inner { state, groups, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            let g = find_group_mut(groups, &group_id_hex)?;
            // Advance the MLS ratchet; post only after persisting (below).
            let body = g.mls.encrypt(session.install.mls_provider(), &ptext)?;
            let group_id = g.host.group_id;
            let host_cred = g.host.cred;
            let row = DisplayRow {
                conv_id: group_id_hex,
                conv_seq: seq,
                text,
                sent_at: now,
                file_name: String::new(),
                file_mime: String::new(),
                file_bytes: Vec::new(),
                fetch_token: String::new(),
                kind: String::new(),
                emoji: String::new(),
                target: 0,
                hidden: false,
                displayed_at: now,
                outgoing: true,
                sender_id: String::new(),
                sender_name: String::new(),
            reply_to,
            };
            (row, group_id, host_cred, body)
        };
        // Persist the advanced MLS ratchet before the ciphertext leaves the
        // device so a crash can never re-use an MLS generation (nonce reuse).
        persist(&inner)?;
        {
            let Inner { state, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.group_append(group_id, &host_cred, MessageType::MlsApp, body))?;
        }
        inner.inbox.push(row.clone());
        persist(&inner)?;
        Ok(row)
    }

    pub fn remove_group_member(
        &self,
        group_id_hex: String,
        credential_id_hex: String,
    ) -> Result<(), FfiError> {
        let group_id = parse_identity_id(&group_id_hex)?;
        let op = GroupOp::Remove {
            credential_id: parse_identity_id(&credential_id_hex)?,
        };
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        await_change(&mut inner, &group_id);
        let (_, g) = group_parts(&mut inner, &group_id)?;
        match g.outbox.change.as_mut() {
            // Asked again while the first request is unconfirmed: send it now.
            Some(change) if change.op == op => {
                change.retry_at = 0;
                advance_change(&mut inner, &group_id)?;
            }
            Some(_) => return Err(CoreError::PendingCommit.into()),
            None => start_change(&mut inner, &group_id, op)?,
        }
        await_change(&mut inner, &group_id);
        persist(&inner)?;
        Ok(())
    }

    pub fn send_file(
        &self,
        peer_id_hex: String,
        name: String,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<DisplayRow, FfiError> {
        self.send_file_with_reply(peer_id_hex, name, mime, bytes, 0)
    }

    pub fn send_file_with_reply(
        &self,
        peer_id_hex: String,
        name: String,
        mime: String,
        bytes: Vec<u8>,
        reply_to: u64,
    ) -> Result<DisplayRow, FfiError> {
        let peer = parse_identity_id(&peer_id_hex)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        let seq = bump_seq(&mut inner.next_seq, &peer_id_hex);
        let meta = FileMeta {
            name: name.clone(),
            mime: mime.clone(),
            size: bytes.len() as u64,
        };
        let reply_opt = if reply_to == 0 { None } else { Some(reply_to) };
        let ptext = encode(&AppMessage {
            header: AppHeader {
                conv_seq: seq,
                sent_at: now,
                reply_to: reply_opt,
            },
            body: AppBody::Attachment {
                enc_file: bytes.clone(),
                meta: meta.clone(),
                fetch_token: None,
            },
        })?;
        {
            let Inner { state, vault, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            send_attachment_safe(session, &peer, TtlBucket::DEFAULT, &ptext, now, vault.as_ref())?;
        }
        let Inner {
            inbox, next_seq, ..
        } = &mut *inner;
        let row = push_file(
            inbox,
            next_seq,
            peer_id_hex,
            seq,
            now,
            meta,
            bytes,
            String::new(),
            reply_to,
            true,
            Sender::default(),
        );
        persist(&inner)?;
        introduce(&mut inner, peer, now);
        Ok(row)
    }

    pub fn send_group_file(
        &self,
        group_id_hex: String,
        name: String,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<DisplayRow, FfiError> {
        self.send_group_file_with_reply(group_id_hex, name, mime, bytes, 0)
    }

    pub fn send_group_file_with_reply(
        &self,
        group_id_hex: String,
        name: String,
        mime: String,
        bytes: Vec<u8>,
        reply_to: u64,
    ) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        prepare_group_send(&mut inner, &group_id_hex)?;
        let now = now_unix();
        let token = mailbox::random_token();
        let (key, bucket, blob) = seal_group_file(&bytes)?;
        let meta = FileMeta {
            name: name.clone(),
            mime: mime.clone(),
            size: bytes.len() as u64,
        };
        let (row, mls_group_id, mls_host_cred, mls_body) = {
            let seq = bump_seq(&mut inner.next_seq, &group_id_hex);
            let Inner { state, groups, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            let g = find_group_mut(groups, &group_id_hex)?;
            let reserve = AttachmentReserve {
                fetch_token: token,
                size_bucket: bucket,
                ttl_bucket: TtlBucket::DEFAULT,
            };
            block_on(session.group_append(
                g.host.group_id,
                &g.host.cred,
                MessageType::AttachmentReserve,
                reserve.encode(),
            ))?;
            block_on(session.upload_file(g.host.group_id, &g.host.cred, token, blob))?;
            let reply_opt = if reply_to == 0 { None } else { Some(reply_to) };
            let ptext = encode(&AppMessage {
                header: AppHeader {
                    conv_seq: seq,
                    sent_at: now,
                    reply_to: reply_opt,
                },
                body: AppBody::Attachment {
                    enc_file: key,
                    meta: meta.clone(),
                    fetch_token: Some(token),
                },
            })?;
            // Advance the MLS ratchet; post only after persisting (below).
            let body = g.mls.encrypt(session.install.mls_provider(), &ptext)?;
            let row = DisplayRow {
                conv_id: group_id_hex,
                conv_seq: seq,
                text: name.clone(),
                sent_at: now,
                file_name: name,
                file_mime: mime,
                file_bytes: bytes,
                fetch_token: ids::to_hex(&token),
                kind: "file".into(),
                emoji: String::new(),
                target: 0,
                hidden: false,
                displayed_at: now,
                outgoing: true,
                sender_id: String::new(),
                sender_name: String::new(),
            reply_to,
            };
            (row, g.host.group_id, g.host.cred, body)
        };
        // Persist the advanced MLS generation before the ciphertext leaves.
        persist(&inner)?;
        {
            let Inner { state, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.group_append(
                mls_group_id,
                &mls_host_cred,
                MessageType::MlsApp,
                mls_body,
            ))?;
        }
        inner.inbox.push(row.clone());
        persist(&inner)?;
        Ok(row)
    }

    pub fn fetch_group_file(
        &self,
        group_id_hex: String,
        token_hex: String,
    ) -> Result<Vec<u8>, FfiError> {
        let gid = parse_identity_id(&group_id_hex)?;
        let token = ids::copy_fixed(&ids::from_hex(&token_hex)?)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let Inner { state, groups, .. } = &mut *inner;
        let session = match state {
            Some(ClientState::Registered(session)) => session,
            Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
            None => return Err(FfiError::Core("busy".into())),
        };
        let cred = groups
            .iter()
            .find(|g| g.host.group_id == gid)
            .ok_or_else(|| FfiError::Core("unknown group".into()))?
            .host
            .cred;
        Ok(block_on(session.fetch_file(gid, &cred, token))?)
    }

    pub fn list_contacts(&self) -> Result<Vec<ContactRow>, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner
            .nicknames
            .iter()
            .map(|(id, nickname)| ContactRow {
                identity_id: id.clone(),
                nickname: nickname.clone(),
            })
            .collect())
    }

    /// Local display name only. Empty clears the nickname (chat falls back to a short id).
    pub fn set_nickname(&self, identity_id_hex: String, nickname: String) -> Result<(), FfiError> {
        let _ = parse_identity_id(&identity_id_hex)?;
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        if nickname.is_empty() {
            inner.nicknames.remove(&identity_id_hex);
        } else {
            inner.nicknames.insert(identity_id_hex, nickname);
        }
        persist(&inner)?;
        Ok(())
    }

    pub fn list_groups(&self) -> Result<Vec<GroupRow>, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner
            .groups
            .iter()
            .map(|g| GroupRow {
                group_id: ids::to_hex(&g.host.group_id),
                nickname: g.nickname.clone(),
                member_count: g.mls.member_count() as u64,
                is_member: g.mls.is_member(),
            })
            .collect())
    }

    pub fn group_member_ids(&self, group_id_hex: String) -> Result<Vec<String>, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        let id = parse_identity_id(&group_id_hex)?;
        let g = inner
            .groups
            .iter()
            .find(|g| g.host.group_id == id)
            .ok_or_else(|| FfiError::Core("unknown group".into()))?;
        Ok(g.mls
            .member_credential_ids()
            .into_iter()
            .map(|c| ids::to_hex(&c))
            .collect())
    }

    /// Current members for the group screen: this installation first, then
    /// named contacts by name, then everybody else.
    pub fn group_members(&self, group_id_hex: String) -> Result<Vec<GroupMember>, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        let id = parse_identity_id(&group_id_hex)?;
        let g = inner
            .groups
            .iter()
            .find(|g| g.host.group_id == id)
            .ok_or_else(|| FfiError::Core("unknown group".into()))?;
        let own = inner.install()?.identity_id();
        let mut members: Vec<GroupMember> = g
            .mls
            .members()
            .into_iter()
            .map(|(identity, credential)| {
                let identity_id = ids::to_hex(&identity);
                GroupMember {
                    name: inner.nicknames.get(&identity_id).cloned().unwrap_or_default(),
                    is_self: identity == own,
                    credential_id: ids::to_hex(&credential),
                    identity_id,
                }
            })
            .collect();
        members.sort_by_cached_key(|m| {
            (
                !m.is_self,
                m.name.is_empty(),
                m.name.to_lowercase(),
                m.identity_id.clone(),
            )
        });
        Ok(members)
    }

    pub fn react(
        &self,
        conv_id: String,
        target: u64,
        emoji: String,
    ) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        // Toggle-off: same emoji from me already present -> remove locally and
        // still transmit (peer toggles off too). Multiple different emojis
        // per user coexist (multi-emoji style).
        let toggled_off =
            take_matching_reaction(&mut inner.inbox, &conv_id, target, &emoji, true, "");
        let seq = bump_seq(&mut inner.next_seq, &conv_id);
        transmit_app(
            &mut inner,
            &conv_id,
            AppBody::Reaction {
                target,
                emoji: emoji.clone(),
            },
            now,
            seq,
        )?;
        if toggled_off {
            persist(&inner)?;
            return Ok(reaction_removed_marker(conv_id, target, emoji, now, true));
        }
        // Store the reaction row locally (own reactions keep outgoing=true).
        let row = DisplayRow {
            conv_id: conv_id.clone(),
            conv_seq: seq,
            text: String::new(),
            sent_at: now,
            file_name: String::new(),
            file_mime: String::new(),
            file_bytes: Vec::new(),
            fetch_token: String::new(),
            kind: "reaction".into(),
            emoji,
            target,
            hidden: false,
            displayed_at: now,
            outgoing: true,
            sender_id: String::new(),
            sender_name: String::new(),
            reply_to: 0,
        };
        inner.inbox.push(row.clone());
        persist(&inner)?;
        Ok(row)
    }

    /// Delete for everyone: hard-remove locally, broadcast `Delete`, return a
    /// transient `removed` marker (never stored, never fetched back).
    ///
    /// `outgoing` and `sender_id` are those of the row: `target` alone can mean two messages.
    pub fn delete_message(
        &self,
        conv_id: String,
        target: u64,
        outgoing: bool,
        sender_id: String,
    ) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        let author = Author::new(&conv_id, outgoing, &sender_id);
        let body = AppBody::Delete {
            target,
            author: Some(match &author {
                Author::Me => inner.install()?.identity_id(),
                Author::Other(id) => parse_identity_id(id)?,
            }),
        };
        remove_target(&mut inner.inbox, &conv_id, target, &author);
        let seq = bump_seq(&mut inner.next_seq, &conv_id);
        // Best-effort broadcast; local removal stands even if offline send fails.
        let res = transmit_app(&mut inner, &conv_id, body, now, seq);
        persist(&inner)?;
        res?;
        Ok(removed_marker(conv_id, target, now, &author))
    }

    /// Delete for me: hard-remove locally only, no network broadcast.
    pub fn delete_message_for_me(
        &self,
        conv_id: String,
        target: u64,
        outgoing: bool,
        sender_id: String,
    ) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        let author = Author::new(&conv_id, outgoing, &sender_id);
        remove_target(&mut inner.inbox, &conv_id, target, &author);
        persist(&inner)?;
        Ok(removed_marker(conv_id, target, now, &author))
    }

    pub fn set_disappear(&self, conv_id: String, seconds: u64) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let now = now_unix();
        let row = send_app(&mut inner, &conv_id, AppBody::Disappear { seconds }, now)?;
        set_timer(&mut inner.disappear, &conv_id, row.conv_seq, seconds);
        persist(&inner)?;
        Ok(row)
    }

    pub fn disappear_secs(&self, conv_id: String) -> Result<u64, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(current_timer(&inner.disappear, &conv_id))
    }

    pub fn expire_now(&self) -> Result<Vec<DisplayRow>, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let mut expired = expire_rows(&mut inner);
        let now = now_unix();
        inner
            .pending_invites
            .retain(|_, invite| invite.expires_at > now);
        // A missed invite has no remote reject/cancel. Release the local call
        // and microphone even if the peer is offline or signaling fails.
        let missed = !inner.call_connected && inner.dial_deadline <= now;
        // The same goes for a call whose connection broke for good.
        if inner
            .live_call
            .as_ref()
            .is_some_and(|call| missed || call.is_closed())
        {
            if let Ok(end) = end_active_call(&mut inner, now) {
                expired.push(end);
            }
        }
        expired.extend(idle_maintenance(&mut inner));
        persist(&inner)?;
        Ok(expired)
    }

    pub fn wait_wakeup(&self) -> Result<(), FfiError> {
        let (home, auth) = {
            let inner = self.inner.lock().map_err(|_| lock_err())?;
            match inner.state.as_ref() {
                Some(ClientState::Registered(session)) => session.wakeup_handle()?,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            }
        };
        let frame = block_on(home.wait_wakeup(&auth))?;
        if !frame.is_empty() {
            return Err(FfiError::Core("wakeup frame must be empty".into()));
        }
        Ok(())
    }

    pub fn start_call(&self, peer_id_hex: String) -> Result<DisplayRow, FfiError> {
        let (turn, cbr) = {
            let mut inner = self.inner.lock().map_err(|_| lock_err())?;
            release_dead_call(&mut inner);
            if inner.live_call.is_some() {
                return Err(FfiError::Core("call already live".into()));
            }
            if let Some(ClientState::Registered(session)) = inner.state.as_ref() {
                if !session.calls_allowed() {
                    return Err(CoreError::CallsUnavailable.into());
                }
            }
            (turn_config(&inner)?, call_cbr(&inner))
        };
        let call = block_on(Call::offer_with(&turn, cbr))?;
        let local = call.local().clone();
        let now = now_unix();
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        if inner.live_call.is_some() || !inner.registered()?.calls_allowed() {
            let _ = block_on(call.close());
            return Err(CoreError::CallsUnavailable.into());
        }
        // They called us in the meantime, so the two of us want to talk.
        let theirs = inner
            .pending_invites
            .iter()
            .find(|(_, invite)| invite.peer == peer_id_hex && invite.expires_at > now)
            .map(|(id, _)| id.clone());
        if let Some(theirs) = theirs {
            drop(inner);
            let _ = block_on(call.close());
            return self.answer_call(theirs);
        }
        let expires_at = now + 60;
        let seq = bump_seq(&mut inner.next_seq, &peer_id_hex);
        let ptext = encode(&AppMessage {
            header: AppHeader {
                conv_seq: seq,
                sent_at: now,
                reply_to: None,
            },
            body: AppBody::CallInvite {
                call_id: local.call_id,
                sdp: local.sdp.clone(),
                dtls_fp: local.dtls_fp.clone(),
                ice: local.ice.clone(),
                expires_at,
            },
        })?;
        let peer = parse_identity_id(&peer_id_hex)?;
        {
            let Inner { state, vault, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            send_to_now_safe(session, &peer, invite_ttl_bucket(), &ptext, now, vault.as_ref())?;
        }
        let call = Arc::new(call);
        inner.live_call = Some(Arc::clone(&call));
        inner.call_peer = Some(peer_id_hex.clone());
        inner.call_connected = false;
        inner.dial_deadline = expires_at;
        self.set_audio_call(&call);
        // Our audio starts with the answer.
        pump_trickle(Arc::clone(&self.inner), call, peer_id_hex.clone());
        let Inner {
            inbox, next_seq, ..
        } = &mut *inner;
        Ok(push_control(
            inbox,
            next_seq,
            peer_id_hex,
            seq,
            now,
            "call_invite",
            ids::to_hex(&local.call_id),
            0,
            true,
        ))
    }

    pub fn answer_call(&self, call_id_hex: String) -> Result<DisplayRow, FfiError> {
        let (pending, turn, cbr) = {
            let mut inner = self.inner.lock().map_err(|_| lock_err())?;
            release_dead_call(&mut inner);
            if inner.live_call.is_some() || !inner.registered()?.calls_allowed() {
                return Err(CoreError::CallsUnavailable.into());
            }
            let pending = inner
                .pending_invites
                .get(&call_id_hex)
                .filter(|invite| invite.expires_at > now_unix())
                .cloned()
                .ok_or_else(|| FfiError::Core("unknown call".into()))?;
            let turn = turn_config(&inner)?;
            let cbr = call_cbr(&inner);
            (pending, turn, cbr)
        };
        let call = block_on(Call::answer_with(&turn, &pending.signal, cbr))?;
        let local = call.local().clone();
        let now = now_unix();
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        // TURN setup runs unlocked. Cancellation, expiry or another answer
        // can win during that interval. Never resurrect a withdrawn invite.
        // L-1: re-check calls_allowed after the unlocked TURN setup, as start_call
        // does — the privacy mode may have switched to High/Maximum during it, and
        // answering anyway would leak the real IP over TURN.
        let calls_ok = inner.registered().map(|s| s.calls_allowed()).unwrap_or(false);
        if inner.live_call.is_some()
            || !calls_ok
            || !inner.pending_invites.get(&call_id_hex).is_some_and(|invite| {
                invite.peer == pending.peer && invite.expires_at > now
            })
        {
            let _ = block_on(call.close());
            return Err(FfiError::Core("call no longer ringing".into()));
        }
        // What came in while ours was set up.
        if let Some(invite) = inner.pending_invites.get(&call_id_hex) {
            let _ = block_on(call.add_remote_ice(&invite.signal.ice[pending.signal.ice.len()..]));
        }
        let seq = bump_seq(&mut inner.next_seq, &pending.peer);
        let ptext = encode(&AppMessage {
            header: AppHeader {
                conv_seq: seq,
                sent_at: now,
                reply_to: None,
            },
            body: AppBody::CallAnswer {
                call_id: local.call_id,
                sdp: local.sdp.clone(),
                dtls_fp: local.dtls_fp.clone(),
                ice: local.ice.clone(),
            },
        })?;
        let peer = parse_identity_id(&pending.peer)?;
        {
            let Inner { state, vault, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            send_to_now_safe(session, &peer, invite_ttl_bucket(), &ptext, now, vault.as_ref())?;
        }
        inner.pending_invites.remove(&call_id_hex);
        let call = Arc::new(call);
        inner.live_call = Some(Arc::clone(&call));
        inner.call_peer = Some(pending.peer.clone());
        inner.call_connected = true;
        self.set_audio_call(&call);
        pump_call(Arc::clone(&call));
        pump_trickle(Arc::clone(&self.inner), call, pending.peer.clone());
        let Inner {
            inbox, next_seq, ..
        } = &mut *inner;
        Ok(push_control(
            inbox,
            next_seq,
            pending.peer,
            seq,
            now,
            "call_answer",
            ids::to_hex(&local.call_id),
            0,
            true,
        ))
    }

    /// Two people called each other at once: answer the call that stays, without ringing.
    /// For after every [`fetch_now`](Self::fetch_now). If it cannot be answered, it rings.
    pub fn answer_crossed_call(&self) -> Result<Option<DisplayRow>, FfiError> {
        let theirs = {
            let mut inner = self.inner.lock().map_err(|_| lock_err())?;
            match inner.crossed.as_mut() {
                Some(crossed) if crossed.answer == CrossedAnswer::Due => {
                    crossed.answer = CrossedAnswer::UnderWay;
                    crossed.theirs.clone()
                }
                _ => return Ok(None),
            }
        };
        let answered = self.answer_call(theirs.clone());
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        if let Some(crossed) = inner.crossed.as_mut().filter(|c| c.theirs == theirs) {
            crossed.answer = CrossedAnswer::Done;
        }
        answered.map(Some)
    }

    pub fn reject_call(&self, call_id_hex: String) -> Result<DisplayRow, FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let pending = inner
            .pending_invites
            .remove(&call_id_hex)
            .filter(|invite| invite.expires_at > now_unix())
            .ok_or_else(|| FfiError::Core("unknown call".into()))?;
        send_call_body(
            &mut inner,
            pending.peer,
            AppBody::CallReject {
                call_id: pending.signal.call_id,
            },
            "call_reject",
            now_unix(),
        )
    }

    pub fn end_call(&self) -> Result<DisplayRow, FfiError> {
        let view = self
            .call_view()?
            .ok_or_else(|| FfiError::Core("no live call".into()))?;
        self.end_call_by_id(view.call_id)
    }

    pub fn end_call_by_id(&self, call_id_hex: String) -> Result<DisplayRow, FfiError> {
        let ours = |call: &Arc<Call>| ids::to_hex(&call.call_id()) == call_id_hex;
        // At once. On a bad network `inner` can stay locked for many seconds, and the other
        // side must not hear us that long.
        let hung_up = self.audio_call()?.filter(ours);
        if let Some(call) = &hung_up {
            let _ = block_on(call.close());
        }
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        // The app may not know yet that another call took the place of this one.
        let crossed = inner
            .crossed
            .clone()
            .filter(|crossed| [&crossed.ours, &crossed.theirs].contains(&&call_id_hex));
        if let Some(crossed) = crossed {
            if inner.pending_invites.contains_key(&crossed.theirs) {
                drop(inner);
                return self.reject_call(crossed.theirs);
            }
            if crossed.ours == call_id_hex {
                drop(inner);
                return self.end_call_by_id(crossed.theirs);
            }
        }
        if !inner.live_call.as_ref().is_some_and(ours) {
            // Whoever had the lock saw that the call is over, and has told the other side.
            let ended = inner.inbox.iter().rev().find(|r| {
                r.emoji == call_id_hex && matches!(r.kind.as_str(), "call_end" | "call_cancel")
            });
            return hung_up
                .and(ended.cloned())
                .ok_or_else(|| FfiError::Core("no matching live call".into()));
        }
        end_active_call(&mut inner, now_unix())
    }

    pub fn call_state(&self) -> Result<String, FfiError> {
        Ok(self.call_view()?.map_or_else(|| "idle".into(), |v| v.phase))
    }

    pub fn call_view(&self) -> Result<Option<CallView>, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        let live = inner.live_call.as_ref().filter(|call| !call.is_closed());
        if let (Some(call), Some(peer)) = (live, &inner.call_peer) {
            return Ok(Some(CallView {
                call_id: ids::to_hex(&call.call_id()),
                peer_id: peer.clone(),
                phase: if inner.call_connected { "live" } else { "calling" }.into(),
                expires_at: if inner.call_connected { 0 } else { inner.dial_deadline },
                video: inner.call_connected && call.has_video(),
            }));
        }
        let now = now_unix();
        let crossed = inner.crossed.as_ref().filter(|c| c.answer != CrossedAnswer::Done);
        let quiet = |id: &String| crossed.is_some_and(|c| c.theirs == *id);
        Ok(inner
            .pending_invites
            .iter()
            .filter(|(_, invite)| invite.expires_at > now)
            .min_by_key(|(id, invite)| (!quiet(id), invite.expires_at, *id))
            .map(|(id, invite)| CallView {
                call_id: id.clone(),
                peer_id: invite.peer.clone(),
                phase: if quiet(id) { "calling" } else { "ringing" }.into(),
                expires_at: invite.expires_at,
                video: false,
            }))
    }

    pub fn received_rtp(&self) -> Result<u64, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner
            .live_call
            .as_ref()
            .map(|c| c.received_rtp())
            .unwrap_or(0))
    }

    /// What the microphone recorded: 16-bit samples, little-endian. Bytes and not
    /// numbers, because Kotlin gets every number of a list as an object of its own.
    pub fn push_capture_pcm(
        &self,
        pcm: Vec<u8>,
        sample_rate: u32,
        channels: u32,
    ) -> Result<(), FfiError> {
        if let Some(call) = self.audio_call()? {
            let samples: Vec<i16> = pcm
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            call.push_capture_pcm(&samples, sample_rate, channels);
        }
        Ok(())
    }

    /// What to play next, in the same form. Empty when there is nothing to play.
    pub fn pull_playback_pcm(&self, max_samples: u32) -> Result<Vec<u8>, FfiError> {
        Ok(self
            .audio_call()?
            .map(|c| c.pull_playback_pcm(max_samples))
            .unwrap_or_default()
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect())
    }

    /// It is off when a call starts, and off again when the call ends.
    pub fn set_camera(&self, on: bool) -> Result<(), FfiError> {
        if let Some(call) = self.audio_call()? {
            call.set_camera(on);
        }
        Ok(())
    }

    /// Films with the camera of this computer until it is off again or the call is over, and
    /// waits as long. Without pictures the camera is turned off, and the error says why.
    pub fn film(&self) -> Result<(), FfiError> {
        let Some(call) = self.audio_call()? else {
            return Ok(());
        };
        let _one = self.filming.lock().map_err(|_| lock_err())?;
        camera::film(&*call).map_err(|why| {
            call.set_camera(false);
            why.into()
        })
    }

    /// What our camera sees. Nothing happens with it while the camera is off.
    pub fn push_camera(&self, picture: CameraPicture) -> Result<(), FfiError> {
        if let Some(call) = self.audio_call()? {
            call.push_camera(&CameraFrame {
                width: picture.width,
                height: picture.height,
                y: &picture.y,
                u: &picture.u,
                v: &picture.v,
                y_stride: picture.y_stride as usize,
                uv_stride: picture.uv_stride as usize,
                uv_step: picture.uv_step as usize,
                turn: picture.turn,
            });
        }
        Ok(())
    }

    /// Waits for a picture of our camera or of theirs that is newer than `after`, at most
    /// `timeout_ms`. The thread waits too, so not for the one that draws.
    pub fn wait_picture(
        &self,
        ours: bool,
        after: u64,
        timeout_ms: u32,
    ) -> Result<Option<VideoPicture>, FfiError> {
        let timeout = std::time::Duration::from_millis(timeout_ms.into());
        let Some(call) = self.audio_call()? else {
            return Ok(None);
        };
        Ok(call
            .wait_picture(ours, after, timeout)
            .map(|(number, picture)| VideoPicture {
                number,
                width: picture.as_ref().map_or(0, |p| p.width),
                height: picture.as_ref().map_or(0, |p| p.height),
                rgba: picture.map(|p| p.to_rgba()).unwrap_or_default(),
            }))
    }

    pub fn inbox(&self) -> Result<Vec<DisplayRow>, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner.inbox.clone())
    }

    /// Highest `conv_seq` the peer confirmed decrypting in this conversation
    /// (inbound `protocol_ack`), or 0 if none. The shell renders outgoing rows
    /// with `conv_seq <= upto` as delivered (✓✓).
    pub fn acked_upto(&self, conv_id: String) -> Result<u64, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner.acked.get(&conv_id).copied().unwrap_or(0))
    }

    /// Non-blocking `acked_upto` for UI-thread receipt passes: returns
    /// `None` instead of stalling when a background transmit/fetch holds
    /// the lock across network I/O. The next pass corrects the ticks.
    pub fn try_acked_upto(&self, conv_id: String) -> Result<Option<u64>, FfiError> {
        let Ok(inner) = self.inner.try_lock() else {
            return Ok(None);
        };
        Ok(inner.acked.get(&conv_id).copied())
    }

    /// Highest `conv_seq` the peer confirmed *viewing* in this 1:1
    /// conversation (inbound `read`), or 0 if none. Full-emphasis ✓✓.
    /// Groups use [`NemoClient::group_view`] instead.
    pub fn read_upto(&self, conv_id: String) -> Result<u64, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        Ok(inner.read.get(&conv_id).copied().unwrap_or(0))
    }

    /// Non-blocking `read_upto`, same contract as `try_acked_upto`.
    pub fn try_read_upto(&self, conv_id: String) -> Result<Option<u64>, FfiError> {
        let Ok(inner) = self.inner.try_lock() else {
            return Ok(None);
        };
        Ok(inner.read.get(&conv_id).copied())
    }

    /// Other members' viewed watermarks for a group. Excludes this
    /// installation and anyone who has left.
    pub fn group_view(&self, group_id_hex: String) -> Result<GroupView, FfiError> {
        let inner = self.inner.lock().map_err(|_| lock_err())?;
        group_view_of(&inner, &group_id_hex)
    }

    /// Tell the peer we viewed everything up to `upto`. The shell calls this
    /// (gated by the read-receipts setting) when the chat is open and
    /// messages are visible — never from background fetch. 1:1 goes to that
    /// peer; a group sends one MLS `read` to the other members. A group with
    /// no messages yet is a no-op.
    pub fn mark_read(&self, conv_id: String, upto: u64) -> Result<(), FfiError> {
        let mut inner = self.inner.lock().map_err(|_| lock_err())?;
        let peer = parse_identity_id(&conv_id)?;
        let now = now_unix();
        let is_group = inner.groups.iter().any(|g| g.host.group_id == peer);
        if is_group {
            let known = inner.next_seq.get(&conv_id).copied().unwrap_or(0);
            let upto = upto.min(known);
            if upto == 0 {
                return Ok(());
            }
            if find_group_mut(&mut inner.groups, &conv_id)?.mls.member_count() <= 1 {
                return Ok(());
            }
            prepare_group_send(&mut inner, &conv_id)?;
            let (group_id, host_cred, body) = {
                let (session, g) = group_parts(&mut inner, &peer)?;
                let ptext = encode(&AppMessage {
                    header: AppHeader {
                        conv_seq: 0,
                        sent_at: now,
                        reply_to: None,
                    },
                    body: AppBody::Read { upto },
                })?;
                // Advance the MLS ratchet; post only after persisting (below).
                let body = g.mls.encrypt(session.install.mls_provider(), &ptext)?;
                (g.host.group_id, g.host.cred, body)
            };
            // Persist the advanced MLS generation before the receipt leaves.
            persist(&inner)?;
            {
                let Inner { state, .. } = &mut *inner;
                let session = match state {
                    Some(ClientState::Registered(session)) => session,
                    Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                    None => return Err(FfiError::Core("busy".into())),
                };
                block_on(session.group_append(
                    group_id,
                    &host_cred,
                    MessageType::MlsApp,
                    body,
                ))?;
            }
            return Ok(());
        }
        let outer = {
            let Inner { state, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            let (dest_hpke, cap) = match session.contacts.get(&peer) {
                Some(c) if !c.revoked => (c.dest_hpke, c.delivery_capability),
                Some(_) => return Err(CoreError::Revoked.into()),
                None => return Err(CoreError::UnknownContact.into()),
            };
            let ptext = encode(&AppMessage {
                header: AppHeader {
                    conv_seq: 0,
                    sent_at: now,
                    reply_to: None,
                },
                body: AppBody::Read { upto },
            })?;
            block_on(session.install.encrypt_to_mailbox(
                &peer,
                &dest_hpke,
                cap,
                TtlBucket::DEFAULT,
                &ptext,
            ))?
        };
        // Persist the advanced 1:1 ratchet before the read receipt leaves.
        persist(&inner)?;
        {
            let Inner { state, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            block_on(session.post_envelope(&outer))?;
        }
        Ok(())
    }
}

fn group_view_of(inner: &Inner, group_id_hex: &str) -> Result<GroupView, FfiError> {
    let gid = parse_identity_id(group_id_hex)?;
    let g = inner
        .groups
        .iter()
        .find(|g| g.host.group_id == gid)
        .ok_or_else(|| FfiError::Core("unknown group".into()))?;
    let self_id = ids::to_hex(&inner.install()?.identity_id());
    let members: Vec<String> = g
        .mls
        .member_identity_ids()
        .into_iter()
        .map(|id| ids::to_hex(&id))
        .filter(|id| id != &self_id)
        .collect();
    let mut viewers = Vec::new();
    if let Some(marks) = inner.group_read.get(group_id_hex) {
        for id in &members {
            let Some(upto) = marks.get(id).copied() else {
                continue;
            };
            if upto == 0 {
                continue;
            }
            viewers.push(GroupViewer {
                identity_id: id.clone(),
                name: inner.nicknames.get(id).cloned().unwrap_or_default(),
                upto,
            });
        }
    }
    viewers.sort_by(|a, b| a.identity_id.cmp(&b.identity_id));
    Ok(GroupView {
        others: members.len() as u64,
        viewers,
    })
}

/// Our next message in this conversation is numbered after `seq`.
fn note_seq(next_seq: &mut HashMap<String, u64>, conv_id: &str, seq: u64) {
    if seq > next_seq.get(conv_id).copied().unwrap_or(0) {
        next_seq.insert(conv_id.to_owned(), seq);
    }
}

fn push_text(
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    conv_id: String,
    conv_seq: u64,
    text: String,
    sent_at: u64,
    reply_to: u64,
    outgoing: bool,
    sender: Sender,
) -> DisplayRow {
    note_seq(next_seq, &conv_id, conv_seq);
    let row = DisplayRow {
        conv_id,
        conv_seq,
        text,
        sent_at,
        file_name: String::new(),
        file_mime: String::new(),
        file_bytes: Vec::new(),
        fetch_token: String::new(),
        kind: String::new(),
        emoji: String::new(),
        target: 0,
        hidden: false,
        // Disappearing timers start when this device receives the row
        // (protocol/07 §4), not at the sender's claimed time.
        displayed_at: if outgoing { sent_at } else { now_unix() },
        outgoing,
        sender_id: sender.id,
        sender_name: sender.name,
        reply_to,
    };
    inbox.push(row.clone());
    row
}

fn push_file(
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    conv_id: String,
    conv_seq: u64,
    sent_at: u64,
    meta: FileMeta,
    file_bytes: Vec<u8>,
    fetch_token: String,
    reply_to: u64,
    outgoing: bool,
    sender: Sender,
) -> DisplayRow {
    note_seq(next_seq, &conv_id, conv_seq);
    let row = DisplayRow {
        conv_id,
        conv_seq,
        text: meta.name.clone(),
        sent_at,
        file_name: meta.name,
        file_mime: meta.mime,
        file_bytes,
        fetch_token,
        kind: "file".into(),
        emoji: String::new(),
        target: 0,
        hidden: false,
        // Disappearing timers start when this device receives the row
        // (protocol/07 §4), not at the sender's claimed time.
        displayed_at: if outgoing { sent_at } else { now_unix() },
        outgoing,
        sender_id: sender.id,
        sender_name: sender.name,
        reply_to,
    };
    inbox.push(row.clone());
    row
}

/// How long the server keeps an undelivered message: the shortest bucket that
/// is not shorter than the timer. A recipient who is offline for less than the
/// timer must still get the message.
fn ttl_for(disappear: &HashMap<String, TimerLog>, conv: &str) -> TtlBucket {
    match current_timer(disappear, conv) {
        0 => TtlBucket::DEFAULT,
        1..=60 => TtlBucket::SECONDS_60,
        61..=3_600 => TtlBucket::HOUR,
        3_601..=86_400 => TtlBucket::DAY,
        _ => TtlBucket::DEFAULT,
    }
}

/// Who wrote a message. Everyone numbers their own, so two people can use the same `conv_seq`
/// (protocol/07 §3).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Author {
    Me,
    /// Identity id, also in a 1:1 chat.
    Other(String),
}

impl Author {
    /// From a row. The rows of a 1:1 chat leave `sender_id` empty.
    fn new(conv_id: &str, outgoing: bool, sender_id: &str) -> Self {
        match (outgoing, sender_id) {
            (true, _) => Self::Me,
            (false, "") => Self::Other(conv_id.to_owned()),
            (false, id) => Self::Other(id.to_owned()),
        }
    }

    fn of(row: &DisplayRow) -> Self {
        Self::new(&row.conv_id, row.outgoing, &row.sender_id)
    }

    /// Whose message a [`AppBody::Delete`] means. Up to 0.13.2 it did not say so. Then it is the
    /// one of `by`, who sent the request, or if they have none with that number, the one there is.
    fn meant(
        named: Option<ids::IdentityId>,
        own: &ids::IdentityId,
        inbox: &[DisplayRow],
        conv_id: &str,
        target: u64,
        by: &str,
    ) -> Self {
        let by = Self::Other(by.to_owned());
        match named {
            Some(id) if id == *own => Self::Me,
            Some(id) => Self::Other(ids::to_hex(&id)),
            None => {
                let authors: Vec<Self> = inbox
                    .iter()
                    .filter(|r| is_message(r, conv_id, target))
                    .map(Self::of)
                    .collect();
                match authors.first() {
                    Some(first) if !authors.contains(&by) => first.clone(),
                    _ => by,
                }
            }
        }
    }
}

fn is_message(row: &DisplayRow, conv_id: &str, conv_seq: u64) -> bool {
    row.conv_id == conv_id && row.conv_seq == conv_seq && row.kind != "reaction"
}

/// Hard delete: completely remove the message of `author`, and with it any
/// reactions pointing at it. Quotes referencing it are hidden (`reply_to`
/// cleared), never tombstoned. Reactions and quotes name only the number: they
/// stay while another message still has it. Returns true when anything changed.
fn remove_target(
    inbox: &mut Vec<DisplayRow>,
    conv_id: &str,
    target: u64,
    author: &Author,
) -> bool {
    let before = inbox.len();
    inbox.retain(|r| {
        if r.conv_id != conv_id {
            return true;
        }
        // Drop the message itself, and legacy soft-delete tombstones for it.
        !(is_message(r, conv_id, target) && Author::of(r) == *author
            || r.kind == "deleted" && r.target == target)
    });
    let twin = |r: &DisplayRow| {
        is_message(r, conv_id, target) && matches!(r.kind.as_str(), "" | "file")
    };
    if inbox.iter().any(twin) {
        return inbox.len() != before;
    }
    inbox.retain(|r| !(r.conv_id == conv_id && r.kind == "reaction" && r.target == target));
    let mut cleared_quote = false;
    for row in inbox.iter_mut() {
        if row.conv_id == conv_id && row.reply_to == target && target != 0 {
            row.reply_to = 0;
            cleared_quote = true;
        }
    }
    inbox.len() != before || cleared_quote
}

/// Drop all legacy soft-delete tombstones (`kind == "deleted"`). Used on
/// vault load so old vaults migrate to hard-delete semantics.
fn drop_legacy_tombstones(inbox: &mut Vec<DisplayRow>) {
    inbox.retain(|r| r.kind != "deleted");
    // Any quote pointing at a now-missing seq is hidden.
    let present: std::collections::HashSet<(String, u64)> = inbox
        .iter()
        .map(|r| (r.conv_id.clone(), r.conv_seq))
        .collect();
    for row in inbox.iter_mut() {
        if row.reply_to != 0 && !present.contains(&(row.conv_id.clone(), row.reply_to)) {
            row.reply_to = 0;
        }
    }
}

/// Toggle-off helper for multi-emoji reactions: remove the matching
/// reaction row (same conv, target, emoji, same author). Multiple different
/// emojis per user coexist; sending the same emoji again removes it.
fn take_matching_reaction(
    inbox: &mut Vec<DisplayRow>,
    conv_id: &str,
    target: u64,
    emoji: &str,
    outgoing: bool,
    sender_id: &str,
) -> bool {
    if let Some(idx) = inbox.iter().position(|r| {
        r.conv_id == conv_id
            && r.kind == "reaction"
            && r.target == target
            && r.emoji == emoji
            && if outgoing {
                r.outgoing
            } else {
                !r.outgoing && r.sender_id == sender_id
            }
    }) {
        inbox.remove(idx);
        true
    } else {
        false
    }
}

/// Transient marker for the shell: tells Kotlin to drop `target` (and its
/// reaction pills / quotes) without adding a bubble. Never stored in
/// `inbox`, so `fetch_now()` never fetches a deleted message back.
fn removed_marker(conv_id: String, target: u64, sent_at: u64, author: &Author) -> DisplayRow {
    let sender_id = match author {
        Author::Other(id) if *id != conv_id => id.clone(),
        _ => String::new(),
    };
    DisplayRow {
        conv_id,
        conv_seq: target,
        text: String::new(),
        sent_at,
        file_name: String::new(),
        file_mime: String::new(),
        file_bytes: Vec::new(),
        fetch_token: String::new(),
        kind: "removed".into(),
        emoji: String::new(),
        target,
        hidden: false,
        displayed_at: sent_at,
        outgoing: *author == Author::Me,
        sender_id,
        sender_name: String::new(),
        reply_to: 0,
    }
}

fn reaction_removed_marker(
    conv_id: String,
    target: u64,
    emoji: String,
    sent_at: u64,
    outgoing: bool,
) -> DisplayRow {
    DisplayRow {
        conv_id,
        conv_seq: 0,
        text: String::new(),
        sent_at,
        file_name: String::new(),
        file_mime: String::new(),
        file_bytes: Vec::new(),
        fetch_token: String::new(),
        kind: "reaction_removed".into(),
        emoji,
        target,
        hidden: false,
        displayed_at: sent_at,
        outgoing,
        sender_id: String::new(),
        sender_name: String::new(),
        reply_to: 0,
    }
}

fn push_control(
    inbox: &mut Vec<DisplayRow>,
    next_seq: &mut HashMap<String, u64>,
    conv_id: String,
    conv_seq: u64,
    sent_at: u64,
    kind: &str,
    emoji: String,
    target: u64,
    outgoing: bool,
) -> DisplayRow {
    let seq = *next_seq.get(&conv_id).unwrap_or(&0);
    if conv_seq > seq {
        next_seq.insert(conv_id.clone(), conv_seq);
    }
    let row = DisplayRow {
        conv_id,
        conv_seq,
        text: if kind == "disappear" || kind.starts_with("call_") || kind == "binding_conflict" {
            emoji.clone()
        } else {
            String::new()
        },
        sent_at,
        file_name: String::new(),
        file_mime: String::new(),
        file_bytes: Vec::new(),
        fetch_token: String::new(),
        kind: kind.into(),
        emoji,
        target,
        hidden: false,
        displayed_at: sent_at,
        outgoing,
        sender_id: String::new(),
        sender_name: String::new(),
        reply_to: 0,
    };
    inbox.push(row.clone());
    row
}

fn transmit_app(
    inner: &mut Inner,
    conv_id: &str,
    body: AppBody,
    now: u64,
    seq: u64,
) -> Result<(), FfiError> {
    // A setting or a delete request must also reach someone who is offline for
    // longer than the messages it is about.
    let ttl = match body {
        AppBody::Disappear { .. } | AppBody::Delete { .. } => TtlBucket::DEFAULT,
        _ => ttl_for(&inner.disappear, conv_id),
    };
    let ptext = encode(&AppMessage {
        header: AppHeader {
            conv_seq: seq,
            sent_at: now,
            reply_to: None,
        },
        body,
    })?;
    let id = parse_identity_id(conv_id)?;
    let is_group = inner.groups.iter().any(|g| g.host.group_id == id);
    if is_group {
        let (group_id, host_cred, cipher) = {
            let Inner { state, groups, .. } = &mut *inner;
            let session = match state {
                Some(ClientState::Registered(session)) => session,
                Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
                None => return Err(FfiError::Core("busy".into())),
            };
            let g = find_group_mut(groups, conv_id)?;
            // Advance the MLS ratchet; post only after persisting (below).
            let cipher = g.mls.encrypt(session.install.mls_provider(), &ptext)?;
            (g.host.group_id, g.host.cred, cipher)
        };
        // Persist the advanced MLS generation before the ciphertext leaves.
        persist(inner)?;
        let Inner { state, .. } = &mut *inner;
        let session = match state {
            Some(ClientState::Registered(session)) => session,
            Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
            None => return Err(FfiError::Core("busy".into())),
        };
        block_on(session.group_append(
            group_id,
            &host_cred,
            MessageType::MlsApp,
            cipher,
        ))?;
    } else {
        let Inner { state, vault, .. } = &mut *inner;
        let session = match state {
            Some(ClientState::Registered(session)) => session,
            Some(ClientState::Local(_)) => return Err(CoreError::NotRegistered.into()),
            None => return Err(FfiError::Core("busy".into())),
        };
        send_to_safe(session, &id, ttl, &ptext, now, vault.as_ref())?;
    }
    Ok(())
}

fn send_app(
    inner: &mut Inner,
    conv_id: &str,
    body: AppBody,
    now: u64,
) -> Result<DisplayRow, FfiError> {
    let seq = bump_seq(&mut inner.next_seq, conv_id);
    let (kind, emoji, target) = match &body {
        AppBody::Reaction { target, emoji } => ("reaction", emoji.clone(), *target),
        AppBody::Delete { .. } => {
            // Hard delete never creates a bubble; callers use transmit_app +
            // removed_marker instead. Kept as an error so old paths fail loud.
            return Err(FfiError::Core("use hard delete path".into()));
        }
        AppBody::Disappear { seconds } => ("disappear", seconds.to_string(), 0),
        _ => return Err(FfiError::Core("unsupported app body".into())),
    };
    transmit_app(inner, conv_id, body, now, seq)?;
    Ok(push_control(
        &mut inner.inbox,
        &mut inner.next_seq,
        conv_id.to_owned(),
        seq,
        now,
        kind,
        emoji,
        target,
        true,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nemo_server::{router, AppState};
    use nemo_wire::envelope::{InnerEnvelope, PaddedMessage};
    use rand::Rng;
    use std::fs;
    use std::sync::Arc;

    fn temp_dir(prefix: &str) -> std::path::PathBuf {
        let mut n = [0u8; 8];
        rand::rng().fill_bytes(&mut n);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", ids::to_hex(&n)));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn serve_home() -> String {
        let listener = runtime()
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        runtime().spawn(async move {
            axum::serve(listener, router(AppState::new()))
                .await
                .expect("serve");
        });
        format!("http://{addr}")
    }

    #[test]
    fn create_exports_ids_and_one_time_mnemonic() {
        let client = NemoClient::create().unwrap();
        let id = client.identity_id_hex().unwrap();
        assert_eq!(id.len(), 64);
        assert_eq!(client.fingerprint().unwrap().len(), 64 + 7);
        let mnemonic = client.take_revocation_mnemonic().unwrap();
        assert!(mnemonic.is_some());
        assert!(client.take_revocation_mnemonic().unwrap().is_none());
    }

    #[test]
    fn preview_contact_shows_peer_fingerprint_before_add() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-preview-a");
        let bob_dir = temp_dir("nemo-ffi-preview-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let uri = alice.mint_share_uri().unwrap();
        let preview = bob.preview_contact(uri).unwrap();
        assert_eq!(preview.identity_id_hex, alice.identity_id_hex().unwrap());
        assert_eq!(preview.fingerprint, alice.fingerprint().unwrap());
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn vault_create_open_same_identity() {
        let dir = temp_dir("nemo-ffi-vault");
        let client = NemoClient::create_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let id = client.identity_id_hex().unwrap();
        let mnemonic = client.take_revocation_mnemonic().unwrap();
        assert!(mnemonic.is_some());
        drop(client);
        let opened = NemoClient::open_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(opened.identity_id_hex().unwrap(), id);
        assert!(opened.take_revocation_mnemonic().unwrap().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn register_share_send_fetch_against_in_process_server() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-alice");
        let bob_dir = temp_dir("nemo-ffi-bob");
        let alice = NemoClient::create_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let bob = NemoClient::create_at(
            bob_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();

        let uri = alice.mint_share_uri().unwrap();
        assert!(uri.starts_with("nemo:1:"));
        let alice_id = alice.identity_id_hex().unwrap();
        let added = bob.add_contact(uri, "Alice".into()).unwrap();
        assert_eq!(added, alice_id);

        let sent = bob
            .send_text(alice_id.clone(), "hello from bob".into())
            .unwrap();
        assert_eq!(sent.text, "hello from bob");
        assert_eq!(sent.conv_id, alice_id);

        let rows = alice.fetch_now().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "hello from bob");
        assert_eq!(rows[0].conv_seq, sent.conv_seq);
        assert_eq!(alice.inbox().unwrap().len(), 1);
        assert!(alice
            .inbox()
            .unwrap()
            .iter()
            .all(|r| r.kind != "binding_conflict"));

        drop(alice);
        drop(bob);
        let alice2 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(alice2.identity_id_hex().unwrap(), alice_id);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn register_again_rehomes_to_a_second_server() {
        let a = serve_home();
        let b = serve_home();
        let dir = temp_dir("nemo-ffi-rehome");
        let alice = NemoClient::create_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        alice.home_url().unwrap_err();
        alice.register(format!("{a}/")).unwrap();
        assert_eq!(alice.home_url().unwrap(), a);
        let err = alice.register(a).unwrap_err();
        assert!(err.to_string().contains("already registered"));
        alice.register(b.clone()).unwrap();
        alice.mint_share_uri().unwrap();
        drop(alice);
        let opened = NemoClient::open_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(opened.home_url().unwrap(), b);
        assert!(opened
            .register(b)
            .unwrap_err()
            .to_string()
            .contains("already registered"));
        opened.mint_share_uri().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refused_address_does_not_leave_the_client_busy() {
        let dir = temp_dir("nemo-ffi-http-home");
        let client = client_at(&dir);
        let plain = || "http://nemo.example".to_string();
        // Before registration...
        client.register(plain()).unwrap_err();
        assert!(!client
            .register(plain())
            .unwrap_err()
            .to_string()
            .contains("busy"));
        // ...and when moving.
        client.register(serve_home()).unwrap();
        client.register(plain()).unwrap_err();
        client.mint_share_uri().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn interrupted_first_registration_can_be_repeated() {
        let home = serve_home();
        let dir = temp_dir("nemo-ffi-interrupted");
        let again = client_at(&dir);
        // The home registers the identity, but this vault never hears back.
        {
            let inner = again.inner.lock().unwrap();
            let install = inner.vault.as_ref().unwrap().load_installation().unwrap();
            let transport = HttpHome::new(&home).unwrap();
            block_on(HomeSession::register(transport, install, now_unix())).unwrap();
        }
        again.register(home.clone()).unwrap();

        // Fully working: others can add it and write to it.
        let bob_dir = temp_dir("nemo-ffi-interrupted-bob");
        let bob = client_at(&bob_dir);
        bob.register(home).unwrap();
        let peer = bob
            .add_contact(again.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        bob.send_text(peer, "hi".into()).unwrap();
        assert!(again.fetch_now().unwrap().iter().any(|r| r.text == "hi"));
        for d in [dir, bob_dir] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn what_is_sent_during_a_move_arrives() {
        let (a_base, a_state) = serve_home_state();
        let (b_base, b_state) = serve_home_state();
        pin_servers(&a_state, &b_state);
        let dirs = ["a", "b"].map(|n| temp_dir(&format!("nemo-ffi-during-{n}")));
        let [alice, bob] = [0, 1].map(|i| client_at(&dirs[i]));
        alice.register(a_base.clone()).unwrap();
        bob.register(a_base).unwrap();
        let peer = bob
            .add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        bob.send_text(peer.clone(), "before".into()).unwrap();
        // The new home takes its time, and by then the old one has been emptied.
        let slow = block_on(Arc::clone(&b_state.home).lock_owned());
        let moving = {
            let alice = Arc::clone(&alice);
            std::thread::spawn(move || alice.register(b_base))
        };
        std::thread::sleep(std::time::Duration::from_millis(500));
        for n in 0..3 {
            bob.send_text(peer.clone(), format!("during {n}")).unwrap();
        }
        drop(slow);
        moving.join().unwrap().unwrap();
        let rows = alice.fetch_now().unwrap();
        let shown: Vec<_> = rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(shown, ["before", "during 0", "during 1", "during 2"]);
        for d in dirs {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn moving_home_keeps_waiting_mail_and_lets_new_people_add_us() {
        let (a_base, a_state) = serve_home_state();
        let (b_base, b_state) = serve_home_state();
        pin_servers(&a_state, &b_state);
        let dirs = ["a", "b", "c"].map(|n| temp_dir(&format!("nemo-ffi-move-{n}")));
        let [alice, bob, cara] = [0, 1, 2].map(|i| client_at(&dirs[i]));
        alice.register(a_base.clone()).unwrap();
        bob.register(a_base).unwrap();
        cara.register(b_base.clone()).unwrap();
        let peer = bob
            .add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        bob.send_text(peer, "sent before the move".into()).unwrap();

        alice.register(b_base).unwrap();
        assert!(alice
            .inbox()
            .unwrap()
            .iter()
            .any(|r| r.text == "sent before the move"));

        let peer = cara
            .add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .expect("prekeys on the new home");
        cara.send_text(peer, "welcome".into()).unwrap();
        assert!(alice.fetch_now().unwrap().iter().any(|r| r.text == "welcome"));
        for d in dirs {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn stuck_group_message_does_not_cost_the_mail_behind_it() {
        let ([alice, bob], dirs, gid) = crew("stuck-move");
        let peer = alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        // Alice is an epoch ahead: Bob never gets the Commit for it.
        alice.test_group(&gid, |inner, id| {
            let (session, g) = group_parts(inner, id).unwrap();
            let provider = session.install.mls_provider();
            let change = g.mls.stage(provider, *id, GroupOp::Update).unwrap().unwrap();
            let echo = InnerEnvelope {
                delivery_capability: [0; KEY_LEN],
                ttl_bucket: TtlBucket::DEFAULT,
                idempotency_token: [0; KEY_LEN],
                padded_message: PaddedMessage::pad(change.message_type(), change.body).unwrap(),
            };
            g.mls.apply_handshake_from_mailbox(provider, &echo).unwrap();
        });
        alice.send_text_unprepared(&gid, "cannot be read");
        alice.send_text(peer, "behind it".into()).unwrap();

        bob.register(serve_home()).unwrap();
        assert!(bob.inbox().unwrap().iter().any(|r| r.text == "behind it"));
        cleanup(dirs);
    }

    #[test]
    fn messages_that_arrive_before_the_welcome_are_kept() {
        mail_before_the_welcome("early", false);
    }

    #[test]
    fn messages_that_arrive_before_a_second_welcome_are_kept() {
        mail_before_the_welcome("early-again", true);
    }

    fn mail_before_the_welcome(name: &str, was_in_it: bool) {
        let (a_base, a_state) = serve_home_state();
        let (b_base, b_state) = serve_home_state();
        pin_servers(&a_state, &b_state);
        let dirs = ["a", "b", "c"].map(|n| temp_dir(&format!("nemo-ffi-{name}-{n}")));
        let [alice, bob, cara] = [0, 1, 2].map(|i| client_at(&dirs[i]));
        for c in [&alice, &bob, &cara] {
            c.register(a_base.clone()).unwrap();
        }
        let gid = alice.create_group("crew".into()).unwrap();
        let join = bob
            .accept_group_invite(alice.mint_group_invite(gid.clone()).unwrap())
            .unwrap();
        alice.admit_join(join).unwrap();
        bob.fetch_now().unwrap();
        if was_in_it {
            let_in(&alice, &cara, &gid);
            cara.fetch_now().unwrap();
            remove(&alice, &cara, &gid);
            cara.fetch_now().unwrap();
            bob.fetch_now().unwrap();
        }
        // Bob, who lets Cara in, moves away from the server of the group.
        bob.register(b_base).unwrap();

        // Bob's own Commit has not come back to him, so Cara has no Welcome.
        let join = cara
            .accept_group_invite(alice.mint_group_invite(gid.clone()).unwrap())
            .unwrap();
        bob.admit_join(join).unwrap();
        alice.fetch_now().unwrap();
        alice.send_group_text(gid.clone(), "hi Cara".into()).unwrap();
        alice.remove_group_member(gid.clone(), {
            let cred = bob.test_group(&gid, |inner, id| {
                group_parts(inner, id).unwrap().1.mls.credential_id()
            });
            ids::to_hex(&cred)
        })
        .unwrap();
        alice.send_group_text(gid.clone(), "only us now".into()).unwrap();
        assert!(cara.fetch_now().unwrap().is_empty());
        assert!(!cara.list_groups().unwrap().iter().any(|g| g.is_member));

        let cara = reopen(cara, &dirs[2]);
        pump_servers(&a_state, &b_state);
        bob.fetch_now().unwrap();
        pump_servers(&b_state, &a_state);
        let texts: Vec<_> = cara
            .fetch_now()
            .unwrap()
            .into_iter()
            .map(|r| r.text)
            .collect();
        assert_eq!(texts, ["hi Cara", "only us now"]);
        assert_eq!(cara.test_epoch(&gid), alice.test_epoch(&gid));
        cleanup(dirs);
    }

    #[test]
    fn failed_register_keeps_identity_retryable() {
        // A refused first connect must not poison the client: the identity
        // stays Local so the address can be fixed and register retried
        // instead of every later call failing with "busy".
        // Port 9 (discard) refuses fast with nothing listening.
        let bad = "https://127.0.0.1:9".to_string();
        let dir = temp_dir("nemo-ffi-bad-home");
        let client = NemoClient::create_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let id = client.identity_id_hex().unwrap();
        let first = client.register(bad.clone()).unwrap_err().to_string();
        assert!(!first.contains("busy"), "first failure poisoned client: {first}");
        let second = client.register(bad).unwrap_err().to_string();
        assert!(
            !second.contains("busy"),
            "retry after failed register says busy: {second}"
        );
        assert_eq!(client.identity_id_hex().unwrap(), id);
        // The recovered identity is Local again: registered-only calls say
        // "not registered", never "busy".
        let local_err = client.privacy_mode().unwrap_err().to_string();
        assert!(
            local_err.contains("not registered"),
            "expected Local state, got: {local_err}"
        );
        drop(client);
        let opened = NemoClient::open_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(opened.identity_id_hex().unwrap(), id);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ffi_records_are_display_only() {
        let row = DisplayRow {
            conv_id: "ab".repeat(32),
            conv_seq: 1,
            text: "hi".into(),
            sent_at: 1,
            file_name: String::new(),
            file_mime: String::new(),
            file_bytes: Vec::new(),
            fetch_token: String::new(),
            kind: String::new(),
            emoji: String::new(),
            target: 0,
            hidden: false,
            displayed_at: 1,
            outgoing: false,
            sender_id: String::new(),
            sender_name: String::new(),
            reply_to: 0,
        };
        assert_eq!(row.conv_id.len(), 64);
        let _ = row.text;
    }

    fn reopen(client: Arc<NemoClient>, dir: &std::path::Path) -> Arc<NemoClient> {
        drop(client);
        NemoClient::open_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap()
    }

    /// Clients in one group, the first of which made it.
    fn crew<const N: usize>(name: &str) -> ([Arc<NemoClient>; N], [std::path::PathBuf; N], String) {
        let base = serve_home();
        let dirs: [_; N] = std::array::from_fn(|i| temp_dir(&format!("nemo-ffi-{name}-{i}")));
        let clients: [_; N] = std::array::from_fn(|i| client_at(&dirs[i]));
        for c in &clients {
            c.register(base.clone()).unwrap();
        }
        let gid = clients[0].create_group("crew".into()).unwrap();
        for i in 1..N {
            let invite = clients[0].mint_group_invite(gid.clone()).unwrap();
            let join = clients[i].accept_group_invite(invite).unwrap();
            clients[0].admit_join(join).unwrap();
            for c in &clients[1..=i] {
                c.fetch_now().unwrap();
            }
        }
        (clients, dirs, gid)
    }

    fn cleanup(dirs: impl IntoIterator<Item = std::path::PathBuf>) {
        for d in dirs {
            let _ = fs::remove_dir_all(d);
        }
    }

    fn client_at(dir: &std::path::Path) -> Arc<NemoClient> {
        NemoClient::create_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap()
    }

    impl NemoClient {
        /// Send at the current epoch, without waiting for our own Commit.
        fn send_text_unprepared(&self, gid: &str, text: &str) {
            self.test_group(gid, |inner, id| {
                let seq = bump_seq(&mut inner.next_seq, gid);
                let body = AppBody::Text { text: text.into() };
                transmit_app(inner, &ids::to_hex(id), body, now_unix(), seq).unwrap();
            });
        }

        fn test_mark_discovery_stale(&self) {
            let mut inner = self.inner.lock().unwrap();
            if let Some(ClientState::Registered(session)) = inner.state.as_mut() {
                for c in session.contacts.values_mut() {
                    c.last_discovery_unix = 0;
                }
            }
            inner.group_discovery_at.clear();
        }

        /// Run `f` on one group, as the engine's own code does.
        fn test_group<T>(&self, gid: &str, f: impl FnOnce(&mut Inner, &[u8; KEY_LEN]) -> T) -> T {
            let id = parse_identity_id(gid).unwrap();
            f(&mut self.inner.lock().unwrap(), &id)
        }

        fn test_epoch(&self, gid: &str) -> u64 {
            self.test_group(gid, |inner, id| group_parts(inner, id).unwrap().1.mls.epoch())
        }

        fn test_publish_revocation(&self, mnemonic: String, identity_hex: String) {
            let id = parse_identity_id(&identity_hex).unwrap();
            let stmt = nemo_core::revocation_from_mnemonic(&mnemonic, id, now_unix()).unwrap();
            let mut inner = self.inner.lock().unwrap();
            let session = inner.registered().unwrap();
            block_on(session.submit_revocation(&stmt)).unwrap();
        }
    }

    #[test]
    fn group_invite_admit_restart_and_remove() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-ga");
        let bob_dir = temp_dir("nemo-ffi-gb");
        let carol_dir = temp_dir("nemo-ffi-gc");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        let carol = client_at(&carol_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base.clone()).unwrap();
        carol.register(base).unwrap();

        let gid = alice.create_group("crew".into()).unwrap();
        let invite = alice.mint_group_invite(gid.clone()).unwrap();
        assert!(invite.starts_with("nemo-g:1:"));
        let join = bob.accept_group_invite(invite.clone()).unwrap();
        assert!(join.starts_with("nemo-j:1:"));
        let denied = carol.accept_group_invite(invite).unwrap_err();
        assert!(denied.to_string().to_lowercase().contains("denied"));

        let bob_cred = alice.admit_join(join).unwrap();
        let _ = bob.fetch_now().unwrap();
        assert_eq!(bob.list_groups().unwrap().len(), 1);
        assert_eq!(alice.list_groups().unwrap()[0].member_count, 2);

        let sent = alice
            .send_group_text(gid.clone(), "hello crew".into())
            .unwrap();
        let rows = bob.fetch_now().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "hello crew");
        assert_eq!(rows[0].conv_id, gid);
        assert_eq!(rows[0].conv_seq, sent.conv_seq);

        drop(alice);
        let alice2 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let groups = alice2.list_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].group_id, gid);
        alice2
            .send_group_text(gid.clone(), "after reopen".into())
            .unwrap();
        let again = bob.fetch_now().unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].text, "after reopen");

        alice2.remove_group_member(gid.clone(), bob_cred).unwrap();
        let err = bob.send_group_text(gid, "still here".into()).unwrap_err();
        assert!(err.to_string().to_lowercase().contains("denied"));

        drop(alice2);
        drop(bob);
        drop(carol);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
        let _ = fs::remove_dir_all(&carol_dir);
    }

    #[test]
    fn group_members_have_names_and_can_be_removed() {
        let ([alice, bob, cara], dirs, gid) = crew("members");
        let [alice_id, bob_id, cara_id] =
            [&alice, &bob, &cara].map(|c| c.identity_id_hex().unwrap());
        // A member without a contact entry has no name, and comes last.
        alice.set_nickname(cara_id.clone(), "Cara".into()).unwrap();
        let members = alice.group_members(gid.clone()).unwrap();
        let seen: Vec<_> = members
            .iter()
            .map(|m| (m.identity_id.as_str(), m.name.as_str(), m.is_self))
            .collect();
        assert_eq!(
            seen,
            [
                (alice_id.as_str(), "", true),
                (cara_id.as_str(), "Cara", false),
                (bob_id.as_str(), "", false),
            ]
        );
        // Everyone sees themselves first.
        assert_eq!(bob.group_members(gid.clone()).unwrap()[0].identity_id, bob_id);

        alice
            .remove_group_member(gid.clone(), members[1].credential_id.clone())
            .unwrap();
        let left: Vec<_> = alice
            .group_members(gid.clone())
            .unwrap()
            .into_iter()
            .map(|m| m.identity_id)
            .collect();
        assert_eq!(left, [alice_id, bob_id]);
        assert!(alice.group_members(cara_id).is_err());
        cleanup(dirs);
    }

    /// Invite `who` and let them in.
    fn let_in(host: &NemoClient, who: &NemoClient, gid: &str) {
        let invite = host.mint_group_invite(gid.into()).unwrap();
        host.admit_join(who.accept_group_invite(invite).unwrap()).unwrap();
    }

    fn remove(host: &NemoClient, who: &NemoClient, gid: &str) {
        let id = who.identity_id_hex().unwrap();
        let members = host.group_members(gid.into()).unwrap();
        let member = members.into_iter().find(|m| m.identity_id == id).unwrap();
        host.remove_group_member(gid.into(), member.credential_id).unwrap();
    }

    fn new_texts(client: &NemoClient) -> Vec<String> {
        client.fetch_now().unwrap().into_iter().map(|r| r.text).collect()
    }

    #[test]
    fn a_removed_member_can_come_back() {
        let ([alice, bob, cara], dirs, gid) = crew("back");
        alice.send_group_text(gid.clone(), "first".into()).unwrap();
        assert_eq!(new_texts(&bob), ["first"]);
        let mut bob = bob;
        // Bob may learn that he was removed before he accepts, or only afterwards.
        for (round, knows) in [(1, true), (2, false)] {
            remove(&alice, &bob, &gid);
            if knows {
                assert!(new_texts(&bob).is_empty());
                assert!(!bob.list_groups().unwrap()[0].is_member);
            }
            alice.send_group_text(gid.clone(), format!("without Bob {round}")).unwrap();
            let_in(&alice, &bob, &gid);
            alice.send_group_text(gid.clone(), format!("back {round}")).unwrap();
            assert_eq!(new_texts(&bob), [format!("back {round}")]);
            let groups = bob.list_groups().unwrap();
            assert_eq!(groups.len(), 1);
            assert!(groups[0].is_member);
            assert_eq!(bob.group_members(gid.clone()).unwrap().len(), 3);
            assert_eq!(bob.test_epoch(&gid), alice.test_epoch(&gid));

            bob = reopen(bob, &dirs[1]);
            assert_eq!(bob.list_groups().unwrap().len(), 1);
            bob.send_group_text(gid.clone(), format!("thanks {round}")).unwrap();
            let thanks = format!("thanks {round}");
            assert!(new_texts(&alice).contains(&thanks));
            assert!(new_texts(&cara).contains(&thanks));
        }
        // What was said before stays.
        let kept: Vec<_> = bob.inbox().unwrap().into_iter().map(|r| r.text).collect();
        assert_eq!(kept, ["first", "back 1", "thanks 1", "back 2", "thanks 2"]);
        cleanup(dirs);
    }

    #[test]
    fn simultaneous_commits_do_not_split_the_group() {
        let ([alice, bob, cara], dirs, gid) = crew("race");
        // Both change the group before either has seen the other's Commit.
        // Alice's lands first; Bob has written a message in between.
        let cara_cred = cara.test_group(&gid, |inner, id| {
            group_parts(inner, id).unwrap().1.mls.credential_id()
        });
        alice.test_group(&gid, |inner, id| {
            start_change(inner, id, GroupOp::Update).unwrap()
        });
        bob.test_group(&gid, |inner, id| {
            start_change(inner, id, GroupOp::Remove { credential_id: cara_cred }).unwrap()
        });
        bob.send_text_unprepared(&gid, "crossing");

        for _ in 0..3 {
            for c in [&alice, &bob] {
                c.fetch_now().unwrap();
            }
        }
        // Bob's removal was staged again on top of Alice's Commit.
        assert_eq!(alice.test_epoch(&gid), bob.test_epoch(&gid));
        assert_eq!(alice.list_groups().unwrap()[0].member_count, 2);
        assert_eq!(bob.list_groups().unwrap()[0].member_count, 2);
        assert!(alice.inbox().unwrap().iter().any(|r| r.text == "crossing"));

        alice.send_group_text(gid.clone(), "from alice".into()).unwrap();
        bob.send_group_text(gid.clone(), "from bob".into()).unwrap();
        bob.fetch_now().unwrap();
        alice.fetch_now().unwrap();
        assert!(bob.inbox().unwrap().iter().any(|r| r.text == "from alice"));
        assert!(alice.inbox().unwrap().iter().any(|r| r.text == "from bob"));
        for c in [&alice, &bob] {
            assert!(c.inbox().unwrap().iter().all(|r| r.kind != "lost"));
        }
        cleanup(dirs);
    }

    #[test]
    fn group_change_that_never_reached_the_host_is_repeated() {
        let ([alice, bob], dirs, gid) = crew("lost-commit");
        let bob_cred = bob.test_group(&gid, |inner, id| {
            group_parts(inner, id).unwrap().1.mls.credential_id()
        });
        // Staged and saved, but the connection dropped before the append.
        alice.test_group(&gid, |inner, id| {
            let (session, g) = group_parts(inner, id).unwrap();
            let op = GroupOp::Remove { credential_id: bob_cred };
            g.outbox.change = g.mls.stage(session.install.mls_provider(), *id, op).unwrap();
            persist(inner).unwrap();
        });
        let alice = reopen(alice, &dirs[0]);
        alice.fetch_now().unwrap();
        alice.fetch_now().unwrap();
        assert_eq!(alice.list_groups().unwrap()[0].member_count, 1);

        // The group is free for the next change.
        let invite = alice.mint_group_invite(gid.clone()).unwrap();
        let cara_dir = temp_dir("nemo-ffi-lost-commit-c");
        let cara = client_at(&cara_dir);
        cara.register(alice.home_url().unwrap()).unwrap();
        alice
            .admit_join(cara.accept_group_invite(invite).unwrap())
            .unwrap();
        cara.fetch_now().unwrap();
        assert_eq!(cara.list_groups().unwrap()[0].member_count, 2);
        cleanup(dirs);
        cleanup([cara_dir]);
    }

    #[test]
    fn refused_or_forgotten_commit_does_not_block_the_group() {
        let ([alice, bob], dirs, gid) = crew("stuck");
        // An earlier version left a Commit staged without a record of it.
        alice.test_group(&gid, |inner, id| {
            let (session, g) = group_parts(inner, id).unwrap();
            g.mls.self_update(session.install.mls_provider()).unwrap();
        });
        alice.fetch_now().unwrap();
        let bob_cred = bob.test_group(&gid, |inner, id| {
            group_parts(inner, id).unwrap().1.mls.credential_id()
        });
        alice
            .remove_group_member(gid.clone(), ids::to_hex(&bob_cred))
            .unwrap();
        assert_eq!(alice.list_groups().unwrap()[0].member_count, 1);

        // The host refuses a removed member.
        let err = bob.test_group(&gid, |inner, id| {
            start_change(inner, id, GroupOp::Update).unwrap_err()
        });
        assert!(err.to_string().contains("denied"));
        bob.test_group(&gid, |inner, id| {
            let (_, g) = group_parts(inner, id).unwrap();
            assert!(g.outbox.change.is_none() && !g.mls.has_pending_commit());
            // The next key update waits instead of being refused on every poll.
            g.mls.set_last_own_update_for_test(SystemTime::UNIX_EPOCH);
            update_if_due(inner, id).unwrap();
            let (_, g) = group_parts(inner, id).unwrap();
            assert_eq!(g.refusal.tries, 1);
            g.refusal.retry_at = 0;
            update_if_due(inner, id).unwrap_err();
            assert_eq!(group_parts(inner, id).unwrap().1.refusal.tries, 2);
        });
        cleanup(dirs);
    }

    #[test]
    fn group_file_is_downloaded_later_when_the_host_is_away() {
        let ([alice, bob], dirs, gid) = crew("file-later");
        alice
            .send_group_file(gid.clone(), "crew.bin".into(), "x/y".into(), b"bytes".to_vec())
            .unwrap();
        let home = bob.home_url().unwrap();
        let set_host = |c: &NemoClient, base: &str| {
            c.test_group(&gid, |inner, id| {
                let session = inner.registered().unwrap();
                let g = session.groups.iter_mut().find(|g| g.group_id == *id);
                g.unwrap().host_base = base.to_owned();
            });
        };
        set_host(&bob, "https://127.0.0.1:9");
        assert!(bob.fetch_now().unwrap().iter().all(|r| r.kind != "file"));

        // The message itself is gone from the mailbox; the file still comes.
        let bob = reopen(bob, &dirs[1]);
        set_host(&bob, &home);
        bob.inner.lock().unwrap().files[0].retry_at = 0;
        let rows = bob.fetch_now().unwrap();
        let file = rows.iter().find(|r| r.kind == "file").expect("the file");
        assert_eq!(file.file_bytes, b"bytes");
        assert!(!file.sender_id.is_empty());
        assert!(bob.fetch_now().unwrap().is_empty());
        cleanup(dirs);
    }

    #[test]
    fn group_sender_survives_reopen() {
        let ([alice, bob], dirs, gid) = crew("sender");
        let alice_id = alice.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "Alice".into())
            .unwrap();
        alice.send_group_text(gid.clone(), "hi".into()).unwrap();
        alice
            .send_group_file(gid, "a.txt".into(), "text/plain".into(), b"a".to_vec())
            .unwrap();
        bob.fetch_now().unwrap();
        let bob = reopen(bob, &dirs[1]);
        let rows = bob.inbox().unwrap();
        for text in ["hi", "a.txt"] {
            let row = rows.iter().find(|r| r.text == text).unwrap();
            assert_eq!(row.sender_id, alice_id);
            assert_eq!(row.sender_name, "Alice");
        }
        cleanup(dirs);
    }

    #[test]
    fn undelivered_messages_are_kept_as_long_as_their_timer() {
        for (secs, bucket) in [
            (0, TtlBucket::DEFAULT),
            (30, TtlBucket::SECONDS_60),
            (3_600, TtlBucket::HOUR),
            (86_400, TtlBucket::DAY),
            (604_800, TtlBucket::DEFAULT),
        ] {
            let mut timers = HashMap::new();
            set_timer(&mut timers, "c", 1, secs);
            assert_eq!(ttl_for(&timers, "c"), bucket, "{secs}");
            let kept = bucket.ttl_secs().unwrap_or(u64::MAX);
            assert!(kept >= secs);
        }
    }

    #[test]
    fn disappearing_messages_leave_earlier_ones_alone() {
        let ([alice, bob], dirs, gid) = crew("timer");
        alice.send_group_text(gid.clone(), "keep".into()).unwrap();
        let old = alice.send_group_text(gid.clone(), "keep too".into()).unwrap();
        alice.set_disappear(gid.clone(), 1).unwrap();
        alice.react(gid.clone(), old.conv_seq, "👍".into()).unwrap();
        alice.send_group_text(gid.clone(), "gone".into()).unwrap();
        alice.set_disappear(gid.clone(), 0).unwrap();
        alice.send_group_text(gid.clone(), "after".into()).unwrap();
        bob.fetch_now().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        for (c, dir) in [(alice, &dirs[0]), (bob, &dirs[1])] {
            c.expire_now().unwrap();
            let c = reopen(c, dir);
            c.expire_now().unwrap();
            let rows = c.inbox().unwrap();
            let shown: Vec<_> = rows
                .iter()
                .filter(|r| !r.hidden && r.kind.is_empty())
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(shown, ["keep", "keep too", "after"]);
            assert!(rows.iter().any(|r| r.kind == "reaction" && !r.hidden));
            assert_eq!(c.disappear_secs(gid.clone()).unwrap(), 0);
        }
        cleanup(dirs);
    }

    #[test]
    fn pending_join_survives_unlock() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-pend-a");
        let bob_dir = temp_dir("nemo-ffi-pend-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let gid = alice.create_group("crew".into()).unwrap();
        let invite = alice.mint_group_invite(gid.clone()).unwrap();
        let join = bob.accept_group_invite(invite).unwrap();
        drop(bob);
        let bob2 = NemoClient::open_at(
            bob_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let _ = alice.admit_join(join).unwrap();
        let _ = bob2.fetch_now().unwrap();
        assert_eq!(bob2.list_groups().unwrap().len(), 1);
        drop(alice);
        drop(bob2);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn group_nickname_survives_reopen() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-gname-a");
        let alice = client_at(&alice_dir);
        alice.register(base).unwrap();
        let gid = alice.create_group("crew".into()).unwrap();
        assert_eq!(alice.list_groups().unwrap()[0].nickname, "crew");
        drop(alice);
        let alice2 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let groups = alice2.list_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].group_id, gid);
        assert_eq!(groups[0].nickname, "crew");
        drop(alice2);
        let _ = fs::remove_dir_all(&alice_dir);
    }

    #[test]
    fn group_name_sync_and_sender_attribution() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-gsync-a");
        let bob_dir = temp_dir("nemo-ffi-gsync-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "Bob".into())
            .unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "Alice".into())
            .unwrap();
        let gid = alice.create_group("crew".into()).unwrap();
        let invite = alice.mint_group_invite(gid.clone()).unwrap();
        let join = bob.accept_group_invite(invite).unwrap();
        alice.admit_join(join).unwrap();
        // Admit syncs the display name over 1:1; the Welcome may land in
        // either order, so the joiner applies whichever arrives first.
        let _ = bob.fetch_now().unwrap();
        let groups = bob.list_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].nickname, "crew");

        alice.send_group_text(gid.clone(), "hi crew".into()).unwrap();
        let rows = bob.fetch_now().unwrap();
        let msg = rows.iter().find(|r| r.text == "hi crew").expect("group text");
        assert_eq!(msg.sender_id, alice_id);
        assert_eq!(msg.sender_name, "Alice");
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn a_member_is_not_admitted_twice() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-twice-a");
        let bob_dir = temp_dir("nemo-ffi-twice-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let gid = alice.create_group("crew".into()).unwrap();
        let joins: Vec<String> = (0..2)
            .map(|_| {
                let invite = alice.mint_group_invite(gid.clone()).unwrap();
                bob.accept_group_invite(invite).unwrap()
            })
            .collect();
        // The second request does not replace the first, also after a restart.
        drop(bob);
        let bob = NemoClient::open_at(
            bob_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let first = alice.admit_join(joins[0].clone()).unwrap();
        let second = alice.admit_join(joins[1].clone()).unwrap();
        assert_eq!(first, second);
        assert_eq!(alice.group_members(gid.clone()).unwrap().len(), 2);

        let _ = bob.fetch_now().unwrap();
        assert_eq!(bob.group_members(gid.clone()).unwrap().len(), 2);
        alice.send_group_text(gid, "hi crew".into()).unwrap();
        let rows = bob.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "hi crew"));
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn bound_invite_requires_inviter_and_proof() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-bnd-a");
        let bob_dir = temp_dir("nemo-ffi-bnd-b");
        let carol_dir = temp_dir("nemo-ffi-bnd-c");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        let carol = client_at(&carol_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base.clone()).unwrap();
        carol.register(base).unwrap();
        let bob_uri = bob.mint_share_uri().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        alice.add_contact(bob_uri, "Bob".into()).unwrap();
        let gid = alice.create_group("crew".into()).unwrap();
        let carol_invite = alice.mint_group_invite(gid.clone()).unwrap();
        let carol_join = carol.accept_group_invite(carol_invite).unwrap();
        alice.admit_join(carol_join).unwrap();
        let _ = carol.fetch_now().unwrap();
        let invite = alice.mint_bound_group_invite(gid.clone(), bob_id).unwrap();
        let join = bob.accept_group_invite(invite).unwrap();
        // Host-stored salt is the source of truth: any live member with a
        // valid proof can admit. A join without a proof still fails.
        let req = parse_join_request(&join).unwrap();
        let stripped = join_request_uri(
            req.group_id,
            req.pending_id,
            &req.key_package,
            req.signing_pk,
            req.cap,
            req.hpke,
            req.credential_id,
            req.nonce,
            None,
            req.invitee_binding,
        );
        let denied = carol.admit_join(stripped).unwrap_err();
        // The invitee proof is now required and checked first, so a proof-stripped
        // join is denied for the missing proof (still a denial — the point of the test).
        assert!(denied.to_string().to_lowercase().contains("proof"));
        carol.admit_join(join).unwrap();
        let _ = bob.fetch_now().unwrap();
        assert_eq!(bob.list_groups().unwrap().len(), 1);
        drop(alice);
        drop(bob);
        drop(carol);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
        let _ = fs::remove_dir_all(&carol_dir);
    }

    #[test]
    fn one_to_one_and_group_attachments() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-fa");
        let bob_dir = temp_dir("nemo-ffi-fb");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();

        let uri = alice.mint_share_uri().unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        bob.add_contact(uri, "Alice".into()).unwrap();
        bob.send_file(
            alice_id.clone(),
            "note.txt".into(),
            "text/plain".into(),
            b"hello file".to_vec(),
        )
        .unwrap();
        let dm = alice.fetch_now().unwrap();
        assert_eq!(dm.len(), 1);
        assert_eq!(dm[0].file_name, "note.txt");
        assert_eq!(dm[0].file_bytes, b"hello file");

        let gid = alice.create_group("files".into()).unwrap();
        let invite = alice.mint_group_invite(gid.clone()).unwrap();
        let join = bob.accept_group_invite(invite).unwrap();
        let bob_cred = alice.admit_join(join).unwrap();
        let _ = bob.fetch_now().unwrap();

        let sent = alice
            .send_group_file(
                gid.clone(),
                "crew.bin".into(),
                "application/octet-stream".into(),
                b"group-bytes".to_vec(),
            )
            .unwrap();
        assert!(!sent.fetch_token.is_empty());
        let rows = bob.fetch_now().unwrap();
        let file = rows
            .iter()
            .find(|r| r.file_name == "crew.bin")
            .expect("group file");
        assert_eq!(file.file_bytes, b"group-bytes");
        let token = file.fetch_token.clone();
        assert_eq!(
            alice
                .fetch_group_file(gid.clone(), token.clone())
                .unwrap()
                .len(),
            262_144
        );

        alice.remove_group_member(gid.clone(), bob_cred).unwrap();
        let err = bob.fetch_group_file(gid, token).unwrap_err();
        assert!(err.to_string().to_lowercase().contains("denied"));

        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn inbox_history_survives_reopen() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-hist-a");
        let bob_dir = temp_dir("nemo-ffi-hist-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();

        bob.send_text(alice_id.clone(), "persist-me".into()).unwrap();
        let got = alice.fetch_now().unwrap();
        assert_eq!(got[0].text, "persist-me");

        bob.send_file(
            alice_id.clone(),
            "note.txt".into(),
            "text/plain".into(),
            b"hello file".to_vec(),
        )
        .unwrap();
        let files = alice.fetch_now().unwrap();
        assert!(files.iter().any(|r| r.file_bytes == b"hello file"));

        drop(alice);
        drop(bob);

        let alice2 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let inbox = alice2.inbox().unwrap();
        assert!(
            inbox.iter().any(|r| r.text == "persist-me" && !r.hidden && !r.outgoing),
            "text row missing after reopen"
        );
        assert!(
            inbox.iter().any(|r| r.file_bytes == b"hello file" && !r.outgoing),
            "file bytes missing after reopen"
        );

        alice2
            .send_text(bob_id.clone(), "after-reopen".into())
            .unwrap();
        let bob2 = NemoClient::open_at(
            bob_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let again = bob2.fetch_now().unwrap();
        assert!(again.iter().any(|r| r.text == "after-reopen" && !r.outgoing));
        // Outgoing row on alice survives with a higher conv_seq than pre-reopen traffic.
        let sent = alice2.inbox().unwrap();
        assert!(sent.iter().any(|r| r.text == "after-reopen" && r.outgoing));

        drop(alice2);
        let alice3 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let reloaded = alice3.inbox().unwrap();
        assert!(
            reloaded.iter().any(|r| r.text == "after-reopen" && r.outgoing),
            "outgoing flag must survive vault reload"
        );
        assert!(
            reloaded.iter().any(|r| r.text == "persist-me" && !r.outgoing),
            "incoming rows must stay non-outgoing after reload"
        );

        drop(alice3);
        drop(bob2);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn react_delete_disappear_survive_reopen() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-i8a");
        let bob_dir = temp_dir("nemo-ffi-i8b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();

        let sent = bob.send_text(alice_id.clone(), "hello".into()).unwrap();
        let got = alice.fetch_now().unwrap();
        assert_eq!(got[0].text, "hello");

        alice
            .react(bob_id.clone(), sent.conv_seq, "👍".into())
            .unwrap();
        let reacted = bob.fetch_now().unwrap();
        assert!(reacted
            .iter()
            .any(|r| r.kind == "reaction" && r.emoji == "👍"));

        // Toggle: same emoji again removes the reaction (multi-emoji per user allowed).
        alice
            .react(bob_id.clone(), sent.conv_seq, "❤️".into())
            .unwrap();
        let reacted2 = bob.fetch_now().unwrap();
        assert!(reacted2
            .iter()
            .any(|r| r.kind == "reaction" && r.emoji == "❤️"));
        alice
            .react(bob_id.clone(), sent.conv_seq, "👍".into())
            .unwrap();
        let untoggled = bob.fetch_now().unwrap();
        assert!(untoggled
            .iter()
            .any(|r| r.kind == "reaction_removed" && r.emoji == "👍"));

        // Reply plumbing: reply_to survives the wire.
        let reply = bob
            .send_text_with_reply(alice_id.clone(), "re: hello".into(), sent.conv_seq)
            .unwrap();
        assert_eq!(reply.reply_to, sent.conv_seq);
        let got_reply = alice.fetch_now().unwrap();
        assert!(got_reply.iter().any(|r| r.reply_to == sent.conv_seq));

        alice
            .delete_message(bob_id.clone(), sent.conv_seq, false, String::new())
            .unwrap();
        let deleted = bob.fetch_now().unwrap();
        // Hard delete: transient `removed` marker, never a `deleted` bubble.
        assert!(deleted.iter().any(|r| r.kind == "removed"));
        assert!(!deleted.iter().any(|r| r.kind == "deleted"));
        // Target + its reactions are completely removed, not tombstoned.
        assert!(!bob
            .inbox()
            .unwrap()
            .iter()
            .any(|r| r.conv_seq == sent.conv_seq));
        // Quote on the reply is hidden (cleared), not tombstoned.
        assert!(bob
            .inbox()
            .unwrap()
            .iter()
            .filter(|r| r.reply_to != 0)
            .all(|r| r.reply_to != sent.conv_seq));

        alice.set_disappear(bob_id.clone(), 1).unwrap();
        let _ = bob.fetch_now().unwrap();
        alice.set_nickname(bob_id.clone(), "Bobby".into()).unwrap();
        assert_eq!(
            alice
                .list_contacts()
                .unwrap()
                .into_iter()
                .find(|c| c.identity_id == bob_id)
                .unwrap()
                .nickname,
            "Bobby"
        );
        drop(alice);
        let alice2 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(alice2.disappear_secs(bob_id.clone()).unwrap(), 1);
        assert_eq!(
            alice2
                .list_contacts()
                .unwrap()
                .into_iter()
                .find(|c| c.identity_id == bob_id)
                .unwrap()
                .nickname,
            "Bobby"
        );
        // Rows may already be expired if disappear=1 and wall time advanced since displayed_at.
        assert!(
            !alice2.inbox().unwrap().is_empty(),
            "alice inbox empty after reopen"
        );

        drop(bob);
        let bob2 = NemoClient::open_at(
            bob_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert!(
            !bob2
                .inbox()
                .unwrap()
                .iter()
                .any(|r| r.conv_seq == sent.conv_seq),
            "deleted target must stay removed after reopen"
        );

        alice2
            .send_text(bob_id.clone(), "ephemeral".into())
            .unwrap();
        let ep = bob2.fetch_now().unwrap();
        assert!(ep.iter().any(|r| r.text == "ephemeral"));
        std::thread::sleep(std::time::Duration::from_secs(2));
        let expired = bob2.expire_now().unwrap();
        assert!(expired.iter().any(|r| r.kind == "expired"));

        drop(alice2);
        drop(bob2);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    /// Needs a relay. Run with `NEMO_TEST_TURN=1` and the `NEMO_TURN_URL` and
    /// `NEMO_TURN_SECRET` of a coturn.
    #[test]
    fn call_answered_late_has_audio_and_ends_when_the_peer_dies() {
        if std::env::var("NEMO_TEST_TURN").is_err() {
            eprintln!("skip relay call test: NEMO_TEST_TURN is not set");
            return;
        }
        let wait_for = |secs: u64, what: &str, done: &mut dyn FnMut() -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
            while !done() {
                assert!(std::time::Instant::now() < end, "timed out: {what}");
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        };
        let base = serve_home();
        let dirs = [0, 1].map(|i| temp_dir(&format!("nemo-ffi-relay-{i}")));
        let [alice, bob] = [0, 1].map(|i| client_at(&dirs[i]));
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let bob_id = alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();

        alice.start_call(bob_id).unwrap();
        // Longer than a connection attempt may take once it has started.
        std::thread::sleep(std::time::Duration::from_secs(22));
        bob.fetch_now().unwrap();
        let ringing = bob.call_view().unwrap().expect("ringing");
        bob.answer_call(ringing.call_id).unwrap();
        alice.fetch_now().unwrap();
        wait_for(20, "audio from the caller", &mut || bob.received_rtp().unwrap() > 0);
        wait_for(20, "audio from the callee", &mut || alice.received_rtp().unwrap() > 0);

        // Audio does not wait for the engine.
        {
            let _busy = alice.inner.lock().unwrap();
            alice.push_capture_pcm(vec![0; 1920], 48_000, 1).unwrap();
            alice.pull_playback_pcm(960).unwrap();
        }

        // Pictures go through as well, and the camera is off again when it says so.
        assert!(alice.call_view().unwrap().unwrap().video);
        assert!(bob.call_view().unwrap().unwrap().video);
        let picture = CameraPicture {
            width: 64,
            height: 48,
            y: vec![200; 64 * 48],
            u: vec![128; 32 * 24],
            v: vec![128; 32 * 24],
            y_stride: 64,
            uv_stride: 32,
            uv_step: 1,
            turn: 90,
        };
        alice.push_camera(picture.clone()).unwrap();
        assert!(alice.wait_picture(true, 0, 50).unwrap().is_none());
        alice.set_camera(true).unwrap();
        let mut seen = 0;
        wait_for(20, "a picture", &mut || {
            alice.push_camera(picture.clone()).unwrap();
            let Some(shown) = bob.wait_picture(false, seen, 20).unwrap() else {
                return false;
            };
            seen = shown.number;
            shown.rgba.len() == 48 * 64 * 4 && (shown.width, shown.height) == (48, 64)
        });
        let own = alice.wait_picture(true, 0, 0).unwrap().unwrap();
        assert_eq!((own.width, own.height, &own.rgba[..4]), (48, 64, &[200, 200, 200, 255][..]));
        alice.set_camera(false).unwrap();
        wait_for(20, "the camera to be off", &mut || {
            let shown = bob.wait_picture(false, seen, 20).unwrap();
            seen = shown.as_ref().map_or(seen, |shown| shown.number);
            shown.is_some_and(|shown| shown.rgba.is_empty() && shown.width == 0)
        });
        // Without the camera on there is nothing to film.
        alice.film().unwrap();

        // Bob's app dies without a word.
        let call = bob.inner.lock().unwrap().live_call.take().unwrap();
        block_on(call.close()).unwrap();
        let mut rows = Vec::new();
        wait_for(60, "the dead call to end", &mut || {
            rows.extend(alice.expire_now().unwrap());
            rows.iter().any(|r| r.kind == "call_end")
        });
        assert!(alice.call_view().unwrap().is_none());
        assert!(alice.audio_call().unwrap().is_none());
        cleanup(dirs);
    }

    /// Needs a relay, like the test above, that listens on all addresses of this machine. Its
    /// `NEMO_TURN_URL` has `{host}` in place of the address.
    #[test]
    fn a_call_between_two_networks_has_sound_on_both_sides() {
        let everywhere = std::env::var("NEMO_TURN_URL").is_ok_and(|url| url.contains("{host}"));
        // Documentation address (RFC 5737). This only looks for the way there.
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        let network = socket.connect("192.0.2.1:9").and_then(|()| socket.local_addr());
        let (Ok(network), true, Ok(_)) = (network, everywhere, std::env::var("NEMO_TEST_TURN"))
        else {
            eprintln!("skip relay call test: no second address, or no relay on it");
            return;
        };
        let (base, server) = serve_home_state();
        // The app speaks HTTP only with this machine, so Bob's way is through a web server that
        // he reaches at the other address.
        let listener = runtime()
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let front = format!("http://{}", listener.local_addr().unwrap());
        let named = format!("{}:8443", network.ip()).parse::<axum::http::HeaderValue>().unwrap();
        let app = router(server).layer(axum::middleware::map_request(
            move |mut req: axum::extract::Request| {
                req.headers_mut().insert("x-forwarded-host", named.clone());
                std::future::ready(req)
            },
        ));
        runtime().spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let dirs = [0, 1].map(|i| temp_dir(&format!("nemo-ffi-networks-{i}")));
        let [alice, bob] = [0, 1].map(|i| client_at(&dirs[i]));
        alice.register(base).unwrap();
        bob.register(front).unwrap();
        let relay = |client: &NemoClient| turn_config(&client.inner.lock().unwrap()).unwrap().url;
        assert!(relay(&alice).starts_with("turn:127.0.0.1:"));
        assert!(relay(&bob).starts_with(&format!("turn:{}:", network.ip())));

        let bob_id = alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice.start_call(bob_id).unwrap();
        bob.fetch_now().unwrap();
        let ringing = bob.call_view().unwrap().expect("ringing");
        bob.answer_call(ringing.call_id).unwrap();
        alice.fetch_now().unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while alice.received_rtp().unwrap() == 0 || bob.received_rtp().unwrap() == 0 {
            assert!(std::time::Instant::now() < end, "no sound between the networks");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        cleanup(dirs);
    }

    /// Needs a relay, like the test above.
    #[test]
    fn two_who_call_each_other_at_once_get_one_call() {
        if std::env::var("NEMO_TEST_TURN").is_err() {
            eprintln!("skip relay call test: NEMO_TEST_TURN is not set");
            return;
        }
        let (_server, [alice, bob], [alice_id, bob_id], dirs) = friends("crossed");
        // Both have called, and neither has heard of it. The one whose call stays comes first.
        let cross = || {
            let hers = alice.start_call(bob_id.clone()).unwrap().text;
            let his = bob.start_call(alice_id.clone()).unwrap().text;
            if hers < his {
                ([&alice, &bob], [hers, his])
            } else {
                ([&bob, &alice], [his, hers])
            }
        };
        let view = |client: &NemoClient| client.call_view().unwrap().map(|v| (v.phase, v.call_id));
        let calling = |id: &String| Some(("calling".to_string(), id.clone()));
        let lines = |client: &NemoClient, id: &String| {
            let rows = client.inbox().unwrap().into_iter();
            rows.filter(|r| r.emoji == *id).map(|r| r.kind).collect::<Vec<_>>()
        };

        let ([stays, gives_way], [id, other]) = cross();
        assert!(stays.fetch_now().unwrap().is_empty());
        assert_eq!(view(stays), calling(&id));
        assert!(stays.answer_crossed_call().unwrap().is_none());
        // No ringing on the other side, and its chat still has one line.
        let changed = gives_way.fetch_now().unwrap();
        assert_eq!(changed.len(), 1);
        assert!(changed[0].outgoing && changed[0].emoji == id);
        assert_eq!(view(gives_way), calling(&id));
        let answer = gives_way.answer_crossed_call().unwrap().unwrap();
        assert_eq!((answer.kind.as_str(), &answer.text), ("call_answer", &id));
        assert!(gives_way.answer_crossed_call().unwrap().is_none());
        let rows = stays.fetch_now().unwrap();
        assert_eq!(rows.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["call_answer"]);
        for client in [stays, gives_way] {
            assert_eq!(view(client), Some(("live".into(), id.clone())));
            assert!(lines(client, &other).is_empty());
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while client.received_rtp().unwrap() == 0 {
                assert!(std::time::Instant::now() < end, "no audio");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        // Its app may still know only the call that it started.
        gives_way.end_call_by_id(other).unwrap();
        stays.fetch_now().unwrap();
        assert!(view(stays).is_none() && view(gives_way).is_none());
        for client in [stays, gives_way] {
            assert_eq!(lines(client, &id), ["call_invite", "call_answer", "call_end"]);
        }

        // Hung up before the other call was answered.
        let ([stays, gives_way], [_, other]) = cross();
        gives_way.fetch_now().unwrap();
        assert_eq!(gives_way.end_call_by_id(other).unwrap().kind, "call_reject");
        assert!(gives_way.answer_crossed_call().is_err());
        stays.fetch_now().unwrap();
        assert!(view(stays).is_none() && view(gives_way).is_none());

        // The one whose call stays hangs up before the other one hears of anything.
        let ([stays, gives_way], [_, _]) = cross();
        stays.end_call().unwrap();
        gives_way.fetch_now().unwrap();
        stays.fetch_now().unwrap();
        assert!(gives_way.answer_crossed_call().is_err());
        assert!(view(stays).is_none() && view(gives_way).is_none());

        // It rings already, and then the button for a call of one's own is pressed.
        let hers = alice.start_call(bob_id.clone()).unwrap().text;
        bob.fetch_now().unwrap();
        assert_eq!(view(&bob), Some(("ringing".into(), hers.clone())));
        let answer = bob.start_call(alice_id.clone()).unwrap();
        assert_eq!((answer.kind.as_str(), &answer.text), ("call_answer", &hers));
        alice.fetch_now().unwrap();
        assert_eq!(view(&alice), Some(("live".into(), hers)));
        alice.end_call().unwrap();
        cleanup(dirs);
    }

    #[test]
    fn call_controls_ignore_expired_and_unrelated_invites_without_turn() {
        let client = NemoClient::create().unwrap();
        let now = now_unix();
        let id = ids::to_hex(&[2; 16]);
        let mut inner = client.inner.lock().unwrap();
        for (byte, expires_at) in [(1, now), (2, now + 30), (3, now + 60)] {
            let call_id = [byte; 16];
            inner.pending_invites.insert(
                ids::to_hex(&call_id),
                PendingInvite {
                    peer: format!("peer-{byte}"),
                    signal: LocalSignal {
                        call_id,
                        sdp: String::new(),
                        dtls_fp: String::new(),
                        ice: vec![],
                    },
                    expires_at,
                },
            );
        }
        drop(inner);
        let view = client.call_view().unwrap().unwrap();
        assert_eq!(view.call_id, id);
        assert_eq!(view.peer_id, "peer-2");
        assert_eq!(view.phase, "ringing");
        assert!(client.end_call_by_id(id.clone()).is_err());
        assert!(client.end_call().is_err());
        assert!(client.reject_call(ids::to_hex(&[1; 16])).is_err());
        let mut inner = client.inner.lock().unwrap();
        let mut live = None;
        let mut peer = None;
        let mut connected = false;
        for sender in ["other", "peer-2"] {
            finish_matching_call(
                sender,
                &[2; 16],
                &mut inner.pending_invites,
                &mut live,
                &mut peer,
                &mut connected,
            );
            assert_eq!(inner.pending_invites.contains_key(&id), sender == "other");
        }
        drop(inner);
        assert_eq!(client.call_view().unwrap().unwrap().peer_id, "peer-3");
    }

    #[test]
    fn one_to_one_call_signaling_through_mailbox() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-call-a");
        let bob_dir = temp_dir("nemo-ffi-call-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        match alice.start_call(bob_id) {
            Err(e) => {
                eprintln!("skip I9 FFI call: {e}");
            }
            Ok(invite) => {
                assert_eq!(invite.kind, "call_invite");
                assert_eq!(alice.call_state().unwrap(), "calling");
                let rows = bob.fetch_now().unwrap();
                let incoming = rows
                    .iter()
                    .find(|r| r.kind == "call_invite")
                    .expect("invite");
                assert_eq!(bob.call_state().unwrap(), "ringing");
                let ring = alice.fetch_now().unwrap();
                assert!(
                    ring.iter().any(|r| r.kind == "call_ringing"),
                    "callee must send call_ringing"
                );
                match bob.answer_call(incoming.text.clone()) {
                    Err(e) => eprintln!("skip I9 FFI answer: {e}"),
                    Ok(answer) => {
                        assert_eq!(answer.kind, "call_answer");
                        let answered = alice.fetch_now().unwrap();
                        assert!(answered.iter().any(|r| r.kind == "call_answer"));
                        assert_eq!(alice.call_state().unwrap(), "live");
                        let ended = alice.end_call().unwrap();
                        assert_eq!(ended.kind, "call_end");
                        let hang = bob.fetch_now().unwrap();
                        assert!(hang.iter().any(|r| r.kind == "call_end"));
                    }
                }
            }
        }
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
        let _ = alice_id;
    }

    #[test]
    fn callee_reject_closes_caller() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-reject-a");
        let bob_dir = temp_dir("nemo-ffi-reject-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        match alice.start_call(bob_id) {
            Err(e) => eprintln!("skip I9 FFI call: {e}"),
            Ok(_) => {
                let incoming = bob
                    .fetch_now()
                    .unwrap()
                    .into_iter()
                    .find(|r| r.kind == "call_invite")
                    .expect("invite");
                let rejected = bob.reject_call(incoming.text).unwrap();
                assert_eq!(rejected.kind, "call_reject");
                assert_eq!(bob.call_state().unwrap(), "idle");
                let rows = alice.fetch_now().unwrap();
                assert!(rows.iter().any(|r| r.kind == "call_reject"));
                assert_eq!(alice.call_state().unwrap(), "idle");
            }
        }
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    /// Two clients of one server that are contacts.
    #[allow(clippy::type_complexity)]
    fn friends(
        name: &str,
    ) -> (
        nemo_server::AppState,
        [Arc<NemoClient>; 2],
        [String; 2],
        [std::path::PathBuf; 2],
    ) {
        let (base, server) = serve_home_state();
        let dirs = ["a", "b"].map(|side| temp_dir(&format!("nemo-ffi-{name}-{side}")));
        let (alice, bob) = (client_at(&dirs[0]), client_at(&dirs[1]));
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        let ids = [&alice, &bob].map(|c| c.identity_id_hex().unwrap());
        (server, [alice, bob], ids, dirs)
    }

    fn texts(client: &NemoClient) -> Vec<String> {
        let rows = client.inbox().unwrap();
        rows.into_iter()
            .map(|r| r.text)
            .filter(|t| !t.is_empty())
            .collect()
    }

    #[test]
    fn only_the_meant_message_is_deleted() {
        let (_server, [alice, bob], [alice_id, bob_id], dirs) = friends("del");
        // Both write before they hear from each other, so both messages have the same number.
        let hers = alice.send_text(bob_id.clone(), "from alice".into()).unwrap();
        let his = bob.send_text(alice_id.clone(), "from bob".into()).unwrap();
        assert_eq!(hers.conv_seq, his.conv_seq);
        alice.fetch_now().unwrap();
        bob.fetch_now().unwrap();
        let removed = alice
            .delete_message(bob_id.clone(), his.conv_seq, false, String::new())
            .unwrap();
        assert!(!removed.outgoing);
        bob.fetch_now().unwrap();
        for client in [&alice, &bob] {
            assert_eq!(texts(client), ["from alice"]);
        }

        // Up to 0.13.2 a request did not say whose message it means.
        let old = |target| {
            let mut inner = alice.inner.lock().unwrap();
            let seq = bump_seq(&mut inner.next_seq, &bob_id);
            let body = AppBody::Delete {
                target,
                author: None,
            };
            transmit_app(&mut inner, &bob_id, body, now_unix(), seq).unwrap();
        };
        let second = bob.send_text(alice_id, "second".into()).unwrap();
        old(hers.conv_seq);
        bob.fetch_now().unwrap();
        assert_eq!(texts(&bob), ["second"]);
        old(second.conv_seq);
        bob.fetch_now().unwrap();
        assert!(texts(&bob).is_empty());
        drop((alice, bob));
        cleanup(dirs);
    }

    #[test]
    fn only_the_meant_message_is_deleted_in_a_group() {
        let (_server, [alice, bob], [alice_id, _], dirs) = friends("del-group");
        let group = alice.create_group("g".into()).unwrap();
        let invite = alice.mint_group_invite(group.clone()).unwrap();
        alice
            .admit_join(bob.accept_group_invite(invite).unwrap())
            .unwrap();
        bob.fetch_now().unwrap();
        alice.fetch_now().unwrap();
        let hers = alice
            .send_group_text(group.clone(), "from alice".into())
            .unwrap();
        let his = bob.send_group_text(group.clone(), "from bob".into()).unwrap();
        assert_eq!(hers.conv_seq, his.conv_seq);
        alice.fetch_now().unwrap();
        bob.fetch_now().unwrap();
        bob.delete_message(group.clone(), his.conv_seq, true, String::new())
            .unwrap();
        alice.fetch_now().unwrap();
        for client in [&alice, &bob] {
            assert_eq!(texts(client), ["from alice"]);
        }
        let removed = bob
            .delete_message_for_me(group, hers.conv_seq, false, alice_id.clone())
            .unwrap();
        assert_eq!((removed.outgoing, removed.sender_id), (false, alice_id));
        assert!(texts(&bob).is_empty());
        assert_eq!(texts(&alice), ["from alice"]);
        drop((alice, bob));
        cleanup(dirs);
    }

    #[test]
    fn messages_use_up_no_contact_tokens() {
        let (server, [alice, bob], [alice_id, bob_id], dirs) = friends("tokens");
        let talk = |times: usize| {
            for _ in 0..times {
                alice.send_text(bob_id.clone(), "hi".into()).unwrap();
                bob.fetch_now().unwrap();
                bob.send_text(alice_id.clone(), "hi".into()).unwrap();
                alice.fetch_now().unwrap();
            }
            runtime().block_on(async { server.home.lock().await.token_count() })
        };
        let first = talk(2);
        assert_eq!(talk(5), first);
        drop((alice, bob));
        cleanup(dirs);
    }

    #[test]
    fn candidates_that_come_while_it_rings_are_kept() {
        let (_server, [alice, bob], [alice_id, bob_id], dirs) = friends("late-ice");
        let call_id = [7u8; 16];
        let hex = ids::to_hex(&call_id);
        bob.inner.lock().unwrap().pending_invites.insert(
            hex.clone(),
            PendingInvite {
                peer: alice_id,
                signal: LocalSignal {
                    call_id,
                    sdp: String::new(),
                    dtls_fp: String::new(),
                    ice: vec![],
                },
                expires_at: now_unix() + 60,
            },
        );
        let relay = "candidate:1 1 udp 1 203.0.113.1 9 typ relay raddr 0.0.0.0 rport 0";
        {
            let mut inner = alice.inner.lock().unwrap();
            let body = AppBody::CallIce {
                call_id,
                ice: vec![relay.into()],
            };
            transmit_app(&mut inner, &bob_id, body, now_unix(), 0).unwrap();
        }
        bob.fetch_now().unwrap();
        assert_eq!(
            bob.inner.lock().unwrap().pending_invites[&hex].signal.ice,
            [relay]
        );
        drop((alice, bob));
        cleanup(dirs);
    }

    #[test]
    fn hanging_up_does_not_wait_for_the_network() {
        let (_server, [alice, bob], [_, bob_id], dirs) = friends("hang-up");
        if let Err(e) = alice.start_call(bob_id.clone()) {
            eprintln!("skip hanging up: {e}");
            return;
        }
        for noticed in [false, true] {
            if noticed {
                alice.start_call(bob_id.clone()).unwrap();
            }
            let id = alice.call_view().unwrap().unwrap().call_id;
            let call = alice.audio_call().unwrap().unwrap();
            // Another request holds the client, as on a bad network.
            let mut busy = alice.inner.lock().unwrap();
            let other = Arc::clone(&alice);
            let hang_up = std::thread::spawn(move || other.end_call_by_id(id));
            let start = std::time::Instant::now();
            while !call.is_closed() && start.elapsed().as_secs() < 5 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(call.is_closed(), "the microphone stayed on");
            if noticed {
                release_dead_call(&mut busy);
            }
            drop(busy);
            assert_eq!(hang_up.join().unwrap().unwrap().kind, "call_cancel");
            assert_eq!(alice.call_state().unwrap(), "idle");
        }
        drop((alice, bob));
        cleanup(dirs);
    }

    #[test]
    fn a_passphrase_is_checked_without_a_second_client() {
        let dir = temp_dir("nemo-ffi-check");
        let client = client_at(&dir);
        let check = |words: &str| {
            check_passphrase(dir.to_string_lossy().into_owned(), words.into(), Vec::new())
        };
        check("correct horse").unwrap();
        assert!(check("wrong horse").is_err());
        drop(client);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caller_hangup_before_answer_sends_cancel() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-cancel-a");
        let bob_dir = temp_dir("nemo-ffi-cancel-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        match alice.start_call(bob_id) {
            Err(e) => eprintln!("skip I9 FFI call: {e}"),
            Ok(_) => {
                let _ = bob.fetch_now().unwrap();
                let canceled = alice.end_call().unwrap();
                assert_eq!(canceled.kind, "call_cancel");
                assert_eq!(alice.call_state().unwrap(), "idle");
                let rows = bob.fetch_now().unwrap();
                assert!(rows.iter().any(|r| r.kind == "call_cancel"));
                assert_eq!(bob.call_state().unwrap(), "idle");

                let invite = alice.start_call(bob.identity_id_hex().unwrap()).unwrap();
                let view = alice.call_view().unwrap().unwrap();
                assert_eq!(view.expires_at, invite.sent_at + 60);
                assert!(alice.end_call_by_id("old-call".into()).is_err());
                assert_eq!(alice.call_state().unwrap(), "calling");
                alice.inner.lock().unwrap().dial_deadline = now_unix();
                let expired = alice.expire_now().unwrap();
                assert!(expired.iter().any(|r| r.kind == "call_cancel"));
                assert_eq!(alice.call_state().unwrap(), "idle");
            }
        }
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn idle_refresh_removes_revoked_group_member() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-idle-a");
        let bob_dir = temp_dir("nemo-ffi-idle-b");
        let alice = client_at(&alice_dir);
        let bob = NemoClient::create_at(
            bob_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let mnemonic = bob.take_revocation_mnemonic().unwrap().unwrap();
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        let gid = alice.create_group("crew".into()).unwrap();
        let invite = alice.mint_group_invite(gid).unwrap();
        let join = bob.accept_group_invite(invite).unwrap();
        let _ = alice.admit_join(join).unwrap();
        let _ = bob.fetch_now().unwrap();
        assert_eq!(alice.list_groups().unwrap()[0].member_count, 2);
        alice.test_publish_revocation(mnemonic, bob_id);
        alice.test_mark_discovery_stale();
        let rows = alice.expire_now().unwrap();
        assert!(
            rows.iter().any(|r| r.kind == "revoked"),
            "idle sweep must surface revocation"
        );
        assert_eq!(alice.list_groups().unwrap()[0].member_count, 1);
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn wrong_passphrase_does_not_open_vault() {
        let dir = temp_dir("nemo-ffi-bad-pass");
        let _ = NemoClient::create_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let err = match NemoClient::open_at(
            dir.to_string_lossy().into_owned(),
            "incorrect!!".into(),
            Vec::new(),
        ) {
            Ok(_) => panic!("wrong passphrase opened the vault"),
            Err(e) => e,
        };
        assert!(!err.to_string().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn privacy_private_and_high_survive_unlock() {
        let base = serve_home();
        let dir = temp_dir("nemo-ffi-privacy");
        let alice = NemoClient::create_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        alice.register(base).unwrap();
        assert_eq!(alice.privacy_mode().unwrap(), "normal");
        alice.set_privacy_mode("private".into()).unwrap();
        assert_eq!(alice.privacy_mode().unwrap(), "private");
        alice.set_privacy_mode("high".into()).unwrap();
        assert_eq!(alice.privacy_mode().unwrap(), "high");
        drop(alice);
        let opened = NemoClient::open_at(
            dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(opened.privacy_mode().unwrap(), "high");
        opened.set_privacy_mode("maximum".into()).unwrap();
        assert_eq!(opened.privacy_mode().unwrap(), "maximum");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wakeup_then_fetch_sees_row() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-wake-a");
        let bob_dir = temp_dir("nemo-ffi-wake-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        std::thread::scope(|s| {
            let h = s.spawn(|| alice.wait_wakeup());
            std::thread::sleep(std::time::Duration::from_millis(300));
            bob.send_text(alice_id, "ping".into()).unwrap();
            h.join().unwrap().unwrap();
        });
        let rows = alice.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "ping"));
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn wakeup_after_drain_waits_for_new_mail() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-idle-a");
        let bob_dir = temp_dir("nemo-ffi-idle-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        bob.send_text(alice_id.clone(), "first".into()).unwrap();
        assert!(alice.fetch_now().unwrap().iter().any(|r| r.text == "first"));
        std::thread::scope(|s| {
            let h = s.spawn(|| alice.wait_wakeup());
            std::thread::sleep(std::time::Duration::from_millis(700));
            assert!(!h.is_finished(), "an already fetched row must not wake the client");
            bob.send_text(alice_id, "second".into()).unwrap();
            h.join().unwrap().unwrap();
        });
        assert!(alice.fetch_now().unwrap().iter().any(|r| r.text == "second"));
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    /// The app may be killed while the fetch still sends its acknowledgements.
    /// The messages must be in the vault by then, because the cursor that is
    /// saved with each of these sends skips them.
    #[test]
    fn fetched_messages_are_saved_before_anything_is_sent() {
        type Snapshot = Arc<Mutex<Option<(std::path::PathBuf, std::path::PathBuf)>>>;
        // Copies the vault when the next envelope arrives, as a crash would leave it.
        let armed: Snapshot = Arc::default();
        let hook = armed.clone();
        let app = router(AppState::new()).layer(axum::middleware::from_fn(
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                let hook = hook.clone();
                async move {
                    if req.uri().path() == "/v1/envelopes" {
                        if let Some((from, to)) = hook.lock().unwrap().take() {
                            for file in fs::read_dir(from).unwrap() {
                                let file = file.unwrap();
                                fs::copy(file.path(), to.join(file.file_name())).unwrap();
                            }
                        }
                    }
                    next.run(req).await
                }
            },
        ));
        let listener = runtime()
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        runtime().spawn(async move { axum::serve(listener, app).await.expect("serve") });

        let alice_dir = temp_dir("nemo-ffi-crash-a");
        let crashed_dir = temp_dir("nemo-ffi-crash-copy");
        let alice = client_at(&alice_dir);
        let bob = NemoClient::create().unwrap();
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        bob.send_text(alice_id, "keep me".into()).unwrap();

        *armed.lock().unwrap() = Some((alice_dir.clone(), crashed_dir.clone()));
        let rows = alice.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "keep me"));
        assert!(armed.lock().unwrap().is_none(), "the fetch sent nothing");

        let crashed = NemoClient::open_at(
            crashed_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let _ = crashed.fetch_now();
        assert!(
            crashed.inbox().unwrap().iter().any(|r| r.text == "keep me"),
            "the message is lost when the app is killed during the fetch"
        );
        drop(crashed);
        drop(alice);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&crashed_dir);
    }

    #[test]
    fn protocol_ack_marks_messages_delivered_and_survives_reopen() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-ack-a");
        let bob_dir = temp_dir("nemo-ffi-ack-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        assert_eq!(bob.acked_upto(alice_id.clone()).unwrap(), 0);

        let sent = bob.send_text(alice_id.clone(), "read me".into()).unwrap();
        // Alice's fetch auto-sends a protocol_ack back to Bob.
        let rows = alice.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "read me"));
        let rows = bob.fetch_now().unwrap();
        assert!(rows.iter().all(|r| r.text != "read me"));
        assert_eq!(bob.acked_upto(alice_id.clone()).unwrap(), sent.conv_seq);

        // A second, newer message moves the mark forward (monotonic).
        let sent2 = bob.send_text(alice_id.clone(), "read me too".into()).unwrap();
        alice.fetch_now().unwrap();
        bob.fetch_now().unwrap();
        assert_eq!(bob.acked_upto(alice_id.clone()).unwrap(), sent2.conv_seq);
        assert!(sent2.conv_seq > sent.conv_seq);

        // Marks survive vault reopen (unlock).
        let bob_path = bob_dir.to_string_lossy().into_owned();
        drop(bob);
        let bob2 = NemoClient::open_at(bob_path, "correct horse".into(), Vec::new()).unwrap();
        assert_eq!(bob2.identity_id_hex().unwrap(), bob_id);
        assert_eq!(bob2.acked_upto(alice_id).unwrap(), sent2.conv_seq);
        drop(alice);
        drop(bob2);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn binding_gossip_tripwire_still_fires_after_rehome() {
        // Gossip is cached per (seq, server): steady-state resends are
        // skipped, but a rehome (new seq) must still reach the peer and heal
        // the pin. Proved end to end over federated servers: without the
        // fresh gossip Bob's reply would still target the disabled old
        // mailbox and never arrive.
        let (a_base, a_state) = serve_home_state();
        let (b_base, b_state) = serve_home_state();
        pin_servers(&a_state, &b_state);
        let alice_dir = temp_dir("nemo-ffi-gossip-a");
        let bob_dir = temp_dir("nemo-ffi-gossip-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(a_base.clone()).unwrap();
        bob.register(a_base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();
        // Warm the gossip cache on both sides with pre-rehome traffic.
        for i in 0..2 {
            alice.send_text(bob_id.clone(), format!("a{i}")).unwrap();
            let rows = bob.fetch_now().unwrap();
            assert!(rows.iter().any(|r| r.text == format!("a{i}")));
            bob.fetch_now().unwrap();
            alice.fetch_now().unwrap();
        }
        // Rehome Alice A -> B. Her next send queues as S2S outbound on B.
        alice.register(b_base).unwrap();
        alice.send_text(bob_id.clone(), "after move".into()).unwrap();
        pump_servers(&b_state, &a_state);
        // Bob heals silently: text arrives, no spurious conflict row.
        let rows = bob.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "after move"));
        assert!(rows.iter().all(|r| r.kind != "binding_conflict"));
        // Bob's reply routes to the NEW home only if the pin healed.
        bob.send_text(alice_id.clone(), "healed".into()).unwrap();
        pump_servers(&a_state, &b_state);
        let rows = alice.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "healed"));
        drop(alice);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    /// Serve a home and keep its state for peering/pumping (federation tests).
    fn serve_home_state() -> (String, nemo_server::AppState) {
        let listener = runtime()
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let state = nemo_server::AppState::new();
        let st = state.clone();
        runtime().spawn(async move {
            axum::serve(listener, nemo_server::router(st))
                .await
                .expect("serve");
        });
        (format!("http://{addr}"), state)
    }

    fn pin_servers(a: &nemo_server::AppState, b: &nemo_server::AppState) {
        runtime().block_on(async {
            let mut ha = a.home.lock().await;
            let mut hb = b.home.lock().await;
            nemo_server::pin_each_other(&mut ha, &mut hb).unwrap();
        });
    }

    fn pump_servers(from: &nemo_server::AppState, to: &nemo_server::AppState) {
        runtime().block_on(async {
            let mut f = from.home.lock().await;
            let mut t = to.home.lock().await;
            nemo_server::pump(&mut f, &mut t).unwrap();
        });
    }

    #[test]
    fn read_receipts_require_explicit_mark_read() {
        // Delivery (protocol_ack) is automatic on fetch; human-read (read)
        // only advances via mark_read. Unknown conversations fail.
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-read-a");
        let bob_dir = temp_dir("nemo-ffi-read-b");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base).unwrap();
        let alice_id = alice.identity_id_hex().unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        bob.add_contact(alice.mint_share_uri().unwrap(), "A".into())
            .unwrap();
        alice
            .add_contact(bob.mint_share_uri().unwrap(), "B".into())
            .unwrap();

        let sent = alice.send_text(bob_id.clone(), "seen?".into()).unwrap();
        // Bob fetches (auto-acks delivery) but never opens the chat.
        let rows = bob.fetch_now().unwrap();
        assert!(rows.iter().any(|r| r.text == "seen?"));
        alice.fetch_now().unwrap();
        assert_eq!(alice.acked_upto(bob_id.clone()).unwrap(), sent.conv_seq);
        assert_eq!(alice.read_upto(bob_id.clone()).unwrap(), 0);

        // Bob views part of the history: only that prefix is read.
        bob.mark_read(alice_id.clone(), sent.conv_seq).unwrap();
        alice.fetch_now().unwrap();
        assert_eq!(alice.read_upto(bob_id.clone()).unwrap(), sent.conv_seq);

        // Marks survive vault reopen.
        let alice_path = alice_dir.to_string_lossy().into_owned();
        drop(alice);
        let alice2 = NemoClient::open_at(alice_path, "correct horse".into(), Vec::new()).unwrap();
        assert_eq!(alice2.read_upto(bob_id.clone()).unwrap(), sent.conv_seq);
        assert_eq!(alice2.acked_upto(bob_id).unwrap(), sent.conv_seq);

        // Unknown conversation is rejected. A group with nothing viewed yet
        // is a no-op, not an error.
        assert!(alice2.mark_read("ab".repeat(32), 1).is_err());
        let gid = alice2.create_group("g".into()).unwrap();
        assert!(alice2.mark_read(gid, 1).is_ok());
        assert_eq!(alice2.read_upto("ab".repeat(32)).unwrap(), 0);
        drop(alice2);
        drop(bob);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
    }

    #[test]
    fn group_read_records_who_viewed() {
        let base = serve_home();
        let alice_dir = temp_dir("nemo-ffi-gr-a");
        let bob_dir = temp_dir("nemo-ffi-gr-b");
        let carol_dir = temp_dir("nemo-ffi-gr-c");
        let alice = client_at(&alice_dir);
        let bob = client_at(&bob_dir);
        let carol = client_at(&carol_dir);
        alice.register(base.clone()).unwrap();
        bob.register(base.clone()).unwrap();
        carol.register(base).unwrap();
        let bob_id = bob.identity_id_hex().unwrap();
        let carol_id = carol.identity_id_hex().unwrap();

        let gid = alice.create_group("crew".into()).unwrap();
        let bob_join = bob
            .accept_group_invite(alice.mint_group_invite(gid.clone()).unwrap())
            .unwrap();
        alice.admit_join(bob_join).unwrap();
        bob.fetch_now().unwrap();
        let carol_join = carol
            .accept_group_invite(alice.mint_group_invite(gid.clone()).unwrap())
            .unwrap();
        alice.admit_join(carol_join).unwrap();
        carol.fetch_now().unwrap();
        bob.fetch_now().unwrap();

        let first = alice.send_group_text(gid.clone(), "one".into()).unwrap();
        assert!(bob.fetch_now().unwrap().iter().any(|r| r.text == "one"));
        assert!(carol.fetch_now().unwrap().iter().any(|r| r.text == "one"));

        // Bob opens the chat. Carol has the message but has not viewed it.
        bob.mark_read(gid.clone(), first.conv_seq).unwrap();
        let bob_rows = alice.fetch_now().unwrap();
        assert!(
            bob_rows.iter().all(|r| r.kind != "read" && r.text != "one"),
            "a group read is a watermark, not a bubble"
        );
        let partial = alice.group_view(gid.clone()).unwrap();
        assert_eq!(partial.others, 2);
        assert_eq!(partial.viewers.len(), 1);
        assert_eq!(partial.viewers[0].identity_id, bob_id);
        assert_eq!(partial.viewers[0].upto, first.conv_seq);

        carol.mark_read(gid.clone(), first.conv_seq).unwrap();
        alice.fetch_now().unwrap();
        let both = alice.group_view(gid.clone()).unwrap();
        assert_eq!(both.viewers.len(), 2);
        assert!(both.viewers.iter().any(|v| v.identity_id == bob_id && v.upto == first.conv_seq));
        assert!(both
            .viewers
            .iter()
            .any(|v| v.identity_id == carol_id && v.upto == first.conv_seq));

        // A later message stays unseen by Carol until she views it.
        let second = alice.send_group_text(gid.clone(), "two".into()).unwrap();
        bob.fetch_now().unwrap();
        carol.fetch_now().unwrap();
        bob.mark_read(gid.clone(), second.conv_seq).unwrap();
        alice.fetch_now().unwrap();
        let later = alice.group_view(gid.clone()).unwrap();
        let bob_upto = later
            .viewers
            .iter()
            .find(|v| v.identity_id == bob_id)
            .unwrap()
            .upto;
        let carol_upto = later
            .viewers
            .iter()
            .find(|v| v.identity_id == carol_id)
            .unwrap()
            .upto;
        assert_eq!(bob_upto, second.conv_seq);
        assert_eq!(carol_upto, first.conv_seq);

        drop(alice);
        let alice2 = NemoClient::open_at(
            alice_dir.to_string_lossy().into_owned(),
            "correct horse".into(),
            Vec::new(),
        )
        .unwrap();
        let kept = alice2.group_view(gid).unwrap();
        assert_eq!(kept.viewers.len(), 2);
        assert_eq!(
            kept.viewers
                .iter()
                .find(|v| v.identity_id == carol_id)
                .unwrap()
                .upto,
            first.conv_seq
        );

        drop(alice2);
        drop(bob);
        drop(carol);
        let _ = fs::remove_dir_all(&alice_dir);
        let _ = fs::remove_dir_all(&bob_dir);
        let _ = fs::remove_dir_all(&carol_dir);
    }

    #[test]
    fn register_and_unlock_do_not_block_on_full_restock() {
        // Only a small synchronous stock publishes inline; the rest fills in
        // the background. Ten fresh peers must all be able to add this client
        // (each consumes one prekey) without waiting on a full restock.
        // Peers stay vaultless (fast, no Argon2): registration and contact
        // adds do not need a vault.
        let base = serve_home();
        let dir = temp_dir("nemo-ffi-restock");
        let alice = client_at(&dir);
        let t = std::time::Instant::now();
        alice.register(base.clone()).unwrap();
        assert!(
            t.elapsed() < std::time::Duration::from_secs(20),
            "register blocked: {:?}",
            t.elapsed()
        );
        let mut peers = Vec::new();
        for _ in 0..10 {
            let peer = NemoClient::create().unwrap();
            peer.register(base.clone()).unwrap();
            peers.push(peer);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        for peer in &peers {
            loop {
                match peer.add_contact(alice.mint_share_uri().unwrap(), "A".into()) {
                    Ok(_) => break,
                    Err(e) => {
                        assert!(
                            std::time::Instant::now() < deadline,
                            "background restock never filled stock: {e}"
                        );
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                }
            }
        }
        drop(peers);
        drop(alice);
        let _ = fs::remove_dir_all(&dir);
    }
}
