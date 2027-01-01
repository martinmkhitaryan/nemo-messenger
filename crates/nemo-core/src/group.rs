//! MLS application profile (RFC 9420 suite `0x0003`).
//!
//! Join is invite → accept → admit. Clients reject External Commits, external
//! joins, ReInit, and an unframed Remove. A Remove is applied only as a
//! [`nemo_wire::RemoveBundle`].
//!
//! The per-group signing key (leaf extension `0xF002`) is the MLS leaf
//! signature key, so invite/admit/sidecar and MLS Commits use one key.
//!
//! Sequencing (ADR-0017): an own Commit is **staged** here and merged only
//! when the host echoes it back on the group stream. If another member's
//! Commit for the same epoch arrives first, ours is discarded and the caller
//! re-issues it ([`HandshakeOutcome::OwnCommitSuperseded`]).
//!
//! Host metadata (`0xF001` credential ids) is always re-derived from the
//! ratchet tree, so a member who joined via Welcome knows every leaf's id.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use nemo_wire::cbor::{self, Value};
use nemo_wire::envelope::{InnerEnvelope, MessageType, OuterEnvelope, TtlBucket};
use nemo_wire::hostframe::{RemoveBundle, SigningKeyReplace};
use nemo_wire::ids::{copy_fixed, IdentityId, KEY_LEN};
use nemo_wire::{identity_id, GroupAdmit, GroupInvite, SigningKey, INTRO_TTL_30_MIN};
use openmls::prelude::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use rand::Rng;
use tls_codec::{Deserialize, Serialize};

use crate::error::{mls_err, CoreError, Result};
use crate::identity::Installation;
use crate::mailbox;

/// RFC 9420 `MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519`.
pub const CIPHERSUITE: Ciphersuite =
    Ciphersuite::MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519;
pub const CREDENTIAL_ID_EXT: u16 = 0xF001;
pub const GROUP_SIGNING_EXT: u16 = 0xF002;
/// Leaf extension `0xF003`: an Ed25519 signature by the leaf's long-term
/// identity key (its credential identity) over its per-group signing key
/// (`0xF002`). Every member verifies it, so a malicious member cannot seat a
/// leaf bearing another identity's public key with a signing key it controls
/// (H-1). Forging it needs the victim's identity key; seating the victim's real
/// signing key is useless without the victim's private key, which signs the leaf.
pub const IDENTITY_BINDING_EXT: u16 = 0xF003;

/// Domain-separation context for the `0xF003` identity→signing-key binding.
pub(crate) const LEAF_BINDING_CONTEXT: &str = "leaf-identity-binding";
pub const UPDATE_BEFORE_SEND: Duration = Duration::from_secs(72 * 3600);
pub const UPDATE_INTERVAL: Duration = Duration::from_secs(7 * 24 * 3600);
pub const UPDATE_ON_ONLINE: Duration = Duration::from_secs(24 * 3600);
/// Earlier epochs whose application messages can still be read. A message sent
/// around the same time as someone's Commit can land behind it in the stream.
const PAST_EPOCHS: usize = 5;

pub type MlsProvider = OpenMlsRustCrypto;

/// KeyPackage produced at accept, with the reserved `credential_id`.
pub struct PendingJoin {
    pub credential_id: [u8; KEY_LEN],
    mls_signer: SignatureKeyPair,
    group_signing: SigningKey,
    pub key_package: Vec<u8>,
    /// The `0xF003` identity→signing-key binding minted for this join's leaf
    /// (H-1), carried so a resumed/echoed join re-emits exactly the same one.
    identity_binding: [u8; 64],
}

/// What kind of own Commit is waiting for the host echo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingKind {
    Update,
    Add,
    Remove,
    SigningKeyRotate,
}

struct PendingOwn {
    kind: PendingKind,
    /// Set for `SigningKeyRotate`: becomes the leaf signer once merged.
    new_signer: Option<SigningKey>,
}

/// A membership or key change this member asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupOp {
    Update,
    Add {
        key_package: Vec<u8>,
        credential_id: [u8; KEY_LEN],
        /// Where the Welcome goes.
        hpke: [u8; KEY_LEN],
        cap: [u8; KEY_LEN],
    },
    Remove {
        credential_id: [u8; KEY_LEN],
    },
}

/// An own Commit on its way through the group stream. It takes effect when the
/// host echoes it (ADR-0017), so what is needed to append it again, or to stage
/// it again after losing the epoch, is kept until then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupChange {
    pub op: GroupOp,
    /// Bytes to append. Empty: another Commit won the epoch, stage it again.
    pub body: Vec<u8>,
    /// Welcome for an added member. Not valid before the Commit is merged.
    pub welcome: Vec<u8>,
    /// Times appended so far.
    pub tries: u64,
    /// Append again at this time (Unix) if there is still no echo.
    pub retry_at: u64,
}

impl GroupChange {
    pub fn message_type(&self) -> MessageType {
        match self.op {
            GroupOp::Remove { .. } => MessageType::RemoveBundle,
            GroupOp::Update | GroupOp::Add { .. } => MessageType::MlsHandshake,
        }
    }
}

/// What a group still has to send. Saved with the vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupOutbox {
    pub change: Option<GroupChange>,
    /// Encoded [`OuterEnvelope`]s with Welcomes that were not delivered yet.
    pub welcomes: Vec<Vec<u8>>,
}

impl GroupOutbox {
    /// Record what became of our Commit.
    pub fn settle(&mut self, outcome: HandshakeOutcome) -> Result<()> {
        match outcome {
            HandshakeOutcome::Applied => {}
            HandshakeOutcome::OwnCommitSuperseded => {
                if let Some(c) = self.change.as_mut() {
                    c.body.clear();
                    c.welcome.clear();
                    c.tries = 0;
                    c.retry_at = 0;
                }
            }
            HandshakeOutcome::OwnCommitMerged => {
                if let Some(GroupChange {
                    op: GroupOp::Add { hpke, cap, .. },
                    welcome,
                    ..
                }) = self.change.take()
                {
                    let outer = Group::wrap_handshake(&hpke, cap, TtlBucket::DEFAULT, welcome)?;
                    self.welcomes.push(outer.encode());
                }
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut pairs = vec![(0, Value::Uint(1))];
        if let Some(c) = &self.change {
            let op = match &c.op {
                GroupOp::Update => vec![Value::Uint(1)],
                GroupOp::Add {
                    key_package,
                    credential_id,
                    hpke,
                    cap,
                } => vec![
                    Value::Uint(2),
                    Value::Bytes(credential_id.to_vec()),
                    Value::Bytes(key_package.clone()),
                    Value::Bytes(hpke.to_vec()),
                    Value::Bytes(cap.to_vec()),
                ],
                GroupOp::Remove { credential_id } => {
                    vec![Value::Uint(3), Value::Bytes(credential_id.to_vec())]
                }
            };
            pairs.push((1, Value::Array(op)));
            pairs.push((2, Value::Bytes(c.body.clone())));
            pairs.push((3, Value::Bytes(c.welcome.clone())));
            pairs.push((4, Value::Uint(c.tries)));
            pairs.push((5, Value::Uint(c.retry_at)));
        }
        pairs.push((
            6,
            Value::Array(self.welcomes.iter().cloned().map(Value::Bytes).collect()),
        ));
        cbor::encode(&Value::Map(pairs))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Self::parse(bytes).map_err(|_| CoreError::VaultCorrupt)
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let bad = || CoreError::VaultCorrupt;
        let Value::Map(m) = cbor::decode(bytes)? else {
            return Err(bad());
        };
        if cbor::expect_uint(cbor::map_get(&m, 0)?)? != 1 {
            return Err(bad());
        }
        let change = match cbor::map_get_opt(&m, 1) {
            Some(op) => {
                let op = cbor::expect_array(op)?;
                let at = |i: usize| -> Result<&[u8]> {
                    Ok(cbor::expect_bytes(op.get(i).ok_or_else(bad)?)?)
                };
                let op = match cbor::expect_uint(op.first().ok_or_else(bad)?)? {
                    1 => GroupOp::Update,
                    2 => GroupOp::Add {
                        credential_id: copy_fixed(at(1)?)?,
                        key_package: at(2)?.to_vec(),
                        hpke: copy_fixed(at(3)?)?,
                        cap: copy_fixed(at(4)?)?,
                    },
                    3 => GroupOp::Remove {
                        credential_id: copy_fixed(at(1)?)?,
                    },
                    _ => return Err(bad()),
                };
                Some(GroupChange {
                    op,
                    body: cbor::expect_bytes(cbor::map_get(&m, 2)?)?.to_vec(),
                    welcome: cbor::expect_bytes(cbor::map_get(&m, 3)?)?.to_vec(),
                    tries: cbor::expect_uint(cbor::map_get(&m, 4)?)?,
                    retry_at: cbor::expect_uint(cbor::map_get(&m, 5)?)?,
                })
            }
            None => None,
        };
        let welcomes = cbor::expect_array(cbor::map_get(&m, 6)?)?
            .iter()
            .map(|w| Ok(cbor::expect_bytes(w)?.to_vec()))
            .collect::<Result<_>>()?;
        Ok(Self { change, welcomes })
    }
}

/// Result of applying a handshake object from the group stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeOutcome {
    /// Another member's Commit was validated and merged.
    Applied,
    /// The host echoed our staged Commit; it is merged now.
    OwnCommitMerged,
    /// Another member's Commit won this epoch. Our staged Commit was
    /// discarded; the caller re-issues the operation if still wanted.
    OwnCommitSuperseded,
}

pub struct Group {
    mls: MlsGroup,
    mls_signer: SignatureKeyPair,
    group_signing: SigningKey,
    credential_id: [u8; KEY_LEN],
    /// Leaf index → host `credential_id` (`0xF001`), rebuilt from the tree.
    credential_ids: HashMap<LeafNodeIndex, [u8; KEY_LEN]>,
    last_own_update: SystemTime,
    pending: Option<PendingOwn>,
    /// `SigningKeyReplace` seen on the stream: old leaf signature key → new.
    announced_keys: HashMap<Vec<u8>, [u8; KEY_LEN]>,
    /// Crash-safety guard (not serialized). `mls_dirty` bumps on every MLS
    /// application-message encrypt; `mark_persisted` sets `mls_persisted` to it
    /// after the vault write. Encrypting again while they differ means the
    /// previous message was posted but not yet persisted — a crash would roll
    /// the generation back and reuse a nonce.
    mls_dirty: AtomicU64,
    mls_persisted: AtomicU64,
    /// Set the first time `mark_persisted` runs, i.e. once a persistence layer
    /// (the FFI vault) is driving this group. The encrypt tripwire only fires
    /// while this is set, so a core-only / vault-less group never trips it.
    mls_persist_tracked: AtomicBool,
}

impl Group {
    pub fn credential_id(&self) -> [u8; KEY_LEN] {
        self.credential_id
    }

