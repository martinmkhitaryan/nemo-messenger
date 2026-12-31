use nemo_server::federation::{pin_each_other, Enqueue, OUTBOUND_MAX_AGE_SECS};
use nemo_server::group::GroupHost;
use nemo_server::s2s;
use nemo_server::{AppState, HomeServer};
use nemo_wire::envelope::{InnerEnvelope, MessageType, PaddedMessage, TtlBucket};
use nemo_wire::hpke::seal_to_server;
use nemo_wire::ids::KEY_LEN;
use nemo_wire::{identity_id, MailboxOwnerAuth, SigningKey};
use rand::Rng;
use tokio::net::TcpListener;

fn wrap(
    dest_pk: &[u8; KEY_LEN],
    capability: [u8; KEY_LEN],
    body: Vec<u8>,
) -> nemo_wire::OuterEnvelope {
    let mut idem = [0u8; KEY_LEN];
    rand::rng().fill_bytes(&mut idem);
    let inner = InnerEnvelope {
        delivery_capability: capability,
        ttl_bucket: TtlBucket::DEFAULT,
        idempotency_token: idem,
        padded_message: PaddedMessage::pad(MessageType::DoubleRatchet, body).unwrap(),
    };
    seal_to_server(dest_pk, &inner).unwrap()
}

fn register(home: &mut HomeServer) -> (SigningKey, [u8; KEY_LEN]) {
    let sk = SigningKey::generate(&mut rand::rng());
    let id = identity_id(&sk.verifying_key().to_bytes());
    home.register(id, sk.verifying_key().to_bytes()).unwrap();
    (sk, id)
}

fn auth(sk: &SigningKey, id: [u8; KEY_LEN], ts: u64, server_id: [u8; KEY_LEN]) -> MailboxOwnerAuth {
    MailboxOwnerAuth::sign(
        sk,
        id.to_vec(),
        0,
        16,
        ts,
        nemo_wire::AuthScope::body(server_id, "POST", "/v1/mailbox/fetch"),
    )
    .unwrap()
}

