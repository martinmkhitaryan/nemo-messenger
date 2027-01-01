use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nemo_core::app::{decode, decode_text, encode_text};
use nemo_core::discovery::resolve_contact;
use nemo_core::home::{
    EnqueueResult, HomeSession, HomeTransport, HttpHome, HttpRequest, HttpResponse,
};
use nemo_core::identity::{revocation_from_mnemonic, Installation};
use nemo_core::{CoreError, Vault};
use nemo_server::{router, AppState};
use nemo_wire::envelope::{MessageType, TtlBucket};
use nemo_wire::{GroupAdmit, GroupInvite, SigningKey, INTRO_TTL_30_MIN};
use rand::Rng;
use tower::ServiceExt;

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs()
}

#[derive(Clone)]
struct RouterTransport {
    origin: String,
    apps: std::sync::Arc<HashMap<String, axum::Router>>,
}

impl RouterTransport {
    fn single(app: axum::Router) -> Self {
        let mut apps = HashMap::new();
        apps.insert(String::new(), app);
        Self {
            origin: String::new(),
            apps: std::sync::Arc::new(apps),
        }
    }
}

impl HomeTransport for RouterTransport {
    fn redirect(&self, origin: &str) -> Option<Self> {
        let origin = origin.trim_end_matches('/');
        if origin.is_empty() || !self.apps.contains_key(origin) {
            return None;
        }
        Some(Self {
            origin: origin.to_string(),
            apps: std::sync::Arc::clone(&self.apps),
        })
    }

    async fn call(&self, req: HttpRequest) -> nemo_core::Result<HttpResponse> {
        let app = self
            .apps
            .get(&self.origin)
            .or_else(|| self.apps.get(""))
            .ok_or(CoreError::HomeHttp(0))?;
        let mut builder = Request::builder().method(req.method).uri(&req.path);
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let res = app
            .clone()
            .oneshot(
                builder
                    .body(Body::from(req.body))
                    .map_err(|_| CoreError::HomeHttp(0))?,
            )
            .await
            .map_err(|_| CoreError::HomeHttp(0))?;
        let status = res.status().as_u16();
        let mut headers = Vec::new();
        for (k, v) in res.headers() {
            if let Ok(v) = v.to_str() {
                headers.push((k.as_str().to_string(), v.to_string()));
            }
        }
        let body = res
            .into_body()
            .collect()
            .await
            .map_err(|_| CoreError::HomeHttp(status))?
            .to_bytes()
            .to_vec();
        Ok(HttpResponse {
            status,
            body,
            headers,
        })
    }
}

/// Delivers the request but loses the answer, once per listed path.
#[derive(Clone)]
struct LossyTransport {
    inner: RouterTransport,
    lose: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl LossyTransport {
    fn new(inner: RouterTransport) -> Self {
        Self {
            inner,
            lose: Default::default(),
        }
    }

    fn lose_next(&self, path: &'static str) {
        self.lose.lock().unwrap().push(path);
    }
}

impl HomeTransport for LossyTransport {
    fn redirect(&self, origin: &str) -> Option<Self> {
        Some(Self {
            inner: self.inner.redirect(origin)?,
            lose: self.lose.clone(),
        })
    }

