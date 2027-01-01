use nemo_server::federation::Enqueue;
use nemo_server::group::{FanoutTarget, GroupHost, INVITES_PER_GROUP, PENDING_PER_GROUP};
use nemo_server::home::{HomeServer, Limits, TOKENS_PER_MAILBOX};
use nemo_server::ServerError;
use nemo_wire::envelope::{InnerEnvelope, MessageType, PaddedMessage, TtlBucket};
use nemo_wire::hpke::seal_to_server;
use nemo_wire::ids::KEY_LEN;
use nemo_wire::{
    identity_id, AttachmentReserve, AttachmentSizeBucket, AuthScope, ContactCard, GroupAdmit,
    GroupInvite, HomeServerBinding, MailboxOwnerAuth, RemoveBundle, RevocationStatement, SigningKey,
    INTRO_TTL_30_MIN,
};
use rand::Rng;

fn wrap(
    dest_pk: &[u8; KEY_LEN],
    capability: [u8; KEY_LEN],
    ttl: TtlBucket,
    type_: MessageType,
    body: Vec<u8>,
) -> nemo_wire::OuterEnvelope {
    let inner = InnerEnvelope {
        delivery_capability: capability,
        ttl_bucket: ttl,
        idempotency_token: {
            let mut t = [0u8; KEY_LEN];
            rand::rng().fill_bytes(&mut t);
            t
        },
        padded_message: PaddedMessage::pad(type_, body).unwrap(),
    };
    seal_to_server(dest_pk, &inner).unwrap()
}

fn register(home: &mut HomeServer) -> (SigningKey, [u8; KEY_LEN]) {
    let sk = SigningKey::generate(&mut rand::rng());
    let id = identity_id(&sk.verifying_key().to_bytes());
    home.register(id, sk.verifying_key().to_bytes()).unwrap();
    (sk, id)
}

fn fetch_auth(
    sk: &SigningKey,
    id: [u8; KEY_LEN],
    cursor: u64,
    limit: u64,
    ts: u64,
    server_id: [u8; KEY_LEN],
) -> MailboxOwnerAuth {
    MailboxOwnerAuth::sign(
        sk,
        id.to_vec(),
        cursor,
        limit,
        ts,
        AuthScope::body(server_id, "POST", "/v1/mailbox/fetch"),
    )
    .unwrap()
}

fn ack_auth(
    sk: &SigningKey,
    id: [u8; KEY_LEN],
    cursor: u64,
    ts: u64,
    server_id: [u8; KEY_LEN],
) -> MailboxOwnerAuth {
    MailboxOwnerAuth::sign(
        sk,
        id.to_vec(),
        cursor,
        1,
        ts,
        AuthScope::body(server_id, "POST", "/v1/mailbox/ack"),
    )
    .unwrap()
}

fn env_auth(
    sk: &SigningKey,
    id: [u8; KEY_LEN],
    ts: u64,
    server_id: [u8; KEY_LEN],
    outer: &nemo_wire::OuterEnvelope,
) -> MailboxOwnerAuth {
    MailboxOwnerAuth::sign(
        sk,
        id.to_vec(),
        0,
        16,
        ts,
        AuthScope::header(server_id, "POST", "/v1/envelopes", &outer.encode()),
    )
    .unwrap()
}

fn ingest_outers(
    homes: &mut [&mut HomeServer],
    outers: Vec<([u8; KEY_LEN], nemo_wire::OuterEnvelope)>,
) {
    for (_, outer) in outers {
        for home in homes.iter_mut() {
            if outer.destination_server_id == home.server_id() {
                home.ingest(&outer).unwrap();
            }
        }
    }
}

#[test]
fn share_token_burns_on_first_append() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let token = home.mint_share_token(id, None).unwrap();
    let seq = home
        .ingest(&wrap(
            &home.hpke_public(),
            token,
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![1, 2, 3],
        ))
        .unwrap();
    assert_eq!(seq, 1);
    assert!(matches!(
        home.ingest(&wrap(
            &home.hpke_public(),
            token,
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![4],
        )),
        Err(ServerError::Denied)
    ));
}

#[test]
fn share_token_prekey_does_not_consume() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    home.publish_prekey(id, b"prekey-blob".to_vec()).unwrap();
    let token = home.mint_share_token(id, None).unwrap();
    assert_eq!(home.fetch_prekey(token).unwrap(), b"prekey-blob");
    assert_eq!(home.fetch_prekey(token).unwrap(), b"prekey-blob");
    home.ingest(&wrap(
        &home.hpke_public(),
        token,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![1],
    ))
    .unwrap();
    assert!(matches!(home.fetch_prekey(token), Err(ServerError::Denied)));
}