#[tokio::test]
async fn mtls_forwards_envelope() {
    nemo_server::tls_install();
    let listen_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_a = listen_a.local_addr().unwrap().port();
    let port_b = listen_b.local_addr().unwrap().port();

    let mut a = HomeServer::advertise("localhost".to_string(), port_a);
    let mut b = HomeServer::advertise("localhost".to_string(), port_b);
    pin_each_other(&mut a, &mut b).unwrap();
    let dest = b.server_id();
    let (bob_sk, bob) = register(&mut b);
    let cap = b.mint_contact_capability(bob).unwrap();
    assert!(matches!(
        a.enqueue(wrap(&b.hpke_public(), cap, vec![7, 7, 7])),
        Ok(Enqueue::Queued)
    ));

    let state_a = AppState::from_parts(a, GroupHost::new());
    let state_b = AppState::from_parts(b, GroupHost::new());
    tokio::spawn(s2s::accept_loop(listen_a, state_a.clone()));
    tokio::spawn(s2s::accept_loop(listen_b, state_b.clone()));

    let stats = s2s::dial_and_pump(&state_a, dest).await.unwrap();
    assert_eq!(stats.delivered, 1);

    let mut home_b = state_b.home.lock().await;
    let now = home_b.now;
    let sid = home_b.server_id();
    let rows = home_b
        .fetch(bob, &auth(&bob_sk, bob, now, sid), now)
        .unwrap();
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn unpinned_peer_cannot_handshake() {
    nemo_server::tls_install();
    let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_b = listen_b.local_addr().unwrap().port();
    let a = HomeServer::advertise("localhost".to_string(), 1);
    let b = HomeServer::advertise("localhost".to_string(), port_b);
    let dest = b.server_id();
    let state_a = AppState::from_parts(a, GroupHost::new());
    let state_b = AppState::from_parts(b, GroupHost::new());
    tokio::spawn(s2s::accept_loop(listen_b, state_b));
    assert!(s2s::dial_and_pump(&state_a, dest).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn silent_peer_times_out_and_keeps_the_message() {
    nemo_server::tls_install();
    // Accepts TCP and never answers the TLS handshake.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    let mut a = HomeServer::advertise("localhost".to_string(), 1);
    let mut b = HomeServer::advertise("localhost".to_string(), port);
    pin_each_other(&mut a, &mut b).unwrap();
    let dest = b.server_id();
    let (_sk, bob) = register(&mut b);
    let cap = b.mint_contact_capability(bob).unwrap();
    a.enqueue(wrap(&b.hpke_public(), cap, vec![1])).unwrap();
    let state_a = AppState::from_parts(a, GroupHost::new());
    assert!(matches!(
        s2s::dial_and_pump(&state_a, dest).await,
        Err(nemo_server::ServerError::S2sUnconfirmed)
    ));
    assert_eq!(state_a.home.lock().await.outbound_len(), 1);
    drop(silent);
}

#[tokio::test]
async fn refused_dialer_cannot_pump() {
    nemo_server::tls_install();
    let listen_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_a = listen_a.local_addr().unwrap().port();
    let port_b = listen_b.local_addr().unwrap().port();

    let mut a = HomeServer::advertise("localhost".to_string(), port_a);
    let mut b = HomeServer::advertise("localhost".to_string(), port_b);
    pin_each_other(&mut a, &mut b).unwrap();
    nemo_server::refuse(&mut a, b.server_id());
    let dest = b.server_id();
    let state_a = AppState::from_parts(a, GroupHost::new());
    let state_b = AppState::from_parts(b, GroupHost::new());
    tokio::spawn(s2s::accept_loop(listen_a, state_a.clone()));
    tokio::spawn(s2s::accept_loop(listen_b, state_b));
    assert!(matches!(
        s2s::dial_and_pump(&state_a, dest).await,
        Err(nemo_server::ServerError::PeerRefused)
    ));
}

#[tokio::test]
async fn rotated_tls_key_without_repin_fails_handshake() {
    nemo_server::tls_install();
    let listen_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_a = listen_a.local_addr().unwrap().port();
    let port_b = listen_b.local_addr().unwrap().port();

    let mut a = HomeServer::advertise("localhost".to_string(), port_a);
    let b_old = HomeServer::advertise("localhost".to_string(), port_b);
    let mut b_old = b_old;
    pin_each_other(&mut a, &mut b_old).unwrap();
    let stale_dest = b_old.server_id();

    // B rotates its identity wholesale but keeps the same addr/port.
    // New B pins A so inbound would accept if TLS passed; A still pins old B.
    let mut b_new = HomeServer::advertise("localhost".to_string(), port_b);
    nemo_server::federation::pin(&mut b_new, a.bundle().clone()).unwrap();

    let state_a = AppState::from_parts(a, GroupHost::new());
    let state_b = AppState::from_parts(b_new, GroupHost::new());
    tokio::spawn(s2s::accept_loop(listen_a, state_a.clone()));
    tokio::spawn(s2s::accept_loop(listen_b, state_b));
    assert!(s2s::dial_and_pump(&state_a, stale_dest).await.is_err());
}

#[tokio::test]
async fn expired_outbound_is_expired_over_wire() {
    nemo_server::tls_install();
    let listen_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_a = listen_a.local_addr().unwrap().port();
    let port_b = listen_b.local_addr().unwrap().port();

    let mut a = HomeServer::advertise("localhost".to_string(), port_a);
    let mut b = HomeServer::advertise("localhost".to_string(), port_b);
    pin_each_other(&mut a, &mut b).unwrap();
    let dest = b.server_id();
    let (bob_sk, bob) = register(&mut b);
    let cap = b.mint_contact_capability(bob).unwrap();
    a.enqueue(wrap(&b.hpke_public(), cap, vec![9])).unwrap();

    let state_a = AppState::from_parts(a, GroupHost::new());
    let state_b = AppState::from_parts(b, GroupHost::new());
    tokio::spawn(s2s::accept_loop(listen_a, state_a.clone()));
    tokio::spawn(s2s::accept_loop(listen_b, state_b.clone()));

    // Age the outbound row past the 14-day TTL on the dialer side.
    {
        let mut home_a = state_a.home.lock().await;
        home_a.now += OUTBOUND_MAX_AGE_SECS + 1;
    }
    let stats = s2s::dial_and_pump(&state_a, dest).await.unwrap();
    assert_eq!(stats.delivered, 0);
    assert_eq!(stats.failed, 0);
    assert_eq!(stats.expired, 1);
    assert_eq!(state_a.home.lock().await.outbound_len(), 0);
    let mut home_b = state_b.home.lock().await;
    let now = home_b.now;
    let sid = home_b.server_id();
    assert!(home_b
        .fetch(bob, &auth(&bob_sk, bob, now, sid), now)
        .unwrap()
        .is_empty());
}

/// Lets a real TLS peer finish its handshake and hello, then drops the first
/// large application record, as a connection loss during forwarding would.
async fn flaky_proxy(
    listener: TcpListener,
    target: u16,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::atomic::Ordering;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    loop {
        let Ok((client, _)) = listener.accept().await else {
            return;
        };
        let cut = cut.clone();
        tokio::spawn(async move {
            let Ok(server) = tokio::net::TcpStream::connect(("127.0.0.1", target)).await else {
                return;
            };
            let (mut cr, mut cw) = client.into_split();
            let (mut sr, mut sw) = server.into_split();
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut sr, &mut cw).await;
            });
            let mut head = [0u8; 5];
            while cr.read_exact(&mut head).await.is_ok() {
                let len = u16::from_be_bytes([head[3], head[4]]) as usize;
                let mut body = vec![0u8; len];
                if cr.read_exact(&mut body).await.is_err() {
                    return;
                }
                // Handshake and hello records are small; the queued envelope is not.
                if head[0] == 0x17 && len > 8_000 && cut.load(Ordering::SeqCst) {
                    let _ = sw.shutdown().await;
                    return;
                }
                if sw.write_all(&head).await.is_err() || sw.write_all(&body).await.is_err() {
                    return;
                }
            }
        });
    }
}