    async fn call(&self, req: HttpRequest) -> nemo_core::Result<HttpResponse> {
        let path = req.path.clone();
        let res = self.inner.call(req).await;
        let mut lose = self.lose.lock().unwrap();
        if let Some(i) = lose.iter().position(|p| path.contains(p)) {
            lose.remove(i);
            return Err(CoreError::Transport("connection reset".into()));
        }
        res
    }
}

/// Two homes that reach each other by origin, plus a transport for each.
fn two_homes() -> ([AppState; 2], [LossyTransport; 2]) {
    let states = ["home-a", "home-b"].map(|host| {
        AppState::from_parts(
            nemo_server::home::HomeServer::advertise(host, 9443),
            nemo_server::group::GroupHost::new(),
        )
    });
    let apps = std::sync::Arc::new(HashMap::from([
        ("http://home-a".to_string(), router(states[0].clone())),
        ("http://home-b".to_string(), router(states[1].clone())),
    ]));
    let transports = ["http://home-a", "http://home-b"].map(|origin| {
        LossyTransport::new(RouterTransport {
            origin: origin.into(),
            apps: apps.clone(),
        })
    });
    (states, transports)
}

const DAY: u64 = 24 * 3600;

#[tokio::test]
async fn binding_is_renewed_before_and_after_it_expires() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, card) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, _) = HomeSession::register(transport, bob_inst, now).await.unwrap();
    alice.publish_prekey().await.unwrap();
    let cap = alice.mint_contact().await.unwrap();
    bob.add_contact(&card, cap, now).await.unwrap();
    let id = alice.identity_id();

    // Fresh: nothing to do.
    assert!(!alice.maintain_home(now).await.unwrap());
    let seq = alice.install.binding_seq();

    // Day 40: expired, so contacts can no longer refresh Alice.
    let later = now + 40 * DAY;
    bob.refresh_contact(&id, later).await.unwrap_err();
    assert!(alice.maintain_home(later).await.unwrap());
    assert_eq!(alice.install.binding_seq(), seq + 1);
    bob.refresh_contact(&id, later).await.unwrap();
    // The mailbox is still open, and new cards still match the listing.
    let card = alice.mint_share_card(later).await.unwrap();
    let disc = bob.discovery(id).await.unwrap();
    resolve_contact(&card, &disc, later).unwrap();

    // Day 56: 14 days left, renewed ahead of time.
    assert!(!alice.maintain_home(later + 10 * DAY).await.unwrap());
    assert!(alice.maintain_home(later + 16 * DAY).await.unwrap());
}

#[tokio::test]
async fn failed_renewal_does_not_break_new_cards() {
    let transport =
        LossyTransport::new(RouterTransport::single(router(AppState::new())));
    let now = now_unix();
    let (inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), inst, now)
        .await
        .unwrap();
    let later = now + 20 * DAY;
    transport.lose_next("/v1/binding");
    alice.maintain_home(later).await.unwrap_err();
    // The home renewed, we did not hear it. Either way the card must not be
    // newer than the listing.
    let card = alice.mint_share_card(later).await.unwrap();
    let disc = alice.discovery(alice.identity_id()).await.unwrap();
    resolve_contact(&card, &disc, later).unwrap();
    alice.maintain_home(later).await.unwrap();
    assert_eq!(alice.install.binding_seq(), disc.binding.seq);
}

#[tokio::test]
async fn registration_survives_a_lost_answer() {
    let transport =
        LossyTransport::new(RouterTransport::single(router(AppState::new())));
    let now = now_unix();
    let (inst, _) = Installation::create().unwrap();
    let saved = inst.encode_snapshot().unwrap();
    transport.lose_next("/v1/register");
    assert!(HomeSession::register(transport.clone(), inst, now).await.is_err());

    let inst = Installation::decode_snapshot(&saved).unwrap();
    let (mut alice, card) = HomeSession::register(transport.clone(), inst, now)
        .await
        .unwrap();
    alice.publish_prekey().await.unwrap();
    let cap = alice.mint_contact().await.unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut bob, _) = HomeSession::register(transport, bob_inst, now).await.unwrap();
    bob.add_contact(&card, cap, now).await.unwrap();
}

#[tokio::test]
async fn rehome_fills_the_new_home_with_prekeys() {
    let (_states, [a, b]) = two_homes();
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(a, alice_inst, now).await.unwrap();
    alice.set_home_base("http://home-a");
    alice.restock_publish().await.unwrap();
    assert!(!alice.install.needs_restock());

    alice.rehome(b.clone(), "http://home-b", now).await.unwrap();
    assert!(alice.install.needs_restock(), "the new home has none yet");
    alice.restock_publish().await.unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut bob, _) = HomeSession::register(b, bob_inst, now).await.unwrap();
    bob.set_home_base("http://home-b");
    let card = alice.mint_share_card(now).await.unwrap();
    let cap = alice.mint_contact().await.unwrap();
    bob.add_contact(&card, cap, now).await.expect("prekey on the new home");
}

#[tokio::test]
async fn unconfirmed_prekeys_do_not_count_as_stock() {
    let transport =
        LossyTransport::new(RouterTransport::single(router(AppState::new())));
    let (inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), inst, now_unix())
        .await
        .unwrap();
    transport.lose_next("/v1/prekeys");
    alice.publish_prekey().await.unwrap_err();
    assert_eq!(alice.install.unused_one_time_prekeys(), 0);
    alice.publish_prekey().await.unwrap();
    assert_eq!(alice.install.unused_one_time_prekeys(), 1);
    // Remembered across a restart.
    let saved = alice.install.encode_snapshot().unwrap();
    let inst = Installation::decode_snapshot(&saved).unwrap();
    assert_eq!(inst.unused_one_time_prekeys(), 1);
}

