//! Passphrase-locked SQLCipher vault (ADR-0034).
//!
//! The revocation mnemonic is never written here.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use nemo_wire::cbor::{self, Value};
use nemo_wire::envelope::InnerEnvelope;
use nemo_wire::ids;
use rand::Rng;
use rusqlite::{params, Connection, OpenFlags};

use crate::app::FileMeta;
use crate::error::{CoreError, Result};
use crate::group::{Group, GroupOutbox, PendingJoin};
use crate::home::{HomeState, HostAccept};
use crate::identity::Installation;

pub const KDF_VERSION: u64 = 2;
pub const KDF_VERSION_PASSPHRASE_ONLY: u64 = 1;
pub const M_COST_KIB: u32 = 64 * 1024;
pub const T_COST: u32 = 3;
pub const P_COST: u32 = 1;
pub const SALT_LEN: usize = 16;
pub const KEY_LEN: usize = 32;
pub const MIN_PASSPHRASE_CHARS: usize = 8;

const KDF_FILE: &str = "kdf.cbor";
const STORE_FILE: &str = "store.db";
const SNAPSHOT_KEY: &str = "installation";
const MLS_KEY: &str = "mls_storage";
const GROUPS_KEY: &str = "groups";
const HOME_KEY: &str = "home";
const DISPLAY_KEY: &str = "display";
const INBOX_KEY: &str = "inbox";
const PENDING_KEY: &str = "pending_joins";
const INVITES_KEY: &str = "minted_invites";
const OUTBOX_KEY: &str = "group_outboxes";
const FILES_KEY: &str = "pending_files";
const JOINING_KEY: &str = "joining";

/// Disappearing-message settings of one conversation, oldest first:
/// `(conv_seq of the change, seconds)`. A message has the setting that was in
/// force when it was sent, which is the last change below its own `conv_seq`.
pub type TimerLog = Vec<(u64, u64)>;

/// What arrived for groups we are still joining. The mailbox has forgotten it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joining {
    /// Group messages that came before our Welcome, in order.
    pub early: Vec<InnerEnvelope>,
    /// Display names, by group id.
    pub names: HashMap<[u8; KEY_LEN], String>,
}

/// A group file that was announced but could not be downloaded yet. The MLS
/// message opens only once, so everything needed to try again is kept here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFile {
    pub group_id: [u8; KEY_LEN],
    pub token: [u8; KEY_LEN],
    pub key: Vec<u8>,
    pub meta: FileMeta,
    pub conv_seq: u64,
    pub sent_at: u64,
    pub reply_to: u64,
    pub sender_id: String,
    /// When the message arrived (Unix).
    pub since: u64,
    pub tries: u64,
    pub retry_at: u64,
}

impl PendingFile {
    fn encode(&self) -> Value {
        Value::Array(vec![
            Value::Bytes(self.group_id.to_vec()),
            Value::Bytes(self.token.to_vec()),
            Value::Bytes(self.key.clone()),
            Value::Text(self.meta.name.clone()),
            Value::Text(self.meta.mime.clone()),
            Value::Uint(self.meta.size),
            Value::Uint(self.conv_seq),
            Value::Uint(self.sent_at),
            Value::Uint(self.reply_to),
            Value::Text(self.sender_id.clone()),
            Value::Uint(self.since),
            Value::Uint(self.tries),
            Value::Uint(self.retry_at),
        ])
    }

    fn decode(v: &Value) -> Result<Self> {
        let row = cbor::expect_array(v)?;
        let at = |i: usize| {
            row.get(i)
                .ok_or(CoreError::VaultCorrupt)
        };
        Ok(Self {
            group_id: ids::copy_fixed(cbor::expect_bytes(at(0)?)?)?,
            token: ids::copy_fixed(cbor::expect_bytes(at(1)?)?)?,
            key: cbor::expect_bytes(at(2)?)?.to_vec(),
            meta: FileMeta {
                name: cbor::expect_text(at(3)?)?.to_owned(),
                mime: cbor::expect_text(at(4)?)?.to_owned(),
                size: cbor::expect_uint(at(5)?)?,
            },
            conv_seq: cbor::expect_uint(at(6)?)?,
            sent_at: cbor::expect_uint(at(7)?)?,
            reply_to: cbor::expect_uint(at(8)?)?,
            sender_id: cbor::expect_text(at(9)?)?.to_owned(),
            since: cbor::expect_uint(at(10)?)?,
            tries: cbor::expect_uint(at(11)?)?,
            retry_at: cbor::expect_uint(at(12)?)?,
        })
    }
}

