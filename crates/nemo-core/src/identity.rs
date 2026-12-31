//! One installation is one Ed25519 identity (ADR-0003). Revocation secret is not stored.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bip39::Mnemonic;
use libsignal_protocol::{
    kem, message_decrypt, message_encrypt, process_prekey_bundle, CiphertextMessage,
    GenericSignedPreKey, IdentityKey, IdentityKeyPair, IdentityKeyStore, KeyPair, KyberPreKeyId,
    KyberPreKeyRecord, KyberPreKeyStore, PreKeyId, PreKeyRecord, PreKeySignalMessage, PreKeyStore,
    ProtocolAddress, SignalMessage, SignedPreKeyId, SignedPreKeyRecord, SignedPreKeyStore,
    Timestamp,
};
use nemo_wire::card::{ContactCard, HomeServerBinding};
use nemo_wire::cbor::{self, Value};
use nemo_wire::envelope::{InnerEnvelope, MessageType, OuterEnvelope, TtlBucket};
use nemo_wire::ids::{self, IdentityId, KEY_LEN};
use nemo_wire::prekey::SignedPrekey;
use nemo_wire::revocation::RevocationStatement;
use nemo_wire::InviteeProof;
use nemo_wire::{fingerprint, identity_id, MailboxOwnerAuth, SigningKey, VerifyingKey};
use rand::Rng;
use rand09::TryRngCore;

use crate::bundle;
use crate::discovery::{resolve_contact, Discovery};
use crate::error::{CoreError, Result};
use crate::mailbox;
use crate::store::SignalStore;
use openmls_rust_crypto::OpenMlsRustCrypto;

pub const PREKEY_STOCK_TARGET: usize = 100;
pub const PREKEY_RESTOCK_BELOW: usize = 25;
/// libsignal signed prekey lifetime before a fresh one is minted.
pub const SIGNED_PREKEY_ROTATE_SECS: u64 = 48 * 3600;
const DEVICE_NAME_HEX_LEN: usize = KEY_LEN * 2;

/// Shown once at identity creation. Never written to the vault.
#[derive(Clone, Debug)]
pub struct RevocationExport {
    pub mnemonic: String,
    pub public_key: [u8; KEY_LEN],
}

pub struct Installation {
    identity: SigningKey,
    revocation_public_key: [u8; KEY_LEN],
    address: ProtocolAddress,
    store: SignalStore,
    next_pre_key_id: u32,
    next_kyber_id: u32,
    signed_pre_key_id: SignedPreKeyId,
    /// Unix seconds when the current signed prekey was minted.
    signed_pre_key_at: u64,
    binding_seq: u64,
    /// One-time prekeys the current home is not known to hold: published to a
    /// previous home, or the upload was never confirmed. The keys stay, because
    /// someone may still use one, but they do not count as stock.
    unlisted_prekeys: HashSet<u32>,
    pub(crate) mls_provider: OpenMlsRustCrypto,
    /// Crash-safety guard (not serialized). `dr_dirty` bumps on every Double
    /// Ratchet advance; `mark_persisted` sets `dr_persisted` to it after the
    /// vault write. A 1:1 post while `dr_dirty != dr_persisted` means ciphertext
    /// is leaving before its ratchet step is durable — a crash there would roll
    /// the ratchet back and reuse a message key.
    dr_dirty: AtomicU64,
    dr_persisted: AtomicU64,
    /// Set the first time `mark_persisted` runs, i.e. once a persistence layer
    /// (the FFI vault) is driving this installation. The 1:1 post tripwire only
    /// fires while this is set, so a core-only or genuinely vault-less
    /// installation — which never calls `mark_persisted` and has no durable
    /// state to roll back — does not false-positive it.
    dr_persist_tracked: AtomicBool,
}