#[tokio::test]
async fn interrupted_move_can_be_repeated_and_finishes_later() {
    let ([a_state, b_state], [a, b]) = two_homes();
    let bundle = b_state.home.lock().await.bundle().clone();
    nemo_server::federation::pin(&mut *a_state.home.lock().await, bundle).unwrap();
    let now = now_unix();
    let (inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(a.clone(), inst, now).await.unwrap();
    alice.set_home_base("http://home-a");
    let created = alice
        .create_group([7u8; 32], alice.mint_contact().await.unwrap())
        .await
        .unwrap();
    alice.remember_group(created);
    let id = alice.identity_id();
    let seq = alice.install.binding_seq();

    // The new home registers us, but the answer is lost: still on the old one.
    b.lose_next("/v1/register");
    assert!(alice.rehome(b.clone(), "http://home-b", now).await.is_err());
    assert_eq!(alice.home_base, "http://home-a");
    assert_eq!(alice.install.binding_seq(), seq);
    alice.mint_contact().await.expect("old mailbox still open");

    // The retry goes through, although every later step fails.
    a.lose_next("/fanout");
    a.lose_next("/v1/binding");
    alice.rehome(b, "http://home-b", now).await.unwrap();
    assert_eq!(alice.home_base, "http://home-b");
    let todo = alice.snapshot().move_todo;
    assert_eq!((todo.groups.len(), todo.homes.len()), (1, 1));

    // What is left survives a restart and is finished later.
    let state = nemo_core::HomeState::decode(&alice.snapshot().encode().unwrap()).unwrap();
    assert_eq!(state.move_todo, todo);
    assert!(alice.maintain_home(now + 3600).await.unwrap());
    assert_eq!(alice.snapshot().move_todo, Default::default());
    assert!(a_state.home.lock().await.mailbox_disabled(id));
}

#[tokio::test]
async fn a_move_takes_the_last_mail_along() {
    let (_states, [a, b]) = two_homes();
    let now = now_unix();
    let text = [7u8; 20];
    for down in [false, true] {
        let mut people = Vec::new();
        for _ in 0..2 {
            let (inst, _) = Installation::create().unwrap();
            let (mut person, _) = HomeSession::register(a.clone(), inst, now).await.unwrap();
            person.set_home_base("http://home-a");
            person.publish_prekey().await.unwrap();
            people.push(person);
        }
        let (mut bob, mut alice) = (people.pop().unwrap(), people.pop().unwrap());
        let card = alice.mint_share_card(now).await.unwrap();
        let cap = alice.mint_contact().await.unwrap();
        bob.add_contact(&card, cap, now).await.unwrap();
        bob.send_to_now(&alice.identity_id(), TtlBucket::DEFAULT, &text, now)
            .await
            .unwrap();

        // The old home may be the reason for the move, and come back later.
        if down {
            a.lose_next("/v1/mailbox/fetch");
        }
        alice.rehome(b.clone(), "http://home-b", now).await.unwrap();
        if down {
            assert!(alice.take_left().is_empty());
            alice.maintain_home(now + 3600).await.unwrap();
        }
        assert_eq!(alice.snapshot().move_todo, Default::default());
        let left = alice.take_left();
        assert_eq!((left.len(), left[0].mail.len()), (1, 1));
        let from = [bob.identity_id()];
        let row = &left[0].mail[0].inner;
        let (_, read) = alice.install.decrypt_incoming(row, &from).await.unwrap();
        assert_eq!(read, text);
        left[0].ack(&alice.install).await.unwrap();
    }
}

#[tokio::test]
async fn move_to_a_home_the_group_host_does_not_know_yet() {
    let ([a_state, b_state], [a, b]) = two_homes();
    let now = now_unix();
    let (inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(a, inst, now).await.unwrap();
    alice.set_home_base("http://home-a");
    let cap = alice.mint_contact().await.unwrap();
    let group = alice.create_group([7u8; 32], cap).await.unwrap();
    alice.remember_group(group);

    alice.rehome(b, "http://home-b", now).await.unwrap();
    let todo = alice.snapshot().move_todo;
    assert!(matches!(todo.groups[..], [(_, Some(_))]));
    // Still unknown: ask again later, with the same capability.
    alice.maintain_home(now + 3600).await.unwrap();
    assert_eq!(alice.snapshot().move_todo, todo);

    let bundle = b_state.home.lock().await.bundle().clone();
    let mut host = a_state.home.lock().await;
    nemo_server::federation::pin(&mut host, bundle).unwrap();
    drop(host);
    alice.maintain_home(now + 7200).await.unwrap();
    assert_eq!(alice.snapshot().move_todo, Default::default());
}

#[tokio::test]
async fn alice_messages_bob_through_home_http() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, bob_card) = HomeSession::register(transport, bob_inst, now)
        .await
        .unwrap();
    bob.publish_prekey().await.unwrap();

    let disc = alice.discovery(bob.identity_id()).await.unwrap();
    resolve_contact(&bob_card, &disc, now).unwrap();
    let prekey = alice.fetch_prekey(bob_card.share_token).await.unwrap();
    alice
        .install
        .start_session(&bob_card, &prekey, now)
        .await
        .unwrap();

    let ptext = encode_text(1, now, "hello bob").unwrap();
    let outer = alice
        .install
        .encrypt_to_mailbox(
            &bob.identity_id(),
            &bob.hpke_public(),
            bob_card.share_token,
            TtlBucket::DEFAULT,
            &ptext,
        )
        .await
        .unwrap();
    assert!(matches!(
        alice.post_envelope(&outer).await.unwrap(),
        EnqueueResult::Local(_)
    ));

    let rows = bob.fetch_mailbox().await.unwrap();
    assert_eq!(rows.len(), 1);
    let opened = bob
        .install
        .decrypt_from_mailbox(&alice.identity_id(), &rows[0].inner)
        .await
        .unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "hello bob".into()));
    bob.ack().await.unwrap();
}

