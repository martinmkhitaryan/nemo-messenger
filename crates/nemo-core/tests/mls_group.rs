use std::time::{Duration, SystemTime};

use nemo_core::group::{Group, PendingJoin, UPDATE_BEFORE_SEND, UPDATE_ON_ONLINE};
use nemo_core::{decode_text, encode_text, CoreError, HandshakeOutcome, Installation, Vault};
use rand::Rng;

fn random_credential_id() -> [u8; 32] {
    let mut id = [0u8; 32];
    rand::rng().fill_bytes(&mut id);
    id
}

const HOST_GROUP: [u8; 32] = [0x11; 32];

fn two_member_group() -> (Installation, Installation, Group, Group) {
    let (alice, _) = Installation::create().unwrap();
    let (bob, _) = Installation::create().unwrap();
    let mut alice_group = alice.create_group().unwrap();
    let reserved = random_credential_id();
    let pending = bob.prepare_join(reserved).unwrap();
    let (commit, welcome) = alice_group
        .admit(alice.mls_provider(), &pending.key_package, reserved)
        .unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &commit)
        .unwrap();
    let bob_group = pending.join(bob.mls_provider(), &welcome).unwrap();
    assert_eq!(alice_group.member_count(), 2);
    assert_eq!(bob_group.member_count(), 2);
    assert_eq!(bob_group.credential_id(), reserved);
    (alice, bob, alice_group, bob_group)
}

#[test]
fn suite_is_rfc_9420_0x0003() {
    assert_eq!(u16::from(nemo_core::CIPHERSUITE), 0x0003);
}

#[test]
fn create_admit_app_message() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let ptext = encode_text(1, 1_700_000_000, "hello group").unwrap();
    let ctext = alice_group.encrypt(alice.mls_provider(), &ptext).unwrap();
    let opened = bob_group.decrypt(bob.mls_provider(), &ctext).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "hello group".into()));

    let reply = encode_text(2, 1_700_000_001, "hi alice").unwrap();
    let reply_ct = bob_group.encrypt(bob.mls_provider(), &reply).unwrap();
    let reply_pt = alice_group
        .decrypt(alice.mls_provider(), &reply_ct)
        .unwrap();
    assert_eq!(decode_text(&reply_pt).unwrap(), (2, "hi alice".into()));
}

#[test]
fn refuse_send_if_update_older_than_72h() {
    let (alice, _bob, mut alice_group, _bob_group) = two_member_group();
    alice_group.set_last_own_update_for_test(
        SystemTime::now() - UPDATE_BEFORE_SEND - Duration::from_secs(1),
    );
    let err = alice_group
        .encrypt(alice.mls_provider(), b"late")
        .unwrap_err();
    assert!(matches!(err, CoreError::StaleMlsUpdate));
    let hs = alice_group.self_update(alice.mls_provider()).unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &hs)
        .unwrap();
    alice_group.encrypt(alice.mls_provider(), b"ok").unwrap();
}

#[test]
fn seven_day_stale_commits_update_before_app() {
    let (alice, _bob, mut alice_group, _bob_group) = two_member_group();
    alice_group.set_last_own_update_for_test(
        SystemTime::now() - nemo_core::UPDATE_INTERVAL - Duration::from_secs(1),
    );
    let handshake = alice_group
        .maybe_self_update(alice.mls_provider(), SystemTime::now())
        .unwrap();
    assert!(handshake.is_some());
    alice_group
        .apply_handshake(alice.mls_provider(), handshake.as_ref().unwrap())
        .unwrap();
    alice_group
        .encrypt(alice.mls_provider(), b"after weekly update")
        .unwrap();
}

#[test]
fn online_after_a_day_commits_update() {
    let (alice, _bob, mut alice_group, _bob_group) = two_member_group();
    alice_group.set_last_own_update_for_test(
        SystemTime::now() - UPDATE_ON_ONLINE - Duration::from_secs(1),
    );
    let handshake = alice_group
        .maybe_self_update(alice.mls_provider(), SystemTime::now())
        .unwrap();
    assert!(handshake.is_some());
}

#[test]
fn remove_bundle_ejects_named_credential() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let bob_id = bob_group.credential_id();
    let bundle = alice_group
        .remove(alice.mls_provider(), HOST_GROUP, bob_id)
        .unwrap();
    bob_group
        .apply_remove_bundle(bob.mls_provider(), &HOST_GROUP, &bundle)
        .unwrap();
    alice_group
        .apply_remove_bundle(alice.mls_provider(), &HOST_GROUP, &bundle)
        .unwrap();
    assert_eq!(alice_group.member_count(), 1);
    assert_eq!(bob_group.member_count(), 1);
}

