//! Group stream host. Does not parse MLS commits. No HTTP.

use std::collections::{HashMap, HashSet};

use nemo_wire::envelope::{MessageType, OuterEnvelope, TtlBucket};
use nemo_wire::hpke::seal_to_server;
use nemo_wire::ids::{self, KEY_LEN};
use nemo_wire::{
    AttachmentReserve, GroupAdmit, GroupInvite, RemoveBundle, RevocationStatement,
    SigningKeyReplace, VerifyingKey,
};
use subtle::ConstantTimeEq;

use crate::error::{Result, ServerError};
use crate::home::random_token;

/// Past this, or past [`STREAM_MAX_AGE_SECS`], the oldest rows go (ADR-0031).
pub const STREAM_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Live group file blobs (reserved or uploaded, unexpired). Distinct from the stream cap.
pub const FILE_BUDGET_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const STREAM_MAX_AGE_SECS: u64 = 30 * 24 * 3600;
/// Groups one mailbox may create on this host.
pub const GROUPS_PER_OWNER: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupId(pub [u8; KEY_LEN]);

#[derive(Clone, Debug)]
pub struct FanoutTarget {
    pub delivery_capability: [u8; KEY_LEN],
    pub home_hpke_public: [u8; KEY_LEN],
}

#[derive(Clone, Debug)]
pub struct MemberCred {
    pub credential_id: [u8; KEY_LEN],
    pub credential_secret: [u8; KEY_LEN],
}

#[derive(Clone, Debug)]
pub struct CreatedGroup {
    pub group_id: GroupId,
    pub cred: MemberCred,
}

#[derive(Clone, Debug)]
pub struct PendingJoin {
    pub pending_id: [u8; KEY_LEN],
    pub cred: MemberCred,
    pub invitee_binding: Option<[u8; KEY_LEN]>,
    pub salt: Option<[u8; KEY_LEN]>,
}

#[derive(Clone, Debug)]
pub struct PendingLookup {
    pub credential_id: [u8; KEY_LEN],
    pub invitee_binding: Option<[u8; KEY_LEN]>,
    pub salt: Option<[u8; KEY_LEN]>,
}

#[derive(Clone, Debug)]
pub struct StreamAppend {
    pub seq: u64,
    /// One copy per member, with the credential it is for.
    pub outers: Vec<([u8; KEY_LEN], OuterEnvelope)>,
}

pub(crate) struct CredRecord {
    pub secret: [u8; KEY_LEN],
    pub live: bool,
    pub signing_pk: Option<[u8; KEY_LEN]>,
    pub fanout: Option<FanoutTarget>,
}

pub(crate) struct StoredInvite {
    pub expires_at: u64,
    pub invitee_binding: Option<[u8; KEY_LEN]>,
    pub salt: Option<[u8; KEY_LEN]>,
}

pub(crate) struct PendingRecord {
    pub cred: MemberCred,
    pub expires_at: u64,
    pub invitee_binding: Option<[u8; KEY_LEN]>,
    pub salt: Option<[u8; KEY_LEN]>,
}

pub(crate) struct FileSlot {
    pub group_id: GroupId,
    pub owner: [u8; KEY_LEN],
    pub size: usize,
    pub expires_at: u64,
    pub bytes: Option<Vec<u8>>,
}

pub(crate) struct StreamRow {
    pub seq: u64,
    pub type_: MessageType,
    pub body: Vec<u8>,
    pub received_at: u64,
}

pub(crate) struct GroupState {
    pub next_seq: u64,
    pub creds: HashMap<[u8; KEY_LEN], CredRecord>,
    pub invites: HashMap<[u8; KEY_LEN], StoredInvite>,
    pub pending: HashMap<[u8; KEY_LEN], PendingRecord>,
    pub bytes: u64,
    pub stream: Vec<StreamRow>,
    pub creator: Option<[u8; KEY_LEN]>,
}

pub struct GroupHost {
    pub now: u64,
    pub(crate) groups: HashMap<GroupId, GroupState>,
    pub(crate) files: HashMap<[u8; KEY_LEN], FileSlot>,
    pub file_budget: u64,
    pub stream_budget: u64,
    /// Incremental-persistence journal, drained by `pg::persist`. See `HomeDirty`.
    pub(crate) dirty: GroupDirty,
}