#[tokio::test]
async fn high_cover_posts_dummy_to_a_contact() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, alice_card) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, _) = HomeSession::register(transport, bob_inst, now)
        .await
        .unwrap();
    alice.publish_prekey().await.unwrap();
    let cap = alice.mint_contact().await.unwrap();
    bob.add_contact(&alice_card, cap, now).await.unwrap();
    bob.set_privacy(nemo_core::PrivacyMode::High).unwrap();
    bob.force_cover_now();
    assert_eq!(bob.pump_cover().await.unwrap(), 1);
    let rows = alice.fetch_mailbox().await.unwrap();
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn group_join_through_home_client() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (bob, _) = HomeSession::register(transport, bob_inst, now)
        .await
        .unwrap();
    let alice_cap = alice.mint_contact().await.unwrap();
    let bob_cap = bob.mint_contact().await.unwrap();

    let alice_group_sk = SigningKey::generate(&mut rand::rng());
    let bob_group_sk = SigningKey::generate(&mut rand::rng());
    let created = alice
        .create_group(alice_group_sk.verifying_key().to_bytes(), alice_cap)
        .await
        .unwrap();

    let nonce = [0x22u8; 32];
    let invite = GroupInvite::sign(
        &alice_group_sk,
        created.group_id,
        nonce,
        INTRO_TTL_30_MIN,
        None,
    )
    .unwrap();
    alice
        .store_invite(created.group_id, &created.cred, &invite)
        .await
        .unwrap();
    let pending = bob.accept_invite(created.group_id, nonce).await.unwrap();
    let admit = GroupAdmit::sign(&alice_group_sk, created.group_id, pending.pending_id).unwrap();
    let activated = alice
        .admit(
            created.group_id,
            &created.cred,
            &admit,
            bob_group_sk.verifying_key().to_bytes(),
            bob_cap,
            bob.hpke_public(),
        )
        .await
        .unwrap();
    assert_eq!(activated, pending.cred.credential_id);
    bob.refresh_fanout(created.group_id, &pending.cred, bob_cap, bob.hpke_public())
        .await
        .unwrap();
}

#[tokio::test]
async fn unknown_discovery_is_denied() {
    let transport = RouterTransport::single(router(AppState::new()));
    let (inst, _) = Installation::create().unwrap();
    let (alice, _) = HomeSession::register(transport, inst, now_unix())
        .await
        .unwrap();
    let err = alice.discovery([0x11u8; 32]).await.unwrap_err();
    assert!(matches!(err, CoreError::Denied));
}

