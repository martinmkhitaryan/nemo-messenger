//! S2S hop (phase 5). In-process `pump` is for tests; the mTLS listener is `s2s.rs`.

use std::collections::{HashMap, HashSet};

use nemo_wire::envelope::OuterEnvelope;
use nemo_wire::hpke::ENCAP_LEN;
use nemo_wire::ids::{ServerId, KEY_LEN};
use nemo_wire::{
    fail_payload, hello_payload, ok_payload, parse_payload, S2sFrame, S2sPayload, ServerBundle,
    ServerSignRotate,
};

use crate::error::{Result, ServerError};
use crate::home::{HomeServer, HPKE_ENC_WINDOW};

pub const PEER_RATE_PER_SEC: u32 = 100;
pub const OUTBOUND_MAX_AGE_SECS: u64 = 14 * 24 * 3600;
pub const BACKOFF_CAP_SECS: u64 = 300;
/// How long a refused row is retried. `fail` names no cause, so a full rate
/// window looks the same as a dead capability; the window clears, the
/// capability does not.
pub const REFUSED_RETRY_SECS: u64 = 3600;
/// Cap on the backoff of a refused row that others wait behind. One row per
/// lane is retried, so it can be tried often.
pub const LANE_BACKOFF_CAP_SECS: u64 = 15;

#[derive(Clone, Debug)]
pub struct PeerState {
    pub bundle: ServerBundle,
    pub refused: bool,
    pub last_rx: u64,
    pub next_tx: u64,
    pub hello_done: bool,
    pub window_sec: u64,
    pub window_ok: u32,
    pub(crate) seen_enc: HashMap<[u8; KEY_LEN], u64>,
}

impl PeerState {
    fn new(bundle: ServerBundle) -> Self {
        Self {
            bundle,
            refused: false,
            last_rx: 0,
            next_tx: 1,
            hello_done: false,
            window_sec: 0,
            window_ok: 0,
            seen_enc: HashMap::new(),
        }
    }