/// What changed in [`GroupHost`] since the last successful [`crate::pg::persist`].
#[derive(Default)]
pub(crate) struct GroupDirty {
    /// Upsert the `groups` row (`next_seq`, `bytes`).
    pub groups: HashSet<GroupId>,
    /// Upsert these member credentials by `(group_id, credential_id)`.
    pub creds: HashSet<(GroupId, [u8; KEY_LEN])>,
    /// Rewrite these groups' `group_invites` sets.
    pub invites: HashSet<GroupId>,
    /// Rewrite these groups' `group_pending` sets.
    pub pending: HashSet<GroupId>,
    /// `INSERT` these stream rows `(group_id, seq)`.
    pub stream_new: Vec<(GroupId, u64)>,
    /// `DELETE` stream rows with `seq <= upto` (retention).
    pub stream_dropped: HashMap<GroupId, u64>,
    /// Upsert these file slots by fetch token.
    pub files: HashSet<[u8; KEY_LEN]>,
    /// `DELETE` these file slots (expired).
    pub files_dropped: HashSet<[u8; KEY_LEN]>,
}

impl GroupDirty {
    pub fn is_clean(&self) -> bool {
        self.groups.is_empty()
            && self.creds.is_empty()
            && self.invites.is_empty()
            && self.pending.is_empty()
            && self.stream_new.is_empty()
            && self.stream_dropped.is_empty()
            && self.files.is_empty()
            && self.files_dropped.is_empty()
    }

    /// Merge a previously drained journal back after a failed persist.
    pub fn absorb(&mut self, other: Self) {
        self.groups.extend(other.groups);
        self.creds.extend(other.creds);
        self.invites.extend(other.invites);
        self.pending.extend(other.pending);
        self.stream_new.extend(other.stream_new);
        for (gid, upto) in other.stream_dropped {
            self.drop_stream(gid, upto);
        }
        self.files.extend(other.files);
        self.files_dropped.extend(other.files_dropped);
    }

    fn drop_stream(&mut self, gid: GroupId, upto: u64) {
        self.stream_dropped
            .entry(gid)
            .and_modify(|u| *u = (*u).max(upto))
            .or_insert(upto);
    }
}

impl GroupHost {
    pub fn new() -> Self {
        Self {
            now: 1_700_000_000,
            groups: HashMap::new(),
            files: HashMap::new(),
            file_budget: FILE_BUDGET_BYTES,
            stream_budget: STREAM_MAX_BYTES,
            dirty: GroupDirty::default(),
        }
    }

    pub fn create_group(
        &mut self,
        signing_pk: [u8; KEY_LEN],
        fanout: FanoutTarget,
    ) -> Result<CreatedGroup> {
        self.create_group_for(signing_pk, fanout, None)
    }

    pub fn create_group_for(
        &mut self,
        signing_pk: [u8; KEY_LEN],
        fanout: FanoutTarget,
        creator: Option<[u8; KEY_LEN]>,
    ) -> Result<CreatedGroup> {
        if let Some(owner) = creator {
            let n = self
                .groups
                .values()
                .filter(|g| g.creator.as_ref() == Some(&owner))
                .count();
            if n >= GROUPS_PER_OWNER {
                return Err(ServerError::Denied);
            }
        }
        let group_id = GroupId(random_token());
        let plaintext = random_token();
        let cred = MemberCred {
            credential_id: random_token(),
            credential_secret: plaintext,
        };
        let mut creds = HashMap::new();
        creds.insert(
            cred.credential_id,
            CredRecord {
                secret: hash_secret(&plaintext),
                live: true,
                signing_pk: Some(signing_pk),
                fanout: Some(fanout),
            },
        );
        self.groups.insert(
            group_id,
            GroupState {
                next_seq: 1,
                creds,
                invites: HashMap::new(),
                pending: HashMap::new(),
                bytes: 0,
                stream: Vec::new(),
                creator,
            },
        );
        self.dirty.groups.insert(group_id);
        self.dirty.creds.insert((group_id, cred.credential_id));
        Ok(CreatedGroup { group_id, cred })
    }

    /// Live member stores a signed invite. The host does not mint it.
    pub fn store_invite(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        invite: &GroupInvite,
    ) -> Result<()> {
        self.authorize_live(group_id, cred)?;
        if invite.group_id != group_id.0 {
            return Err(ServerError::Denied);
        }
        let pk = self
            .signing_pk(group_id, cred.credential_id)
            .ok_or(ServerError::Denied)?;
        let vk = VerifyingKey::from_bytes(&pk).map_err(|_| ServerError::Denied)?;
        invite.verify(&vk).map_err(|_| ServerError::Denied)?;
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        g.invites.insert(
            invite.nonce,
            StoredInvite {
                expires_at: self.now.saturating_add(invite.ttl_secs),
                invitee_binding: invite.invitee_binding,
                salt: invite.salt,
            },
        );
        self.dirty.invites.insert(group_id);
        Ok(())
    }

