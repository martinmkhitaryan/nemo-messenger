//! mTLS listener and outbound hop (phase 5, ADR-0032). In-process `pump` remains for tests.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use nemo_wire::ids::ServerId;
use nemo_wire::{hello_payload, parse_payload, S2sFrame, S2sPayload, ServerBundle};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use crate::error::{Result, ServerError};
use crate::federation::{
    accept_frame, drop_refused, due, pin, reset_link, take_frame, PumpStats, OUTBOUND_MAX_AGE_SECS,
};
use crate::home::HomeServer;
use crate::http::AppState;
use crate::tls;

const MAX_FRAME: usize = 18_000_000;
/// Connect, TLS and hello. A peer that accepts and then says nothing must not
/// hold up delivery to the others.
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest wait for the next frame, for progress within one, or for the
/// reply to one.
const FRAME_TIMEOUT: Duration = Duration::from_secs(120);
/// The slowest uplink a large attachment still gets through on. Clients allow
/// the same (`MIN_UPLOAD_BYTES_SEC` in `nemo-core`).
const MIN_SEND_BYTES_SEC: u64 = 16 * 1024;

pub async fn listen(addr: &str, state: AppState) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    eprintln!("nemo-server s2s {addr}");
    accept_loop(listener, state).await
}

pub async fn accept_loop(listener: TcpListener, state: AppState) -> std::io::Result<()> {
    let cfg = tls::server_config(state.home.clone())
        .await
        .map_err(std::io::Error::other)?;
    let acceptor = TlsAcceptor::from(cfg);
    loop {
        let (tcp, _) = listener.accept().await?;
        let acc = acceptor.clone();
        let st = state.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_inbound(st, acc, tcp).await {
                crate::log_ops("s2s inbound", e);
            }
        });
    }
}

async fn handle_inbound(
    state: AppState,
    acceptor: TlsAcceptor,
    tcp: TcpStream,
) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let tls = timeout(DIAL_TIMEOUT, acceptor.accept(tcp)).await??;
    let (_, conn) = tls.get_ref();
    let cert = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or("no client cert")?;
    let pk = tls::ed25519_spki(cert)?;
    let peer = {
        let home = state.home.lock().await;
        home.peer_id_for_sign_key(&pk)
            .ok_or(ServerError::NotPinned)?
    };
    let mut stream = tls;
    let hello = timeout(DIAL_TIMEOUT, read_frame(&mut stream)).await??;
    let our_hello = {
        let mut home = state.home.lock().await;
        inbound_hello(&mut home, peer, &hello)
    };
    state.persist().await;
    write_frame(&mut stream, &our_hello?).await?;
    loop {
        let frame = read_frame(&mut stream).await?;
        let reply = {
            let mut home = state.home.lock().await;
            match accept_frame(&mut home, peer, &frame) {
                Ok(payload) if !payload.is_empty() => take_frame(&mut home, peer, payload).map(Some),
                Ok(_) => Ok(None),
                Err(ServerError::CounterGap) => {
                    reset_link(&mut home, peer);
                    Err(ServerError::CounterGap)
                }
                Err(e) => Err(e),
            }
        };
        // A lost reply must not skip persistence of the append and deduplication state.
        state.persist().await;
        let reply = reply?;
        state.wakes.notify_waiters();
        if let Some(reply) = reply {
            write_frame(&mut stream, &reply).await?;
        }
    }
}

fn inbound_hello(home: &mut HomeServer, peer: ServerId, hello: &S2sFrame) -> Result<S2sFrame> {
    let us = home.server_id();
    if hello.payload != hello_payload(&peer, &us) {
        return Err(ServerError::HelloMismatch);
    }
    // A dialer with an uncertain write or lost reply restarts at one. Only a
    // verified first hello on a fresh mTLS connection can restart our side.
    if hello.counter == 1 && home.peers.get(&peer).is_some_and(|p| p.last_rx > 0) {
        reset_link(home, peer);
    }
    accept_hello(home, peer, hello)?;
    take_frame(home, peer, hello_payload(&us, &peer))
}