    pub fn group_signing_public(&self) -> [u8; KEY_LEN] {
        self.group_signing.verifying_key().to_bytes()
    }

    pub fn epoch(&self) -> u64 {
        self.mls.epoch().as_u64()
    }

    /// False once we were removed.
    pub fn is_member(&self) -> bool {
        self.mls.is_active()
    }

    pub fn member_count(&self) -> usize {
        self.mls.members().count()
    }

    pub fn has_pending_commit(&self) -> bool {
        self.pending.is_some()
    }

    pub fn pending_kind(&self) -> Option<PendingKind> {
        self.pending.as_ref().map(|p| p.kind)
    }

    /// Drop a staged own Commit (e.g. the host refused the append).
    pub fn discard_pending(&mut self, provider: &MlsProvider) -> Result<()> {
        self.mls
            .clear_pending_commit(provider.storage())
            .map_err(mls_err)?;
        self.pending = None;
        Ok(())
    }

    /// True when an MLS application message has been encrypted but not yet
    /// persisted. Posting it while this holds risks generation reuse on crash.
    pub fn app_unpersisted(&self) -> bool {
        self.mls_dirty.load(Ordering::Relaxed) != self.mls_persisted.load(Ordering::Relaxed)
    }

    /// True once a persistence layer has taken charge of this group
    /// (`mark_persisted` has run at least once). The encrypt tripwire is gated
    /// on this so core-only / vault-less groups never trip it.
    pub fn persist_tracked(&self) -> bool {
        self.mls_persist_tracked.load(Ordering::Relaxed)
    }