impl Installation {
    pub fn create() -> Result<(Self, RevocationExport)> {
        let identity = SigningKey::generate(&mut rand::rng());
        let revocation = SigningKey::generate(&mut rand::rng());
        let mnemonic = Mnemonic::from_entropy(&revocation.to_bytes())
            .map_err(|_| CoreError::Mnemonic)?
            .to_string();
        let export = RevocationExport {
            mnemonic,
            public_key: revocation.verifying_key().to_bytes(),
        };

        let mut rng = rand09::rngs::OsRng.unwrap_err();
        let libsignal_id = IdentityKeyPair::generate(&mut rng);
        let mut rid = [0u8; 4];
        rand::rng().fill_bytes(&mut rid);
        let registration_id = u32::from_le_bytes(rid).max(1);
        let id = identity_id(&identity.verifying_key().to_bytes());
        let address = ProtocolAddress::new(hex_bytes(&id), bundle::device_id());
        let store = SignalStore::new(libsignal_id, registration_id);

        let mut installation = Self {
            identity,
            revocation_public_key: export.public_key,
            address,
            store,
            next_pre_key_id: 1,
            next_kyber_id: 1,
            signed_pre_key_id: SignedPreKeyId::from(1u32),
            signed_pre_key_at: 0,
            binding_seq: 0,
            unlisted_prekeys: HashSet::new(),
            mls_provider: OpenMlsRustCrypto::default(),
            dr_dirty: AtomicU64::new(0),
            dr_persisted: AtomicU64::new(0),
            dr_persist_tracked: AtomicBool::new(false),
        };
        installation.rotate_signed_prekey()?;
        Ok((installation, export))
    }

    /// Mint a new signed prekey if the current one is older than
    /// [`SIGNED_PREKEY_ROTATE_SECS`]. Old records stay so in-flight PQXDH
    /// handshakes still complete. Returns true if rotated.
    pub fn maybe_rotate_signed_prekey(&mut self, now_unix: u64) -> Result<bool> {
        if now_unix.saturating_sub(self.signed_pre_key_at) < SIGNED_PREKEY_ROTATE_SECS {
            return Ok(false);
        }
        self.signed_pre_key_id = SignedPreKeyId::from(u32::from(self.signed_pre_key_id).saturating_add(1));
        self.rotate_signed_prekey()?;
        Ok(true)
    }

    /// Serialized libsignal `IdentityKey` of this installation (33 bytes).
    pub fn session_identity_key(&self) -> Result<Vec<u8>> {
        Ok(ready(self.store.get_identity_key_pair())?
            .identity_key()
            .serialize()
            .to_vec())
    }

    /// Remote libsignal `IdentityKey` pinned for `peer`'s session, if any.
    pub fn peer_session_identity_key(&self, peer: &IdentityId) -> Option<Vec<u8>> {
        ready(self.store.get_identity(&address_for(peer)))
            .ok()
            .flatten()
            .map(|k| k.serialize().to_vec())
    }

    /// Build the signed self-introduction sent inside a 1:1 session (README
    /// §20). Binds this identity to the session key and the offered capability.
    pub fn sign_capability_intro(
        &self,
        recipient: IdentityId,
        contact_capability: [u8; KEY_LEN],
        dest_hpke: [u8; KEY_LEN],
    ) -> Result<crate::CapabilityIntro> {
        let mut intro = crate::CapabilityIntro {
            identity_id: self.identity_id(),
            identity_public_key: self.identity_public_key(),
            revocation_public_key: self.revocation_public_key,
            dest_hpke,
            binding_seq: self.binding_seq,
            session_key: self.session_identity_key()?,
            recipient,
            signature: [0; 64],
            home_host: None,
        };
        intro.signature = nemo_wire::sign::sign(
            &self.identity,
            nemo_wire::sign::CAPABILITY_INTRO,
            &intro.signed_payload(&contact_capability),
        )?;
        Ok(intro)
    }

    /// Verify an intro that arrived on `session_peer`'s Double Ratchet
    /// session: signature under the claimed identity, addressed to us, and
    /// naming exactly the libsignal key that session is pinned to.
    pub fn verify_capability_intro(
        &self,
        session_peer: &IdentityId,
        contact_capability: &[u8; KEY_LEN],
        intro: &crate::CapabilityIntro,
    ) -> Result<()> {
        intro.verify(contact_capability, &self.identity_id())?;
        match self.peer_session_identity_key(session_peer) {
            Some(k) if k == intro.session_key => Ok(()),
            _ => Err(CoreError::BadIntro),
        }
    }

