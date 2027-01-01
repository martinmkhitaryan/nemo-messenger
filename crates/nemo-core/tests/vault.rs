use std::fs;
use std::path::PathBuf;

use nemo_core::app::{decode_text, encode_text};
use nemo_core::identity::Installation;
use nemo_core::{CoreError, Vault};
use rand::Rng;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

fn temp_dir() -> PathBuf {
    let mut n = [0u8; 8];
    rand::rng().fill_bytes(&mut n);
    let dir = std::env::temp_dir().join(format!("nemo-vault-{}", nemo_wire::ids::to_hex(&n)));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn snapshot_roundtrip_keeps_ratchet() {
    let (mut alice, export) = Installation::create().unwrap();
    let (mut bob, _) = Installation::create().unwrap();
    let hpke = [3u8; 32];
    let bob_card = bob.mint_card(hpke, "bob.example", 1_800_000_000).unwrap();
    let bob_prekey = bob.mint_prekey().unwrap();
    block_on(alice.start_session(&bob_card, &bob_prekey, 1_700_000_000)).unwrap();
    let ptext = encode_text(1, 1_700_000_010, "hello bob").unwrap();
    let ctext = block_on(alice.encrypt(&bob.identity_id(), &ptext)).unwrap();

    let restored = Installation::decode_snapshot(&alice.encode_snapshot().unwrap()).unwrap();
    assert_eq!(restored.identity_id(), alice.identity_id());
    assert_eq!(
        restored.revocation_public_key(),
        alice.revocation_public_key()
    );
    assert!(!alice
        .encode_snapshot()
        .unwrap()
        .windows(export.mnemonic.len())
        .any(|w| w == export.mnemonic.as_bytes()));

    let opened = block_on(bob.decrypt(&alice.identity_id(), &ctext)).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "hello bob".into()));

    let reply = encode_text(2, 1_700_000_011, "hello alice").unwrap();
    let reply_ct = block_on(bob.encrypt(&alice.identity_id(), &reply)).unwrap();
    let mut alice2 = restored;
    let reply_pt = block_on(alice2.decrypt(&bob.identity_id(), &reply_ct)).unwrap();
    assert_eq!(decode_text(&reply_pt).unwrap(), (2, "hello alice".into()));
}