#[test]
fn idempotent_append_same_seq() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    let outer = wrap(
        &home.hpke_public(),
        cap,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![9],
    );
    assert_eq!(home.ingest(&outer).unwrap(), home.ingest(&outer).unwrap());
}

#[test]
fn owner_fetch_ack_not_capability() {
    let mut home = HomeServer::new();
    let (sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    home.ingest(&wrap(
        &home.hpke_public(),
        cap,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![1],
    ))
    .unwrap();

    let ts = home.now;
    let stranger = SigningKey::generate(&mut rand::rng());
    let bad = fetch_auth(&stranger, id, 0, 16, ts, home.server_id());
    assert!(home.fetch(id, &bad, ts).is_err());

    let rows = home
        .fetch(id, &fetch_auth(&sk, id, 0, 16, ts, home.server_id()), ts)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seq, 1);

    let stale = fetch_auth(&sk, id, 0, 16, ts.saturating_sub(121), home.server_id());
    assert!(matches!(
        home.fetch(id, &stale, ts),
        Err(ServerError::OwnerAuth)
    ));

    home.ack(id, &ack_auth(&sk, id, 1, ts, home.server_id()), ts).unwrap();
    assert!(home
        .fetch(id, &fetch_auth(&sk, id, 0, 16, ts, home.server_id()), ts)
        .unwrap()
        .is_empty());
}

#[test]
fn owner_auth_nonce_cannot_be_replayed() {
    let mut home = HomeServer::new();
    let (sk, id) = register(&mut home);
    let ts = home.now;
    let auth = fetch_auth(&sk, id, 0, 16, ts, home.server_id());
    home.fetch(id, &auth, ts).unwrap();
    assert!(matches!(
        home.fetch(id, &auth, ts),
        Err(ServerError::OwnerAuth)
    ));
}

#[test]
fn contact_capability_rate_limit_is_generic_denied() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    for i in 0..nemo_server::home::RATE_PER_MIN {
        home.ingest(&wrap(
            &home.hpke_public(),
            cap,
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![i as u8],
        ))
        .unwrap();
    }
    assert!(matches!(
        home.ingest(&wrap(
            &home.hpke_public(),
            cap,
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![0xff],
        )),
        Err(ServerError::Denied)
    ));
}

#[test]
fn busy_group_is_not_held_to_the_conversation_limit() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    let copy = |home: &HomeServer| {
        wrap(
            &home.hpke_public(),
            cap,
            TtlBucket::DEFAULT,
            MessageType::MlsApp,
            vec![1],
        )
    };
    // From another server: more room than one conversation, still bounded.
    for _ in 0..nemo_server::home::GROUP_RATE_PER_MIN {
        let outer = copy(&home);
        home.ingest(&outer).unwrap();
    }
    let outer = copy(&home);
    assert!(matches!(home.ingest(&outer), Err(ServerError::Denied)));
    // From a group hosted here: nothing would retry it, so never refused.
    for _ in 0..10 {
        let outer = copy(&home);
        assert!(matches!(
            home.enqueue_fanout([0; KEY_LEN], outer),
            Ok(Enqueue::Local(seq)) if seq > 0
        ));
    }
}

#[test]
fn unknown_token_denied() {
    let mut home = HomeServer::new();
    let (_sk, _id) = register(&mut home);
    assert!(matches!(
        home.ingest(&wrap(
            &home.hpke_public(),
            [0x11; 32],
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![1],
        )),
        Err(ServerError::Denied)
    ));
}