/// Decrypted chat row stored in the vault (ADR-0034). Not crypto state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxRow {
    pub conv_id: String,
    pub conv_seq: u64,
    pub text: String,
    pub sent_at: u64,
    pub file_name: String,
    pub file_mime: String,
    pub file_bytes: Vec<u8>,
    pub fetch_token: String,
    pub kind: String,
    pub emoji: String,
    pub target: u64,
    pub hidden: bool,
    pub displayed_at: u64,
    pub outgoing: bool,
    pub sender_id: String,
    pub sender_name: String,
    /// Quoted message seq for replies. 0 = none. Cleared when the quoted
    /// message is hard-deleted (quote hidden, not tombstoned).
    pub reply_to: u64,
}

pub struct Vault {
    dir: PathBuf,
    conn: Connection,
}

impl Vault {
    pub fn create(dir: impl AsRef<Path>, passphrase: &str, install: &Installation) -> Result<Self> {
        Self::create_bound(dir, passphrase, install, None)
    }

    pub fn create_bound(
        dir: impl AsRef<Path>,
        passphrase: &str,
        install: &Installation,
        device_secret: Option<&[u8]>,
    ) -> Result<Self> {
        check_passphrase(passphrase)?;
        let dir = dir.as_ref();
        fs::create_dir_all(dir).map_err(vault_io)?;
        let kdf_path = dir.join(KDF_FILE);
        let db_path = dir.join(STORE_FILE);
        if kdf_path.exists() {
            return Err(CoreError::VaultExists);
        }
        remove_orphan(&db_path)?;

        let mut salt = [0u8; SALT_LEN];
        rand::rng().fill_bytes(&mut salt);
        write_kdf(&kdf_path, KDF_VERSION, &salt, M_COST_KIB, T_COST, P_COST)?;
        let mut key = derive(passphrase, &salt, M_COST_KIB, T_COST, P_COST)?;
        let mut device = crate::device_bind::resolve(device_secret, &salt, true)?;
        mix_device_key(&mut key, &device);
        zero(&mut device);
        let conn = open_cipher(&db_path, &key, OpenFlags::default())?;
        zero(&mut key);
        conn.execute_batch("CREATE TABLE kv (k TEXT PRIMARY KEY NOT NULL, v BLOB NOT NULL);")
            .map_err(map_sql)?;
        let vault = Self {
            dir: dir.to_path_buf(),
            conn,
        };
        vault.save(install)?;
        Ok(vault)
    }

    pub fn open(dir: impl AsRef<Path>, passphrase: &str) -> Result<(Self, Installation)> {
        Self::open_bound(dir, passphrase, None)
    }

    pub fn open_bound(
        dir: impl AsRef<Path>,
        passphrase: &str,
        device_secret: Option<&[u8]>,
    ) -> Result<(Self, Installation)> {
        check_passphrase(passphrase)?;
        let dir = dir.as_ref();
        let kdf_path = dir.join(KDF_FILE);
        let db_path = dir.join(STORE_FILE);
        if !kdf_path.is_file() || !db_path.is_file() {
            return Err(CoreError::VaultMissing);
        }
        let kdf = read_kdf(&kdf_path)?;
        let mut key = derive(passphrase, &kdf.salt, kdf.m_cost, kdf.t_cost, kdf.p_cost)?;
        if kdf.version >= KDF_VERSION {
            let mut device = crate::device_bind::resolve(device_secret, &kdf.salt, false)?;
            mix_device_key(&mut key, &device);
            zero(&mut device);
        }
        // The vault can be deleted while the key is derived, which takes a second. Never make an
        // empty store in its place.
        let existing = OpenFlags::default().difference(OpenFlags::SQLITE_OPEN_CREATE);
        let conn = open_cipher(&db_path, &key, existing).map_err(|e| {
            if db_path.is_file() {
                e
            } else {
                CoreError::VaultMissing
            }
        })?;
        zero(&mut key);
        let vault = Self {
            dir: dir.to_path_buf(),
            conn,
        };
        let install = vault.load()?;
        if let Some(mls) = vault.get_opt(MLS_KEY)? {
            install.apply_mls_storage(&mls)?;
        }
        Ok((vault, install))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Reload the installation snapshot from an open vault, including MLS
    /// storage. Used to restore an unregistered identity after a failed
    /// register without requiring the passphrase again.
    pub fn load_installation(&self) -> Result<Installation> {
        let install = self.load()?;
        if let Some(mls) = self.get_opt(MLS_KEY)? {
            install.apply_mls_storage(&mls)?;
        }
        Ok(install)
    }

    pub fn save(&self, install: &Installation) -> Result<()> {
        self.put(SNAPSHOT_KEY, &install.encode_snapshot()?)?;
        self.put(MLS_KEY, &install.encode_mls_storage()?)?;
        Ok(())
    }

    pub fn save_groups<'a>(
        &self,
        install: &Installation,
        groups: impl IntoIterator<Item = &'a Group>,
    ) -> Result<()> {
        self.save(install)?;
        let mut items = Vec::new();
        for g in groups {
            items.push(Value::Bytes(g.encode_sidecar()?));
        }
        self.put(GROUPS_KEY, &cbor::encode(&Value::Array(items)))?;
        Ok(())
    }