    /// Mark MLS application-message state durable (call right after the vault
    /// write for this group).
    pub fn mark_persisted(&self) {
        self.mls_persist_tracked.store(true, Ordering::Relaxed);
        self.mls_persisted
            .store(self.mls_dirty.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    pub fn member_credential_ids(&self) -> Vec<[u8; KEY_LEN]> {
        let mut ids: Vec<_> = self.credential_ids.values().copied().collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// MLS BasicCredential identities hashed to `identity_id` (ADR-0004 / 0018).
    pub fn member_identity_ids(&self) -> Vec<IdentityId> {
        let mut ids: Vec<_> = self
            .mls
            .members()
            .filter_map(|m| identity_pk_from_credential(&m.credential).ok())
            .map(|pk| identity_id(&pk))
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Every member with the host `credential_id` that removes them. A member
    /// whose leaf carries no `0xF001` cannot be removed and is left out.
    pub fn members(&self) -> Vec<(IdentityId, [u8; KEY_LEN])> {
        self.mls
            .members()
            .filter_map(|m| {
                let pk = identity_pk_from_credential(&m.credential).ok()?;
                Some((identity_id(&pk), *self.credential_ids.get(&m.index)?))
            })
            .collect()
    }

    /// Invitee identity public key from a KeyPackage (not the group signing key).
    pub fn key_package_identity_pk(
        provider: &MlsProvider,
        key_package_bytes: &[u8],
    ) -> Result<[u8; KEY_LEN]> {
        let kp = validate_key_package(provider, key_package_bytes)?;
        identity_pk_from_credential(kp.leaf_node().credential())
    }

    /// `0xF001` carried by a KeyPackage. The admitter sends this to the host
    /// as the expected reserved id (ADR-0018).
    pub fn key_package_credential_id(
        provider: &MlsProvider,
        key_package_bytes: &[u8],
    ) -> Result<[u8; KEY_LEN]> {
        let kp = validate_key_package(provider, key_package_bytes)?;
        check_new_leaf(kp.leaf_node())
    }

    /// Leaf signature key (= group signing key, `0xF002`) of a KeyPackage.
    pub fn key_package_signing_pk(
        provider: &MlsProvider,
        key_package_bytes: &[u8],
    ) -> Result<[u8; KEY_LEN]> {
        let kp = validate_key_package(provider, key_package_bytes)?;
        copy_fixed(kp.leaf_node().signature_key().as_slice())
            .map_err(|_| CoreError::LeafExtensionViolation)
    }

    /// Commit an Update when the last own Update is at least 7 days old, or 24 h
    /// while the client is online (ADR-0005). Never while a Commit is pending.
    pub fn maybe_self_update(
        &mut self,
        provider: &MlsProvider,
        now: SystemTime,
    ) -> Result<Option<Vec<u8>>> {
        if self.pending.is_some() {
            return Ok(None);
        }
        if self.needs_scheduled_update(now) || self.needs_online_update(now) {
            Ok(Some(self.self_update(provider)?))
        } else {
            Ok(None)
        }
    }

    /// Host `credential_id` for an MLS member's identity, if they are still a leaf.
    pub fn credential_id_for_identity(&self, identity: &IdentityId) -> Option<[u8; KEY_LEN]> {
        self.mls.members().find_map(|m| {
            let pk = identity_pk_from_credential(&m.credential).ok()?;
            if identity_id(&pk) == *identity {
                self.credential_ids.get(&m.index).copied()
            } else {
                None
            }
        })
    }

    pub fn mls_group_id(&self) -> Vec<u8> {
        self.mls.group_id().as_slice().to_vec()
    }

    pub fn encode_sidecar(&self) -> Result<Vec<u8>> {
        let updated = self
            .last_own_update
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut announced: Vec<_> = self.announced_keys.iter().collect();
        announced.sort_by(|a, b| a.0.cmp(b.0));
        let announced = announced
            .into_iter()
            .map(|(old, new)| {
                Value::Array(vec![Value::Bytes(old.clone()), Value::Bytes(new.to_vec())])
            })
            .collect();
        let mut pairs = vec![
            (0, Value::Uint(1)),
            (1, Value::Bytes(self.mls_group_id())),
            (2, Value::Bytes(self.group_signing.to_bytes().to_vec())),
            (3, Value::Bytes(self.credential_id.to_vec())),
            // Field 4 used to persist the credential map; it is derived from
            // the ratchet tree now. Kept empty for older readers.
            (4, Value::Array(Vec::new())),
            (5, Value::Uint(updated)),
            (6, Value::Uint(pending_kind_code(self.pending.as_ref().map(|p| p.kind)))),
            (8, Value::Array(announced)),
        ];
        if let Some(seed) = self.pending.as_ref().and_then(|p| p.new_signer.as_ref()) {
            pairs.push((7, Value::Bytes(seed.to_bytes().to_vec())));
        }
        pairs.sort_by_key(|(k, _)| *k);
        Ok(cbor::encode(&Value::Map(pairs)))
    }

    pub fn load_sidecar(provider: &MlsProvider, bytes: &[u8]) -> Result<Self> {
        let Value::Map(m) = cbor::decode(bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if version != 1 {
            return Err(CoreError::VaultCorrupt);
        }
        let gid = cbor::expect_bytes(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        let sk = cbor::expect_bytes(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        let seed = copy_fixed(sk).map_err(|_| CoreError::VaultCorrupt)?;
        let group_signing = SigningKey::from_bytes(&seed);
        let credential_id = copy_fixed(
            cbor::expect_bytes(cbor::map_get(&m, 3).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?,
        )
        .map_err(|_| CoreError::VaultCorrupt)?;
        let updated = cbor::expect_uint(cbor::map_get(&m, 5).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        let last_own_update = std::time::UNIX_EPOCH + Duration::from_millis(updated);
        let pending_code = match cbor::map_get_opt(&m, 6) {
            Some(v) => cbor::expect_uint(v).map_err(|_| CoreError::VaultCorrupt)?,
            None => 0,
        };
        let new_signer = match cbor::map_get_opt(&m, 7) {
            Some(v) => {
                let s = copy_fixed(cbor::expect_bytes(v).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?;
                Some(SigningKey::from_bytes(&s))
            }
            None => None,
        };
        let mut announced_keys = HashMap::new();
        if let Some(v) = cbor::map_get_opt(&m, 8) {
            for item in cbor::expect_array(v).map_err(|_| CoreError::VaultCorrupt)? {
                let Value::Array(row) = item else {
                    return Err(CoreError::VaultCorrupt);
                };
                if row.len() != 2 {
                    return Err(CoreError::VaultCorrupt);
                }
                let old = cbor::expect_bytes(&row[0])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_vec();
                let new = copy_fixed(cbor::expect_bytes(&row[1]).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?;
                announced_keys.insert(old, new);
            }
        }
        let mls_signer = SignatureKeyPair::from_raw(
            CIPHERSUITE.signature_algorithm(),
            group_signing.to_bytes().to_vec(),
            group_signing.verifying_key().to_bytes().to_vec(),
        );
        let group_id = GroupId::from_slice(gid);
        let mls = MlsGroup::load(provider.storage(), &group_id)
            .map_err(mls_err)?
            .ok_or(CoreError::VaultCorrupt)?;
        if mls.ciphersuite() != CIPHERSUITE {
            return Err(CoreError::WrongCiphersuite);
        }
        let pending = match (pending_kind_from_code(pending_code), mls.pending_commit().is_some()) {
            (Some(kind), true) => Some(PendingOwn { kind, new_signer }),
            _ => None,
        };
        let mut g = Self {
            mls,
            mls_signer,
            group_signing,
            credential_id,
            credential_ids: HashMap::new(),
            last_own_update,
            pending,
            announced_keys,
            mls_dirty: AtomicU64::new(0),
            mls_persisted: AtomicU64::new(0),
            // Loaded from a vault, so persistence is already driving this group:
            // guard the first post-reload encrypt too (M-1), not just later ones.
            mls_persist_tracked: AtomicBool::new(true),
        };
        if g.pending.is_none() && g.mls.pending_commit().is_some() {
            // Metadata lost: the staged commit cannot be finished correctly.
            g.mls
                .clear_pending_commit(provider.storage())
                .map_err(mls_err)?;
        }
        // Groups saved by an earlier version kept no past epochs.
        let past = PastEpochDeletionPolicy::MaxEpochs(PAST_EPOCHS);
        if *g.mls.past_epoch_deletion_policy() != past {
            g.mls
                .set_past_epoch_deletion_policy(provider, past)
                .map_err(mls_err)?;
        }
        g.sync_credential_ids();
        Ok(g)
    }

    pub fn needs_scheduled_update(&self, now: SystemTime) -> bool {
        now.duration_since(self.last_own_update)
            .map(|d| d >= UPDATE_INTERVAL)
            .unwrap_or(true)
    }

    pub fn needs_online_update(&self, now: SystemTime) -> bool {
        now.duration_since(self.last_own_update)
            .map(|d| d >= UPDATE_ON_ONLINE)
            .unwrap_or(true)
    }

    pub fn sign_invite(
        &self,
        host_group_id: [u8; KEY_LEN],
        ttl_secs: u64,
        bind_identity_pk: Option<&[u8; KEY_LEN]>,
    ) -> Result<GroupInvite> {
        let mut nonce = [0u8; KEY_LEN];
        rand::rng().fill_bytes(&mut nonce);
        let bind = bind_identity_pk.map(|pk| {
            let mut salt = [0u8; KEY_LEN];
            rand::rng().fill_bytes(&mut salt);
            (nemo_wire::invitee_binding(pk, &salt), salt)
        });
        Ok(GroupInvite::sign(
            &self.group_signing,
            host_group_id,
            nonce,
            ttl_secs,
            bind,
        )?)
    }

    pub fn sign_admit(
        &self,
        host_group_id: [u8; KEY_LEN],
        pending_id: [u8; KEY_LEN],
    ) -> Result<GroupAdmit> {
        Ok(GroupAdmit::sign(
            &self.group_signing,
            host_group_id,
            pending_id,
        )?)
    }

    pub fn default_invite_ttl() -> u64 {
        INTRO_TTL_30_MIN
    }

    pub fn encrypt(&mut self, provider: &MlsProvider, plaintext: &[u8]) -> Result<Vec<u8>> {
        debug_assert!(
            !self.mls_persist_tracked.load(Ordering::Relaxed)
                || self.mls_dirty.load(Ordering::Relaxed)
                    == self.mls_persisted.load(Ordering::Relaxed),
            "MLS app message encrypted before the previous one was persisted; a crash here would roll the group generation back and reuse a nonce"
        );
        self.ensure_fresh_update(SystemTime::now())?;
        let out = self
            .mls
            .create_message(provider, &self.mls_signer, plaintext)
            .map_err(mls_err)?;
        // Count the generation advance as soon as it happens — before any
        // serialization that could fail and desync the counter from the ratchet.
        self.mls_dirty.fetch_add(1, Ordering::Relaxed);
        serialize_msg(&out)
    }

    pub fn decrypt(&mut self, provider: &MlsProvider, ciphertext: &[u8]) -> Result<Vec<u8>> {
        Ok(self.decrypt_with_sender(provider, ciphertext)?.0)
    }

    /// Decrypt an application message and return the sender's `identity_id`
    /// (from the member leaf credential). Non-member senders are rejected.
    pub fn decrypt_with_sender(
        &mut self,
        provider: &MlsProvider,
        ciphertext: &[u8],
    ) -> Result<(Vec<u8>, IdentityId)> {
        let processed = self.process(provider, ciphertext)?;
        let sender = match processed.sender() {
            // Not looked up in the tree: that is the current epoch's, and the
            // sender of an older message may have left since.
            Sender::Member(_) => {
                identity_id(&identity_pk_from_credential(processed.credential())?)
            }
            _ => return Err(CoreError::ExternalMlsJoin),
        };
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(m) => Ok((m.into_bytes(), sender)),
            _ => Err(CoreError::Mls("expected application message".into())),
        }
    }

    pub fn encrypt_to_mailbox(
        &mut self,
        provider: &MlsProvider,
        dest_hpke_public: &[u8; KEY_LEN],
        delivery_capability: [u8; KEY_LEN],
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
    ) -> Result<OuterEnvelope> {
        let body = self.encrypt(provider, plaintext)?;
        mailbox::wrap(
            dest_hpke_public,
            delivery_capability,
            ttl_bucket,
            MessageType::MlsApp,
            body,
        )
    }

    pub fn decrypt_from_mailbox(
        &mut self,
        provider: &MlsProvider,
        inner: &InnerEnvelope,
    ) -> Result<Vec<u8>> {
        Ok(self.decrypt_from_mailbox_with_sender(provider, inner)?.0)
    }

    pub fn decrypt_from_mailbox_with_sender(
        &mut self,
        provider: &MlsProvider,
        inner: &InnerEnvelope,
    ) -> Result<(Vec<u8>, IdentityId)> {
        let body = mailbox::expect_type(inner, MessageType::MlsApp)?;
        self.decrypt_with_sender(provider, body)
    }

    pub fn wrap_handshake(
        dest_hpke_public: &[u8; KEY_LEN],
        delivery_capability: [u8; KEY_LEN],
        ttl_bucket: TtlBucket,
        handshake: Vec<u8>,
    ) -> Result<OuterEnvelope> {
        mailbox::wrap(
            dest_hpke_public,
            delivery_capability,
            ttl_bucket,
            MessageType::MlsHandshake,
            handshake,
        )
    }

    pub fn apply_handshake_from_mailbox(
        &mut self,
        provider: &MlsProvider,
        inner: &InnerEnvelope,
    ) -> Result<HandshakeOutcome> {
        let body = mailbox::expect_type(inner, MessageType::MlsHandshake)?;
        self.apply_handshake(provider, body)
    }

    /// MLS group id and epoch of a stream object. A Commit from an epoch below
    /// [`Group::epoch`] lost the race for it, or was appended twice.
    pub fn stream_position(inner: &InnerEnvelope) -> Result<(Vec<u8>, u64)> {
        let type_ = inner.padded_message.type_;
        let body = mailbox::expect_type(inner, type_)?;
        let msg = if type_ == MessageType::RemoveBundle {
            decode_mls(&RemoveBundle::decode(body)?.mls_commit)?
        } else {
            decode_mls(body)?
        };
        let protocol = msg.try_into_protocol_message().map_err(mls_err)?;
        Ok((
            protocol.group_id().as_slice().to_vec(),
            protocol.epoch().as_u64(),
        ))
    }

    pub fn wrap_remove(
        dest_hpke_public: &[u8; KEY_LEN],
        delivery_capability: [u8; KEY_LEN],
        ttl_bucket: TtlBucket,
        bundle: &RemoveBundle,
    ) -> Result<OuterEnvelope> {
        mailbox::wrap(
            dest_hpke_public,
            delivery_capability,
            ttl_bucket,
            MessageType::RemoveBundle,
            bundle.encode()?,
        )
    }

    pub fn apply_remove_from_mailbox(
        &mut self,
        provider: &MlsProvider,
        host_group_id: &[u8; KEY_LEN],
        inner: &InnerEnvelope,
    ) -> Result<HandshakeOutcome> {
        let body = mailbox::expect_type(inner, MessageType::RemoveBundle)?;
        let bundle = RemoveBundle::decode(body)?;
        self.apply_remove_bundle(provider, host_group_id, &bundle)
    }

    /// Record a host-framed `SigningKeyReplace` from the stream. The member is
    /// whoever's **current** leaf key verifies it (ADR-0018). A later leaf
    /// update may then move that leaf to the new key, and only to that key.
    pub fn apply_signing_key_replace(&mut self, body: &[u8]) -> Result<()> {
        let replace = SigningKeyReplace::decode(body)?;
        for m in self.mls.members() {
            let Ok(arr) = <[u8; KEY_LEN]>::try_from(m.signature_key.as_slice()) else {
                continue;
            };
            let Ok(pk) = nemo_wire::VerifyingKey::from_bytes(&arr) else {
                continue;
            };
            if replace.verify(&pk).is_ok() {
                self.announced_keys
                    .insert(m.signature_key.clone(), replace.new_public_key);
                return Ok(());
            }
        }
        Err(CoreError::UnannouncedSignerChange)
    }

    /// Apply a non-Remove handshake (Add, Update, or the echo of an own Commit).
    pub fn apply_handshake(
        &mut self,
        provider: &MlsProvider,
        message: &[u8],
    ) -> Result<HandshakeOutcome> {
        let processed = self.process(provider, message)?;
        let sender = processed.sender().clone();
        match processed.into_content() {
            ProcessedMessageContent::OwnPendingCommit => self.finish_own_commit(provider),
            // Some OpenMLS 0.9 paths report an own Commit as a private
            // message rather than OwnPendingCommit. If we staged one, this
            // is the host echo.
            ProcessedMessageContent::OwnPrivateMessage if self.pending.is_some() => {
                self.finish_own_commit(provider)
            }
            ProcessedMessageContent::StagedCommitMessage(commit) => {
                if is_external_commit(&commit) {
                    return Err(CoreError::ExternalMlsJoin);
                }
                if staged_remove_count(&commit) > 0 {
                    return Err(CoreError::UnframedRemove);
                }
                self.validate_commit(&commit, &sender)?;
                self.merge_foreign(provider, *commit)
            }
            ProcessedMessageContent::ExternalJoinProposalMessage(_) => {
                Err(CoreError::ExternalMlsJoin)
            }
            ProcessedMessageContent::ProposalMessage(p) => {
                if is_reinit(&p) {
                    return Err(CoreError::MlsReinit);
                }
                Err(CoreError::Mls(
                    "standalone proposal is not used in v1".into(),
                ))
            }
            ProcessedMessageContent::ApplicationMessage(_) => Err(CoreError::Mls(
                "handshake path got an application message".into(),
            )),
            ProcessedMessageContent::OwnPrivateMessage => Err(CoreError::Mls(
                "own private message in handshake path".into(),
            )),
        }
    }

    /// Stage an Update. Returns the Commit to append; merged on echo.
    pub fn self_update(&mut self, provider: &MlsProvider) -> Result<Vec<u8>> {
        self.ensure_no_pending()?;
        let params = LeafNodeParameters::builder()
            .with_capabilities(nemo_capabilities())
            .with_extensions(self.own_leaf_extensions()?)
            .build();
        let bundle = self
            .mls
            .self_update(provider, &self.mls_signer, params)
            .map_err(mls_err)?;
        self.pending = Some(PendingOwn {
            kind: PendingKind::Update,
            new_signer: None,
        });
        // Issued an Update: sending at the current epoch is allowed while
        // the host echo is in flight.
        self.last_own_update = SystemTime::now();
        serialize_msg(&bundle.into_commit())
    }

    /// Rotate the per-group signing key (02 §7.4). Append the returned
    /// `SigningKeyReplace` **before** the Commit so members accept the new
    /// leaf key. Both are host-framed stream objects.
    pub fn rotate_signing_key(
        &mut self,
        provider: &MlsProvider,
        identity_signer: &SigningKey,
    ) -> Result<(SigningKeyReplace, Vec<u8>)> {
        self.ensure_no_pending()?;
        let (new_mls, new_signing) = new_group_keys(provider)?;
        let new_pk = new_signing.verifying_key().to_bytes();
        let replace = SigningKeyReplace::sign(&self.group_signing, new_pk)?;
        // H-1: the new per-group signing key needs a fresh identity binding,
        // signed by the long-term identity key (the Group holds no identity key).
        let new_binding = nemo_wire::sign(identity_signer, LEAF_BINDING_CONTEXT, &new_pk)
            .map_err(|_| CoreError::LeafExtensionViolation)?;
        let params = LeafNodeParameters::builder()
            .with_capabilities(nemo_capabilities())
            .with_extensions(leaf_extensions(self.credential_id, new_pk, new_binding)?)
            .build();
        let cwk = credential_with_key(self.own_identity_pk()?, &new_mls);
        let bundle = self
            .mls
            .self_update_with_new_signer(
                provider,
                &self.mls_signer,
                NewSignerBundle {
                    signer: &new_mls,
                    credential_with_key: cwk,
                },
                params,
            )
            .map_err(mls_err)?;
        self.pending = Some(PendingOwn {
            kind: PendingKind::SigningKeyRotate,
            new_signer: Some(new_signing),
        });
        Ok((replace, serialize_msg(&bundle.into_commit())?))
    }

    /// Stage `op`. `None`: there is nothing left to do, for example because
    /// someone else removed that member first.
    pub fn stage(
        &mut self,
        provider: &MlsProvider,
        host_group_id: [u8; KEY_LEN],
        op: GroupOp,
    ) -> Result<Option<GroupChange>> {
        let (body, welcome) = match &op {
            GroupOp::Update => (self.self_update(provider)?, Vec::new()),
            GroupOp::Add {
                key_package,
                credential_id,
                ..
            } => {
                if self.leaf_index_for(*credential_id).is_some() {
                    return Ok(None);
                }
                self.admit(provider, key_package, *credential_id)?
            }
            GroupOp::Remove { credential_id } => {
                if self.leaf_index_for(*credential_id).is_none() {
                    return Ok(None);
                }
                let bundle = self.remove(provider, host_group_id, *credential_id)?;
                (bundle.encode()?, Vec::new())
            }
        };
        Ok(Some(GroupChange {
            op,
            body,
            welcome,
            tries: 0,
            retry_at: 0,
        }))
    }

    /// Stage an Add. `expected_credential_id` is the host-reserved id for this
    /// pending join; the KeyPackage leaf MUST carry exactly it (ADR-0018).
    pub fn admit(
        &mut self,
        provider: &MlsProvider,
        key_package_bytes: &[u8],
        expected_credential_id: [u8; KEY_LEN],
    ) -> Result<(Vec<u8>, Vec<u8>)> {
        self.ensure_no_pending()?;
        let kp = validate_key_package(provider, key_package_bytes)?;
        if kp.ciphersuite() != CIPHERSUITE {
            return Err(CoreError::WrongCiphersuite);
        }
        let cid = check_new_leaf(kp.leaf_node())?;
        if cid != expected_credential_id {
            return Err(CoreError::CredentialIdMismatch);
        }
        if self.credential_ids.values().any(|c| *c == cid) {
            return Err(CoreError::CredentialIdMismatch);
        }
        let (commit, welcome, _info) = self
            .mls
            .add_members(provider, &self.mls_signer, core::slice::from_ref(&kp))
            .map_err(mls_err)?;
        self.pending = Some(PendingOwn {
            kind: PendingKind::Add,
            new_signer: None,
        });
        Ok((serialize_msg(&commit)?, serialize_msg(&welcome)?))
    }

    /// Stage a Remove as a `RemoveBundle` bound to `host_group_id`.
    pub fn remove(
        &mut self,
        provider: &MlsProvider,
        host_group_id: [u8; KEY_LEN],
        credential_id: [u8; KEY_LEN],
    ) -> Result<RemoveBundle> {
        self.ensure_no_pending()?;
        let index = self
            .leaf_index_for(credential_id)
            .ok_or(CoreError::BadRemoveBundle)?;
        let (commit, _welcome, _info) = self
            .mls
            .remove_members(provider, &self.mls_signer, &[index])
            .map_err(mls_err)?;
        self.pending = Some(PendingOwn {
            kind: PendingKind::Remove,
            new_signer: None,
        });
        Ok(RemoveBundle::sign(
            &self.group_signing,
            host_group_id,
            credential_id,
            serialize_msg(&commit)?,
        )?)
    }

    pub fn apply_remove_bundle(
        &mut self,
        provider: &MlsProvider,
        host_group_id: &[u8; KEY_LEN],
        bundle: &RemoveBundle,
    ) -> Result<HandshakeOutcome> {
        let processed = self.process(provider, &bundle.mls_commit)?;
        let sender = processed.sender().clone();
        if matches!(
            processed.content(),
            ProcessedMessageContent::OwnPendingCommit
                | ProcessedMessageContent::OwnPrivateMessage
        ) && self.pending.is_some()
        {
            return self.finish_own_commit(provider);
        }
        let sender_pk = match &sender {
            Sender::Member(index) => self
                .group_signing_at(*index)
                .ok_or(CoreError::BadRemoveBundle)?,
            _ => return Err(CoreError::ExternalMlsJoin),
        };
        bundle.verify_sidecar(&sender_pk, host_group_id)?;
        match processed.into_content() {
            ProcessedMessageContent::StagedCommitMessage(commit) => {
                if is_external_commit(&commit) {
                    return Err(CoreError::ExternalMlsJoin);
                }
                if staged_remove_count(&commit) != 1 {
                    return Err(CoreError::BadRemoveBundle);
                }
                if !self.staged_remove_matches(&commit, &bundle.credential_id) {
                    return Err(CoreError::BadRemoveBundle);
                }
                self.validate_commit(&commit, &sender)?;
                self.merge_foreign(provider, *commit)
            }
            _ => Err(CoreError::Mls("RemoveBundle body is not a Commit".into())),
        }
    }

    fn process(&mut self, provider: &MlsProvider, bytes: &[u8]) -> Result<ProcessedMessage> {
        let msg = decode_mls(bytes)?;
        let protocol = msg.try_into_protocol_message().map_err(mls_err)?;
        self.mls.process_message(provider, protocol).map_err(|e| {
            if matches!(
                e,
                ProcessMessageError::ValidationError(ValidationError::WrongEpoch)
            ) {
                CoreError::MlsWrongEpoch
            } else {
                mls_err(e)
            }
        })
    }

    fn ensure_no_pending(&self) -> Result<()> {
        if self.pending.is_some() {
            return Err(CoreError::PendingCommit);
        }
        Ok(())
    }

    fn finish_own_commit(&mut self, provider: &MlsProvider) -> Result<HandshakeOutcome> {
        self.mls.merge_pending_commit(provider).map_err(mls_err)?;
        if let Some(p) = self.pending.take() {
            if let Some(new_signing) = p.new_signer {
                self.mls_signer = SignatureKeyPair::from_raw(
                    CIPHERSUITE.signature_algorithm(),
                    new_signing.to_bytes().to_vec(),
                    new_signing.verifying_key().to_bytes().to_vec(),
                );
                self.group_signing = new_signing;
            }
        }
        self.last_own_update = SystemTime::now();
        self.sync_credential_ids();
        Ok(HandshakeOutcome::OwnCommitMerged)
    }

    fn merge_foreign(
        &mut self,
        provider: &MlsProvider,
        commit: StagedCommit,
    ) -> Result<HandshakeOutcome> {
        let had_pending = self.pending.is_some();
        self.mls
            .merge_staged_commit(provider, commit)
            .map_err(mls_err)?;
        // merge_staged_commit clears any pending own commit.
        self.pending = None;
        self.sync_credential_ids();
        Ok(if had_pending {
            HandshakeOutcome::OwnCommitSuperseded
        } else {
            HandshakeOutcome::Applied
        })
    }

    /// 02 §7.1 / ADR-0018: `0xF001` is immutable, `0xF002` equals the leaf
    /// signature key, and a leaf signature key only changes after a
    /// `SigningKeyReplace` naming exactly that new key.
    fn validate_commit(&self, commit: &StagedCommit, sender: &Sender) -> Result<()> {
        for up in commit.update_proposals() {
            let Sender::Member(idx) = up.sender() else {
                return Err(CoreError::ExternalMlsJoin);
            };
            self.check_leaf_update(*idx, up.update_proposal().leaf_node())?;
        }
        if let Some(leaf) = commit.update_path_leaf_node() {
            let Sender::Member(idx) = sender else {
                return Err(CoreError::ExternalMlsJoin);
            };
            self.check_leaf_update(*idx, leaf)?;
        }
        // A1: host credential ids (0xF001) must be unique not only against the
        // existing members but also WITHIN a single commit. A malicious member
        // can hand-craft one commit with two Add proposals bearing the same cid
        // (each with a valid, distinct 0xF003 binding over its own identity);
        // every honest member would accept it identically, but the next joiner's
        // whole-tree uniqueness check in `join` would then find the cid twice and
        // reject — permanently locking out all future joins. Mirror the `join`
        // `seen_cids` guard here so the poisoned commit is refused up front.
        let mut added_cids = std::collections::HashSet::new();
        for add in commit.add_proposals() {
            let cid = check_new_leaf(add.add_proposal().key_package().leaf_node())?;
            if self.credential_ids.values().any(|c| *c == cid) || !added_cids.insert(cid) {
                return Err(CoreError::LeafExtensionViolation);
            }
        }
        Ok(())
    }

    fn check_leaf_update(&self, index: LeafNodeIndex, leaf: &LeafNode) -> Result<()> {
        let cid = check_new_leaf(leaf)?;
        if let Some(prev) = self.credential_ids.get(&index) {
            if *prev != cid {
                return Err(CoreError::LeafExtensionViolation);
            }
        }
        let Some(member) = self.mls.members().find(|m| m.index == index) else {
            return Err(CoreError::LeafExtensionViolation);
        };
        // H-1: the credential identity is immutable across updates; a member must
        // not relabel its leaf with a different identity.
        if identity_pk_from_credential(&member.credential)?
            != identity_pk_from_credential(leaf.credential())?
        {
            return Err(CoreError::LeafExtensionViolation);
        }
        if member.signature_key.as_slice() != leaf.signature_key().as_slice() {
            let new: [u8; KEY_LEN] = copy_fixed(leaf.signature_key().as_slice())
                .map_err(|_| CoreError::LeafExtensionViolation)?;
            if self.announced_keys.get(&member.signature_key) != Some(&new) {
                return Err(CoreError::UnannouncedSignerChange);
            }
        }
        Ok(())
    }

    fn sync_credential_ids(&mut self) {
        let tree = self.mls.export_ratchet_tree();
        let by_sig: HashMap<Vec<u8>, [u8; KEY_LEN]> = tree
            .leaves()
            .filter_map(|leaf| {
                let cid = extension_bytes(leaf.extensions(), CREDENTIAL_ID_EXT)?;
                let cid = copy_fixed(&cid).ok()?;
                Some((leaf.signature_key().as_slice().to_vec(), cid))
            })
            .collect();
        self.credential_ids = self
            .mls
            .members()
            .filter_map(|m| by_sig.get(&m.signature_key).map(|c| (m.index, *c)))
            .collect();
        // Announcements for keys that are no longer in the tree are stale.
        let live: Vec<Vec<u8>> = self.mls.members().map(|m| m.signature_key).collect();
        self.announced_keys.retain(|old, _| live.contains(old));
    }

    fn ensure_fresh_update(&self, now: SystemTime) -> Result<()> {
        let age = now
            .duration_since(self.last_own_update)
            .unwrap_or(Duration::ZERO);
        if age > UPDATE_BEFORE_SEND {
            return Err(CoreError::StaleMlsUpdate);
        }
        Ok(())
    }

    fn own_identity_pk(&self) -> Result<[u8; KEY_LEN]> {
        let own = self
            .mls
            .own_leaf()
            .ok_or(CoreError::Mls("own leaf missing".into()))?;
        identity_pk_from_credential(own.credential())
    }

    fn own_leaf_extensions(&self) -> Result<Extensions<LeafNode>> {
        // Re-emit the identity binding already in our leaf: a plain Update keeps
        // the per-group signing key (0xF002), so the existing 0xF003 stays valid
        // and need not be re-signed (the Group holds no identity key). It lives in
        // the MLS leaf, which OpenMLS persists, so it survives reload.
        let own = self
            .mls
            .own_leaf()
            .ok_or_else(|| CoreError::Mls("own leaf missing".into()))?;
        let binding: [u8; 64] = extension_bytes(own.extensions(), IDENTITY_BINDING_EXT)
            .and_then(|b| copy_fixed(&b).ok())
            .ok_or(CoreError::LeafExtensionViolation)?;
        leaf_extensions(
            self.credential_id,
            self.group_signing.verifying_key().to_bytes(),
            binding,
        )
    }

    fn leaf_index_for(&self, credential_id: [u8; KEY_LEN]) -> Option<LeafNodeIndex> {
        self.credential_ids
            .iter()
            .find(|(_, c)| **c == credential_id)
            .map(|(i, _)| *i)
    }

    fn credential_id_at(&self, index: LeafNodeIndex) -> Option<[u8; KEY_LEN]> {
        self.credential_ids.get(&index).copied()
    }

    fn group_signing_at(&self, index: LeafNodeIndex) -> Option<nemo_wire::VerifyingKey> {
        let member = self.mls.members().find(|m| m.index == index)?;
        let arr: [u8; KEY_LEN] = member.signature_key.as_slice().try_into().ok()?;
        nemo_wire::VerifyingKey::from_bytes(&arr).ok()
    }

    fn staged_remove_matches(&self, commit: &StagedCommit, credential_id: &[u8; KEY_LEN]) -> bool {
        let mut matched = 0usize;
        for p in commit.remove_proposals() {
            if self
                .credential_id_at(p.remove_proposal().removed())
                .as_ref()
                == Some(credential_id)
            {
                matched += 1;
            } else {
                return false;
            }
        }
        matched == 1
    }

    /// Test helper: pretend the last own Update happened at `t`.
    pub fn set_last_own_update_for_test(&mut self, t: SystemTime) {
        self.last_own_update = t;
    }
}

impl Installation {
    pub fn mls_provider(&self) -> &MlsProvider {
        &self.mls_provider
    }

    pub fn encode_mls_storage(&self) -> Result<Vec<u8>> {
        let values = self
            .mls_provider
            .storage()
            .values
            .read()
            .map_err(|_| CoreError::Mls("storage lock".into()))?;
        let mut pairs: Vec<_> = values.iter().collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let items = pairs
            .into_iter()
            .map(|(k, v)| Value::Array(vec![Value::Bytes(k.clone()), Value::Bytes(v.clone())]))
            .collect();
        Ok(cbor::encode(&Value::Array(items)))
    }

    pub fn apply_mls_storage(&self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let Value::Array(items) = cbor::decode(bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let mut values = self
            .mls_provider
            .storage()
            .values
            .write()
            .map_err(|_| CoreError::Mls("storage lock".into()))?;
        values.clear();
        for item in items {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            if row.len() != 2 {
                return Err(CoreError::VaultCorrupt);
            }
            let k = cbor::expect_bytes(&row[0])
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_vec();
            let v = cbor::expect_bytes(&row[1])
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_vec();
            values.insert(k, v);
        }
        Ok(())
    }

    pub fn create_group(&self) -> Result<Group> {
        let credential_id = random_id();
        let (mls_signer, group_signing) = new_group_keys(self.mls_provider())?;
        let credential = credential_with_key(self.identity_public_key(), &mls_signer);
        let group_signing_pk = group_signing.verifying_key().to_bytes();
        let identity_binding = self.sign_leaf_binding(&group_signing_pk)?;
        let leaf = leaf_extensions(credential_id, group_signing_pk, identity_binding)?;
        let config = group_create_config(leaf)?;
        let mls = MlsGroup::new(self.mls_provider(), &mls_signer, &config, credential)
            .map_err(mls_err)?;
        if mls.ciphersuite() != CIPHERSUITE {
            return Err(CoreError::WrongCiphersuite);
        }
        let mut g = Group {
            mls,
            mls_signer,
            group_signing,
            credential_id,
            credential_ids: HashMap::new(),
            last_own_update: SystemTime::now(),
            pending: None,
            announced_keys: HashMap::new(),
            mls_dirty: AtomicU64::new(0),
            mls_persisted: AtomicU64::new(0),
            mls_persist_tracked: AtomicBool::new(false),
        };
        g.sync_credential_ids();
        Ok(g)
    }

    /// Accept: build a KeyPackage that carries the reserved `credential_id`.
    pub fn prepare_join(&self, credential_id: [u8; KEY_LEN]) -> Result<PendingJoin> {
        let (mls_signer, group_signing) = new_group_keys(self.mls_provider())?;
        let credential = credential_with_key(self.identity_public_key(), &mls_signer);
        let group_signing_pk = group_signing.verifying_key().to_bytes();
        let identity_binding = self.sign_leaf_binding(&group_signing_pk)?;
        let leaf = leaf_extensions(credential_id, group_signing_pk, identity_binding)?;
        let bundle = KeyPackage::builder()
            .leaf_node_capabilities(nemo_capabilities())
            .leaf_node_extensions(leaf)
            .build(CIPHERSUITE, self.mls_provider(), &mls_signer, credential)
            .map_err(mls_err)?;
        let key_package = bundle
            .key_package()
            .tls_serialize_detached()
            .map_err(mls_err)?;
        Ok(PendingJoin {
            credential_id,
            mls_signer,
            group_signing,
            key_package,
            identity_binding,
        })
    }
}

impl PendingJoin {
    pub fn group_signing_public(&self) -> [u8; KEY_LEN] {
        self.group_signing.verifying_key().to_bytes()
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(cbor::encode(&Value::Map(vec![
            (0, Value::Uint(1)),
            (1, Value::Bytes(self.credential_id.to_vec())),
            (2, Value::Bytes(self.group_signing.to_bytes().to_vec())),
            (3, Value::Bytes(self.key_package.clone())),
            (
                4,
                Value::Bytes(self.mls_signer.tls_serialize_detached().map_err(mls_err)?),
            ),
            (5, Value::Bytes(self.identity_binding.to_vec())),
        ])))
    }

    pub fn decode(provider: &MlsProvider, bytes: &[u8]) -> Result<Self> {
        let Value::Map(m) = cbor::decode(bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if version != 1 {
            return Err(CoreError::VaultCorrupt);
        }
        let credential_id = copy_fixed(
            cbor::expect_bytes(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?,
        )
        .map_err(|_| CoreError::VaultCorrupt)?;
        let seed = copy_fixed(
            cbor::expect_bytes(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?,
        )
        .map_err(|_| CoreError::VaultCorrupt)?;
        let group_signing = SigningKey::from_bytes(&seed);
        let key_package =
            cbor::expect_bytes(cbor::map_get(&m, 3).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_vec();
        let signer_bytes =
            cbor::expect_bytes(cbor::map_get(&m, 4).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?;
        let mls_signer = SignatureKeyPair::tls_deserialize_exact(signer_bytes).map_err(mls_err)?;
        mls_signer.store(provider.storage()).map_err(mls_err)?;
        let identity_binding: [u8; 64] = copy_fixed(
            cbor::expect_bytes(cbor::map_get(&m, 5).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?,
        )
        .map_err(|_| CoreError::VaultCorrupt)?;
        Ok(Self {
            credential_id,
            mls_signer,
            group_signing,
            key_package,
            identity_binding,
        })
    }

    pub fn is_welcome(bytes: &[u8]) -> bool {
        matches!(
            decode_mls(bytes).map(|m| m.extract()),
            Ok(MlsMessageBodyIn::Welcome(_))
        )
    }

    /// Does this Welcome address our KeyPackage? Cheap pre-check so a stray
    /// Welcome never consumes a pending join.
    pub fn welcome_matches(&self, provider: &MlsProvider, welcome_bytes: &[u8]) -> bool {
        let Ok(kp) = KeyPackageIn::tls_deserialize_exact(&self.key_package) else {
            return false;
        };
        let Ok(kp) = kp.validate(provider.crypto(), ProtocolVersion::Mls10) else {
            return false;
        };
        let Ok(kp_ref) = kp.hash_ref(provider.crypto()) else {
            return false;
        };
        match decode_mls(welcome_bytes).map(|m| m.extract()) {
            Ok(MlsMessageBodyIn::Welcome(w)) => w
                .secrets()
                .iter()
                .any(|s| s.new_member() == kp_ref),
            _ => false,
        }
    }

    /// Whoever was in this group before replaces that membership. If the Welcome
    /// turns out to be bad, `provider` is as it was.
    pub fn join(self, provider: &MlsProvider, welcome_bytes: &[u8]) -> Result<Group> {
        let lock = || CoreError::Mls("storage lock".into());
        let values = &provider.storage().values;
        let before = values.read().map_err(|_| lock())?.clone();
        let joined = self.join_replacing(provider, welcome_bytes);
        if joined.is_err() {
            *values.write().map_err(|_| lock())? = before;
        }
        joined
    }

    fn join_replacing(self, provider: &MlsProvider, welcome_bytes: &[u8]) -> Result<Group> {
        let welcome = match decode_mls(welcome_bytes)?.extract() {
            MlsMessageBodyIn::Welcome(w) => w,
            _ => return Err(CoreError::Mls("expected Welcome".into())),
        };
        let config = group_create_config(leaf_extensions(
            self.credential_id,
            self.group_signing.verifying_key().to_bytes(),
            self.identity_binding,
        )?)?;
        let joining = StagedWelcome::build_from_welcome(provider, config.join_config(), welcome)
            .map_err(mls_err)?;
        let id = joining.processed_welcome().unverified_group_info().group_id();
        if let Some(mut old) = MlsGroup::load(provider.storage(), id).map_err(mls_err)? {
            old.delete(provider.storage()).map_err(mls_err)?;
        }
        let mls = joining
            .build()
            .map_err(mls_err)?
            .into_group(provider)
            .map_err(mls_err)?;
        if mls.ciphersuite() != CIPHERSUITE {
            return Err(CoreError::WrongCiphersuite);
        }
        let mut g = Group {
            mls,
            mls_signer: self.mls_signer,
            group_signing: self.group_signing,
            credential_id: self.credential_id,
            credential_ids: HashMap::new(),
            last_own_update: SystemTime::now(),
            pending: None,
            announced_keys: HashMap::new(),
            mls_dirty: AtomicU64::new(0),
            mls_persisted: AtomicU64::new(0),
            mls_persist_tracked: AtomicBool::new(false),
        };
        g.sync_credential_ids();
        // Our own leaf must carry the id we reserved, and every leaf in the
        // tree must be well-formed under the v1 profile.
        let own_ok = g
            .mls
            .own_leaf()
            .map(|own| check_new_leaf(own).ok() == Some(g.credential_id))
            .unwrap_or(false);
        if !own_ok {
            return Err(CoreError::CredentialIdMismatch);
        }
        let tree = g.mls.export_ratchet_tree();
        // L-2: every leaf is well-formed AND the host credential ids (0xF001) are
        // unique across the whole tree, so a Welcome cannot seat two leaves that
        // collide on one id.
        let mut seen_cids = std::collections::HashSet::new();
        for leaf in tree.leaves() {
            let cid = check_new_leaf(leaf)?;
            if !seen_cids.insert(cid) {
                return Err(CoreError::LeafExtensionViolation);
            }
        }
        Ok(g)
    }
}

fn group_create_config(leaf: Extensions<LeafNode>) -> Result<MlsGroupCreateConfig> {
    Ok(MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        .use_ratchet_tree_extension(true)
        .sender_ratchet_configuration(SenderRatchetConfiguration::new(1000, 2000))
        .max_past_epochs(PAST_EPOCHS)
        .capabilities(nemo_capabilities())
        .with_leaf_node_extensions(leaf)
        .map_err(mls_err)?
        .build())
}

fn nemo_capabilities() -> Capabilities {
    Capabilities::new(
        None,
        Some(&[CIPHERSUITE]),
        Some(&[
            ExtensionType::Unknown(CREDENTIAL_ID_EXT),
            ExtensionType::Unknown(GROUP_SIGNING_EXT),
            ExtensionType::Unknown(IDENTITY_BINDING_EXT),
        ]),
        None,
        Some(&[CredentialType::Basic]),
    )
}

fn leaf_extensions(
    credential_id: [u8; KEY_LEN],
    group_signing_pk: [u8; KEY_LEN],
    identity_binding: [u8; 64],
) -> Result<Extensions<LeafNode>> {
    Extensions::from_vec(vec![
        Extension::Unknown(CREDENTIAL_ID_EXT, UnknownExtension(credential_id.to_vec())),
        Extension::Unknown(
            GROUP_SIGNING_EXT,
            UnknownExtension(group_signing_pk.to_vec()),
        ),
        Extension::Unknown(
            IDENTITY_BINDING_EXT,
            UnknownExtension(identity_binding.to_vec()),
        ),
    ])
    .map_err(mls_err)
}

/// A leaf is valid under the v1 profile iff it has a 32-byte `0xF001` and a
/// `0xF002` equal to its own signature key. Returns the credential id.
fn check_new_leaf(leaf: &LeafNode) -> Result<[u8; KEY_LEN]> {
    let cid = extension_bytes(leaf.extensions(), CREDENTIAL_ID_EXT)
        .ok_or(CoreError::LeafExtensionViolation)?;
    let cid = copy_fixed(&cid).map_err(|_| CoreError::LeafExtensionViolation)?;
    let gsk = extension_bytes(leaf.extensions(), GROUP_SIGNING_EXT)
        .ok_or(CoreError::LeafExtensionViolation)?;
    if gsk.as_slice() != leaf.signature_key().as_slice() {
        return Err(CoreError::LeafExtensionViolation);
    }
    // Credential type and identity shape (02 §7.1).
    let identity = identity_pk_from_credential(leaf.credential())?;
    // H-1: the leaf must prove its long-term identity authorized this per-group
    // signing key (0xF002, which equals the leaf signature key checked above and
    // signs the leaf itself), so no member can seat a leaf under another identity
    // with a signing key it controls.
    let gsk_fixed: [u8; KEY_LEN] =
        copy_fixed(&gsk).map_err(|_| CoreError::LeafExtensionViolation)?;
    verify_identity_binding(&identity, &gsk_fixed, leaf.extensions())?;
    Ok(cid)
}

/// Verify the `0xF003` identity→signing-key binding (H-1): an Ed25519 signature
/// by the leaf's credential identity over its `0xF002` per-group signing key.
fn verify_identity_binding(
    identity_pk: &[u8; KEY_LEN],
    group_signing_pk: &[u8; KEY_LEN],
    exts: &Extensions<LeafNode>,
) -> Result<()> {
    let raw =
        extension_bytes(exts, IDENTITY_BINDING_EXT).ok_or(CoreError::LeafExtensionViolation)?;
    let binding: [u8; 64] = copy_fixed(&raw).map_err(|_| CoreError::LeafExtensionViolation)?;
    let vk = nemo_wire::VerifyingKey::from_bytes(identity_pk)
        .map_err(|_| CoreError::LeafExtensionViolation)?;
    nemo_wire::verify(&vk, LEAF_BINDING_CONTEXT, group_signing_pk, &binding)
        .map_err(|_| CoreError::LeafExtensionViolation)
}

fn validate_key_package(provider: &MlsProvider, bytes: &[u8]) -> Result<KeyPackage> {
    KeyPackageIn::tls_deserialize_exact(bytes)
        .map_err(mls_err)?
        .validate(provider.crypto(), ProtocolVersion::Mls10)
        .map_err(mls_err)
}

fn identity_pk_from_credential(cred: &Credential) -> Result<[u8; KEY_LEN]> {
    let basic = BasicCredential::try_from(cred.clone())
        .map_err(|_| CoreError::Mls("basic credential".into()))?;
    copy_fixed(basic.identity()).map_err(|_| CoreError::Mls("identity must be 32 bytes".into()))
}

fn credential_with_key(identity_pk: [u8; KEY_LEN], signer: &SignatureKeyPair) -> CredentialWithKey {
    let credential = BasicCredential::new(identity_pk.to_vec());
    CredentialWithKey {
        credential: credential.into(),
        signature_key: signer.public().into(),
    }
}

fn new_group_keys(provider: &MlsProvider) -> Result<(SignatureKeyPair, SigningKey)> {
    let group_signing = SigningKey::generate(&mut rand::rng());
    let mls_signer = SignatureKeyPair::from_raw(
        CIPHERSUITE.signature_algorithm(),
        group_signing.to_bytes().to_vec(),
        group_signing.verifying_key().to_bytes().to_vec(),
    );
    mls_signer.store(provider.storage()).map_err(mls_err)?;
    Ok((mls_signer, group_signing))
}

fn random_id() -> [u8; KEY_LEN] {
    let mut id = [0u8; KEY_LEN];
    rand::rng().fill_bytes(&mut id);
    id
}

fn pending_kind_code(kind: Option<PendingKind>) -> u64 {
    match kind {
        None => 0,
        Some(PendingKind::Update) => 1,
        Some(PendingKind::Add) => 2,
        Some(PendingKind::Remove) => 3,
        Some(PendingKind::SigningKeyRotate) => 4,
    }
}

fn pending_kind_from_code(code: u64) -> Option<PendingKind> {
    match code {
        1 => Some(PendingKind::Update),
        2 => Some(PendingKind::Add),
        3 => Some(PendingKind::Remove),
        4 => Some(PendingKind::SigningKeyRotate),
        _ => None,
    }
}

fn serialize_msg(msg: &MlsMessageOut) -> Result<Vec<u8>> {
    msg.tls_serialize_detached().map_err(mls_err)
}

fn decode_mls(bytes: &[u8]) -> Result<MlsMessageIn> {
    if let Ok(m) = MlsMessageIn::tls_deserialize_exact(bytes) {
        return Ok(m);
    }
    let mut cur = bytes;
    MlsMessageIn::tls_deserialize(&mut cur).map_err(mls_err)
}

fn extension_bytes(exts: &Extensions<LeafNode>, ty: u16) -> Option<Vec<u8>> {
    exts.unknown(ty).map(|e| e.0.clone())
}

fn is_reinit(proposal: &QueuedProposal) -> bool {
    matches!(proposal.proposal(), Proposal::ReInit(_))
}

fn is_external_commit(commit: &StagedCommit) -> bool {
    commit.queued_proposals().any(|p| {
        matches!(
            p.proposal(),
            Proposal::ExternalInit(_) | Proposal::ReInit(_)
        )
    })
}

fn staged_remove_count(commit: &StagedCommit) -> usize {
    commit.remove_proposals().count()
}

#[cfg(test)]
mod identity_binding_tests {
    //! Crypto H-1 negative tests. `verify_identity_binding` is what every member
    //! runs on every Add/Update/Welcome leaf (inside `check_new_leaf`, after it
    //! has checked that `0xF002` equals the leaf's own MLS signature key). It must
    //! accept a leaf only when that leaf's long-term identity key signed the
    //! signing key, so no member can seat a leaf under another identity with a
    //! signing key it controls.
    use super::*;

    fn signer() -> SigningKey {
        SigningKey::generate(&mut rand::rng())
    }

    #[test]
    fn genuine_binding_verifies() {
        let identity = signer();
        let gsk_pk = signer().verifying_key().to_bytes();
        let binding = nemo_wire::sign(&identity, LEAF_BINDING_CONTEXT, &gsk_pk).unwrap();
        let exts = leaf_extensions([1u8; KEY_LEN], gsk_pk, binding).unwrap();
        assert!(
            verify_identity_binding(&identity.verifying_key().to_bytes(), &gsk_pk, &exts).is_ok()
        );
    }

    #[test]
    fn binding_from_another_identity_is_rejected() {
        // The forgery: a leaf whose credential claims the victim's identity, but
        // whose binding is signed by the attacker — who lacks the victim's key.
        let victim = signer();
        let attacker = signer();
        let gsk_pk = signer().verifying_key().to_bytes();
        let forged = nemo_wire::sign(&attacker, LEAF_BINDING_CONTEXT, &gsk_pk).unwrap();
        let exts = leaf_extensions([1u8; KEY_LEN], gsk_pk, forged).unwrap();
        assert!(matches!(
            verify_identity_binding(&victim.verifying_key().to_bytes(), &gsk_pk, &exts),
            Err(CoreError::LeafExtensionViolation)
        ));
    }

    #[test]
    fn missing_binding_is_rejected() {
        let identity = signer();
        let gsk_pk = signer().verifying_key().to_bytes();
        // A leaf carrying the credential id and signing key but no `0xF003`.
        let exts = Extensions::from_vec(vec![
            Extension::Unknown(CREDENTIAL_ID_EXT, UnknownExtension([1u8; KEY_LEN].to_vec())),
            Extension::Unknown(GROUP_SIGNING_EXT, UnknownExtension(gsk_pk.to_vec())),
        ])
        .unwrap();
        assert!(matches!(
            verify_identity_binding(&identity.verifying_key().to_bytes(), &gsk_pk, &exts),
            Err(CoreError::LeafExtensionViolation)
        ));
    }

    #[test]
    fn binding_over_a_different_signing_key_is_rejected() {
        // A real signature by the identity, but over some other signing key, so
        // it does not license the key this leaf actually carries (0xF002).
        let identity = signer();
        let leaf_gsk_pk = signer().verifying_key().to_bytes();
        let other_gsk_pk = signer().verifying_key().to_bytes();
        let binding = nemo_wire::sign(&identity, LEAF_BINDING_CONTEXT, &other_gsk_pk).unwrap();
        let exts = leaf_extensions([1u8; KEY_LEN], leaf_gsk_pk, binding).unwrap();
        assert!(matches!(
            verify_identity_binding(&identity.verifying_key().to_bytes(), &leaf_gsk_pk, &exts),
            Err(CoreError::LeafExtensionViolation)
        ));
    }
}

#[cfg(test)]
mod commit_dedup_tests {
    //! A1: one commit must not seat two leaves sharing a host credential id
    //! (0xF001), even though each leaf is individually well-formed. Honest
    //! `admit` only ever adds one member per commit (`from_ref`), so this models
    //! a malicious member hand-crafting a two-Add commit straight through
    //! OpenMLS to brick every future joiner's whole-tree uniqueness check.
    use super::*;
    use crate::identity::Installation;

    #[test]
    fn commit_with_two_same_cid_adds_is_rejected() {
        let (alice, _) = Installation::create().unwrap();
        let (bob, _) = Installation::create().unwrap();
        let (cara, _) = Installation::create().unwrap();
        let (dave, _) = Installation::create().unwrap();

        // Live two-member group (alice + bob).
        let mut alice_group = alice.create_group().unwrap();
        let bob_cid = [0x01u8; KEY_LEN];
        let bob_pending = bob.prepare_join(bob_cid).unwrap();
        let (commit, welcome) = alice_group
            .admit(alice.mls_provider(), &bob_pending.key_package, bob_cid)
            .unwrap();
        alice_group
            .apply_handshake(alice.mls_provider(), &commit)
            .unwrap();
        let mut bob_group = bob_pending.join(bob.mls_provider(), &welcome).unwrap();

        // Two key packages colliding on one 0xF001 cid but with distinct
        // identities and signing keys (each carrying its own valid 0xF003
        // binding, so `check_new_leaf` passes for both individually).
        let shared_cid = [0x42u8; KEY_LEN];
        let cara_kp = validate_key_package(
            alice.mls_provider(),
            &cara.prepare_join(shared_cid).unwrap().key_package,
        )
        .unwrap();
        let dave_kp = validate_key_package(
            alice.mls_provider(),
            &dave.prepare_join(shared_cid).unwrap().key_package,
        )
        .unwrap();

        // Alice, acting maliciously, seats both in ONE commit. OpenMLS permits
        // it (their signature/encryption keys differ); only nemo's credential-id
        // check should catch the collision.
        let (poison, _welcome, _info) = alice_group
            .mls
            .add_members(
                alice.mls_provider(),
                &alice_group.mls_signer,
                &[cara_kp, dave_kp],
            )
            .unwrap();
        let poison_bytes = serialize_msg(&poison).unwrap();

        // An honest member must reject it rather than seat two leaves under one
        // cid and permanently lock out all future joins.
        let err = bob_group
            .apply_handshake(bob.mls_provider(), &poison_bytes)
            .unwrap_err();
        assert!(matches!(err, CoreError::LeafExtensionViolation));
    }
}