#[test]
fn ttl_expires_before_fetch() {
    let mut home = HomeServer::new();
    let (sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    home.ingest(&wrap(
        &home.hpke_public(),
        cap,
        TtlBucket::SECONDS_60,
        MessageType::DoubleRatchet,
        vec![1],
    ))
    .unwrap();
    home.now += 61;
    assert!(home
        .fetch(id, &fetch_auth(&sk, id, 0, 16, home.now, home.server_id()), home.now)
        .unwrap()
        .is_empty());
}

#[test]
fn retention_drops_oldest() {
    let mut home = HomeServer::with_limits(Limits {
        mailbox_max_bytes: 25_000,
        mailbox_max_age_secs: 14 * 24 * 3600,
    });
    let (sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    for i in 0..3u8 {
        home.ingest(&wrap(
            &home.hpke_public(),
            cap,
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![i],
        ))
        .unwrap();
    }
    let rows = home
        .fetch(id, &fetch_auth(&sk, id, 0, 16, home.now, home.server_id()), home.now)
        .unwrap();
    assert!(rows.len() < 3);
    assert_eq!(rows.last().map(|r| r.seq), Some(3));
}

#[test]
fn group_fanout_and_remove() {
    let mut alice_home = HomeServer::new();
    let mut bob_home = HomeServer::new();
    let (alice_sk, alice_id) = register(&mut alice_home);
    let (bob_sk, bob_id) = register(&mut bob_home);
    let alice_cap = alice_home.mint_contact_capability(alice_id).unwrap();
    let bob_cap = bob_home.mint_contact_capability(bob_id).unwrap();

    let alice_group_sk = SigningKey::generate(&mut rand::rng());
    let bob_group_sk = SigningKey::generate(&mut rand::rng());
    let mut host = GroupHost::new();
    let created = host
        .create_group(
            alice_group_sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: alice_cap,
                home_hpke_public: alice_home.hpke_public(),
            },
        )
        .unwrap();
    let invite = GroupInvite::sign(
        &alice_group_sk,
        created.group_id.0,
        [0x22u8; 32],
        INTRO_TTL_30_MIN,
        None,
    )
    .unwrap();
    host.store_invite(created.group_id, &created.cred, &invite)
        .unwrap();
    let pending = host.accept(created.group_id, invite.nonce).unwrap();
    let admit = GroupAdmit::sign(&alice_group_sk, created.group_id.0, pending.pending_id).unwrap();
    host.admit(
        created.group_id,
        &created.cred,
        &admit,
        bob_group_sk.verifying_key().to_bytes(),
        FanoutTarget {
            delivery_capability: bob_cap,
            home_hpke_public: bob_home.hpke_public(),
        },
    )
    .unwrap();

    let appended = host
        .append(
            created.group_id,
            &created.cred,
            MessageType::MlsHandshake,
            vec![0xaa, 0xbb],
        )
        .unwrap();
    assert_eq!(appended.seq, 1);
    ingest_outers(&mut [&mut alice_home, &mut bob_home], appended.outers);

    let alice_rows = alice_home
        .fetch(
            alice_id,
            &fetch_auth(&alice_sk, alice_id, 0, 16, alice_home.now, alice_home.server_id()),
            alice_home.now,
        )
        .unwrap();
    let bob_rows = bob_home
        .fetch(
            bob_id,
            &fetch_auth(&bob_sk, bob_id, 0, 16, bob_home.now, bob_home.server_id()),
            bob_home.now,
        )
        .unwrap();
    assert_eq!(alice_rows.len(), 1);
    assert_eq!(bob_rows.len(), 1);
    assert_eq!(
        alice_rows[0].inner.padded_message.type_,
        MessageType::MlsHandshake
    );

    let bundle = RemoveBundle::sign(
        &alice_group_sk,
        created.group_id.0,
        pending.cred.credential_id,
        vec![1, 2, 3],
    )
    .unwrap();
    let removed = host
        .append(
            created.group_id,
            &created.cred,
            MessageType::RemoveBundle,
            bundle.encode().unwrap(),
        )
        .unwrap();
    ingest_outers(&mut [&mut alice_home, &mut bob_home], removed.outers);
    assert!(matches!(
        host.append(
            created.group_id,
            &pending.cred,
            MessageType::MlsHandshake,
            vec![1],
        ),
        Err(ServerError::Denied)
    ));
    let bob_after = bob_home
        .fetch(
            bob_id,
            &fetch_auth(&bob_sk, bob_id, 0, 16, bob_home.now, bob_home.server_id()),
            bob_home.now,
        )
        .unwrap();
    assert!(bob_after
        .iter()
        .any(|r| r.inner.padded_message.type_ == MessageType::RemoveBundle));
}

#[test]
fn non_founder_cannot_remove_another_member() {
    // #6: only the founder, or a member removing itself, may mark another
    // member's fan-out not-live. A non-founder's RemoveBundle is still relayed
    // (its sidecar signature is the appender's own), but must NOT take the
    // named member offline — otherwise any member could censor any other.
    let mut alice_home = HomeServer::new();
    let mut bob_home = HomeServer::new();
    let mut carol_home = HomeServer::new();
    let (_alice_sk, alice_id) = register(&mut alice_home);
    let (_bob_sk, bob_id) = register(&mut bob_home);
    let (_carol_sk, carol_id) = register(&mut carol_home);
    let alice_cap = alice_home.mint_contact_capability(alice_id).unwrap();
    let bob_cap = bob_home.mint_contact_capability(bob_id).unwrap();
    let carol_cap = carol_home.mint_contact_capability(carol_id).unwrap();

    let alice_group_sk = SigningKey::generate(&mut rand::rng());
    let bob_group_sk = SigningKey::generate(&mut rand::rng());
    let carol_group_sk = SigningKey::generate(&mut rand::rng());
    let mut host = GroupHost::new();
    let created = host
        .create_group(
            alice_group_sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: alice_cap,
                home_hpke_public: alice_home.hpke_public(),
            },
        )
        .unwrap();

    // Admit Bob (a non-founder member).
    let bob_invite = GroupInvite::sign(
        &alice_group_sk,
        created.group_id.0,
        [0x22u8; 32],
        INTRO_TTL_30_MIN,
        None,
    )
    .unwrap();
    host.store_invite(created.group_id, &created.cred, &bob_invite)
        .unwrap();
    let bob = host.accept(created.group_id, bob_invite.nonce).unwrap();
    let bob_admit = GroupAdmit::sign(&alice_group_sk, created.group_id.0, bob.pending_id).unwrap();
    host.admit(
        created.group_id,
        &created.cred,
        &bob_admit,
        bob_group_sk.verifying_key().to_bytes(),
        FanoutTarget {
            delivery_capability: bob_cap,
            home_hpke_public: bob_home.hpke_public(),
        },
    )
    .unwrap();

    // Admit Carol (another non-founder member).
    let carol_invite = GroupInvite::sign(
        &alice_group_sk,
        created.group_id.0,
        [0x23u8; 32],
        INTRO_TTL_30_MIN,
        None,
    )
    .unwrap();
    host.store_invite(created.group_id, &created.cred, &carol_invite)
        .unwrap();
    let carol = host.accept(created.group_id, carol_invite.nonce).unwrap();
    let carol_admit =
        GroupAdmit::sign(&alice_group_sk, created.group_id.0, carol.pending_id).unwrap();
    host.admit(
        created.group_id,
        &created.cred,
        &carol_admit,
        carol_group_sk.verifying_key().to_bytes(),
        FanoutTarget {
            delivery_capability: carol_cap,
            home_hpke_public: carol_home.hpke_public(),
        },
    )
    .unwrap();

    // Bob (non-founder) submits a RemoveBundle naming Carol. The append itself
    // succeeds (Bob signs it), but the gate must leave Carol live.
    let against_carol = RemoveBundle::sign(
        &bob_group_sk,
        created.group_id.0,
        carol.cred.credential_id,
        vec![9],
    )
    .unwrap();
    host.append(
        created.group_id,
        &bob.cred,
        MessageType::RemoveBundle,
        against_carol.encode().unwrap(),
    )
    .unwrap();

    // Carol is still a live member — she can still append.
    assert!(host
        .append(
            created.group_id,
            &carol.cred,
            MessageType::MlsHandshake,
            vec![1],
        )
        .is_ok());

    // Self-leave is still honored: Bob removes himself, then cannot append.
    let self_leave = RemoveBundle::sign(
        &bob_group_sk,
        created.group_id.0,
        bob.cred.credential_id,
        vec![9],
    )
    .unwrap();
    host.append(
        created.group_id,
        &bob.cred,
        MessageType::RemoveBundle,
        self_leave.encode().unwrap(),
    )
    .unwrap();
    assert!(matches!(
        host.append(
            created.group_id,
            &bob.cred,
            MessageType::MlsHandshake,
            vec![1],
        ),
        Err(ServerError::Denied)
    ));
}