    pub fn identity_public_key(&self) -> [u8; KEY_LEN] {
        self.identity.verifying_key().to_bytes()
    }

    pub fn identity_id(&self) -> IdentityId {
        identity_id(&self.identity_public_key())
    }

    pub fn binding_seq(&self) -> u64 {
        self.binding_seq
    }

    pub(crate) fn set_binding_seq(&mut self, seq: u64) {
        self.binding_seq = seq;
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.identity_id(), &self.revocation_public_key)
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        self.identity.verifying_key()
    }

    pub fn revocation_public_key(&self) -> [u8; KEY_LEN] {
        self.revocation_public_key
    }

    pub fn sign_invitee_proof(
        &self,
        group_id: [u8; KEY_LEN],
        pending_id: [u8; KEY_LEN],
    ) -> Result<InviteeProof> {
        Ok(InviteeProof::sign(&self.identity, group_id, pending_id)?)
    }

    /// Sign the group-leaf identity binding (`0xF003`, H-1): the long-term
    /// identity key over a group member's per-group signing key, proving to every
    /// member that this identity authorized that signing key.
    pub fn sign_leaf_binding(&self, group_signing_pk: &[u8; KEY_LEN]) -> Result<[u8; 64]> {
        Ok(nemo_wire::sign(
            &self.identity,
            crate::group::LEAF_BINDING_CONTEXT,
            group_signing_pk,
        )?)
    }

    pub fn mailbox_owner_auth(
        &self,
        cursor: u64,
        limit: u64,
        now_unix: u64,
        scope: nemo_wire::AuthScope,
    ) -> Result<MailboxOwnerAuth> {
        Ok(MailboxOwnerAuth::sign(
            &self.identity,
            self.identity_id().to_vec(),
            cursor,
            limit,
            now_unix,
            scope,
        )?)
    }

    /// Unused one-time prekeys the current home can hand out.
    pub fn unused_one_time_prekeys(&self) -> usize {
        self.store
            .all_pre_key_ids()
            .filter(|id| !self.unlisted_prekeys.contains(&u32::from(**id)))
            .count()
    }

    /// The current home confirmed it stores this prekey.
    pub(crate) fn prekey_listed(&mut self, prekey_id: u32) {
        self.unlisted_prekeys.remove(&prekey_id);
    }

    /// A new home starts with no prekeys, whatever the previous one held.
    pub(crate) fn unlist_prekeys(&mut self) {
        self.unlisted_prekeys = self.store.all_pre_key_ids().map(|id| u32::from(*id)).collect();
    }

    pub fn needs_restock(&self) -> bool {
        self.unused_one_time_prekeys() < PREKEY_RESTOCK_BELOW
    }

    /// Mint a discovery blob. Always includes a one-time EC prekey and a one-time Kyber prekey.
    /// Counts as stock only after [`Self::prekey_listed`].
    pub fn mint_prekey(&mut self) -> Result<SignedPrekey> {
        let mut rng = rand09::rngs::OsRng.unwrap_err();
        let otpk_id = PreKeyId::from(self.next_pre_key_id);
        self.next_pre_key_id = self.next_pre_key_id.saturating_add(1);
        let otpk = KeyPair::generate(&mut rng);
        ready(
            self.store
                .save_pre_key(otpk_id, &PreKeyRecord::new(otpk_id, &otpk)),
        )?;
        self.unlisted_prekeys.insert(u32::from(otpk_id));

        let kyber_id = KyberPreKeyId::from(self.next_kyber_id);
        self.next_kyber_id = self.next_kyber_id.saturating_add(1);
        let identity_pair = ready(self.store.get_identity_key_pair())?;
        let kyber = KyberPreKeyRecord::generate(
            kem::KeyType::Kyber1024,
            kyber_id,
            identity_pair.private_key(),
        )?;
        ready(self.store.save_kyber_pre_key(kyber_id, &kyber))?;

        let signed = ready(self.store.get_signed_pre_key(self.signed_pre_key_id))?;
        let bundle = libsignal_protocol::PreKeyBundle::new(
            ready(self.store.get_local_registration_id())?,
            bundle::device_id(),
            Some((otpk_id, otpk.public_key)),
            signed.id()?,
            signed.public_key()?,
            signed.signature()?,
            kyber.id()?,
            kyber.public_key()?,
            kyber.signature()?,
            *identity_pair.identity_key(),
        )?;
        let opaque = bundle::encode(&bundle)?;
        Ok(SignedPrekey::sign(
            &self.identity,
            u32::from(otpk_id) as u64,
            opaque,
        )?)
    }

    pub fn restock(&mut self) -> Result<Vec<SignedPrekey>> {
        let mut out = Vec::new();
        while self.store.all_pre_key_ids().count() < PREKEY_STOCK_TARGET {
            out.push(self.mint_prekey()?);
        }
        Ok(out)
    }

    /// Each share mints a new share token (ADR-0007).
    pub fn mint_card(
        &mut self,
        server_hpke_public_key: [u8; KEY_LEN],
        host: &str,
        expires_at: u64,
    ) -> Result<ContactCard> {
        let mut share_token = [0u8; KEY_LEN];
        rand::rng().fill_bytes(&mut share_token);
        self.binding_seq += 1;
        self.card_with_share(server_hpke_public_key, host, expires_at, share_token)
    }

    /// Card for an already-minted share token, signed with the current binding seq.
    pub fn card_with_share(
        &self,
        server_hpke_public_key: [u8; KEY_LEN],
        host: &str,
        expires_at: u64,
        share_token: [u8; KEY_LEN],
    ) -> Result<ContactCard> {
        let binding = HomeServerBinding::sign(
            &self.identity,
            HomeServerBinding {
                server_id: ids::server_id(&server_hpke_public_key),
                server_hpke_public_key,
                host: host.to_owned(),
                seq: self.binding_seq,
                expires_at,
                signature: [0; 64],
            },
        )?;
        Ok(ContactCard::signed(
            &self.identity,
            self.identity_public_key(),
            self.revocation_public_key,
            share_token,
            binding,
        )?)
    }

    /// First contact: resolve the current binding via discovery, then start.
    pub async fn start_session_from_discovery(
        &mut self,
        card: &ContactCard,
        discovery: &Discovery,
        prekey: &SignedPrekey,
        now_unix: u64,
    ) -> Result<()> {
        resolve_contact(card, discovery, now_unix)?;
        self.start_session(card, prekey, now_unix).await
    }

    /// Start a 1:1 after verifying the contact card and the signed prekey blob.
    /// Refuses a bundle with no one-time prekey.
    pub async fn start_session(
        &mut self,
        card: &ContactCard,
        prekey: &SignedPrekey,
        now_unix: u64,
    ) -> Result<()> {
        card.verify(now_unix)?;
        prekey.verify(&card_verifying_key(card)?)?;
        if prekey.identity_public_key != card.identity_public_key {
            return Err(CoreError::IdentityMismatch);
        }
        let bundle = bundle::decode(&prekey.libsignal_prekey)?;
        if bundle.pre_key_id()?.is_none() || bundle.pre_key_public()?.is_none() {
            return Err(CoreError::EmptyPrekeyStock);
        }
        let remote = address_for(&card.identity_id());
        let their_ls = *bundle.identity_key()?;
        if let Some(known) = self.store.get_identity(&remote).await? {
            if known != their_ls {
                return Err(CoreError::IdentityMismatch);
            }
        }
        let mut rng = rand09::rngs::OsRng.unwrap_err();
        process_prekey_bundle(
            &remote,
            &self.address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            &bundle,
            SystemTime::now(),
            &mut rng,
        )
        .await?;
        Ok(())
    }

    pub async fn encrypt(&mut self, peer: &IdentityId, plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut rng = rand09::rngs::OsRng.unwrap_err();
        let remote = address_for(peer);
        let msg = message_encrypt(
            plaintext,
            &remote,
            &self.address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            SystemTime::now(),
            &mut rng,
        )
        .await?;
        // Ratchet advanced: mark 1:1 state dirty until the next vault write.
        self.dr_dirty.fetch_add(1, Ordering::Relaxed);
        Ok(msg.serialize().to_vec())
    }

    /// Double Ratchet ciphertext, then a sealed-sender mailbox envelope to the
    /// peer's home server. No sender field.
    pub async fn encrypt_to_mailbox(
        &mut self,
        peer: &IdentityId,
        dest_hpke_public: &[u8; KEY_LEN],
        delivery_capability: [u8; KEY_LEN],
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
    ) -> Result<OuterEnvelope> {
        let body = self.encrypt(peer, plaintext).await?;
        mailbox::wrap(
            dest_hpke_public,
            delivery_capability,
            ttl_bucket,
            MessageType::DoubleRatchet,
            body,
        )
    }

    /// 1:1 attachment: DR wrapping file ciphertext, padded to an A* bucket.
    pub async fn encrypt_attachment_to_mailbox(
        &mut self,
        peer: &IdentityId,
        dest_hpke_public: &[u8; KEY_LEN],
        delivery_capability: [u8; KEY_LEN],
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
    ) -> Result<OuterEnvelope> {
        let body = self.encrypt(peer, plaintext).await?;
        mailbox::wrap(
            dest_hpke_public,
            delivery_capability,
            ttl_bucket,
            MessageType::AttachmentDr,
            body,
        )
    }

    pub async fn decrypt_from_mailbox(
        &mut self,
        peer: &IdentityId,
        inner: &InnerEnvelope,
    ) -> Result<Vec<u8>> {
        let body = mailbox::expect_ratchet(inner)?;
        self.decrypt(peer, &parse_padded_dr(body)?).await
    }

    /// Open a sealed-sender 1:1 row. PreKey messages are decrypted once (the
    /// one-time prekey must not be tried under the wrong address).
    pub async fn decrypt_incoming(
        &mut self,
        inner: &InnerEnvelope,
        extra_peers: &[IdentityId],
    ) -> Result<(IdentityId, Vec<u8>)> {
        let body = mailbox::expect_ratchet(inner)?;
        let ctext = parse_padded_dr(body)?;
        let mut peers: Vec<IdentityId> = extra_peers.to_vec();
        for name in self.store.peer_address_names() {
            if let Ok(id) = ids::parse_identity_id(&name) {
                peers.push(id);
            }
        }
        peers.sort();
        peers.dedup();

        if let Ok(pksm) = PreKeySignalMessage::try_from(ctext.as_slice()) {
            let ls = pksm.identity_key();
            for peer in &peers {
                if identity_matches(&self.store, peer, ls).await {
                    let pt = self.decrypt(peer, &ctext).await?;
                    return Ok((*peer, pt));
                }
            }
            let peer = provisional_peer_id(ls);
            let pt = self.decrypt(&peer, &ctext).await?;
            return Ok((peer, pt));
        }

        let mut last = CoreError::UnknownContact;
        for peer in &peers {
            match self.decrypt(peer, &ctext).await {
                Ok(pt) => return Ok((*peer, pt)),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    pub async fn decrypt(&mut self, peer: &IdentityId, ciphertext: &[u8]) -> Result<Vec<u8>> {
        let mut rng = rand09::rngs::OsRng.unwrap_err();
        let remote = address_for(peer);
        let msg = parse_ciphertext(ciphertext)?;
        Ok(message_decrypt(
            &msg,
            &remote,
            &self.address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            &mut self.store.pre_key_store,
            &self.store.signed_pre_key_store,
            &mut self.store.kyber_pre_key_store,
            &mut rng,
        )
        .await?)
    }

    fn rotate_signed_prekey(&mut self) -> Result<()> {
        let mut rng = rand09::rngs::OsRng.unwrap_err();
        let identity = ready(self.store.get_identity_key_pair())?;
        let kp = KeyPair::generate(&mut rng);
        let signature = identity
            .private_key()
            .calculate_signature(&kp.public_key.serialize(), &mut rng)
            .map_err(|_| CoreError::BadKey)?
            .into_vec();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_millis();
        let record = SignedPreKeyRecord::new(
            self.signed_pre_key_id,
            Timestamp::from_epoch_millis(now as u64),
            &kp,
            &signature,
        );
        ready(
            self.store
                .save_signed_pre_key(self.signed_pre_key_id, &record),
        )?;
        self.signed_pre_key_at = (now / 1000) as u64;
        Ok(())
    }

    pub fn encode_snapshot(&self) -> Result<Vec<u8>> {
        // Used prekeys leave the store; drop their ids here so the set stays small.
        let mut unlisted: Vec<u32> = self
            .store
            .all_pre_key_ids()
            .map(|id| u32::from(*id))
            .filter(|id| self.unlisted_prekeys.contains(id))
            .collect();
        unlisted.sort_unstable();
        let unlisted = unlisted.into_iter().map(|id| Value::Uint(id.into())).collect();
        Ok(cbor::encode(&Value::Map(vec![
            (0, Value::Uint(1)),
            (1, Value::Bytes(self.identity.to_bytes().to_vec())),
            (2, Value::Bytes(self.revocation_public_key.to_vec())),
            (3, Value::Bytes(self.store.encode()?)),
            (4, Value::Uint(self.next_pre_key_id as u64)),
            (5, Value::Uint(self.next_kyber_id as u64)),
            (6, Value::Uint(u32::from(self.signed_pre_key_id) as u64)),
            (7, Value::Uint(self.binding_seq)),
            (8, Value::Uint(self.signed_pre_key_at)),
            (9, Value::Array(unlisted)),
        ])))
    }

    pub fn decode_snapshot(bytes: &[u8]) -> Result<Self> {
        let Value::Map(m) = cbor::decode(bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if version != 1 {
            return Err(CoreError::VaultCorrupt);
        }
        let sk = cbor::expect_bytes(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if sk.len() != KEY_LEN {
            return Err(CoreError::VaultCorrupt);
        }
        let mut seed = [0u8; KEY_LEN];
        seed.copy_from_slice(sk);
        let identity = SigningKey::from_bytes(&seed);
        let rev = cbor::expect_bytes(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if rev.len() != KEY_LEN {
            return Err(CoreError::VaultCorrupt);
        }
        let mut revocation_public_key = [0u8; KEY_LEN];
        revocation_public_key.copy_from_slice(rev);
        let store_bytes =
            cbor::expect_bytes(cbor::map_get(&m, 3).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?;
        let store = SignalStore::decode(store_bytes)?;
        let next_pre_key_id =
            cbor::expect_uint(cbor::map_get(&m, 4).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)? as u32;
        let next_kyber_id =
            cbor::expect_uint(cbor::map_get(&m, 5).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)? as u32;
        let signed_pre_key_id = SignedPreKeyId::from(
            cbor::expect_uint(cbor::map_get(&m, 6).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)? as u32,
        );
        let binding_seq =
            cbor::expect_uint(cbor::map_get(&m, 7).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?;
        // Older snapshots have no field 8: treat the signed prekey as due.
        let signed_pre_key_at = match cbor::map_get_opt(&m, 8) {
            Some(v) => cbor::expect_uint(v).map_err(|_| CoreError::VaultCorrupt)?,
            None => 0,
        };
        // Snapshots without field 9 counted prekeys the home may not have.
        // Treating them all as unlisted publishes one fresh batch.
        let unlisted_prekeys = match cbor::map_get_opt(&m, 9) {
            Some(v) => cbor::expect_array(v)
                .map_err(|_| CoreError::VaultCorrupt)?
                .iter()
                .map(|id| cbor::expect_uint(id).map(|id| id as u32))
                .collect::<std::result::Result<_, _>>()
                .map_err(|_| CoreError::VaultCorrupt)?,
            None => store.all_pre_key_ids().map(|id| u32::from(*id)).collect(),
        };
        let id = identity_id(&identity.verifying_key().to_bytes());
        let address = ProtocolAddress::new(hex_bytes(&id), bundle::device_id());
        Ok(Self {
            identity,
            revocation_public_key,
            address,
            store,
            next_pre_key_id,
            next_kyber_id,
            signed_pre_key_id,
            signed_pre_key_at,
            binding_seq,
            unlisted_prekeys,
            mls_provider: OpenMlsRustCrypto::default(),
            dr_dirty: AtomicU64::new(0),
            dr_persisted: AtomicU64::new(0),
            dr_persist_tracked: AtomicBool::new(false),
        })
    }
}

fn ready<T>(fut: impl std::future::Future<Output = T>) -> T {
    futures::executor::block_on(fut)
}

pub fn revocation_from_mnemonic(
    mnemonic: &str,
    identity_id: IdentityId,
    coarse_timestamp: u64,
) -> Result<RevocationStatement> {
    let m = Mnemonic::parse_normalized(mnemonic).map_err(|_| CoreError::Mnemonic)?;
    let entropy = m.to_entropy();
    if entropy.len() != KEY_LEN {
        return Err(CoreError::Mnemonic);
    }
    let mut seed = [0u8; KEY_LEN];
    seed.copy_from_slice(&entropy);
    let sk = SigningKey::from_bytes(&seed);
    Ok(RevocationStatement::sign(
        &sk,
        identity_id,
        coarse_timestamp,
    )?)
}

fn card_verifying_key(card: &ContactCard) -> Result<VerifyingKey> {
    VerifyingKey::from_bytes(&card.identity_public_key)
        .map_err(|_| CoreError::Wire(nemo_wire::WireError::Signature))
}

async fn identity_matches(
    store: &crate::store::SignalStore,
    peer: &IdentityId,
    ls: &IdentityKey,
) -> bool {
    match store.get_identity(&address_for(peer)).await {
        Ok(Some(known)) => known == *ls,
        _ => false,
    }
}

fn provisional_peer_id(ls: &IdentityKey) -> IdentityId {
    ids::sha256(ls.serialize().as_ref())
}

fn address_for(id: &IdentityId) -> ProtocolAddress {
    ProtocolAddress::new(hex_bytes(id), bundle::device_id())
}

impl Installation {
    /// Move Double Ratchet state from a provisional peer id to the real identity.
    pub fn rematerialize_peer(&mut self, from: &IdentityId, to: &IdentityId) {
        if from == to {
            return;
        }
        self.store
            .rematerialize_peer(&address_for(from), &address_for(to));
    }

    /// True when the Double Ratchet has advanced since the last vault write.
    /// Posting 1:1 ciphertext while this holds risks message-key reuse on crash.
    pub fn ratchet_unpersisted(&self) -> bool {
        self.dr_dirty.load(Ordering::Relaxed) != self.dr_persisted.load(Ordering::Relaxed)
    }

    /// True once a persistence layer has taken charge of this installation
    /// (`mark_persisted` has run at least once). The post tripwire is gated on
    /// this so core-only / vault-less installations never trip it.
    pub fn persist_tracked(&self) -> bool {
        self.dr_persist_tracked.load(Ordering::Relaxed)
    }

    /// Mark the 1:1 ratchet state durable (call right after the vault write).
    pub fn mark_persisted(&self) {
        self.dr_persist_tracked.store(true, Ordering::Relaxed);
        self.dr_persisted
            .store(self.dr_dirty.load(Ordering::Relaxed), Ordering::Relaxed);
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(DEVICE_NAME_HEX_LEN);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn parse_ciphertext(bytes: &[u8]) -> Result<CiphertextMessage> {
    if let Ok(m) = PreKeySignalMessage::try_from(bytes) {
        return Ok(CiphertextMessage::PreKeySignalMessage(m));
    }
    if let Ok(m) = SignalMessage::try_from(bytes) {
        return Ok(CiphertextMessage::SignalMessage(m));
    }
    Err(CoreError::BadCiphertext)
}

/// Inner padding is zeros. libsignal messages are length-delimited from the start;
/// extra trailing zeros are not part of the packet.
fn parse_padded_dr(body: &[u8]) -> Result<Vec<u8>> {
    if parse_ciphertext(body).is_ok() {
        return Ok(body.to_vec());
    }
    let last = body
        .iter()
        .rposition(|&b| b != 0)
        .map(|i| i + 1)
        .unwrap_or(0);
    for end in last..=body.len() {
        if parse_ciphertext(&body[..end]).is_ok() {
            return Ok(body[..end].to_vec());
        }
    }
    Err(CoreError::BadCiphertext)
}