#[tokio::test]
async fn reqwest_talks_to_listening_server() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(AppState::new()))
            .await
            .expect("serve");
    });
    let t = HttpHome::new(format!("http://{addr}")).unwrap();
    let (inst, _) = Installation::create().unwrap();
    let (alice, _) = HomeSession::register(t, inst, now_unix()).await.unwrap();
    alice
        .discovery(alice.identity_id())
        .await
        .expect("own discovery");
}

#[tokio::test]
async fn wakeup_empty_binary_then_fetch() {
    use nemo_core::app::encode_text;
    use nemo_wire::envelope::TtlBucket;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(AppState::new()))
            .await
            .expect("serve");
    });
    let now = now_unix();
    let base = format!("http://{addr}");
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, alice_card) =
        HomeSession::register(HttpHome::new(base.clone()).unwrap(), alice_inst, now)
            .await
            .unwrap();
    let (mut bob, _) = HomeSession::register(HttpHome::new(base).unwrap(), bob_inst, now)
        .await
        .unwrap();
    alice.publish_prekey().await.unwrap();
    let cap = alice.mint_contact().await.unwrap();
    bob.add_contact(&alice_card, cap, now).await.unwrap();

    let wake = tokio::spawn({
        let handle = alice.wakeup_handle().unwrap();
        async move { handle.0.wait_wakeup(&handle.1).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let ptext = encode_text(1, now, "wake me").unwrap();
    bob.send_to(&alice.identity_id(), TtlBucket::DEFAULT, &ptext, now)
        .await
        .unwrap();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(3), wake)
        .await
        .expect("wakeup joined")
        .unwrap()
        .unwrap();
    assert!(frame.is_empty());
    let rows = alice.fetch_mailbox().await.unwrap();
    assert_eq!(rows.len(), 1);
}

fn temp_vault() -> std::path::PathBuf {
    let mut n = [0u8; 8];
    rand::rng().fill_bytes(&mut n);
    let dir = std::env::temp_dir().join(format!("nemo-home-vault-{}", nemo_wire::ids::to_hex(&n)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn vault_restart_keeps_1to1_session() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, bob_card) = HomeSession::register(transport.clone(), bob_inst, now)
        .await
        .unwrap();
    bob.publish_prekey().await.unwrap();
    let bob_cap = bob.mint_contact().await.unwrap();
    alice.add_contact(&bob_card, bob_cap, now).await.unwrap();

    let ptext = encode_text(1, now, "hello bob").unwrap();
    assert!(matches!(
        alice
            .send_to(&bob.identity_id(), TtlBucket::DEFAULT, &ptext, now)
            .await
            .unwrap(),
        EnqueueResult::Local(_)
    ));
    let rows = bob.fetch_mailbox().await.unwrap();
    let opened = bob
        .install
        .decrypt_from_mailbox(&alice.identity_id(), &rows[0].inner)
        .await
        .unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "hello bob".into()));
    bob.ack().await.unwrap();

    let alice_dir = temp_vault();
    let bob_dir = temp_vault();
    let alice_vault = Vault::create(&alice_dir, "correct horse", &alice.install).unwrap();
    alice_vault
        .save_home(&alice.install, &alice.snapshot())
        .unwrap();
    let bob_vault = Vault::create(&bob_dir, "correct horse", &bob.install).unwrap();
    bob_vault.save_home(&bob.install, &bob.snapshot()).unwrap();
    drop(alice);
    drop(bob);
    drop(alice_vault);
    drop(bob_vault);

    let (alice_vault, alice_inst) = Vault::open(&alice_dir, "correct horse").unwrap();
    let alice_state = alice_vault.load_home().unwrap().unwrap();
    let mut alice = HomeSession::resume(transport.clone(), alice_inst, alice_state);
    let (bob_vault, bob_inst) = Vault::open(&bob_dir, "correct horse").unwrap();
    let bob_state = bob_vault.load_home().unwrap().unwrap();
    let mut bob = HomeSession::resume(transport, bob_inst, bob_state);

    let ptext = encode_text(2, now, "still there").unwrap();
    alice
        .send_to(&bob.identity_id(), TtlBucket::DEFAULT, &ptext, now)
        .await
        .unwrap();
    let rows = bob.fetch_mailbox().await.unwrap();
    let opened = bob
        .install
        .decrypt_from_mailbox(&alice.identity_id(), &rows[0].inner)
        .await
        .unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (2, "still there".into()));
    let _ = std::fs::remove_dir_all(&alice_dir);
    let _ = std::fs::remove_dir_all(&bob_dir);
}