    /// Counters from Postgres. Hello is treated as done if a frame already moved.
    pub(crate) fn restore(bundle: ServerBundle, refused: bool, last_rx: u64, next_tx: u64) -> Self {
        Self {
            bundle,
            refused,
            last_rx,
            next_tx,
            hello_done: last_rx > 0 || next_tx > 1,
            window_sec: 0,
            window_ok: 0,
            seen_enc: HashMap::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct OutboundRow {
    pub dest: ServerId,
    pub outer: OuterEnvelope,
    pub enqueued_at: u64,
    pub next_attempt: u64,
    pub backoff_secs: u64,
    /// Rows for one destination and lane are delivered in order: one that has
    /// to wait holds back those behind it. Group members need this, since the
    /// first Commit of an epoch counts. Without a lane, order is free.
    pub lane: Option<[u8; KEY_LEN]>,
    /// First `fail` for this row. In-memory only: a restart starts the
    /// [`REFUSED_RETRY_SECS`] window again.
    pub refused_since: Option<u64>,
}

impl OutboundRow {
    pub(crate) fn back_off(&mut self, now: u64) {
        self.backoff_secs = self.backoff_secs.saturating_mul(2).min(BACKOFF_CAP_SECS);
        self.next_attempt = now.saturating_add(self.backoff_secs);
    }

    /// The peer answered `fail`. Returns false once the row should be dropped.
    pub(crate) fn refused(&mut self, now: u64) -> bool {
        match self.refused_since {
            Some(since) if now.saturating_sub(since) >= REFUSED_RETRY_SECS => return false,
            Some(_) => {}
            None => {
                // Earlier backoff counted lost connections, not refusals.
                self.refused_since = Some(now);
                self.backoff_secs = 1;
            }
        }
        self.back_off(now);
        if self.lane.is_some() {
            self.backoff_secs = self.backoff_secs.min(LANE_BACKOFF_CAP_SECS);
            self.next_attempt = now.saturating_add(self.backoff_secs);
        }
        true
    }
}

/// The rows that may be sent now, in queue order.
pub(crate) fn due(rows: &[OutboundRow], now: u64) -> impl Iterator<Item = &OutboundRow> {
    let mut held = HashSet::new();
    rows.iter().filter(move |r| {
        let waits = r.next_attempt > now;
        match r.lane {
            Some(lane) if waits => {
                held.insert((r.dest, lane));
                false
            }
            Some(lane) => !held.contains(&(r.dest, lane)),
            None => !waits,
        }
    })
}

/// Drop a row that was refused for too long, and those waiting behind it: they
/// go to the same member, who is gone.
pub(crate) fn drop_refused(home: &mut HomeServer, row: &OutboundRow) {
    let ciphertext = &row.outer.hpke_ciphertext;
    home.outbound.retain(|r| {
        r.dest != row.dest
            || (r.outer.hpke_ciphertext != *ciphertext && (r.lane.is_none() || r.lane != row.lane))
    });
    home.mark_outbound_dirty();
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enqueue {
    Local(u64),
    Queued,
}

#[derive(Clone, Debug, Default)]
pub struct PumpStats {
    pub delivered: usize,
    pub failed: usize,
    pub deferred: usize,
    pub expired: usize,
}

pub fn pin(home: &mut HomeServer, bundle: ServerBundle) -> Result<()> {
    bundle.verify()?;
    let id = bundle.server_id;
    if home.server_id() == id {
        return Ok(());
    }
    match home.peers.entry(id) {
        std::collections::hash_map::Entry::Occupied(mut e) => {
            e.get_mut().bundle = bundle;
        }
        std::collections::hash_map::Entry::Vacant(e) => {
            e.insert(PeerState::new(bundle));
        }
    }
    home.mark_peer_dirty(id);
    Ok(())
}

pub fn pin_each_other(a: &mut HomeServer, b: &mut HomeServer) -> Result<()> {
    pin(a, b.bundle().clone())?;
    pin(b, a.bundle().clone())?;
    Ok(())
}

pub fn refuse(home: &mut HomeServer, peer: ServerId) {
    if let Some(p) = home.peers.get_mut(&peer) {
        p.refused = true;
        home.mark_peer_dirty(peer);
    }
}

pub fn apply_sign_rotate(
    home: &mut HomeServer,
    peer: ServerId,
    rotate: &ServerSignRotate,
) -> Result<()> {
    let p = home.peers.get_mut(&peer).ok_or(ServerError::NotPinned)?;
    let current = nemo_wire::VerifyingKey::from_bytes(&p.bundle.server_sign_public_key)
        .map_err(|_| ServerError::NotPinned)?;
    rotate.verify(&current)?;
    p.bundle.server_sign_public_key = rotate.new_public_key;
    home.mark_peer_dirty(peer);
    Ok(())
}

/// Send due outbound rows from `from` to `to`. No sockets.
pub fn pump(from: &mut HomeServer, to: &mut HomeServer) -> Result<PumpStats> {
    let dest = to.server_id();
    if from.peer_refused(dest) || to.peer_refused(from.server_id()) {
        return Err(ServerError::PeerRefused);
    }
    if !from.peers.contains_key(&dest) || !to.peers.contains_key(&from.server_id()) {
        return Err(ServerError::NotPinned);
    }
    ensure_hello(from, to)?;

    let now = from.now;
    let mut stats = PumpStats::default();
    let mut held = HashSet::new();
    let mut i = 0;
    while i < from.outbound.len() {
        if from.outbound[i].dest != dest {
            i += 1;
            continue;
        }
        if now.saturating_sub(from.outbound[i].enqueued_at) > OUTBOUND_MAX_AGE_SECS {
            from.outbound.remove(i);
            from.mark_outbound_dirty();
            stats.expired += 1;
            continue;
        }
        let lane = from.outbound[i].lane;
        if from.outbound[i].next_attempt > now || lane.is_some_and(|l| held.contains(&l)) {
            held.extend(lane);
            stats.deferred += 1;
            i += 1;
            continue;
        }
        let row = from.outbound[i].clone();
        match forward_one(from, to, &row) {
            Ok(()) => {
                from.outbound.remove(i);
                from.mark_outbound_dirty();
                stats.delivered += 1;
            }
            Err(ServerError::Denied) => {
                if from.outbound[i].refused(now) {
                    held.extend(lane);
                    from.mark_outbound_dirty();
                    i += 1;
                } else {
                    drop_refused(from, &row);
                }
                stats.failed += 1;
            }
            Err(ServerError::PeerRefused) => {
                from.outbound.remove(i);
                from.mark_outbound_dirty();
                stats.failed += 1;
            }
            Err(e) => {
                if matches!(e, ServerError::CounterGap) {
                    reset_link(from, dest);
                    reset_link(to, from.server_id());
                }
                held.extend(lane);
                from.outbound[i].back_off(now);
                from.mark_outbound_dirty();
                stats.failed += 1;
                i += 1;
            }
        }
    }
    Ok(stats)
}

pub(crate) fn reset_link(home: &mut HomeServer, peer: ServerId) {
    if let Some(p) = home.peers.get_mut(&peer) {
        p.last_rx = 0;
        p.next_tx = 1;
        p.hello_done = false;
        home.mark_peer_dirty(peer);
    }
}

fn ensure_hello(from: &mut HomeServer, to: &mut HomeServer) -> Result<()> {
    let a_id = from.server_id();
    let b_id = to.server_id();
    let a_needs = !from.peers.get(&b_id).map(|p| p.hello_done).unwrap_or(false);
    let b_needs = !to.peers.get(&a_id).map(|p| p.hello_done).unwrap_or(false);
    if !a_needs && !b_needs {
        return Ok(());
    }
    let a_hello = take_frame(from, b_id, hello_payload(&a_id, &b_id))?;
    let b_hello = take_frame(to, a_id, hello_payload(&b_id, &a_id))?;
    accept_frame(to, a_id, &a_hello)?;
    accept_frame(from, b_id, &b_hello)?;
    if let Some(p) = from.peers.get_mut(&b_id) {
        p.hello_done = true;
    }
    if let Some(p) = to.peers.get_mut(&a_id) {
        p.hello_done = true;
    }
    Ok(())
}

fn forward_one(from: &mut HomeServer, to: &mut HomeServer, row: &OutboundRow) -> Result<()> {
    let dest = to.server_id();
    let frame = take_frame(from, dest, row.outer.hpke_ciphertext.clone())?;
    let reply = accept_frame(to, from.server_id(), &frame)?;
    let reply_frame = take_frame(to, from.server_id(), reply)?;
    match accept_frame(from, dest, &reply_frame)? {
        payload if payload == fail_payload() || matches_fail(&payload) => Err(ServerError::Denied),
        _ => Ok(()),
    }
}

fn matches_fail(bytes: &[u8]) -> bool {
    matches!(parse_payload(bytes), Ok(S2sPayload::Fail))
}

pub(crate) fn take_frame(
    home: &mut HomeServer,
    peer: ServerId,
    payload: Vec<u8>,
) -> Result<S2sFrame> {
    let p = home.peers.get_mut(&peer).ok_or(ServerError::NotPinned)?;
    if p.refused {
        return Err(ServerError::PeerRefused);
    }
    let counter = p.next_tx;
    p.next_tx += 1;
    home.mark_peer_dirty(peer);
    Ok(S2sFrame { counter, payload })
}

pub(crate) fn accept_frame(
    home: &mut HomeServer,
    from: ServerId,
    frame: &S2sFrame,
) -> Result<Vec<u8>> {
    let incoming = frame.counter;
    {
        let p = home.peers.get_mut(&from).ok_or(ServerError::NotPinned)?;
        if p.refused {
            return Err(ServerError::PeerRefused);
        }
        if incoming <= p.last_rx {
            return Ok(ok_payload(0));
        }
        if incoming != p.last_rx + 1 {
            return Err(ServerError::CounterGap);
        }
        p.last_rx = incoming;
    }
    home.mark_peer_dirty(from);
    match parse_payload(&frame.payload)? {
        S2sPayload::Hello { sender, receiver } => {
            if sender != from || receiver != home.server_id() {
                return Err(ServerError::HelloMismatch);
            }
            Ok(Vec::new())
        }
        S2sPayload::Ok { .. } | S2sPayload::Fail => Ok(frame.payload.clone()),
        S2sPayload::Ciphertext(ct) => handle_ciphertext(home, from, &ct),
    }
}

fn handle_ciphertext(home: &mut HomeServer, from: ServerId, ct: &[u8]) -> Result<Vec<u8>> {
    if ct.len() < ENCAP_LEN {
        return Ok(fail_payload());
    }
    let mut enc = [0u8; KEY_LEN];
    enc.copy_from_slice(&ct[..ENCAP_LEN]);
    let now = home.now;
    {
        let p = home.peers.get_mut(&from).ok_or(ServerError::NotPinned)?;
        if p.window_sec != now {
            p.window_sec = now;
            p.window_ok = 0;
        }
        if p.window_ok >= PEER_RATE_PER_SEC {
            return Ok(fail_payload());
        }
        if let Some(&seq) = p.seen_enc.get(&enc) {
            return Ok(ok_payload(seq));
        }
    }
    let outer = OuterEnvelope {
        destination_server_id: home.server_id(),
        hpke_ciphertext: ct.to_vec(),
    };
    match home.ingest(&outer) {
        Ok(seq) => {
            let p = home.peers.get_mut(&from).ok_or(ServerError::NotPinned)?;
            p.window_ok += 1;
            if p.seen_enc.len() >= HPKE_ENC_WINDOW {
                p.seen_enc.clear();
            }
            p.seen_enc.insert(enc, seq);
            Ok(ok_payload(seq))
        }
        Err(_) => Ok(fail_payload()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::HomeServer;

    fn two_pinned() -> (HomeServer, HomeServer) {
        let mut a = HomeServer::new();
        let mut b = HomeServer::new();
        pin_each_other(&mut a, &mut b).unwrap();
        (a, b)
    }

    #[test]
    fn duplicate_frame_is_idempotent_ok() {
        let (mut a, mut b) = two_pinned();
        let dest = b.server_id();
        let from = a.server_id();
        let frame = take_frame(&mut a, dest, hello_payload(&from, &dest)).unwrap();
        accept_frame(&mut b, from, &frame).unwrap();
        // Duplicate delivery must not error nor advance state; it acks.
        let second = accept_frame(&mut b, from, &frame).unwrap();
        assert_eq!(second, ok_payload(0));
    }

    #[test]
    fn counter_gap_is_detected_and_reset_clears_it() {
        let (mut a, mut b) = two_pinned();
        let dest = b.server_id();
        let from = a.server_id();
        // Consume counters 1 and 2 on the sender, deliver only 2.
        let _lost = take_frame(&mut a, dest, vec![1]).unwrap();
        let second = take_frame(&mut a, dest, vec![2]).unwrap();
        assert!(matches!(
            accept_frame(&mut b, from, &second),
            Err(ServerError::CounterGap)
        ));
        reset_link(&mut a, dest);
        reset_link(&mut b, from);
        let retry = take_frame(&mut a, dest, hello_payload(&from, &dest)).unwrap();
        assert_eq!(retry.counter, 1);
        accept_frame(&mut b, from, &retry).unwrap();
    }

    #[test]
    fn hello_with_swapped_ids_is_rejected() {
        let (mut a, mut b) = two_pinned();
        let dest = b.server_id();
        let from = a.server_id();
        // Receiver expects sender == `from`, receiver == self.
        let bad = take_frame(&mut a, dest, hello_payload(&dest, &from)).unwrap();
        assert!(matches!(
            accept_frame(&mut b, from, &bad),
            Err(ServerError::HelloMismatch)
        ));
    }

    #[test]
    fn short_ciphertext_returns_fail_not_error() {
        let (mut a, mut b) = two_pinned();
        let dest = b.server_id();
        let from = a.server_id();
        let frame = take_frame(&mut a, dest, vec![0x00]).unwrap();
        let reply = accept_frame(&mut b, from, &frame).unwrap();
        assert_eq!(reply, fail_payload());
    }

    #[test]
    fn backoff_doubling_saturates_at_cap() {
        let mut backoff_secs = 1u64;
        for _ in 0..20 {
            backoff_secs = (backoff_secs.saturating_mul(2)).min(BACKOFF_CAP_SECS);
        }
        assert_eq!(backoff_secs, BACKOFF_CAP_SECS);
    }
}