    pub fn load_groups(&self, install: &Installation) -> Result<Vec<Group>> {
        let Some(bytes) = self.get_opt(GROUPS_KEY)? else {
            return Ok(Vec::new());
        };
        let Value::Array(items) = cbor::decode(&bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let mut groups = Vec::with_capacity(items.len());
        for item in items {
            let sidecar = cbor::expect_bytes(&item).map_err(|_| CoreError::VaultCorrupt)?;
            groups.push(Group::load_sidecar(install.mls_provider(), sidecar)?);
        }
        Ok(groups)
    }

    pub fn save_home(&self, install: &Installation, state: &HomeState) -> Result<()> {
        self.save(install)?;
        self.put(HOME_KEY, &state.encode()?)?;
        Ok(())
    }

    pub fn load_home(&self) -> Result<Option<HomeState>> {
        let Some(bytes) = self.get_opt(HOME_KEY)? else {
            return Ok(None);
        };
        Ok(Some(HomeState::decode(&bytes)?))
    }

    /// Nicknames, group names, and disappear timers only. Never ratchet or MLS keys.
    pub fn save_display(
        &self,
        nicknames: &HashMap<String, String>,
        disappear: &HashMap<String, TimerLog>,
        group_names: &HashMap<String, String>,
    ) -> Result<()> {
        let mut nicks = Vec::new();
        let mut keys: Vec<_> = nicknames.keys().cloned().collect();
        keys.sort();
        for k in keys {
            nicks.push(Value::Array(vec![
                Value::Text(k.clone()),
                Value::Text(nicknames[&k].clone()),
            ]));
        }
        let mut timers = Vec::new();
        let mut tkeys: Vec<_> = disappear.keys().cloned().collect();
        tkeys.sort();
        let mut logs = Vec::new();
        for k in tkeys {
            let log = &disappear[&k];
            timers.push(Value::Array(vec![
                Value::Text(k.clone()),
                Value::Uint(log.last().map_or(0, |(_, secs)| *secs)),
            ]));
            let changes = log
                .iter()
                .map(|(seq, secs)| Value::Array(vec![Value::Uint(*seq), Value::Uint(*secs)]))
                .collect();
            logs.push(Value::Array(vec![Value::Text(k), Value::Array(changes)]));
        }
        let mut gnames = Vec::new();
        let mut gkeys: Vec<_> = group_names.keys().cloned().collect();
        gkeys.sort();
        for k in gkeys {
            gnames.push(Value::Array(vec![
                Value::Text(k.clone()),
                Value::Text(group_names[&k].clone()),
            ]));
        }
        self.put(
            DISPLAY_KEY,
            &cbor::encode(&Value::Map(vec![
                (0, Value::Uint(1)),
                (1, Value::Array(nicks)),
                (2, Value::Array(timers)),
                (3, Value::Array(gnames)),
                (4, Value::Array(logs)),
            ])),
        )
    }

    pub fn load_display(
        &self,
    ) -> Result<(
        HashMap<String, String>,
        HashMap<String, TimerLog>,
        HashMap<String, String>,
    )> {
        let Some(bytes) = self.get_opt(DISPLAY_KEY)? else {
            return Ok((HashMap::new(), HashMap::new(), HashMap::new()));
        };
        let Value::Map(m) = cbor::decode(&bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if version != 1 {
            return Err(CoreError::VaultCorrupt);
        }
        let mut nicknames = HashMap::new();
        for item in cbor::expect_array(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
        {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            if row.len() != 2 {
                return Err(CoreError::VaultCorrupt);
            }
            let k = cbor::expect_text(&row[0])
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_owned();
            let v = cbor::expect_text(&row[1])
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_owned();
            nicknames.insert(k, v);
        }
        let mut disappear = HashMap::new();
        for item in cbor::expect_array(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
        {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            if row.len() != 2 {
                return Err(CoreError::VaultCorrupt);
            }
            let k = cbor::expect_text(&row[0])
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_owned();
            let secs = cbor::expect_uint(&row[1]).map_err(|_| CoreError::VaultCorrupt)?;
            disappear.insert(k, vec![(0, secs)]);
        }
        // Key 4 has the full history. Without it (older vaults) the setting
        // counts for every message, as it did when that vault was written.
        if let Some(v) = cbor::map_get_opt(&m, 4) {
            for item in cbor::expect_array(v).map_err(|_| CoreError::VaultCorrupt)? {
                let (k, log) = decode_timer_log(item).map_err(|_| CoreError::VaultCorrupt)?;
                disappear.insert(k, log);
            }
        }
        // Key 3 (group names) is optional: vaults written before group names
        // were persisted have no entry and load with an empty map.
        let mut group_names = HashMap::new();
        if let Some(v) = cbor::map_get_opt(&m, 3) {
            for item in cbor::expect_array(v).map_err(|_| CoreError::VaultCorrupt)? {
                let Value::Array(row) = item else {
                    return Err(CoreError::VaultCorrupt);
                };
                if row.len() != 2 {
                    return Err(CoreError::VaultCorrupt);
                }
                let k = cbor::expect_text(&row[0])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned();
                let name = cbor::expect_text(&row[1])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned();
                group_names.insert(k, name);
            }
        }
        Ok((nicknames, disappear, group_names))
    }

    /// Decrypted display rows + per-conversation seq counters + per-conversation
    /// read-receipt high-water marks (`protocol_ack` uptos) + human-read marks
    /// (`read` uptos) + per-member group read marks. Keys 3, 4, and 5 are
    /// optional: vaults written before them load with empty marks, and old
    /// readers ignore unknown keys. Key 5 is `[group_id, viewer_id, upto]`.
    pub fn save_inbox(
        &self,
        rows: &[InboxRow],
        next_seq: &HashMap<String, u64>,
        acked: &HashMap<String, u64>,
        read: &HashMap<String, u64>,
        group_read: &HashMap<String, HashMap<String, u64>>,
    ) -> Result<()> {
        let mut encoded_rows = Vec::with_capacity(rows.len());
        for row in rows {
            encoded_rows.push(encode_inbox_row(row));
        }
        let mut seqs = Vec::new();
        let mut keys: Vec<_> = next_seq.keys().cloned().collect();
        keys.sort();
        for k in keys {
            seqs.push(Value::Array(vec![
                Value::Text(k.clone()),
                Value::Uint(next_seq[&k]),
            ]));
        }
        let mut acks = Vec::new();
        let mut akeys: Vec<_> = acked.keys().cloned().collect();
        akeys.sort();
        for k in akeys {
            acks.push(Value::Array(vec![
                Value::Text(k.clone()),
                Value::Uint(acked[&k]),
            ]));
        }
        let mut reads = Vec::new();
        let mut rkeys: Vec<_> = read.keys().cloned().collect();
        rkeys.sort();
        for k in rkeys {
            reads.push(Value::Array(vec![
                Value::Text(k.clone()),
                Value::Uint(read[&k]),
            ]));
        }
        let mut group_reads = Vec::new();
        let mut gkeys: Vec<_> = group_read.keys().cloned().collect();
        gkeys.sort();
        for g in gkeys {
            let marks = &group_read[&g];
            let mut vkeys: Vec<_> = marks.keys().cloned().collect();
            vkeys.sort();
            for v in vkeys {
                group_reads.push(Value::Array(vec![
                    Value::Text(g.clone()),
                    Value::Text(v.clone()),
                    Value::Uint(marks[&v]),
                ]));
            }
        }
        self.put(
            INBOX_KEY,
            &cbor::encode(&Value::Map(vec![
                (0, Value::Uint(1)),
                (1, Value::Array(encoded_rows)),
                (2, Value::Array(seqs)),
                (3, Value::Array(acks)),
                (4, Value::Array(reads)),
                (5, Value::Array(group_reads)),
            ])),
        )
    }

    pub fn load_inbox(
        &self,
    ) -> Result<(
        Vec<InboxRow>,
        HashMap<String, u64>,
        HashMap<String, u64>,
        HashMap<String, u64>,
        HashMap<String, HashMap<String, u64>>,
    )> {
        let Some(bytes) = self.get_opt(INBOX_KEY)? else {
            return Ok((
                Vec::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
            ));
        };
        let Value::Map(m) = cbor::decode(&bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if version != 1 {
            return Err(CoreError::VaultCorrupt);
        }
        let mut rows = Vec::new();
        for item in cbor::expect_array(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
        {
            rows.push(decode_inbox_row(item)?);
        }
        let mut next_seq = HashMap::new();
        for item in cbor::expect_array(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
        {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            if row.len() != 2 {
                return Err(CoreError::VaultCorrupt);
            }
            let k = cbor::expect_text(&row[0])
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_owned();
            let seq = cbor::expect_uint(&row[1]).map_err(|_| CoreError::VaultCorrupt)?;
            next_seq.insert(k, seq);
        }
        let mut acked = HashMap::new();
        if let Some(v) = cbor::map_get_opt(&m, 3) {
            for item in cbor::expect_array(v).map_err(|_| CoreError::VaultCorrupt)? {
                let Value::Array(row) = item else {
                    return Err(CoreError::VaultCorrupt);
                };
                if row.len() != 2 {
                    return Err(CoreError::VaultCorrupt);
                }
                let k = cbor::expect_text(&row[0])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned();
                let seq = cbor::expect_uint(&row[1]).map_err(|_| CoreError::VaultCorrupt)?;
                acked.insert(k, seq);
            }
        }
        let mut read = HashMap::new();
        if let Some(v) = cbor::map_get_opt(&m, 4) {
            for item in cbor::expect_array(v).map_err(|_| CoreError::VaultCorrupt)? {
                let Value::Array(row) = item else {
                    return Err(CoreError::VaultCorrupt);
                };
                if row.len() != 2 {
                    return Err(CoreError::VaultCorrupt);
                }
                let k = cbor::expect_text(&row[0])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned();
                let seq = cbor::expect_uint(&row[1]).map_err(|_| CoreError::VaultCorrupt)?;
                read.insert(k, seq);
            }
        }
        let mut group_read: HashMap<String, HashMap<String, u64>> = HashMap::new();
        if let Some(v) = cbor::map_get_opt(&m, 5) {
            for item in cbor::expect_array(v).map_err(|_| CoreError::VaultCorrupt)? {
                let Value::Array(row) = item else {
                    return Err(CoreError::VaultCorrupt);
                };
                if row.len() != 3 {
                    return Err(CoreError::VaultCorrupt);
                }
                let g = cbor::expect_text(&row[0])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned();
                let viewer = cbor::expect_text(&row[1])
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned();
                let seq = cbor::expect_uint(&row[2]).map_err(|_| CoreError::VaultCorrupt)?;
                group_read.entry(g).or_default().insert(viewer, seq);
            }
        }
        Ok((rows, next_seq, acked, read, group_read))
    }

    pub fn save_pending(
        &self,
        entries: &[([u8; nemo_wire::ids::KEY_LEN], &PendingJoin, &HostAccept)],
    ) -> Result<()> {
        let mut items = Vec::new();
        for (gid, pending, host) in entries {
            items.push(Value::Array(vec![
                Value::Bytes(gid.to_vec()),
                Value::Bytes(pending.encode()?),
                Value::Bytes(host.encode()),
            ]));
        }
        self.put(PENDING_KEY, &cbor::encode(&Value::Array(items)))
    }

    pub fn load_pending(
        &self,
        install: &Installation,
    ) -> Result<Vec<([u8; nemo_wire::ids::KEY_LEN], PendingJoin, HostAccept)>> {
        let Some(bytes) = self.get_opt(PENDING_KEY)? else {
            return Ok(Vec::new());
        };
        let Value::Array(items) = cbor::decode(&bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let mut out = Vec::new();
        for item in items {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            if row.len() != 3 {
                return Err(CoreError::VaultCorrupt);
            }
            let gid =
                ids::copy_fixed(cbor::expect_bytes(&row[0]).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?;
            let pending = PendingJoin::decode(
                install.mls_provider(),
                cbor::expect_bytes(&row[1]).map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            let host = HostAccept::decode(
                cbor::expect_bytes(&row[2]).map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            out.push((gid, pending, host));
        }
        Ok(out)
    }

    pub fn save_invites(&self, invites: &[nemo_wire::GroupInvite]) -> Result<()> {
        let items: Vec<_> = invites.iter().map(|i| Value::Bytes(i.encode())).collect();
        self.put(INVITES_KEY, &cbor::encode(&Value::Array(items)))
    }

    pub fn load_invites(&self) -> Result<Vec<nemo_wire::GroupInvite>> {
        let Some(bytes) = self.get_opt(INVITES_KEY)? else {
            return Ok(Vec::new());
        };
        let Value::Array(items) = cbor::decode(&bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let mut out = Vec::new();
        for item in items {
            let raw = cbor::expect_bytes(&item).map_err(|_| CoreError::VaultCorrupt)?;
            out.push(nemo_wire::GroupInvite::decode(raw)?);
        }
        Ok(out)
    }

    /// Run `f` inside a single SQLite transaction (SECURITY B1 — atomic
    /// persist). Every vault write `f` performs commits together or not at
    /// all, so a crash mid-persist can never advance the receive cursor and
    /// Double Ratchet while dropping the decrypted rows that belong with them.
    /// Callers MUST defer any `mark_persisted()` until after this returns `Ok`,
    /// or a rollback would leave in-memory state marked durable when it is not.
    /// The `Transaction` rolls back on drop, so an early `?` return aborts the
    /// whole batch.
    pub fn in_transaction<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let tx = self.conn.unchecked_transaction().map_err(map_sql)?;
        let out = f(self)?;
        tx.commit().map_err(map_sql)?;
        Ok(out)
    }

    pub fn save_group_outboxes<'a>(
        &self,
        boxes: impl IntoIterator<Item = (&'a [u8; KEY_LEN], &'a GroupOutbox)>,
    ) -> Result<()> {
        let items = boxes
            .into_iter()
            .map(|(id, b)| {
                Value::Array(vec![Value::Bytes(id.to_vec()), Value::Bytes(b.encode())])
            })
            .collect();
        self.put(OUTBOX_KEY, &cbor::encode(&Value::Array(items)))
    }

    pub fn load_group_outboxes(&self) -> Result<HashMap<[u8; KEY_LEN], GroupOutbox>> {
        let mut out = HashMap::new();
        for item in self.get_array(OUTBOX_KEY)? {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            let [Value::Bytes(id), Value::Bytes(b)] = row.as_slice() else {
                return Err(CoreError::VaultCorrupt);
            };
            let id = ids::copy_fixed(id).map_err(|_| CoreError::VaultCorrupt)?;
            out.insert(id, GroupOutbox::decode(b)?);
        }
        Ok(out)
    }

    pub fn save_pending_files(&self, files: &[PendingFile]) -> Result<()> {
        let items = files.iter().map(PendingFile::encode).collect();
        self.put(FILES_KEY, &cbor::encode(&Value::Array(items)))
    }

    pub fn load_pending_files(&self) -> Result<Vec<PendingFile>> {
        self.get_array(FILES_KEY)?
            .iter()
            .map(|v| PendingFile::decode(v).map_err(|_| CoreError::VaultCorrupt))
            .collect()
    }

    pub fn save_joining(&self, joining: &Joining) -> Result<()> {
        let early = joining
            .early
            .iter()
            .map(|e| Ok(Value::Bytes(e.encode_padded()?)))
            .collect::<Result<_>>()?;
        let names = joining
            .names
            .iter()
            .map(|(id, n)| Value::Array(vec![Value::Bytes(id.to_vec()), Value::Text(n.clone())]))
            .collect();
        let items = vec![Value::Array(early), Value::Array(names)];
        self.put(JOINING_KEY, &cbor::encode(&Value::Array(items)))
    }

    pub fn load_joining(&self) -> Result<Joining> {
        let items = self.get_array(JOINING_KEY)?;
        let mut out = Joining::default();
        if items.is_empty() {
            return Ok(out);
        }
        let [Value::Array(early), Value::Array(names)] = items.as_slice() else {
            return Err(CoreError::VaultCorrupt);
        };
        for e in early {
            let bytes = cbor::expect_bytes(e).map_err(|_| CoreError::VaultCorrupt)?;
            let inner = InnerEnvelope::decode_padded(bytes).map_err(|_| CoreError::VaultCorrupt)?;
            out.early.push(inner);
        }
        for row in names {
            let Value::Array(row) = row else {
                return Err(CoreError::VaultCorrupt);
            };
            let [Value::Bytes(id), Value::Text(name)] = row.as_slice() else {
                return Err(CoreError::VaultCorrupt);
            };
            let id = ids::copy_fixed(id).map_err(|_| CoreError::VaultCorrupt)?;
            out.names.insert(id, name.clone());
        }
        Ok(out)
    }

    /// Empty when the vault has no such key yet.
    fn get_array(&self, k: &str) -> Result<Vec<Value>> {
        let Some(bytes) = self.get_opt(k)? else {
            return Ok(Vec::new());
        };
        match cbor::decode(&bytes) {
            Ok(Value::Array(items)) => Ok(items),
            _ => Err(CoreError::VaultCorrupt),
        }
    }

    fn put(&self, k: &str, v: &[u8]) -> Result<()> {
        let n = self
            .conn
            .execute(
                "INSERT INTO kv(k, v) VALUES(?1, ?2)
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![k, v],
            )
            .map_err(map_sql)?;
        if n == 0 {
            return Err(CoreError::VaultIo("snapshot not written".into()));
        }
        Ok(())
    }

    fn get_opt(&self, k: &str) -> Result<Option<Vec<u8>>> {
        let mut stmt = self
            .conn
            .prepare("SELECT v FROM kv WHERE k = ?1")
            .map_err(map_sql)?;
        let mut rows = stmt.query(params![k]).map_err(map_sql)?;
        match rows.next().map_err(map_sql)? {
            Some(row) => Ok(Some(row.get(0).map_err(map_sql)?)),
            None => Ok(None),
        }
    }

    fn load(&self) -> Result<Installation> {
        let bytes: Vec<u8> = self
            .conn
            .query_row(
                "SELECT v FROM kv WHERE k = ?1",
                params![SNAPSHOT_KEY],
                |row| row.get(0),
            )
            .map_err(map_sql)?;
        Installation::decode_snapshot(&bytes)
    }
}

fn decode_timer_log(item: &Value) -> Result<(String, TimerLog)> {
    let bad = || CoreError::VaultCorrupt;
    let [conv, changes] = cbor::expect_array(item)? else {
        return Err(bad());
    };
    let log = cbor::expect_array(changes)?
        .iter()
        .map(|c| match cbor::expect_array(c)? {
            [seq, secs] => Ok((cbor::expect_uint(seq)?, cbor::expect_uint(secs)?)),
            _ => Err(bad()),
        })
        .collect::<Result<_>>()?;
    Ok((cbor::expect_text(conv)?.to_owned(), log))
}

struct Kdf {
    version: u64,
    salt: Vec<u8>,
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
}

fn mix_device_key(pass_key: &mut [u8; KEY_LEN], device: &[u8; KEY_LEN]) {
    for (p, d) in pass_key.iter_mut().zip(device.iter()) {
        *p ^= *d;
    }
}

fn check_passphrase(passphrase: &str) -> Result<()> {
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(CoreError::WeakPassphrase);
    }
    Ok(())
}

fn encode_inbox_row(row: &InboxRow) -> Value {
    Value::Map(vec![
        (0, Value::Text(row.conv_id.clone())),
        (1, Value::Uint(row.conv_seq)),
        (2, Value::Text(row.text.clone())),
        (3, Value::Uint(row.sent_at)),
        (4, Value::Text(row.file_name.clone())),
        (5, Value::Text(row.file_mime.clone())),
        (6, Value::Bytes(row.file_bytes.clone())),
        (7, Value::Text(row.fetch_token.clone())),
        (8, Value::Text(row.kind.clone())),
        (9, Value::Text(row.emoji.clone())),
        (10, Value::Uint(row.target)),
        (11, Value::Uint(if row.hidden { 1 } else { 0 })),
        (12, Value::Uint(row.displayed_at)),
        (13, Value::Uint(if row.outgoing { 1 } else { 0 })),
        (14, Value::Text(row.sender_id.clone())),
        (15, Value::Text(row.sender_name.clone())),
        (16, Value::Uint(row.reply_to)),
    ])
}

fn decode_inbox_row(item: &Value) -> Result<InboxRow> {
    let Value::Map(m) = item else {
        return Err(CoreError::VaultCorrupt);
    };
    let text = |k: u64| -> Result<String> {
        Ok(cbor::expect_text(cbor::map_get(&m, k).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
            .to_owned())
    };
    let uint = |k: u64| -> Result<u64> {
        cbor::expect_uint(cbor::map_get(&m, k).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)
    };
    let bytes = |k: u64| -> Result<Vec<u8>> {
        Ok(cbor::expect_bytes(cbor::map_get(&m, k).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
            .to_vec())
    };
    Ok(InboxRow {
        conv_id: text(0)?,
        conv_seq: uint(1)?,
        text: text(2)?,
        sent_at: uint(3)?,
        file_name: text(4)?,
        file_mime: text(5)?,
        file_bytes: bytes(6)?,
        fetch_token: text(7)?,
        kind: text(8)?,
        emoji: text(9)?,
        target: uint(10)?,
        hidden: uint(11)? != 0,
        displayed_at: uint(12)?,
        // Missing keys → defaults (vaults written before these were stored).
        outgoing: match cbor::map_get(&m, 13) {
            Ok(v) => cbor::expect_uint(v).map_err(|_| CoreError::VaultCorrupt)? != 0,
            Err(_) => false,
        },
        sender_id: match cbor::map_get(&m, 14) {
            Ok(v) => cbor::expect_text(v)
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_owned(),
            Err(_) => String::new(),
        },
        sender_name: match cbor::map_get(&m, 15) {
            Ok(v) => cbor::expect_text(v)
                .map_err(|_| CoreError::VaultCorrupt)?
                .to_owned(),
            Err(_) => String::new(),
        },
        // Vaults written before replies existed lack key 16.
        reply_to: match cbor::map_get(&m, 16) {
            Ok(v) => cbor::expect_uint(v).map_err(|_| CoreError::VaultCorrupt)?,
            Err(_) => 0,
        },
    })
}

fn write_kdf(
    path: &Path,
    version: u64,
    salt: &[u8],
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<()> {
    let bytes = cbor::encode(&Value::Map(vec![
        (0, Value::Uint(version)),
        (1, Value::Bytes(salt.to_vec())),
        (2, Value::Uint(m_cost as u64)),
        (3, Value::Uint(t_cost as u64)),
        (4, Value::Uint(p_cost as u64)),
    ]));
    fs::write(path, bytes).map_err(vault_io)
}

fn read_kdf(path: &Path) -> Result<Kdf> {
    let bytes = fs::read(path).map_err(vault_io)?;
    let Value::Map(m) = cbor::decode(&bytes).map_err(|_| CoreError::VaultCorrupt)? else {
        return Err(CoreError::VaultCorrupt);
    };
    let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
        .map_err(|_| CoreError::VaultCorrupt)?;
    if version != KDF_VERSION && version != KDF_VERSION_PASSPHRASE_ONLY {
        return Err(CoreError::VaultCorrupt);
    }
    let salt = cbor::expect_bytes(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
        .map_err(|_| CoreError::VaultCorrupt)?
        .to_vec();
    if salt.len() < 8 {
        return Err(CoreError::VaultCorrupt);
    }
    let m_cost = cbor::expect_uint(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
        .map_err(|_| CoreError::VaultCorrupt)? as u32;
    let t_cost = cbor::expect_uint(cbor::map_get(&m, 3).map_err(|_| CoreError::VaultCorrupt)?)
        .map_err(|_| CoreError::VaultCorrupt)? as u32;
    let p_cost = cbor::expect_uint(cbor::map_get(&m, 4).map_err(|_| CoreError::VaultCorrupt)?)
        .map_err(|_| CoreError::VaultCorrupt)? as u32;
    Ok(Kdf {
        version,
        salt,
        m_cost,
        t_cost,
        p_cost,
    })
}

fn derive(
    passphrase: &str,
    salt: &[u8],
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<[u8; KEY_LEN]> {
    let params =
        Params::new(m_cost, t_cost, p_cost, Some(KEY_LEN)).map_err(|_| CoreError::VaultCorrupt)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; KEY_LEN];
    argon
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|_| CoreError::VaultCorrupt)?;
    Ok(key)
}

/// A store without its key file can never be opened again: the salt is gone. It is what is left
/// of a deleted vault, and must not stand in the way of a new one.
fn remove_orphan(store: &Path) -> Result<()> {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = store.as_os_str().to_owned();
        name.push(suffix);
        match fs::remove_file(&name) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(vault_io(e)),
            _ => {}
        }
    }
    Ok(())
}

fn open_cipher(path: &Path, key: &[u8; KEY_LEN], flags: OpenFlags) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, flags).map_err(map_sql)?;
    let pragma = format!("x'{}'", ids::to_hex(key));
    conn.pragma_update(None, "key", &pragma).map_err(map_sql)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
        row.get::<_, i64>(0)
    })
    .map_err(map_sql)?;
    Ok(conn)
}

fn map_sql(err: rusqlite::Error) -> CoreError {
    let s = err.to_string();
    if s.contains("not a database")
        || s.contains("file is encrypted")
        || s.contains("file is not a database")
    {
        CoreError::VaultLocked
    } else {
        CoreError::VaultIo(s)
    }
}

fn vault_io(err: std::io::Error) -> CoreError {
    CoreError::VaultIo(err.to_string())
}

/// Wipe key material. `zeroize` issues a volatile write the optimizer may not
/// elide as a dead store (CWE-14), unlike a plain `*b = 0` loop.
fn zero(key: &mut [u8]) {
    use zeroize::Zeroize;
    key.zeroize();
}