#[tokio::test]
async fn revoked_contact_refuses_send() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, bob_export) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, bob_card) = HomeSession::register(transport, bob_inst, now)
        .await
        .unwrap();
    bob.publish_prekey().await.unwrap();
    let bob_cap = bob.mint_contact().await.unwrap();
    alice.add_contact(&bob_card, bob_cap, now).await.unwrap();

    let stmt = revocation_from_mnemonic(&bob_export.mnemonic, bob.identity_id(), now).unwrap();
    alice.submit_revocation(&stmt).await.unwrap();
    let err = alice
        .refresh_contact(&bob.identity_id(), now)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Revoked));
    let ptext = encode_text(1, now, "nope").unwrap();
    let err = alice
        .send_to(&bob.identity_id(), TtlBucket::DEFAULT, &ptext, now)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Revoked));
}

#[tokio::test]
async fn idle_discovery_notices_revocation_without_send() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, bob_export) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, bob_card) = HomeSession::register(transport, bob_inst, now)
        .await
        .unwrap();
    bob.publish_prekey().await.unwrap();
    let bob_cap = bob.mint_contact().await.unwrap();
    alice.add_contact(&bob_card, bob_cap, now).await.unwrap();
    let stmt = revocation_from_mnemonic(&bob_export.mnemonic, bob.identity_id(), now).unwrap();
    alice.submit_revocation(&stmt).await.unwrap();
    alice
        .contacts
        .get_mut(&bob.identity_id())
        .unwrap()
        .last_discovery_unix = 0;
    let revoked = alice.refresh_idle_discovery(now).await;
    assert!(revoked.contains(&bob.identity_id()));
    assert!(alice.contacts[&bob.identity_id()].revoked);
}

#[tokio::test]
async fn revoked_identity_fails_discovery_check() {
    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, bob_export) = Installation::create().unwrap();
    let (carol_inst, carol_export) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, bob_card) = HomeSession::register(transport.clone(), bob_inst, now)
        .await
        .unwrap();
    let (carol, _) = HomeSession::register(transport, carol_inst, now)
        .await
        .unwrap();

    // Bob is a pinned 1:1 contact: his revocation is signed by the revocation
    // key alice pinned, so it is trusted and the discovery check fails closed.
    bob.publish_prekey().await.unwrap();
    let bob_cap = bob.mint_contact().await.unwrap();
    alice.add_contact(&bob_card, bob_cap, now).await.unwrap();
    let stmt = revocation_from_mnemonic(&bob_export.mnemonic, bob.identity_id(), now).unwrap();
    alice.submit_revocation(&stmt).await.unwrap();
    let err = alice
        .check_discovery_not_revoked(bob.identity_id(), now)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Revoked));

    // A3: carol is NOT a contact, so alice pinned no revocation key for her. A
    // revocation the untrusted home attaches to a non-contact's discovery is
    // forgeable (the home chooses both the revocation key and the signature),
    // so it must be ignored rather than acted on — matching the non-contact
    // skip in `refresh_mls_identities`. The check therefore returns Ok even
    // though a (here genuine, but unverifiable) revocation is present.
    let carol_stmt =
        revocation_from_mnemonic(&carol_export.mnemonic, carol.identity_id(), now).unwrap();
    alice.submit_revocation(&carol_stmt).await.unwrap();
    alice
        .check_discovery_not_revoked(carol.identity_id(), now)
        .await
        .unwrap();

    // A client's own identity is never treated as revoked here.
    alice
        .check_discovery_not_revoked(alice.identity_id(), now)
        .await
        .unwrap();
}