#[test]
fn sqlcipher_open_wrong_passphrase_fails() {
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    Vault::create(&dir, "correct horse", &install).unwrap();
    let err = match Vault::open(&dir, "incorrect!!") {
        Ok(_) => panic!("wrong passphrase opened the vault"),
        Err(e) => e,
    };
    assert!(matches!(
        err,
        CoreError::VaultLocked | CoreError::VaultIo(_)
    ));
    let db = fs::read(dir.join("store.db")).unwrap();
    let pk = install.revocation_public_key();
    assert!(
        !db.windows(pk.len()).any(|w| w == pk),
        "revocation public key must not appear in the ciphertext file"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stolen_vault_without_passphrase_does_not_unlock() {
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    Vault::create(&dir, "correct horse", &install).unwrap();
    assert!(matches!(
        Vault::open(&dir, "not the passphrase!!"),
        Err(CoreError::VaultLocked | CoreError::VaultIo(_))
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sqlcipher_roundtrip_and_refuse_short_passphrase() {
    let dir = temp_dir();
    let (mut alice, _) = Installation::create().unwrap();
    let (mut bob, _) = Installation::create().unwrap();
    let hpke = [9u8; 32];
    let bob_card = bob.mint_card(hpke, "bob.example", 1_800_000_000).unwrap();
    let bob_prekey = bob.mint_prekey().unwrap();
    block_on(alice.start_session(&bob_card, &bob_prekey, 1_700_000_000)).unwrap();

    assert!(matches!(
        Vault::create(&dir, "short", &alice),
        Err(CoreError::WeakPassphrase)
    ));

    let vault = Vault::create(&dir, "correct horse", &alice).unwrap();
    drop(vault);
    let (_vault, mut loaded) = Vault::open(&dir, "correct horse").unwrap();
    assert_eq!(loaded.identity_id(), alice.identity_id());

    let ptext = encode_text(1, 1_700_000_010, "ping").unwrap();
    let ctext = block_on(loaded.encrypt(&bob.identity_id(), &ptext)).unwrap();
    let opened = block_on(bob.decrypt(&alice.identity_id(), &ctext)).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "ping".into()));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn vault_needs_matching_device_secret() {
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    let secret = [7u8; 32];
    Vault::create_bound(&dir, "correct horse", &install, Some(&secret)).unwrap();
    assert!(matches!(
        Vault::open_bound(&dir, "correct horse", Some(&[8u8; 32])),
        Err(CoreError::VaultLocked | CoreError::VaultIo(_) | CoreError::VaultCorrupt)
    ));
    let (_vault, loaded) = Vault::open_bound(&dir, "correct horse", Some(&secret)).unwrap();
    assert_eq!(loaded.identity_id(), install.identity_id());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn display_roundtrip_keeps_group_names() {
    use std::collections::HashMap;
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    let vault = Vault::create(&dir, "correct horse", &install).unwrap();
    let mut nicks = HashMap::new();
    nicks.insert("id-a".to_string(), "Alice".to_string());
    let mut timers = HashMap::new();
    let log = vec![(4, 60), (9, 0), (12, 3600)];
    timers.insert("id-a".to_string(), log.clone());
    let mut groups = HashMap::new();
    groups.insert("gid-1".to_string(), "crew".to_string());
    vault.save_display(&nicks, &timers, &groups).unwrap();
    drop(vault);
    let (vault, _) = Vault::open(&dir, "correct horse").unwrap();
    let (n, t, g) = vault.load_display().unwrap();
    assert_eq!(n.get("id-a").map(String::as_str), Some("Alice"));
    assert_eq!(t.get("id-a"), Some(&log));
    assert_eq!(g.get("gid-1").map(String::as_str), Some("crew"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn several_saves_are_one() {
    use std::collections::HashMap;
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    let vault = Vault::create(&dir, "correct horse", &install).unwrap();
    let nicks = |name: &str| HashMap::from([("id".to_string(), name.to_string())]);
    let save = |name: &str| vault.save_display(&nicks(name), &HashMap::new(), &HashMap::new());
    vault.in_transaction(|_| save("before")).unwrap();
    // The second half fails, as it would if the app were killed here.
    let failed: Result<(), CoreError> = vault.in_transaction(|_| {
        save("half")?;
        Err(CoreError::VaultCorrupt)
    });
    failed.unwrap_err();
    assert_eq!(vault.load_display().unwrap().0, nicks("before"));
    vault.in_transaction(|_| save("after")).unwrap();
    assert_eq!(vault.load_display().unwrap().0, nicks("after"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unfinished_group_work_roundtrips() {
    use nemo_core::{FileMeta, GroupChange, GroupOp, GroupOutbox, Joining, PendingFile};
    use nemo_wire::envelope::{InnerEnvelope, MessageType, PaddedMessage, TtlBucket};
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    let vault = Vault::create(&dir, "correct horse", &install).unwrap();
    assert!(vault.load_group_outboxes().unwrap().is_empty());
    assert!(vault.load_pending_files().unwrap().is_empty());
    let ops = [
        GroupOp::Update,
        GroupOp::Add {
            key_package: vec![1, 2],
            credential_id: [3; 32],
            hpke: [4; 32],
            cap: [5; 32],
        },
        GroupOp::Remove {
            credential_id: [6; 32],
        },
    ];
    for op in ops {
        let outbox = GroupOutbox {
            change: Some(GroupChange {
                op,
                body: vec![7],
                welcome: vec![8, 9],
                tries: 2,
                retry_at: 10,
            }),
            welcomes: vec![vec![11], vec![12, 13]],
        };
        vault.save_group_outboxes([(&[1; 32], &outbox)]).unwrap();
        assert_eq!(vault.load_group_outboxes().unwrap()[&[1; 32]], outbox);
    }
    let file = PendingFile {
        group_id: [1; 32],
        token: [2; 32],
        key: vec![3; 64],
        meta: FileMeta {
            name: "a.txt".into(),
            mime: "text/plain".into(),
            size: 4,
        },
        conv_seq: 5,
        sent_at: 6,
        reply_to: 7,
        sender_id: "ab".into(),
        since: 8,
        tries: 9,
        retry_at: 10,
    };
    vault.save_pending_files(std::slice::from_ref(&file)).unwrap();
    assert_eq!(vault.load_pending_files().unwrap(), [file]);

    assert_eq!(vault.load_joining().unwrap(), Joining::default());
    let joining = Joining {
        early: vec![InnerEnvelope {
            delivery_capability: [1; 32],
            ttl_bucket: TtlBucket::DEFAULT,
            idempotency_token: [2; 32],
            padded_message: PaddedMessage::pad(MessageType::MlsApp, vec![3; 200]).unwrap(),
        }],
        names: [([4; 32], "crew".into())].into(),
    };
    vault.save_joining(&joining).unwrap();
    let loaded = vault.load_joining().unwrap();
    assert_eq!(loaded.names, joining.names);
    let bytes = |j: &Joining| j.early[0].encode_padded().unwrap();
    assert_eq!(bytes(&loaded), bytes(&joining));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_vault_deleted_while_it_opens_leaves_nothing_behind() {
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    Vault::create(&dir, "correct horse", &install).unwrap();

    // Deriving the key takes far longer than this.
    let opening = {
        let dir = dir.clone();
        std::thread::spawn(move || Vault::open(&dir, "correct horse").map(|_| ()))
    };
    std::thread::sleep(std::time::Duration::from_millis(30));
    for entry in fs::read_dir(&dir).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }
    assert!(matches!(
        opening.join().unwrap(),
        Err(CoreError::VaultMissing)
    ));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

    Vault::create(&dir, "correct horse", &install).unwrap();
    Vault::open(&dir, "correct horse").unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_store_without_its_key_file_does_not_block_a_new_vault() {
    let dir = temp_dir();
    let (install, _) = Installation::create().unwrap();
    // What earlier versions left when the vault was deleted while it opened.
    fs::write(dir.join("store.db"), b"").unwrap();
    fs::write(dir.join("store.db-journal"), b"old").unwrap();
    Vault::create(&dir, "correct horse", &install).unwrap();
    assert!(!dir.join("store.db-journal").exists());
    let (_vault, loaded) = Vault::open(&dir, "correct horse").unwrap();
    assert_eq!(loaded.identity_id(), install.identity_id());

    // A complete vault is never replaced.
    assert!(matches!(
        Vault::create(&dir, "correct horse", &install),
        Err(CoreError::VaultExists)
    ));
    let _ = fs::remove_dir_all(&dir);
}