#[test]
fn card_share_token_registers_and_bad_ttl_is_denied() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let token = [0xABu8; 32];
    home.register_share_token(id, token, None).unwrap();
    assert_eq!(
        home.ingest(&wrap(
            &home.hpke_public(),
            token,
            TtlBucket::DEFAULT,
            MessageType::DoubleRatchet,
            vec![1],
        ))
        .unwrap(),
        1
    );
    assert!(home
        .register_share_token(id, [0xCDu8; 32], Some(99))
        .is_err());
}

#[test]
fn hpke_enc_replay_returns_original_seq() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let token = home.mint_share_token(id, None).unwrap();
    let outer = wrap(
        &home.hpke_public(),
        token,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![1, 2, 3],
    );
    let a = home.ingest(&outer).unwrap();
    let b = home.ingest(&outer).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, 1);
}

#[test]
fn forged_invite_is_rejected() {
    let mut host = GroupHost::new();
    let alice_sk = SigningKey::generate(&mut rand::rng());
    let stranger = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            alice_sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let forged = GroupInvite::sign(
        &stranger,
        created.group_id.0,
        [3u8; 32],
        INTRO_TTL_30_MIN,
        None,
    )
    .unwrap();
    assert!(matches!(
        host.store_invite(created.group_id, &created.cred, &forged),
        Err(ServerError::Denied)
    ));
}

#[test]
fn pending_join_expires_with_invite() {
    let mut host = GroupHost::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let invite =
        GroupInvite::sign(&sk, created.group_id.0, [4u8; 32], INTRO_TTL_30_MIN, None).unwrap();
    host.store_invite(created.group_id, &created.cred, &invite)
        .unwrap();
    let pending = host.accept(created.group_id, invite.nonce).unwrap();
    host.now += INTRO_TTL_30_MIN + 1;
    let admit = GroupAdmit::sign(&sk, created.group_id.0, pending.pending_id).unwrap();
    assert!(matches!(
        host.admit(
            created.group_id,
            &created.cred,
            &admit,
            [9u8; 32],
            FanoutTarget {
                delivery_capability: [3u8; 32],
                home_hpke_public: [4u8; 32],
            },
        ),
        Err(ServerError::Denied)
    ));
}