/// Alice removes Bob, who may not know it yet, and lets him in again.
fn second_welcome(
    alice: &Installation,
    bob: &Installation,
    alice_group: &mut Group,
    bob_group: &Group,
) -> (PendingJoin, Vec<u8>) {
    let bundle = alice_group
        .remove(alice.mls_provider(), HOST_GROUP, bob_group.credential_id())
        .unwrap();
    alice_group
        .apply_remove_bundle(alice.mls_provider(), &HOST_GROUP, &bundle)
        .unwrap();
    let reserved = random_credential_id();
    let pending = bob.prepare_join(reserved).unwrap();
    let (commit, welcome) = alice_group
        .admit(alice.mls_provider(), &pending.key_package, reserved)
        .unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &commit)
        .unwrap();
    (pending, welcome)
}

#[test]
fn a_second_welcome_replaces_the_first_membership() {
    let (alice, bob, mut alice_group, bob_group) = two_member_group();
    let (pending, welcome) = second_welcome(&alice, &bob, &mut alice_group, &bob_group);
    let mut back = pending.join(bob.mls_provider(), &welcome).unwrap();
    assert!(back.is_member());
    assert_eq!(back.epoch(), alice_group.epoch());

    let hello = encode_text(1, 1_700_000_000, "back again").unwrap();
    let ctext = alice_group.encrypt(alice.mls_provider(), &hello).unwrap();
    let opened = back.decrypt(bob.mls_provider(), &ctext).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "back again".into()));
}

#[test]
fn a_bad_second_welcome_changes_nothing() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let before = encode_text(1, 1_700_000_000, "still here").unwrap();
    let ctext = alice_group.encrypt(alice.mls_provider(), &before).unwrap();
    let (pending, welcome) = second_welcome(&alice, &bob, &mut alice_group, &bob_group);
    // Another credential id than the one in the Welcome: found only after the join.
    let mut wrong = pending.encode().unwrap();
    let id = pending.credential_id;
    let at = wrong.windows(id.len()).position(|w| w == id).unwrap();
    wrong[at] ^= 1;
    let wrong = PendingJoin::decode(bob.mls_provider(), &wrong).unwrap();

    let stored = bob.encode_mls_storage().unwrap();
    assert!(wrong.join(bob.mls_provider(), &welcome).is_err());
    assert_eq!(bob.encode_mls_storage().unwrap(), stored);
    let opened = bob_group.decrypt(bob.mls_provider(), &ctext).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "still here".into()));
    // The real one still works.
    assert!(pending.join(bob.mls_provider(), &welcome).unwrap().is_member());
}

#[test]
fn admit_rejects_key_package_id_mismatch() {
    let (alice, bob, mut alice_group, _bob_group) = two_member_group();
    let (cara, _) = Installation::create().unwrap();
    let reserved = random_credential_id();
    let pending = cara.prepare_join(reserved).unwrap();
    let other = random_credential_id();
    let err = alice_group
        .admit(alice.mls_provider(), &pending.key_package, other)
        .unwrap_err();
    assert!(matches!(err, CoreError::CredentialIdMismatch));
    let _ = (bob, pending);
}

#[test]
fn unframed_remove_is_rejected() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let bob_id = bob_group.credential_id();
    let bundle = alice_group
        .remove(alice.mls_provider(), HOST_GROUP, bob_id)
        .unwrap();
    let err = bob_group
        .apply_handshake(bob.mls_provider(), &bundle.mls_commit)
        .unwrap_err();
    assert!(matches!(err, CoreError::UnframedRemove));
}