    pub fn accept(&mut self, group_id: GroupId, nonce: [u8; KEY_LEN]) -> Result<PendingJoin> {
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        let stored = g.invites.remove(&nonce).ok_or(ServerError::Denied)?;
        if self.now >= stored.expires_at {
            return Err(ServerError::Denied);
        }
        let plaintext = random_token();
        let cred = MemberCred {
            credential_id: random_token(),
            credential_secret: plaintext,
        };
        g.creds.insert(
            cred.credential_id,
            CredRecord {
                secret: hash_secret(&plaintext),
                live: false,
                signing_pk: None,
                fanout: None,
            },
        );
        let pending_id = random_token();
        g.pending.insert(
            pending_id,
            PendingRecord {
                cred: MemberCred {
                    credential_id: cred.credential_id,
                    credential_secret: hash_secret(&plaintext),
                },
                expires_at: stored.expires_at,
                invitee_binding: stored.invitee_binding,
                salt: stored.salt,
            },
        );
        self.dirty.invites.insert(group_id);
        self.dirty.pending.insert(group_id);
        self.dirty.creds.insert((group_id, cred.credential_id));
        Ok(PendingJoin {
            pending_id,
            cred,
            invitee_binding: stored.invitee_binding,
            salt: stored.salt,
        })
    }

    pub fn lookup_pending(
        &self,
        group_id: GroupId,
        cred: &MemberCred,
        pending_id: [u8; KEY_LEN],
    ) -> Result<PendingLookup> {
        self.authorize_live(group_id, cred)?;
        let g = self.groups.get(&group_id).ok_or(ServerError::Denied)?;
        let p = g.pending.get(&pending_id).ok_or(ServerError::Denied)?;
        if self.now >= p.expires_at {
            return Err(ServerError::Denied);
        }
        Ok(PendingLookup {
            credential_id: p.cred.credential_id,
            invitee_binding: p.invitee_binding,
            salt: p.salt,
        })
    }

    pub fn admit(
        &mut self,
        group_id: GroupId,
        admitter: &MemberCred,
        admit: &GroupAdmit,
        joiner_signing_pk: [u8; KEY_LEN],
        fanout: FanoutTarget,
    ) -> Result<[u8; KEY_LEN]> {
        self.authorize_live(group_id, admitter)?;
        if admit.group_id != group_id.0 {
            return Err(ServerError::Denied);
        }
        let pk = self
            .signing_pk(group_id, admitter.credential_id)
            .ok_or(ServerError::Denied)?;
        let vk = VerifyingKey::from_bytes(&pk).map_err(|_| ServerError::Denied)?;
        admit.verify(&vk).map_err(|_| ServerError::Denied)?;
        self.gc_pending(group_id);
        self.dirty.invites.insert(group_id);
        self.dirty.pending.insert(group_id);
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        let reserved = g
            .pending
            .remove(&admit.pending_id)
            .ok_or(ServerError::Denied)?;
        if self.now >= reserved.expires_at {
            return Err(ServerError::Denied);
        }
        let rec = g
            .creds
            .get_mut(&reserved.cred.credential_id)
            .ok_or(ServerError::Denied)?;
        rec.live = true;
        rec.signing_pk = Some(joiner_signing_pk);
        rec.fanout = Some(fanout);
        self.dirty.creds.insert((group_id, reserved.cred.credential_id));
        Ok(reserved.cred.credential_id)
    }

    /// Host-only stream object. Caller has already verified the statement.
    pub fn append_host_revocation(
        &mut self,
        group_id: GroupId,
        stmt: &RevocationStatement,
    ) -> Result<StreamAppend> {
        if !self.groups.contains_key(&group_id) {
            return Err(ServerError::Denied);
        }
        self.fanout_copy(group_id, MessageType::RevocationStatement, stmt.encode())
    }

    pub fn refresh_fanout(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        fanout: FanoutTarget,
    ) -> Result<()> {
        self.authorize_live(group_id, cred)?;
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        if let Some(rec) = g.creds.get_mut(&cred.credential_id) {
            rec.fanout = Some(fanout);
        }
        self.dirty.creds.insert((group_id, cred.credential_id));
        Ok(())
    }