fn accept_hello(home: &mut HomeServer, peer: ServerId, hello: &S2sFrame) -> Result<()> {
    if hello.payload != hello_payload(&peer, &home.server_id()) {
        return Err(ServerError::HelloMismatch);
    }
    if !accept_frame(home, peer, hello)?.is_empty() {
        // A duplicate counter returns a synthetic OK, not an accepted hello.
        return Err(ServerError::CounterGap);
    }
    if let Some(p) = home.peers.get_mut(&peer) {
        p.hello_done = true;
    }
    Ok(())
}

async fn dial(state: &AppState, dest: ServerId) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let (bundle, cfg) = {
        let home = state.home.lock().await;
        let peer = home.peers.get(&dest).ok_or(ServerError::NotPinned)?;
        if peer.refused {
            return Err(ServerError::PeerRefused);
        }
        let bundle = peer.bundle.clone();
        let cfg = tls::client_config(&home, bundle.server_sign_public_key)
            .map_err(|_| ServerError::NotPinned)?;
        (bundle, cfg)
    };
    let host = if bundle.host.is_empty() {
        "localhost".into()
    } else {
        bundle.host.clone()
    };
    let port = bundle.s2s_port as u16;
    let tcp = TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|_| ServerError::S2sUnconfirmed)?;
    let server_name = rustls::pki_types::ServerName::try_from(host)
        .map_err(|_| ServerError::NotPinned)?
        .to_owned();
    let connector = tokio_rustls::TlsConnector::from(cfg);
    connector
        .connect(server_name, tcp)
        .await
        .map_err(|_| ServerError::S2sUnconfirmed)
}

async fn exchange_hello<S: AsyncRead + AsyncWrite + Unpin>(
    state: &AppState,
    dest: ServerId,
    tls: &mut S,
) -> Result<()> {
    let hello = {
        let mut home = state.home.lock().await;
        let us = home.server_id();
        take_frame(&mut home, dest, hello_payload(&us, &dest))?
    };
    write_frame(tls, &hello)
        .await
        .map_err(|_| ServerError::S2sUnconfirmed)?;
    let peer_hello = read_frame(tls)
        .await
        .map_err(|_| ServerError::S2sUnconfirmed)?;
    let mut home = state.home.lock().await;
    accept_hello(&mut home, dest, &peer_hello)
}

/// Dial a pinned peer and forward due outbound rows.
pub async fn dial_and_pump(state: &AppState, dest: ServerId) -> Result<PumpStats> {
    let mut stats = PumpStats::default();
    let dialed = timeout(DIAL_TIMEOUT, dial(state, dest))
        .await
        .unwrap_or(Err(ServerError::S2sUnconfirmed));
    let mut tls = match dialed {
        Ok(tls) => tls,
        Err(ServerError::S2sUnconfirmed) => {
            defer_dial(state, dest, false).await;
            return Err(ServerError::S2sUnconfirmed);
        }
        Err(e) => return Err(e),
    };
    let hello = timeout(DIAL_TIMEOUT, exchange_hello(state, dest, &mut tls))
        .await
        .unwrap_or(Err(ServerError::S2sUnconfirmed));
    if let Err(e) = hello {
        defer_dial(state, dest, true).await;
        return Err(e);
    }
    {
        let mut home = state.home.lock().await;
        stats.expired = purge_expired(&mut home, dest);
        release_waiting(&mut home, dest);
    }
    state.persist().await;
    loop {
        let row = {
            let home = state.home.lock().await;
            next_due(&home, dest)
        };
        let Some(row) = row else {
            break;
        };
        let size = row.outer.hpke_ciphertext.len() as u64;
        let limit = FRAME_TIMEOUT + Duration::from_secs(size / MIN_SEND_BYTES_SEC);
        let result = timeout(limit, forward_row(state, dest, &mut tls, &row))
            .await
            .unwrap_or(Err(ServerError::S2sUnconfirmed));
        let mut home = state.home.lock().await;
        match result {
            Ok(()) => {
                remove_matching_outbound(&mut home, &row);
                stats.delivered += 1;
            }
            Err(ServerError::Denied) => {
                let now = home.now;
                let keep = matching_outbound(&mut home, &row).is_some_and(|r| r.refused(now));
                if keep {
                    home.mark_outbound_dirty();
                } else {
                    drop_refused(&mut home, &row);
                }
                stats.failed += 1;
            }
            Err(ServerError::PeerRefused) => {
                remove_matching_outbound(&mut home, &row);
                stats.failed += 1;
            }
            Err(_) => {
                // Either direction may have advanced a counter without the
                // other side seeing it. Retry the same ciphertext on a new link.
                reset_link(&mut home, dest);
                defer_due(&mut home, dest);
                stats.failed += 1;
                drop(home);
                state.persist().await;
                break;
            }
        }
        drop(home);
        state.persist().await;
    }
    Ok(stats)
}

