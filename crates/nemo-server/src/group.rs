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
/// #3: bounded per-group set of applied append idempotency tokens. Caps RAM;
/// oldest are cleared wholesale on overflow (same policy as the HPKE dedup
/// window) so a 503-retry near the bound still dedups the common case.
pub const GROUP_IDEMPOTENCY_WINDOW: usize = 1024;
/// B2: per-group structural caps. Without them a live member can store
/// unbounded invites and, via `accept` (which needs only a nonce it minted),
/// create unbounded never-reclaimed non-live creds — memory/DB exhaustion plus
/// O(N^2) invite/pending rewrites. Bounding the counts bounds all three. The
/// invite ttl itself is already clamped to <=1h by `GroupInvite::verify`.
pub const MEMBERS_PER_GROUP: usize = 1024;
pub const INVITES_PER_GROUP: usize = 256;
pub const PENDING_PER_GROUP: usize = 256;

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
    /// #3: applied group-append idempotency tokens → the seq they produced, so
    /// a 503 (persist-unavailable) retry reuses the original seq instead of
    /// appending and fanning out a second time. In-memory and bounded
    /// ([`GROUP_IDEMPOTENCY_WINDOW`]); a failed persist keeps the matching
    /// unpersisted stream row in memory too, so the pair stays consistent
    /// across the retry, and a restart drops both together (the row was never
    /// committed), letting the retry re-append cleanly.
    pub seen_tokens: HashMap<[u8; KEY_LEN], u64>,
    pub creator: Option<[u8; KEY_LEN]>,
    /// The founder's *member* `credential_id` — distinct from [`GroupState::creator`],
    /// which is the owner mailbox id (the quota key). Only this credential, or a
    /// member removing itself, may mark another member's fan-out not-live (#6).
    /// Always recorded at group creation.
    pub founder_cred: [u8; KEY_LEN],
}

pub struct GroupHost {
    pub now: u64,
    pub(crate) groups: HashMap<GroupId, GroupState>,
    pub(crate) files: HashMap<[u8; KEY_LEN], FileSlot>,
    pub file_budget: u64,
    /// #1 (ADR-0031): stream byte cap. A field (defaulting to
    /// [`STREAM_MAX_BYTES`]) rather than a bare const so deployments and tests
    /// can tune it; trimming drops oldest rows to stay under it.
    pub stream_max_bytes: u64,
    /// #1: stream row max age (defaulting to [`STREAM_MAX_AGE_SECS`]); rows
    /// older than this are dropped on append or on the maintenance tick.
    pub stream_max_age_secs: u64,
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
    /// B2: `DELETE` these member credentials `(group_id, credential_id)` —
    /// non-live creds reclaimed when their pending join expired un-admitted.
    pub creds_dropped: Vec<(GroupId, [u8; KEY_LEN])>,
    /// Rewrite these groups' `group_invites` sets.
    pub invites: HashSet<GroupId>,
    /// Rewrite these groups' `group_pending` sets.
    pub pending: HashSet<GroupId>,
    /// `INSERT` these stream rows `(group_id, seq)`.
    pub stream_new: Vec<(GroupId, u64)>,
    /// #1 (ADR-0031): `DELETE` these trimmed stream rows `(group_id, seq)`.
    pub stream_dropped: Vec<(GroupId, u64)>,
    /// Upsert these file slots by fetch token.
    pub files: HashSet<[u8; KEY_LEN]>,
    /// #5: `DELETE` these expired file slots by fetch token.
    pub files_dropped: Vec<[u8; KEY_LEN]>,
}

impl GroupDirty {
    pub fn is_clean(&self) -> bool {
        self.groups.is_empty()
            && self.creds.is_empty()
            && self.creds_dropped.is_empty()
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
        self.creds_dropped.extend(other.creds_dropped);
        self.invites.extend(other.invites);
        self.pending.extend(other.pending);
        self.stream_new.extend(other.stream_new);
        self.stream_dropped.extend(other.stream_dropped);
        self.files.extend(other.files);
        self.files_dropped.extend(other.files_dropped);
    }
}