    pub fn append(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        type_: MessageType,
        body: Vec<u8>,
    ) -> Result<StreamAppend> {
        self.authorize_live(group_id, cred)?;
        match type_ {
            MessageType::RemoveBundle => self.append_remove(group_id, cred, body),
            MessageType::SigningKeyReplace => {
                self.apply_signing_replace(group_id, cred, &body)?;
                self.fanout_copy(group_id, type_, body)
            }
            MessageType::MlsHandshake | MessageType::MlsApp | MessageType::RevocationStatement => {
                self.fanout_copy(group_id, type_, body)
            }
            MessageType::AttachmentReserve => self.append_reserve(group_id, cred, body),
            _ => Err(ServerError::Denied),
        }
    }

    /// After reserve: body length MUST equal the reserved A* bucket. First upload wins.
    pub fn upload_file(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        fetch_token: [u8; KEY_LEN],
        body: Vec<u8>,
    ) -> Result<()> {
        self.authorize_live(group_id, cred)?;
        let slot = self
            .files
            .get_mut(&fetch_token)
            .ok_or(ServerError::Denied)?;
        if slot.group_id != group_id
            || slot.owner != cred.credential_id
            || self.now >= slot.expires_at
        {
            return Err(ServerError::Denied);
        }
        if slot.bytes.is_some() || body.len() != slot.size {
            return Err(ServerError::Denied);
        }
        slot.bytes = Some(body);
        self.dirty.files.insert(fetch_token);
        Ok(())
    }

    /// Fetch needs a live member credential **and** the token.
    pub fn fetch_file(
        &self,
        group_id: GroupId,
        cred: &MemberCred,
        fetch_token: [u8; KEY_LEN],
    ) -> Result<Vec<u8>> {
        self.authorize_live(group_id, cred)?;
        match self.files.get(&fetch_token) {
            Some(slot)
                if slot.group_id == group_id
                    && self.now < slot.expires_at
                    && slot.bytes.is_some() =>
            {
                Ok(slot.bytes.clone().expect("checked"))
            }
            _ => {
                dummy_scan();
                Err(ServerError::Denied)
            }
        }
    }

    fn append_remove(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        body: Vec<u8>,
    ) -> Result<StreamAppend> {
        let bundle = RemoveBundle::decode(&body)?;
        let appender_pk = self
            .signing_pk(group_id, cred.credential_id)
            .ok_or(ServerError::Denied)?;
        let pk = VerifyingKey::from_bytes(&appender_pk).map_err(|_| ServerError::Denied)?;
        bundle.verify_sidecar(&pk, &group_id.0)?;
        let named = bundle.credential_id;
        // Fan-out to the pre-revoke set, including the named credential.
        let out = self.fanout_copy(group_id, MessageType::RemoveBundle, body)?;
        if let Some(g) = self.groups.get_mut(&group_id) {
            if let Some(rec) = g.creds.get_mut(&named) {
                rec.live = false;
                rec.fanout = None;
            }
        }
        self.dirty.creds.insert((group_id, named));
        Ok(out)
    }

    fn append_reserve(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        body: Vec<u8>,
    ) -> Result<StreamAppend> {
        let reserve = AttachmentReserve::decode(&body)?;
        self.gc_files();
        if self.files.contains_key(&reserve.fetch_token) {
            return Err(ServerError::Denied);
        }
        let size = reserve.size_bucket.inner_len() as u64;
        if self.live_file_bytes(group_id).saturating_add(size) > self.file_budget {
            return Err(ServerError::Denied);
        }
        let expires_at = match reserve.ttl_bucket.ttl_secs() {
            Some(s) => self.now.saturating_add(s),
            None => self.now.saturating_add(STREAM_MAX_AGE_SECS),
        };
        let out = self.fanout_copy(group_id, MessageType::AttachmentReserve, body)?;
        self.files.insert(
            reserve.fetch_token,
            FileSlot {
                group_id,
                owner: cred.credential_id,
                size: reserve.size_bucket.inner_len(),
                expires_at,
                bytes: None,
            },
        );
        self.dirty.files.insert(reserve.fetch_token);
        Ok(out)
    }

    /// Free the blobs of expired files. `fetch_file` already refuses them.
    fn gc_files(&mut self) {
        let now = self.now;
        let dirty = &mut self.dirty;
        self.files.retain(|token, slot| {
            let live = now < slot.expires_at;
            if !live {
                dirty.files.remove(token);
                dirty.files_dropped.insert(*token);
            }
            live
        });
    }