#[tokio::test]
async fn rehome_opens_new_mailbox_and_disables_old() {
    let a_state = AppState::new();
    let b_state = AppState::new();
    let a = RouterTransport::single(router(a_state.clone()));
    let b = RouterTransport::single(router(b_state.clone()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(a.clone(), alice_inst, now)
        .await
        .unwrap();
    let created = alice
        .create_group([7u8; 32], alice.mint_contact().await.unwrap())
        .await
        .unwrap();
    alice.remember_group(created);
    let old_seq = alice.install.binding_seq();
    let id = alice.identity_id();

    let same = alice.rehome(a.clone(), "", now).await.unwrap_err();
    assert!(matches!(same, CoreError::AlreadyRegistered));

    let card = alice.rehome(b, "http://b.example", now).await.unwrap();
    assert_eq!(card.binding.seq, old_seq + 1);
    assert_eq!(alice.install.binding_seq(), old_seq + 1);
    assert_eq!(alice.home_base, "http://b.example");
    assert_eq!(alice.cursor, 0);
    assert!(a_state.home.lock().await.mailbox_disabled(id));
    let on_b = b_state.home.lock().await.discovery(id).unwrap();
    assert_eq!(on_b.binding.seq, old_seq + 1);
    let on_a = a_state.home.lock().await.discovery(id).unwrap();
    assert_eq!(on_a.binding.seq, old_seq + 1);
    assert_eq!(on_a.binding.server_id, on_b.binding.server_id);
    alice.mint_contact().await.expect("new mailbox on B");
}

#[tokio::test]
async fn rehome_keeps_group_append_on_old_host() {
    let a_state = AppState::new();
    let b_state = AppState::new();
    let a_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a_addr = a_listener.local_addr().unwrap();
    let b_addr = b_listener.local_addr().unwrap();
    let a_app = router(a_state.clone());
    let b_app = router(b_state);
    tokio::spawn(async move {
        axum::serve(a_listener, a_app).await.expect("serve a");
    });
    tokio::spawn(async move {
        axum::serve(b_listener, b_app).await.expect("serve b");
    });
    let now = now_unix();
    let a_base = format!("http://{a_addr}");
    let b_base = format!("http://{b_addr}");
    let (alice_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(HttpHome::new(&a_base).unwrap(), alice_inst, now)
        .await
        .unwrap();
    alice.set_home_base(&a_base);
    let created = alice
        .create_group([7u8; 32], alice.mint_contact().await.unwrap())
        .await
        .unwrap();
    assert_eq!(created.host_base, a_base);
    alice.remember_group(created.clone());
    alice
        .rehome(HttpHome::new(&b_base).unwrap(), &b_base, now)
        .await
        .unwrap();
    assert_eq!(alice.groups[0].host_base, a_base);
    alice
        .group_append(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![1, 2, 3],
        )
        .await
        .expect("append on old group host");
}

/// Set `NEMO_TEST_HOME_URL` (e.g. `https://localhost:8443` after compose up).
#[tokio::test]
async fn two_installations_register_on_env_home() {
    let Ok(base) = std::env::var("NEMO_TEST_HOME_URL") else {
        eprintln!("skip two_installations_register_on_env_home: set NEMO_TEST_HOME_URL");
        return;
    };
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, alice_card) =
        HomeSession::register(HttpHome::new(&base).unwrap(), alice_inst, now)
            .await
            .expect("alice register");
    let (mut bob, bob_card) = HomeSession::register(HttpHome::new(&base).unwrap(), bob_inst, now)
        .await
        .expect("bob register");
    assert_ne!(alice_card.identity_id(), bob_card.identity_id());

    alice.publish_prekey().await.unwrap();
    let cap = alice.mint_contact().await.unwrap();
    bob.add_contact(&alice_card, cap, now).await.unwrap();
    let wake = tokio::spawn({
        let handle = alice.wakeup_handle().unwrap();
        async move { handle.0.wait_wakeup(&handle.1).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let ptext = encode_text(1, now, "https wake").unwrap();
    bob.send_to(&alice.identity_id(), TtlBucket::DEFAULT, &ptext, now)
        .await
        .unwrap();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(8), wake)
        .await
        .expect("wss wakeup joined")
        .unwrap()
        .expect("wss wakeup");
    assert!(frame.is_empty());
}

#[tokio::test]
async fn add_contact_fetches_discovery_and_prekey_on_peer_home() {
    let mut home_a = nemo_server::home::HomeServer::advertise("home-a", 9443);
    let mut home_b = nemo_server::home::HomeServer::advertise("home-b", 9444);
    nemo_server::pin_each_other(&mut home_a, &mut home_b).unwrap();
    let a_state = AppState::from_parts(home_a, nemo_server::group::GroupHost::new());
    let b_state = AppState::from_parts(home_b, nemo_server::group::GroupHost::new());
    let mut apps = HashMap::new();
    apps.insert("http://home-a".into(), router(a_state));
    apps.insert("http://home-b".into(), router(b_state));
    let apps = std::sync::Arc::new(apps);
    let a_tr = RouterTransport {
        origin: "http://home-a".into(),
        apps: std::sync::Arc::clone(&apps),
    };
    let b_tr = RouterTransport {
        origin: "http://home-b".into(),
        apps,
    };
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(a_tr, alice_inst, now).await.unwrap();
    alice.set_home_base("http://home-a");
    let (mut bob, bob_card) = HomeSession::register(b_tr, bob_inst, now).await.unwrap();
    bob.set_home_base("http://home-b");
    bob.publish_prekey().await.unwrap();
    let cap = bob.mint_contact().await.unwrap();
    alice.add_contact(&bob_card, cap, now).await.unwrap();
    let stored = &alice.contacts[&bob.identity_id()];
    assert_eq!(stored.home_origin, "http://home-b");
    assert_eq!(stored.dest_hpke, bob.hpke_public());
}

#[tokio::test]
async fn bob_replies_after_capability_intro_without_card() {
    use nemo_core::{encode, AppBody, AppHeader, AppMessage};

    let transport = RouterTransport::single(router(AppState::new()));
    let now = now_unix();
    let (alice_inst, _) = Installation::create().unwrap();
    let (bob_inst, _) = Installation::create().unwrap();
    let (mut alice, _) = HomeSession::register(transport.clone(), alice_inst, now)
        .await
        .unwrap();
    let (mut bob, bob_card) = HomeSession::register(transport, bob_inst, now)
        .await
        .unwrap();
    bob.publish_prekey().await.unwrap();
    alice.publish_prekey().await.unwrap();
    let bob_cap = bob.mint_contact().await.unwrap();
    alice.add_contact(&bob_card, bob_cap, now).await.unwrap();

    let alice_cap = alice.mint_contact().await.unwrap();
    let intro = encode(&AppMessage {
        header: AppHeader {
            conv_seq: 0,
            sent_at: now,
            reply_to: None,
        },
        body: AppBody::Capability {
            contact_capability: alice_cap,
            intro: Some(
                alice
                    .install
                    .sign_capability_intro(bob.identity_id(), alice_cap, alice.hpke_public())
                    .unwrap(),
            ),
        },
    })
    .unwrap();
    alice
        .send_to(&bob.identity_id(), TtlBucket::DEFAULT, &intro, now)
        .await
        .unwrap();

    let hello = encode_text(1, now, "hello bob").unwrap();
    alice
        .send_to(&bob.identity_id(), TtlBucket::DEFAULT, &hello, now)
        .await
        .unwrap();

    let rows = bob.fetch_mailbox().await.unwrap();
    assert!(rows.len() >= 2);
    let contacts: Vec<_> = bob.contacts.keys().copied().collect();
    let mut real_peer = None;
    for row in &rows {
        let (peer, pt) = bob
            .install
            .decrypt_incoming(&row.inner, &contacts)
            .await
            .unwrap();
        match decode(&pt) {
            Ok(AppMessage {
                body: AppBody::Capability {
                    contact_capability,
                    intro,
                },
                ..
            }) => {
                real_peer = Some(
                    bob.apply_contact_capability(peer, contact_capability, intro, now)
                        .unwrap(),
                );
            }
            Ok(AppMessage {
                body: AppBody::Text { .. },
                ..
            }) => {}
            _ => {}
        }
    }
    bob.ack().await.unwrap();

    let alice_id = real_peer.expect("capability intro");
    assert_eq!(alice_id, alice.identity_id());
    assert!(bob.contacts.contains_key(&alice_id));

    let reply = encode_text(1, now, "hello alice").unwrap();
    bob.send_to(&alice_id, TtlBucket::DEFAULT, &reply, now)
        .await
        .unwrap();

    let rows = alice.fetch_mailbox().await.unwrap();
    assert_eq!(rows.len(), 1);
    let opened = alice
        .install
        .decrypt_incoming(&rows[0].inner, &[bob.identity_id()])
        .await
        .unwrap();
    assert_eq!(opened.0, bob.identity_id());
    assert_eq!(decode_text(&opened.1).unwrap(), (1, "hello alice".into()));
}