#[test]
fn group_file_reserve_upload_fetch() {
    let mut host = GroupHost::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let token = [0x11u8; 32];
    let reserve = AttachmentReserve {
        fetch_token: token,
        size_bucket: AttachmentSizeBucket::A1,
        ttl_bucket: TtlBucket::DAY,
    };
    host.append(
        created.group_id,
        &created.cred,
        MessageType::AttachmentReserve,
        reserve.encode(),
    )
    .unwrap();
    let body = vec![7u8; AttachmentSizeBucket::A1.inner_len()];
    host.upload_file(created.group_id, &created.cred, token, body.clone())
        .unwrap();
    assert_eq!(
        host.fetch_file(created.group_id, &created.cred, token)
            .unwrap(),
        body
    );
    assert!(host
        .upload_file(created.group_id, &created.cred, token, body)
        .is_err());
}

#[test]
fn group_file_budget_is_separate_from_stream() {
    let mut host = GroupHost::new();
    host.file_budget = 8;
    let created = host
        .create_group(
            [9u8; 32],
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let token = [0x22u8; 32];
    let reserve = AttachmentReserve {
        fetch_token: token,
        size_bucket: AttachmentSizeBucket::A1,
        ttl_bucket: TtlBucket::DAY,
    };
    let err = host
        .append(
            created.group_id,
            &created.cred,
            MessageType::AttachmentReserve,
            reserve.encode(),
        )
        .unwrap_err();
    assert!(matches!(err, ServerError::Denied));
}

#[test]
fn full_group_stream_drops_oldest_and_keeps_working() {
    let mut host = GroupHost::new();
    host.stream_max_bytes = 100;
    let created = host
        .create_group(
            [9u8; 32],
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    for i in 1..=20u64 {
        let out = host
            .append(
                created.group_id,
                &created.cred,
                MessageType::MlsApp,
                vec![0; 40],
            )
            .unwrap();
        assert_eq!(out.seq, i);
    }
    // Only an object bigger than the whole budget is refused.
    assert!(matches!(
        host.append(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![0; 101],
        ),
        Err(ServerError::Denied)
    ));
}

fn signed_card(home: &HomeServer, sk: &SigningKey, rev_pk: [u8; 32], seq: u64) -> ContactCard {
    let binding = HomeServerBinding::sign(
        sk,
        HomeServerBinding {
            server_id: home.server_id(),
            server_hpke_public_key: home.hpke_public(),
            host: "local".into(),
            seq,
            expires_at: home.now + 86_400,
            signature: [0; 64],
        },
    )
    .unwrap();
    let mut share = [0u8; 32];
    rand::rng().fill_bytes(&mut share);
    ContactCard::signed(sk, sk.verifying_key().to_bytes(), rev_pk, share, binding)
        .unwrap()
}

#[test]
fn discovery_register_and_fetch() {
    let mut home = HomeServer::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let rev = SigningKey::generate(&mut rand::rng());
    let card = signed_card(&home, &sk, rev.verifying_key().to_bytes(), 1);
    let id = home.register_from_card(&card).unwrap();
    let row = home.discovery(id).unwrap();
    assert_eq!(row.identity_public_key, card.identity_public_key);
    assert_eq!(row.binding.seq, 1);
    assert!(row.revocation.is_none());
    home.publish_prekey(id, vec![1, 2, 3]).unwrap();
    assert_eq!(home.fetch_prekey(card.share_token).unwrap(), vec![1, 2, 3]);
}

#[test]
fn enqueue_from_owner_requires_auth() {
    let mut home = HomeServer::new();
    let (sk, id) = register(&mut home);
    let cap = home.mint_contact_capability(id).unwrap();
    let outer = wrap(
        &home.hpke_public(),
        cap,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![1],
    );
    let bad = env_auth(&sk, id, home.now - 10_000, home.server_id(), &outer);
    assert!(matches!(
        home.enqueue_from_owner(id, &bad, home.now, outer.clone()),
        Err(ServerError::OwnerAuth)
    ));
    let ok = env_auth(&sk, id, home.now, home.server_id(), &outer);
    assert!(matches!(
        home.enqueue_from_owner(id, &ok, home.now, outer).unwrap(),
        Enqueue::Local(1)
    ));
}

#[test]
fn higher_binding_seq_disables_old_mailbox() {
    let mut old = HomeServer::new();
    let new = HomeServer::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let rev = SigningKey::generate(&mut rand::rng());
    let rev_pk = rev.verifying_key().to_bytes();
    let card = signed_card(&old, &sk, rev_pk, 1);
    let id = old.register_from_card(&card).unwrap();
    let cap = old.mint_contact_capability(id).unwrap();
    old.ingest(&wrap(
        &old.hpke_public(),
        cap,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![1],
    ))
    .unwrap();

    let migrated = HomeServerBinding::sign(
        &sk,
        HomeServerBinding {
            server_id: new.server_id(),
            server_hpke_public_key: new.hpke_public(),
            host: "other.example".into(),
            seq: 2,
            expires_at: old.now + 86_400,
            signature: [0; 64],
        },
    )
    .unwrap();
    old.observe_binding(id, &migrated).unwrap();
    assert!(old.mailbox_disabled(id));
    assert!(old.mint_contact_capability(id).is_err());
    let late = wrap(
        &old.hpke_public(),
        cap,
        TtlBucket::DEFAULT,
        MessageType::DoubleRatchet,
        vec![2],
    );
    assert!(old.ingest(&late).is_err());

    // What came before the move is still there for its owner, and goes when it has it.
    let (now, sid) = (old.now, old.server_id());
    let fetch = || fetch_auth(&sk, id, 0, 10, now, sid);
    assert_eq!(old.fetch(id, &fetch(), now).unwrap().len(), 1);
    old.ack(id, &ack_auth(&sk, id, 1, now, sid), now).unwrap();
    assert!(old.fetch(id, &fetch(), now).unwrap().is_empty());
    let row = old.discovery(id).unwrap();
    assert_eq!(row.binding.seq, 2);
}

#[test]
fn revocation_wipes_and_hosts_append() {
    let mut home = HomeServer::new();
    let mut host = GroupHost::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let rev = SigningKey::generate(&mut rand::rng());
    let card = signed_card(&home, &sk, rev.verifying_key().to_bytes(), 1);
    let id = home.register_from_card(&card).unwrap();
    let group_sk = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            group_sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: home.hpke_public(),
            },
        )
        .unwrap();
    home.note_group_membership(id, created.group_id);
    let stmt = RevocationStatement::sign(&rev, id, home.now).unwrap();
    let groups = home.ingest_revocation(&stmt).unwrap();
    assert_eq!(groups, vec![created.group_id]);
    assert!(home.mailbox_disabled(id));
    let out = host
        .append_host_revocation(created.group_id, &stmt)
        .unwrap();
    assert_eq!(out.seq, 1);
    assert_eq!(
        home.discovery(id).unwrap().revocation.unwrap().identity_id,
        id
    );
}