/// One delivery task per peer, so a slow one only delays its own queue.
#[derive(Default)]
pub struct Pumps(HashMap<ServerId, JoinHandle<()>>);

/// Start delivery to every peer with due rows, unless it is still running.
pub async fn pump_due(state: &AppState, pumps: &mut Pumps) {
    pumps.0.retain(|_, task| !task.is_finished());
    let dests = {
        let home = state.home.lock().await;
        due_destinations(&home)
    };
    for dest in dests {
        let state = state.clone();
        pumps.0.entry(dest).or_insert_with(|| {
            tokio::spawn(async move {
                if let Err(e) = dial_and_pump(&state, dest).await {
                    crate::log_ops("s2s pump", e);
                }
            })
        });
    }
}

pub fn load_peers_dir(home: &mut HomeServer, dir: &Path) -> Result<usize> {
    let mut n = 0;
    for ent in std::fs::read_dir(dir).map_err(|_| ServerError::Denied)? {
        let path = ent.map_err(|_| ServerError::Denied)?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("cbor") {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|_| ServerError::Denied)?;
        let bundle = ServerBundle::decode(&bytes)?;
        pin(home, bundle)?;
        n += 1;
    }
    Ok(n)
}

fn due_destinations(home: &HomeServer) -> Vec<ServerId> {
    let mut out = Vec::new();
    for row in due(&home.outbound, home.now) {
        if !out.contains(&row.dest)
            && home.peers.contains_key(&row.dest)
            && !home.peer_refused(row.dest)
        {
            out.push(row.dest);
        }
    }
    out
}

fn next_due(home: &HomeServer, dest: ServerId) -> Option<crate::federation::OutboundRow> {
    let now = home.now;
    due(&home.outbound, now)
        .find(|r| r.dest == dest && now.saturating_sub(r.enqueued_at) <= OUTBOUND_MAX_AGE_SECS)
        .cloned()
}

/// The peer answers again. Rows that waited for the link go out now, in queue
/// order. Refused rows keep their own wait.
fn release_waiting(home: &mut HomeServer, dest: ServerId) {
    let now = home.now;
    for row in &mut home.outbound {
        if row.dest == dest && row.refused_since.is_none() {
            row.next_attempt = row.next_attempt.min(now);
        }
    }
}

fn remove_matching_outbound(home: &mut HomeServer, row: &crate::federation::OutboundRow) {
    if let Some(i) = home
        .outbound
        .iter()
        .position(|r| r.dest == row.dest && r.outer.hpke_ciphertext == row.outer.hpke_ciphertext)
    {
        home.outbound.remove(i);
        home.mark_outbound_dirty();
    }
}

fn purge_expired(home: &mut HomeServer, dest: ServerId) -> usize {
    let now = home.now;
    let before = home.outbound.len();
    home.outbound
        .retain(|r| r.dest != dest || now.saturating_sub(r.enqueued_at) <= OUTBOUND_MAX_AGE_SECS);
    let expired = before - home.outbound.len();
    if expired > 0 {
        home.mark_outbound_dirty();
    }
    expired
}