#[tokio::test]
async fn interrupted_transfer_is_retried_and_delivered_once() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    nemo_server::tls_install();
    let listen_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_a = listen_a.local_addr().unwrap().port();
    let port_b = listen_b.local_addr().unwrap().port();
    let proxy_port = proxy.local_addr().unwrap().port();

    let mut a = HomeServer::advertise("localhost".to_string(), port_a);
    // A dials B through the proxy. B's identity and pinned keys stay unchanged.
    let mut b = HomeServer::advertise("localhost".to_string(), proxy_port);
    pin_each_other(&mut a, &mut b).unwrap();
    let dest = b.server_id();
    let (bob_sk, bob) = register(&mut b);
    let cap = b.mint_contact_capability(bob).unwrap();
    a.enqueue(wrap(&b.hpke_public(), cap, vec![4; 4096]))
        .unwrap();

    let state_a = AppState::from_parts(a, GroupHost::new());
    let state_b = AppState::from_parts(b, GroupHost::new());
    tokio::spawn(s2s::accept_loop(listen_a, state_a.clone()));
    tokio::spawn(s2s::accept_loop(listen_b, state_b.clone()));
    let cut = Arc::new(AtomicBool::new(true));
    tokio::spawn(flaky_proxy(proxy, port_b, cut.clone()));

    let stats = s2s::dial_and_pump(&state_a, dest).await.unwrap();
    assert_eq!((stats.delivered, stats.failed), (0, 1));
    assert_eq!(
        state_a.home.lock().await.outbound_len(),
        1,
        "unconfirmed row must stay queued"
    );
    {
        let mut home_b = state_b.home.lock().await;
        let (now, sid) = (home_b.now, home_b.server_id());
        assert!(home_b
            .fetch(bob, &auth(&bob_sk, bob, now, sid), now)
            .unwrap()
            .is_empty());
    }

    cut.store(false, Ordering::SeqCst);
    state_a.home.lock().await.now += 24 * 60 * 60;
    let stats = s2s::dial_and_pump(&state_a, dest).await.unwrap();
    assert_eq!((stats.delivered, stats.failed), (1, 0));
    assert_eq!(state_a.home.lock().await.outbound_len(), 0);
    let mut home_b = state_b.home.lock().await;
    let (now, sid) = (home_b.now, home_b.server_id());
    assert_eq!(
        home_b
            .fetch(bob, &auth(&bob_sk, bob, now, sid), now)
            .unwrap()
            .len(),
        1
    );
}

/// Two homes that pin each other, with B listening behind `flaky_proxy`.
struct Pair {
    a: AppState,
    b: AppState,
    dest: [u8; KEY_LEN],
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
    bob_sk: SigningKey,
    bob: [u8; KEY_LEN],
    cap: [u8; KEY_LEN],
}