impl GroupHost {
    pub fn new() -> Self {
        Self {
            now: 1_700_000_000,
            groups: HashMap::new(),
            files: HashMap::new(),
            file_budget: FILE_BUDGET_BYTES,
            stream_max_bytes: STREAM_MAX_BYTES,
            stream_max_age_secs: STREAM_MAX_AGE_SECS,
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
                seen_tokens: HashMap::new(),
                creator,
                founder_cred: cred.credential_id,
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
        // B2: reclaim expired invites/pending first, then bound outstanding
        // invites. Re-storing an existing nonce is allowed so an idempotent
        // retry never trips the cap.
        self.gc_pending(group_id);
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        if g.invites.len() >= INVITES_PER_GROUP && !g.invites.contains_key(&invite.nonce) {
            return Err(ServerError::Denied);
        }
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
        // B2: reclaim expired invites/pending (and their orphaned non-live
        // creds), then bound members and outstanding pending joins before
        // consuming the invite so a full group never burns an invite.
        self.gc_pending(group_id);
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
        if g.creds.len() >= MEMBERS_PER_GROUP || g.pending.len() >= PENDING_PER_GROUP {
            return Err(ServerError::Denied);
        }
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
        self.fanout_copy(group_id, MessageType::RevocationStatement, stmt.encode(), None)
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
        self.append_with_idem(group_id, cred, type_, body, None)
    }

    /// Append carrying an optional client idempotency token (#3). A repeat of
    /// the same token on the same group returns the original seq and an empty
    /// fan-out, so a 503-retry neither duplicates the stream row nor re-enqueues
    /// to every member's mailbox. `None` preserves the legacy non-idempotent
    /// behavior for callers that don't supply one.
    pub fn append_with_idem(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        type_: MessageType,
        body: Vec<u8>,
        idem: Option<[u8; KEY_LEN]>,
    ) -> Result<StreamAppend> {
        self.authorize_live(group_id, cred)?;
        // #3: short-circuit an already-applied token before any mutation.
        if let Some(tok) = idem {
            if let Some(&seq) = self
                .groups
                .get(&group_id)
                .and_then(|g| g.seen_tokens.get(&tok))
            {
                return Ok(StreamAppend {
                    seq,
                    outers: Vec::new(),
                });
            }
        }
        let out = match type_ {
            MessageType::RemoveBundle => self.append_remove(group_id, cred, body, idem),
            MessageType::SigningKeyReplace => {
                self.apply_signing_replace(group_id, cred, &body)?;
                self.fanout_copy(group_id, type_, body, idem)
            }
            MessageType::MlsHandshake | MessageType::MlsApp | MessageType::RevocationStatement => {
                self.fanout_copy(group_id, type_, body, idem)
            }
            MessageType::AttachmentReserve => self.append_reserve(group_id, cred, body, idem),
            _ => Err(ServerError::Denied),
        }?;
        // #3: record the token → seq only after the append fully succeeded.
        if let Some(tok) = idem {
            if let Some(g) = self.groups.get_mut(&group_id) {
                if g.seen_tokens.len() >= GROUP_IDEMPOTENCY_WINDOW {
                    g.seen_tokens.clear();
                }
                g.seen_tokens.insert(tok, out.seq);
            }
        }
        Ok(out)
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

    // #6: a RemoveBundle fan-out marks the named member's delivery `live =
    // false`. Only the founder's member credential, or a member removing itself,
    // may do that now — a live member can no longer censor an arbitrary member's
    // delivery. The MLS commit (opaque to the server) is always relayed so the
    // group's crypto state stays consistent; only the server-side fan-out flag
    // is gated. The server never parses MLS, so cryptographic removal still
    // depends on the accompanying commit and client-side commit authorization.
    fn append_remove(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        body: Vec<u8>,
        idem: Option<[u8; KEY_LEN]>,
    ) -> Result<StreamAppend> {
        let bundle = RemoveBundle::decode(&body)?;
        let appender_pk = self
            .signing_pk(group_id, cred.credential_id)
            .ok_or(ServerError::Denied)?;
        let pk = VerifyingKey::from_bytes(&appender_pk).map_err(|_| ServerError::Denied)?;
        bundle.verify_sidecar(&pk, &group_id.0)?;
        let named = bundle.credential_id;
        // Fan-out to the pre-revoke set, including the named credential.
        let out = self.fanout_copy(group_id, MessageType::RemoveBundle, body, idem)?;
        let unlived = if let Some(g) = self.groups.get_mut(&group_id) {
            // Only the founder, or a member removing itself, may mark a member's
            // fan-out not-live.
            let may_unlive =
                named == cred.credential_id || g.founder_cred == cred.credential_id;
            if may_unlive {
                if let Some(rec) = g.creds.get_mut(&named) {
                    rec.live = false;
                    rec.fanout = None;
                }
            }
            may_unlive
        } else {
            false
        };
        if unlived {
            self.dirty.creds.insert((group_id, named));
        }
        Ok(out)
    }

    fn append_reserve(
        &mut self,
        group_id: GroupId,
        cred: &MemberCred,
        body: Vec<u8>,
        idem: Option<[u8; KEY_LEN]>,
    ) -> Result<StreamAppend> {
        let reserve = AttachmentReserve::decode(&body)?;
        self.evict_expired_files();
        if self.files.contains_key(&reserve.fetch_token) {
            return Err(ServerError::Denied);
        }
        let size = reserve.size_bucket.inner_len() as u64;
        if self.live_file_bytes(group_id).saturating_add(size) > self.file_budget {
            return Err(ServerError::Denied);
        }
        let expires_at = match reserve.ttl_bucket.ttl_secs() {
            Some(s) => self.now.saturating_add(s),
            None => self.now.saturating_add(self.stream_max_age_secs),
        };
        let out = self.fanout_copy(group_id, MessageType::AttachmentReserve, body, idem)?;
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

    fn live_file_bytes(&self, group_id: GroupId) -> u64 {
        self.files
            .values()
            .filter(|s| s.group_id == group_id && self.now < s.expires_at)
            .map(|s| s.size as u64)
            .sum()
    }

    fn gc_pending(&mut self, group_id: GroupId) {
        let now = self.now;
        // B2: an expired pending join is one that never reached `admit`, so its
        // reserved cred is still non-live. Reclaim those orphaned creds too —
        // otherwise they accumulate forever (`accept` creates them, nothing ever
        // removed them). Never touch a `live` cred or the founder's credential.
        let mut dropped_creds: Vec<[u8; KEY_LEN]> = Vec::new();
        let (mut pending_changed, mut invites_changed) = (false, false);
        if let Some(g) = self.groups.get_mut(&group_id) {
            let founder = g.founder_cred;
            let orphaned: Vec<[u8; KEY_LEN]> = g
                .pending
                .values()
                .filter(|p| p.expires_at <= now)
                .map(|p| p.cred.credential_id)
                .collect();
            let before_pending = g.pending.len();
            g.pending.retain(|_, p| p.expires_at > now);
            pending_changed = g.pending.len() != before_pending;
            let before_invites = g.invites.len();
            g.invites.retain(|_, i| i.expires_at > now);
            invites_changed = g.invites.len() != before_invites;
            for cid in orphaned {
                if cid == founder {
                    continue;
                }
                if g.creds.get(&cid).is_some_and(|rec| !rec.live) {
                    g.creds.remove(&cid);
                    dropped_creds.push(cid);
                }
            }
        }
        if pending_changed {
            self.dirty.pending.insert(group_id);
        }
        if invites_changed {
            self.dirty.invites.insert(group_id);
        }
        for cid in dropped_creds {
            // Cancel any pending upsert for this cred so persist does not try to
            // resurrect it, then journal the delete.
            self.dirty.creds.remove(&(group_id, cid));
            self.dirty.creds_dropped.push((group_id, cid));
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
        idem: Option<[u8; KEY_LEN]>,
    ) -> Result<StreamAppend> {
        let now = self.now;
        let add = body.len() as u64;
        // #1 (ADR-0031): a single row larger than the whole cap can never fit;
        // reject it rather than drop the entire history trying to make room.
        if add > self.stream_max_bytes {
            return Err(ServerError::Denied);
        }
        // #1: bound the stream BEFORE appending — drop rows past the age limit
        // and the oldest rows until the incoming one fits under the byte cap —
        // so a group that filled up keeps accepting new appends instead of
        // being `Denied` forever (permanent brick) with RAM growing unbounded.
        self.prune_stream(group_id, add);
        let g = self.groups.get_mut(&group_id).ok_or(ServerError::Denied)?;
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
        // 0.6.0 lane: carry each copy's member id so the outbound row is tagged
        // with the credential it is for (per-member fan-out ordering/dedup).
        let targets: Vec<([u8; KEY_LEN], FanoutTarget)> = g
            .creds
            .iter()
            .filter(|(_, rec)| rec.live)
            .filter_map(|(id, rec)| Some((*id, rec.fanout.clone()?)))
            .collect();
        let mut outers = Vec::new();
        for (member, t) in targets {
            // #3: with a client idempotency token, derive each fanned-out
            // inner's token deterministically from it so a retry (even after a
            // restart, where the in-memory seen-token set is gone) produces the
            // SAME inner tokens and each recipient mailbox dedups the duplicate.
            // Without a token, keep the random per-copy token (legacy behavior).
            let idempotency_token = match idem {
                Some(tok) => derive_fanout_token(&tok, &t.delivery_capability),
                None => random_token(),
            };
            let inner = nemo_wire::InnerEnvelope {
                delivery_capability: t.delivery_capability,
                ttl_bucket: TtlBucket::DEFAULT,
                idempotency_token,
                padded_message: nemo_wire::PaddedMessage::pad(type_, body.clone())?,
            };
            outers.push((member, seal_to_server(&t.home_hpke_public, &inner)?));
        }
        Ok(StreamAppend { seq, outers })
    }

    /// #1 (ADR-0031): bound one group's stream. Drops the oldest-first prefix
    /// older than `stream_max_age_secs`, then the oldest rows until `incoming`
    /// more bytes fit under `stream_max_bytes`, decrementing `g.bytes` and
    /// journaling each dropped `(group_id, seq)` for DELETE from `group_stream`.
    /// Rows are appended with increasing seq / monotonic `received_at`, so the
    /// stream is oldest-first and a prefix drain removes the oldest.
    fn prune_stream(&mut self, group_id: GroupId, incoming: u64) {
        let now = self.now;
        let max_age = self.stream_max_age_secs;
        let max_bytes = self.stream_max_bytes;
        let Some(g) = self.groups.get_mut(&group_id) else {
            return;
        };
        // Count the oldest-first prefix to drop, tracking `remaining` = the byte
        // total that WOULD be left after dropping `cut` rows. First drop every
        // aged row, then keep dropping the oldest until the incoming row fits
        // under the cap. Counted before draining so the whole method stays O(n).
        let mut remaining = g.bytes;
        let mut cut = 0usize;
        while cut < g.stream.len()
            && now.saturating_sub(g.stream[cut].received_at) > max_age
        {
            remaining = remaining.saturating_sub(g.stream[cut].body.len() as u64);
            cut += 1;
        }
        while cut < g.stream.len() && remaining.saturating_add(incoming) > max_bytes {
            remaining = remaining.saturating_sub(g.stream[cut].body.len() as u64);
            cut += 1;
        }
        if cut == 0 {
            return;
        }
        let mut dropped: Vec<u64> = Vec::with_capacity(cut);
        for row in g.stream.drain(..cut) {
            g.bytes = g.bytes.saturating_sub(row.body.len() as u64);
            dropped.push(row.seq);
        }
        self.dirty.groups.insert(group_id);
        for seq in dropped {
            self.dirty.stream_dropped.push((group_id, seq));
        }
    }

    /// #1 / #5: periodic bound enforcement for groups that stop appending.
    /// Append-time pruning cannot fire without an append, so idle groups would
    /// otherwise keep aged stream rows and expired file slots forever. Called
    /// from the server maintenance tick.
    pub fn maintenance_tick(&mut self) {
        let ids: Vec<GroupId> = self.groups.keys().copied().collect();
        for gid in ids {
            self.prune_stream(gid, 0);
        }
        self.evict_expired_files();
    }

    /// #5: drop file slots whose `expires_at` has passed from memory and
    /// journal them for DELETE from `group_files`. `live_file_bytes` already
    /// ignores expired slots for the budget, but without this the rows leak.
    fn evict_expired_files(&mut self) {
        let now = self.now;
        let expired: Vec<[u8; KEY_LEN]> = self
            .files
            .iter()
            .filter(|(_, s)| now >= s.expires_at)
            .map(|(t, _)| *t)
            .collect();
        for token in expired {
            self.files.remove(&token);
            self.dirty.files_dropped.push(token);
        }
    }

    /// #1: current number of retained stream rows for a group (ops/tests).
    pub fn stream_len(&self, group_id: GroupId) -> usize {
        self.groups.get(&group_id).map(|g| g.stream.len()).unwrap_or(0)
    }

    /// #1: current retained stream byte total for a group (ops/tests).
    pub fn stream_bytes(&self, group_id: GroupId) -> u64 {
        self.groups.get(&group_id).map(|g| g.bytes).unwrap_or(0)
    }

    /// #1: the seqs still retained in a group's stream, oldest-first (tests).
    pub fn stream_seqs(&self, group_id: GroupId) -> Vec<u64> {
        self.groups
            .get(&group_id)
            .map(|g| g.stream.iter().map(|r| r.seq).collect())
            .unwrap_or_default()
    }

    /// #5: whether a file slot is still retained in memory (tests).
    pub fn has_file(&self, fetch_token: &[u8; KEY_LEN]) -> bool {
        self.files.contains_key(fetch_token)
    }

    /// B2: member credentials (live + reserved) retained for a group (ops/tests).
    pub fn cred_count(&self, group_id: GroupId) -> usize {
        self.groups.get(&group_id).map(|g| g.creds.len()).unwrap_or(0)
    }

    /// B2: outstanding (un-admitted) pending joins for a group (ops/tests).
    pub fn pending_count(&self, group_id: GroupId) -> usize {
        self.groups.get(&group_id).map(|g| g.pending.len()).unwrap_or(0)
    }

    /// B2: outstanding stored invites for a group (ops/tests).
    pub fn invite_count(&self, group_id: GroupId) -> usize {
        self.groups.get(&group_id).map(|g| g.invites.len()).unwrap_or(0)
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

/// #3: stable per-recipient fan-out idempotency token = sha256(append token ||
/// delivery capability). A retry with the same client token reproduces it, so
/// each recipient mailbox's own idempotency dedup collapses the duplicate.
fn derive_fanout_token(idem: &[u8; KEY_LEN], capability: &[u8; KEY_LEN]) -> [u8; KEY_LEN] {
    let mut buf = [0u8; 2 * KEY_LEN];
    buf[..KEY_LEN].copy_from_slice(idem);
    buf[KEY_LEN..].copy_from_slice(capability);
    ids::sha256(&buf)
}