fn plain_group(host: &mut GroupHost) -> nemo_server::group::CreatedGroup {
    let sk = SigningKey::generate(&mut rand::rng());
    host.create_group(
        sk.verifying_key().to_bytes(),
        FanoutTarget {
            delivery_capability: [1u8; 32],
            home_hpke_public: [2u8; 32],
        },
    )
    .unwrap()
}

#[test]
fn group_stream_trims_oldest_past_byte_cap() {
    // #1 (ADR-0031): once a group stream fills up it must keep accepting new
    // appends (not be `Denied` forever) by dropping the oldest rows, and the
    // byte total must stay bounded. Models the mailbox `retention_drops_oldest`.
    let mut host = GroupHost::new();
    host.stream_max_bytes = 100; // tiny cap for the test
    let created = plain_group(&mut host);
    for i in 0..10u8 {
        host.append(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![i; 40],
        )
        .expect("append must keep succeeding past the cap");
    }
    // Still accepts a further append after filling up — no permanent brick.
    let last = host
        .append(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![0xff; 40],
        )
        .expect("append still accepted after the cap filled");
    assert_eq!(last.seq, 11);
    // Bounded and trimmed: byte total under the cap, far fewer than 11 rows,
    // and the oldest rows are gone.
    assert!(host.stream_bytes(created.group_id) <= host.stream_max_bytes);
    assert!(host.stream_len(created.group_id) < 11);
    let seqs = host.stream_seqs(created.group_id);
    assert!(!seqs.contains(&1), "oldest row should have been dropped");
    assert_eq!(seqs.last().copied(), Some(11));
}

#[test]
fn group_stream_trims_aged_rows_on_maintenance() {
    // #1: idle groups (no further appends to trigger inline pruning) must still
    // have rows older than the age limit dropped by the maintenance tick.
    let mut host = GroupHost::new();
    host.stream_max_age_secs = 10;
    let created = plain_group(&mut host);
    for _ in 0..3 {
        host.append(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![0u8; 8],
        )
        .unwrap();
    }
    assert_eq!(host.stream_len(created.group_id), 3);
    host.now += host.stream_max_age_secs + 1;
    host.maintenance_tick();
    assert_eq!(host.stream_len(created.group_id), 0);
    assert_eq!(host.stream_bytes(created.group_id), 0);
}