#[test]
fn vault_reopen_keeps_mls_epoch() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let ptext = encode_text(1, 1_700_000_000, "before save").unwrap();
    let ctext = alice_group.encrypt(alice.mls_provider(), &ptext).unwrap();
    let opened = bob_group.decrypt(bob.mls_provider(), &ctext).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (1, "before save".into()));

    let mut n = [0u8; 8];
    rand::rng().fill_bytes(&mut n);
    let dir = std::env::temp_dir().join(format!("nemo-mls-vault-{}", nemo_wire::ids::to_hex(&n)));
    std::fs::create_dir_all(&dir).unwrap();
    let vault = Vault::create(&dir, "correct horse", &alice).unwrap();
    vault.save_groups(&alice, &[alice_group]).unwrap();
    drop(vault);

    let (_vault, loaded) = Vault::open(&dir, "correct horse").unwrap();
    let mut groups = _vault.load_groups(&loaded).unwrap();
    assert_eq!(groups.len(), 1);
    let mut restored = groups.remove(0);
    assert_eq!(restored.member_count(), 2);

    let reply = encode_text(2, 1_700_000_001, "after reload").unwrap();
    let reply_ct = bob_group.encrypt(bob.mls_provider(), &reply).unwrap();
    let reply_pt = restored.decrypt(loaded.mls_provider(), &reply_ct).unwrap();
    assert_eq!(decode_text(&reply_pt).unwrap(), (2, "after reload".into()));

    let ping = encode_text(3, 1_700_000_002, "from restored").unwrap();
    let ping_ct = restored.encrypt(loaded.mls_provider(), &ping).unwrap();
    let ping_pt = bob_group.decrypt(bob.mls_provider(), &ping_ct).unwrap();
    assert_eq!(decode_text(&ping_pt).unwrap(), (3, "from restored".into()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn late_joiner_applies_remove_of_earlier_member() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let (carol, _) = Installation::create().unwrap();
    let reserved = random_credential_id();
    let pending = carol.prepare_join(reserved).unwrap();
    let (commit, welcome) = alice_group
        .admit(alice.mls_provider(), &pending.key_package, reserved)
        .unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &commit)
        .unwrap();
    bob_group
        .apply_handshake(bob.mls_provider(), &commit)
        .unwrap();
    let mut carol_group = pending.join(carol.mls_provider(), &welcome).unwrap();
    assert_eq!(alice_group.member_count(), 3);
    assert_eq!(bob_group.member_count(), 3);
    assert_eq!(carol_group.member_count(), 3);

    let bob_id = bob_group.credential_id();
    let bundle = alice_group
        .remove(alice.mls_provider(), HOST_GROUP, bob_id)
        .unwrap();
    alice_group
        .apply_remove_bundle(alice.mls_provider(), &HOST_GROUP, &bundle)
        .unwrap();
    carol_group
        .apply_remove_bundle(carol.mls_provider(), &HOST_GROUP, &bundle)
        .unwrap();
    bob_group
        .apply_remove_bundle(bob.mls_provider(), &HOST_GROUP, &bundle)
        .unwrap();
    assert_eq!(alice_group.member_count(), 2);
    assert_eq!(carol_group.member_count(), 2);
    assert_eq!(bob_group.member_count(), 2);
}

#[test]
fn concurrent_self_update_supersedes_pending() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let alice_hs = alice_group.self_update(alice.mls_provider()).unwrap();
    let bob_hs = bob_group.self_update(bob.mls_provider()).unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &alice_hs)
        .unwrap();
    let outcome = bob_group
        .apply_handshake(bob.mls_provider(), &alice_hs)
        .unwrap();
    assert!(matches!(outcome, HandshakeOutcome::OwnCommitSuperseded));
    assert!(!bob_group.has_pending_commit());
    assert!(bob_group
        .apply_handshake(bob.mls_provider(), &bob_hs)
        .is_err());
    let bob_hs2 = bob_group.self_update(bob.mls_provider()).unwrap();
    bob_group
        .apply_handshake(bob.mls_provider(), &bob_hs2)
        .unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &bob_hs2)
        .unwrap();
    let ptext = encode_text(3, 1_700_000_002, "after race").unwrap();
    let ctext = alice_group.encrypt(alice.mls_provider(), &ptext).unwrap();
    let opened = bob_group.decrypt(bob.mls_provider(), &ctext).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (3, "after race".into()));
}

#[test]
fn future_epoch_decrypt_is_retryable() {
    let (alice, bob, mut alice_group, mut bob_group) = two_member_group();
    let hs = alice_group.self_update(alice.mls_provider()).unwrap();
    alice_group
        .apply_handshake(alice.mls_provider(), &hs)
        .unwrap();
    let ptext = encode_text(3, 1_700_000_002, "next epoch").unwrap();
    let ctext = alice_group.encrypt(alice.mls_provider(), &ptext).unwrap();
    let err = bob_group.decrypt(bob.mls_provider(), &ctext).unwrap_err();
    assert!(matches!(err, CoreError::MlsWrongEpoch));
    assert!(err.mls_retryable());
    bob_group
        .apply_handshake(bob.mls_provider(), &hs)
        .unwrap();
    let opened = bob_group.decrypt(bob.mls_provider(), &ctext).unwrap();
    assert_eq!(decode_text(&opened).unwrap(), (3, "next epoch".into()));
}