async fn defer_dial(state: &AppState, dest: ServerId, reset: bool) {
    let mut home = state.home.lock().await;
    if reset {
        reset_link(&mut home, dest);
    }
    purge_expired(&mut home, dest);
    defer_due(&mut home, dest);
    drop(home);
    state.persist().await;
}

fn defer_due(home: &mut HomeServer, dest: ServerId) {
    let now = home.now;
    for row in &mut home.outbound {
        if row.dest == dest && row.next_attempt <= now {
            row.back_off(now);
        }
    }
    home.mark_outbound_dirty();
}

fn matching_outbound<'a>(
    home: &'a mut HomeServer,
    row: &crate::federation::OutboundRow,
) -> Option<&'a mut crate::federation::OutboundRow> {
    home.outbound
        .iter_mut()
        .find(|r| r.dest == row.dest && r.outer.hpke_ciphertext == row.outer.hpke_ciphertext)
}

async fn forward_row<S: AsyncRead + AsyncWrite + Unpin>(
    state: &AppState,
    dest: ServerId,
    stream: &mut S,
    row: &crate::federation::OutboundRow,
) -> Result<()> {
    let frame = {
        let mut home = state.home.lock().await;
        take_frame(&mut home, dest, row.outer.hpke_ciphertext.clone())?
    };
    write_frame(stream, &frame)
        .await
        .map_err(|_| ServerError::S2sUnconfirmed)?;
    let reply = read_frame(stream)
        .await
        .map_err(|_| ServerError::S2sUnconfirmed)?;
    let result = match parse_payload(&reply.payload)? {
        S2sPayload::Fail => Err(ServerError::Denied),
        S2sPayload::Ok { seq } if seq > 0 => Ok(()),
        _ => return Err(ServerError::S2sUnconfirmed),
    };
    let mut home = state.home.lock().await;
    if accept_frame(&mut home, dest, &reply)? != reply.payload {
        // Duplicate frames yield a synthetic OK(0), not a delivery receipt.
        return Err(ServerError::CounterGap);
    }
    result
}

async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, frame: &S2sFrame) -> std::io::Result<()> {
    let bytes = frame
        .encode()
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "s2s frame"))?;
    w.write_all(&bytes).await?;
    w.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<S2sFrame> {
    let mut hdr = [0u8; 12];
    timeout(FRAME_TIMEOUT, r.read_exact(&mut hdr)).await??;
    let n = u32::from_be_bytes(hdr[8..12].try_into().unwrap()) as usize;
    if n > MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "s2s frame too large",
        ));
    }
    // A slow sender is fine as long as it gets on.
    let mut payload = vec![0u8; n];
    for chunk in payload.chunks_mut(16 * 1024) {
        timeout(FRAME_TIMEOUT, r.read_exact(chunk)).await??;
    }
    Ok(S2sFrame {
        counter: u64::from_be_bytes(hdr[0..8].try_into().unwrap()),
        payload,
    })
}

pub async fn pump_loop(state: AppState) {
    let mut pumps = Pumps::default();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .ok();
        {
            let mut home = state.home.lock().await;
            if let Some(n) = now {
                home.now = n;
            }
        }
        // Periodic token-capability sweeper (24h gate, first tick sweeps).
        let maintenance_due = {
            let mut home = state.home.lock().await;
            if !home.token_sweep_due() {
                false
            } else {
                home.sweep_dead_tokens();
                home.sweep_left_mail();
                home.record_token_sweep();
                true
            }
        };
        if maintenance_due {
            // #1 / #5: on the same daily cadence, age out idle groups' stream
            // rows and evict expired file slots (append-time pruning cannot
            // fire for a group that stopped appending). Separate lock scope so
            // we never hold `home` and `groups` at once (handlers lock
            // home-before-groups; keeping them disjoint here avoids any
            // ordering hazard).
            {
                let mut groups = state.groups.lock().await;
                if let Some(n) = now {
                    groups.now = n;
                }
                groups.maintenance_tick();
            }
            state.persist().await;
        }
        pump_due(&state, &mut pumps).await;
    }
}