    fn live_file_bytes(&self, group_id: GroupId) -> u64 {
        self.files
            .values()
            .filter(|s| s.group_id == group_id && self.now < s.expires_at)
            .map(|s| s.size as u64)
            .sum()
    }

    fn gc_pending(&mut self, group_id: GroupId) {
        let now = self.now;
        if let Some(g) = self.groups.get_mut(&group_id) {
            g.pending.retain(|_, p| p.expires_at > now);
            g.invites.retain(|_, i| i.expires_at > now);
        }
    }

    fn apply_signing_replace(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        body: &[u8],
    ) -> Result<()> {
        let replace = SigningKeyReplace::decode(body)?;
        let current = self
            .signing_pk(group_id, cred.credential_id)
            .ok_or(ServerError::Denied)?;
        let pk = VerifyingKey::from_bytes(&current).map_err(|_| ServerError::Denied)?;
        replace.verify(&pk)?;
        if let Some(g) = self.groups.get_mut(&group_id) {
            if let Some(rec) = g.creds.get_mut(&cred.credential_id) {
                rec.signing_pk = Some(replace.new_public_key);
            }
        }
        self.dirty.creds.insert((group_id, cred.credential_id));
        Ok(())
    }

    fn fanout_copy(
        &mut self,
        group_id: GroupId,
        type_: MessageType,
        body: Vec<u8>,
    ) -> Result<StreamAppend> {
        let now = self.now;
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        let add = body.len() as u64;
        if add > self.stream_budget {
            return Err(ServerError::Denied);
        }
        // Drop the oldest rows instead of refusing the append: a full stream
        // would otherwise stop the group for good.
        let mut keep_from = 0;
        for row in &g.stream {
            let aged = now.saturating_sub(row.received_at) > STREAM_MAX_AGE_SECS;
            if !aged && g.bytes.saturating_add(add) <= self.stream_budget {
                break;
            }
            g.bytes = g.bytes.saturating_sub(row.body.len() as u64);
            keep_from += 1;
        }
        if let Some(last) = g.stream.drain(..keep_from).next_back() {
            self.dirty.drop_stream(group_id, last.seq);
        }
        let seq = g.next_seq;
        g.next_seq += 1;
        g.bytes = g.bytes.saturating_add(add);
        g.stream.push(StreamRow {
            seq,
            type_,
            body: body.clone(),
            received_at: now,
        });
        self.dirty.groups.insert(group_id);
        self.dirty.stream_new.push((group_id, seq));
        let targets: Vec<([u8; KEY_LEN], FanoutTarget)> = g
            .creds
            .iter()
            .filter(|(_, rec)| rec.live)
            .filter_map(|(id, rec)| Some((*id, rec.fanout.clone()?)))
            .collect();
        let mut outers = Vec::new();
        for (member, t) in targets {
            let inner = nemo_wire::InnerEnvelope {
                delivery_capability: t.delivery_capability,
                ttl_bucket: TtlBucket::DEFAULT,
                idempotency_token: random_token(),
                padded_message: nemo_wire::PaddedMessage::pad(type_, body.clone())?,
            };
            outers.push((member, seal_to_server(&t.home_hpke_public, &inner)?));
        }
        Ok(StreamAppend { seq, outers })
    }

    pub(crate) fn authorize_live(&self, group_id: GroupId, cred: &MemberCred) -> Result<()> {
        let Some(g) = self.groups.get(&group_id) else {
            dummy_scan();
            return Err(ServerError::Denied);
        };
        match g.creds.get(&cred.credential_id) {
            Some(rec)
                if rec.live && bool::from(rec.secret.ct_eq(&hash_secret(&cred.credential_secret))) =>
            {
                Ok(())
            }
            _ => {
                dummy_scan();
                Err(ServerError::Denied)
            }
        }
    }

    fn signing_pk(&self, group_id: GroupId, credential_id: [u8; KEY_LEN]) -> Option<[u8; KEY_LEN]> {
        self.groups
            .get(&group_id)?
            .creds
            .get(&credential_id)?
            .signing_pk
    }
}

impl Default for GroupHost {
    fn default() -> Self {
        Self::new()
    }
}

fn dummy_scan() {
    let _ = 0u8;
}

fn hash_secret(secret: &[u8; KEY_LEN]) -> [u8; KEY_LEN] {
    ids::sha256(secret)
}