impl Pair {
    async fn new() -> Self {
        nemo_server::tls_install();
        let listen_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port_b = listen_b.local_addr().unwrap().port();
        let mut a = HomeServer::advertise("localhost".to_string(), 1);
        let mut b =
            HomeServer::advertise("localhost".to_string(), proxy.local_addr().unwrap().port());
        pin_each_other(&mut a, &mut b).unwrap();
        let dest = b.server_id();
        let (bob_sk, bob) = register(&mut b);
        let cap = b.mint_contact_capability(bob).unwrap();
        let a = AppState::from_parts(a, GroupHost::new());
        let b = AppState::from_parts(b, GroupHost::new());
        let cut = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        tokio::spawn(s2s::accept_loop(listen_b, b.clone()));
        tokio::spawn(flaky_proxy(proxy, port_b, cut.clone()));
        Self {
            a,
            b,
            dest,
            cut,
            bob_sk,
            bob,
            cap,
        }
    }

    async fn send(&self, member: u8, body: Vec<u8>) {
        let outer = wrap(&self.b.home.lock().await.hpke_public(), self.cap, body);
        let mut home = self.a.home.lock().await;
        home.enqueue_fanout([member; KEY_LEN], outer).unwrap();
    }

    /// First byte of each message in the mailbox.
    async fn received(&self) -> Vec<u8> {
        let mut home = self.b.home.lock().await;
        let (now, sid) = (home.now, home.server_id());
        home.fetch(self.bob, &auth(&self.bob_sk, self.bob, now, sid), now)
            .unwrap()
            .iter()
            .map(|r| r.inner.padded_message.body[0])
            .collect()
    }
}

#[tokio::test]
async fn messages_go_out_in_order_after_an_outage() {
    use std::sync::atomic::Ordering;
    let pair = Pair::new().await;
    pair.cut.store(true, Ordering::SeqCst);
    pair.send(1, vec![1; 4096]).await;
    // Fails often enough to earn a long wait.
    for _ in 0..8 {
        let stats = s2s::dial_and_pump(&pair.a, pair.dest).await.unwrap();
        assert_eq!((stats.delivered, stats.failed), (0, 1));
    }
    pair.cut.store(false, Ordering::SeqCst);
    // A new message finds the link up again. It must not overtake the old one.
    pair.send(1, vec![2; 4096]).await;
    let stats = s2s::dial_and_pump(&pair.a, pair.dest).await.unwrap();
    assert_eq!((stats.delivered, stats.failed), (2, 0));
    assert_eq!(pair.received().await, [1, 2]);
}

#[tokio::test]
async fn silent_peer_does_not_delay_others() {
    let pair = Pair::new().await;
    // Accepts TCP and never answers the TLS handshake.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    let gone = HomeServer::advertise("localhost".to_string(), port);
    {
        let mut a = pair.a.home.lock().await;
        nemo_server::federation::pin(&mut a, gone.bundle().clone()).unwrap();
        a.enqueue(wrap(&gone.hpke_public(), pair.cap, vec![9])).unwrap();
    }
    let mut pumps = s2s::Pumps::default();
    s2s::pump_due(&pair.a, &mut pumps).await;
    // Queued while the silent peer is still being dialled.
    pair.send(1, vec![1]).await;
    let started = std::time::Instant::now();
    // Only the message for the silent peer may be left.
    while pair.a.home.lock().await.outbound_len() > 1 {
        assert!(started.elapsed().as_secs() < 5, "waited for the silent peer");
        s2s::pump_due(&pair.a, &mut pumps).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(pair.received().await, [1]);
    drop(silent);
}

#[tokio::test(start_paused = true)]
async fn large_file_gets_through_on_a_slow_link() {
    // 16 MiB at 32 KiB/s takes more than eight minutes.
    let (mut near, mut far) = tokio::io::duplex(16 * 1024);
    let frame = nemo_wire::S2sFrame {
        counter: 1,
        payload: vec![7; 16 << 20],
    };
    let (slow_in, slow_out) = tokio::io::duplex(16 * 1024);
    let relay = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut slow_in = slow_in;
        let mut buf = vec![0; 16 * 1024];
        while let Ok(n) = far.read(&mut buf).await {
            if n == 0 || slow_in.write_all(&buf[..n]).await.is_err() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(n as u64 / 32)).await;
        }
    });
    let bytes = frame.encode().unwrap();
    let send = tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        near.write_all(&bytes).await.unwrap();
        near
    });
    let mut slow_out = slow_out;
    let got = s2s::read_frame(&mut slow_out).await.unwrap();
    assert_eq!(got.payload.len(), frame.payload.len());
    // Nothing more comes: the reader gives up instead of waiting forever.
    let _open = send.await.unwrap();
    assert!(s2s::read_frame(&mut slow_out).await.is_err());
    relay.abort();
}