#[test]
fn group_append_is_idempotent_on_retry() {
    // #3: a 503 (persist-unavailable) retry carries the same idempotency token.
    // The retry must reuse the original seq and NOT fan out a second time.
    let mut host = GroupHost::new();
    let created = plain_group(&mut host);
    let token = [0x7au8; 32];

    let first = host
        .append_with_idem(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![1, 2, 3],
            Some(token),
        )
        .unwrap();
    assert_eq!(first.seq, 1);
    assert_eq!(first.outers.len(), 1, "one live member ⇒ one fan-out copy");

    // Same token again: same seq, and no second fan-out.
    let retry = host
        .append_with_idem(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![1, 2, 3],
            Some(token),
        )
        .unwrap();
    assert_eq!(retry.seq, first.seq);
    assert!(retry.outers.is_empty(), "retry must not re-fan-out");

    // A genuinely new token advances normally.
    let next = host
        .append_with_idem(
            created.group_id,
            &created.cred,
            MessageType::MlsApp,
            vec![4],
            Some([0x7bu8; 32]),
        )
        .unwrap();
    assert_eq!(next.seq, 2);
    // The duplicate never became a stored row: seqs are exactly [1, 2].
    assert_eq!(host.stream_seqs(created.group_id), vec![1, 2]);
}

#[test]
fn expired_group_file_slots_are_evicted() {
    // #5: expired file slots must be evicted from memory (and DB), not leak.
    let mut host = GroupHost::new();
    let created = plain_group(&mut host);
    let token = [0x33u8; 32];
    let reserve = AttachmentReserve {
        fetch_token: token,
        size_bucket: AttachmentSizeBucket::A1,
        ttl_bucket: TtlBucket::SECONDS_60,
    };
    host.append(
        created.group_id,
        &created.cred,
        MessageType::AttachmentReserve,
        reserve.encode(),
    )
    .unwrap();
    assert!(host.has_file(&token));
    // Past expiry, the maintenance tick removes the slot.
    host.now += 61;
    host.maintenance_tick();
    assert!(!host.has_file(&token), "expired file slot should be evicted");
}

#[test]
fn open_registration_is_throttled() {
    // #6: open registration must be rate-limited so it cannot mint unlimited
    // identities/mailboxes. A full window is denied; a fresh window recovers.
    let mut home = HomeServer::new();
    home.registration_cap = 2;
    let rev = SigningKey::generate(&mut rand::rng());
    let rev_pk = rev.verifying_key().to_bytes();

    for _ in 0..2 {
        let sk = SigningKey::generate(&mut rand::rng());
        let card = signed_card(&home, &sk, rev_pk, 1);
        home.register_from_card(&card).unwrap();
    }
    // Third within the same window is denied.
    let sk = SigningKey::generate(&mut rand::rng());
    let card = signed_card(&home, &sk, rev_pk, 1);
    assert!(matches!(
        home.register_from_card(&card),
        Err(ServerError::Denied)
    ));
    // A new window admits registrations again.
    home.now += nemo_server::home::REGISTRATION_WINDOW_SECS;
    let sk = SigningKey::generate(&mut rand::rng());
    let card = signed_card(&home, &sk, rev_pk, 1);
    assert!(home.register_from_card(&card).is_ok());
}

// ---------------------------------------------------------------------------
// B2 (per-group DoS caps + orphan-cred reclaim) and B5 (per-mailbox token cap)
// regression tests.
// ---------------------------------------------------------------------------

/// B2: a pending join that is accepted but never admitted reserves a non-live
/// credential. `gc_pending` (run on the next invite/accept after the TTL) must
/// reclaim that orphan — without touching the founder or a live member — else
/// reserved creds leak forever.
#[test]
fn b2_gc_reclaims_orphan_cred_keeps_live_members() {
    let mut host = GroupHost::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let gid = created.group_id;
    assert_eq!(host.cred_count(gid), 1); // founder only

    // Admit Bob as a live member.
    let bob_invite = GroupInvite::sign(&sk, gid.0, [10u8; 32], INTRO_TTL_30_MIN, None).unwrap();
    host.store_invite(gid, &created.cred, &bob_invite).unwrap();
    let bob = host.accept(gid, bob_invite.nonce).unwrap();
    let admit = GroupAdmit::sign(&sk, gid.0, bob.pending_id).unwrap();
    host.admit(
        gid,
        &created.cred,
        &admit,
        [9u8; 32],
        FanoutTarget {
            delivery_capability: [3u8; 32],
            home_hpke_public: [4u8; 32],
        },
    )
    .unwrap();
    assert_eq!(host.cred_count(gid), 2); // founder + bob

    // Carol accepts but is never admitted: a reserved (non-live) cred.
    let carol_invite = GroupInvite::sign(&sk, gid.0, [11u8; 32], INTRO_TTL_30_MIN, None).unwrap();
    host.store_invite(gid, &created.cred, &carol_invite).unwrap();
    let carol = host.accept(gid, carol_invite.nonce).unwrap();
    assert_eq!(host.cred_count(gid), 3);
    assert_ne!(carol.cred.credential_id, created.cred.credential_id);
    assert_ne!(carol.cred.credential_id, bob.cred.credential_id);

    // After the TTL, the next gc pass (triggered by any store_invite) reclaims
    // Carol's orphan but leaves founder and the live member.
    host.now += INTRO_TTL_30_MIN + 1;
    let trigger = GroupInvite::sign(&sk, gid.0, [12u8; 32], INTRO_TTL_30_MIN, None).unwrap();
    host.store_invite(gid, &created.cred, &trigger).unwrap();
    assert_eq!(host.cred_count(gid), 2);
    assert_eq!(host.pending_count(gid), 0);

    // Founder is intact and can still append.
    assert!(host
        .append(gid, &created.cred, MessageType::MlsHandshake, vec![1])
        .is_ok());
}

/// B2: stored invites are capped per group; the overflow is rejected and the
/// retained set stays exactly at the cap.
#[test]
fn b2_invite_count_is_capped() {
    let mut host = GroupHost::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let gid = created.group_id;
    // Distinct nonces (the 3rd `sign` arg is the invite nonce, the map key).
    let nonce = |k: u16| {
        let mut n = [0u8; 32];
        n[0] = k as u8;
        n[1] = (k >> 8) as u8;
        n
    };
    for i in 0..INVITES_PER_GROUP {
        let inv = GroupInvite::sign(&sk, gid.0, nonce(i as u16), INTRO_TTL_30_MIN, None).unwrap();
        host.store_invite(gid, &created.cred, &inv).unwrap();
    }
    assert_eq!(host.invite_count(gid), INVITES_PER_GROUP);
    let over = GroupInvite::sign(&sk, gid.0, nonce(60_000), INTRO_TTL_30_MIN, None).unwrap();
    assert!(matches!(
        host.store_invite(gid, &created.cred, &over),
        Err(ServerError::Denied)
    ));
    assert_eq!(host.invite_count(gid), INVITES_PER_GROUP);
}

/// B2: outstanding pending joins are capped, and the cap is checked *before*
/// the invite is consumed, so a full group never burns a valid invite.
#[test]
fn b2_pending_cap_does_not_burn_invite() {
    let mut host = GroupHost::new();
    let sk = SigningKey::generate(&mut rand::rng());
    let created = host
        .create_group(
            sk.verifying_key().to_bytes(),
            FanoutTarget {
                delivery_capability: [1u8; 32],
                home_hpke_public: [2u8; 32],
            },
        )
        .unwrap();
    let gid = created.group_id;
    // Fill pending to the cap; each accept consumes its own invite.
    for i in 0..PENDING_PER_GROUP {
        let inv =
            GroupInvite::sign(&sk, gid.0, [(i % 251) as u8; 32], INTRO_TTL_30_MIN, None).unwrap();
        host.store_invite(gid, &created.cred, &inv).unwrap();
        host.accept(gid, inv.nonce).unwrap();
    }
    assert_eq!(host.pending_count(gid), PENDING_PER_GROUP);

    // One more invite stores fine, but accepting it is rejected and the invite
    // is left intact (not consumed by the failed attempt).
    let over = GroupInvite::sign(&sk, gid.0, [0xFEu8; 32], INTRO_TTL_30_MIN, None).unwrap();
    host.store_invite(gid, &created.cred, &over).unwrap();
    let invites_before = host.invite_count(gid);
    assert!(matches!(host.accept(gid, over.nonce), Err(ServerError::Denied)));
    assert_eq!(host.invite_count(gid), invites_before);
}

/// B5: capability tokens are capped per mailbox; once full, both mint paths
/// refuse. The store is one Vec scanned on every delivery, so unbounded minting
/// is a memory + per-delivery-latency DoS.
#[test]
fn b5_tokens_per_mailbox_capped() {
    let mut home = HomeServer::new();
    let (_sk, id) = register(&mut home);
    let mut minted = 0usize;
    while home.mint_contact_capability(id).is_ok() {
        minted += 1;
        assert!(minted <= TOKENS_PER_MAILBOX, "token cap not enforced");
    }
    assert!(matches!(
        home.mint_contact_capability(id),
        Err(ServerError::Denied)
    ));
    assert!(matches!(
        home.mint_share_token(id, None),
        Err(ServerError::Denied)
    ));
}
