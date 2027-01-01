//! Client-to-home HTTP (phase 8). The server crate is not a runtime dependency.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use nemo_wire::cbor::{self, Value};
use nemo_wire::envelope::{InnerEnvelope, MessageType, OuterEnvelope, TtlBucket};
use nemo_wire::ids::{self, IdentityId, ServerId, KEY_LEN};
use nemo_wire::prekey::SignedPrekey;
use nemo_wire::{
    AuthScope, ContactCard, DiscoveryRecord, GroupAdmit, GroupInvite, HomeServerBinding,
    RevocationStatement, ServerBundle, VerifyingKey, RESPONSE_NONCE_HEADER,
    RESPONSE_SIG_HEADER, verify_response,
};

use crate::call::TurnConfig;
use crate::discovery::{resolve_contact, ContactPin, Discovery, DISCOVERY_REFRESH_SECS};
use crate::error::{CoreError, Result};
use crate::identity::{Installation, PREKEY_RESTOCK_BELOW};
use crate::privacy::{
    calls_allowed, cover_interval_ms, dummy_outer, private_send_delay_ms, PrivacyMode,
    MAXIMUM_SLOT_MS,
};
use rand::Rng;

pub const FETCH_LIMIT: u64 = 64;

/// Idle bound for one `/v1/wakeup` frame wait (see `wait_wakeup`).
pub const WAKEUP_IDLE_TIMEOUT_SECS: u64 = 90;
const CARD_TTL_SECS: u64 = 30 * 24 * 3600;
/// Contacts stop accepting a binding once it expires, so renew at half-life.
pub const BINDING_RENEW_BEFORE_SECS: u64 = CARD_TTL_SECS / 2;
/// Wait between attempts at a [`MoveTodo`].
const MOVE_RETRY_SECS: u64 = 15 * 60;

#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub method: &'static str,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub trait HomeTransport: Send + Sync {
    fn call(&self, req: HttpRequest) -> impl Future<Output = Result<HttpResponse>> + Send;
    /// HTTP origin for a group that still lives on another home. In-process
    /// transports stay on `self`.
    fn redirect(&self, origin: &str) -> Option<Self>
    where
        Self: Sized,
    {
        let _ = origin;
        None
    }
    /// Route client→home through Tor SOCKS (High/Maximum, non-loopback).
    fn set_anonymous(&self, on: bool) {
        let _ = on;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostCred {
    pub credential_id: [u8; KEY_LEN],
    pub credential_secret: [u8; KEY_LEN],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostGroup {
    pub group_id: [u8; KEY_LEN],
    pub cred: HostCred,
    /// Group host HTTP origin. Empty means the current home (in-process tests).
    pub host_base: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostAccept {
    pub pending_id: [u8; KEY_LEN],
    pub cred: HostCred,
    pub invitee_binding: Option<[u8; KEY_LEN]>,
    pub salt: Option<[u8; KEY_LEN]>,
}

/// Live-member view of a pending join: reserved credential id and any
/// host-stored bound-invite material. Never includes the credential secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingLookup {
    pub credential_id: [u8; KEY_LEN],
    pub invitee_binding: Option<[u8; KEY_LEN]>,
    pub salt: Option<[u8; KEY_LEN]>,
}

impl HostAccept {
    pub fn encode(&self) -> Vec<u8> {
        let mut pairs = vec![
            (0, Value::Bytes(self.pending_id.to_vec())),
            (1, Value::Bytes(self.cred.credential_id.to_vec())),
            (2, Value::Bytes(self.cred.credential_secret.to_vec())),
        ];
        if let Some(b) = self.invitee_binding {
            pairs.push((3, Value::Bytes(b.to_vec())));
        }
        if let Some(s) = self.salt {
            pairs.push((4, Value::Bytes(s.to_vec())));
        }
        cbor::encode(&Value::Map(pairs))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let Value::Map(m) = cbor::decode(bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        Ok(Self {
            pending_id: ids::copy_fixed(
                cbor::expect_bytes(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?,
            )?,
            cred: HostCred {
                credential_id: ids::copy_fixed(
                    cbor::expect_bytes(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
                        .map_err(|_| CoreError::VaultCorrupt)?,
                )?,
                credential_secret: ids::copy_fixed(
                    cbor::expect_bytes(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
                        .map_err(|_| CoreError::VaultCorrupt)?,
                )?,
            },
            invitee_binding: match cbor::map_get_opt(&m, 3) {
                Some(v) => Some(ids::copy_fixed(
                    cbor::expect_bytes(v).map_err(|_| CoreError::VaultCorrupt)?,
                )?),
                None => None,
            },
            salt: match cbor::map_get_opt(&m, 4) {
                Some(v) => Some(ids::copy_fixed(
                    cbor::expect_bytes(v).map_err(|_| CoreError::VaultCorrupt)?,
                )?),
                None => None,
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnqueueResult {
    Local(u64),
    Queued,
}

#[derive(Clone, Debug)]
pub struct MailboxRow {
    pub seq: u64,
    pub inner: InnerEnvelope,
}

/// What a home that we left still had for us.
pub struct LeftHome<T> {
    transport: T,
    bundle: ServerBundle,
    cursor: u64,
    pub mail: Vec<MailboxRow>,
}

impl<T: HomeTransport> LeftHome<T> {
    async fn fetch_rest(&mut self, install: &Installation) -> Result<()> {
        loop {
            let rows = fetch_rows(&self.transport, &self.bundle, install, self.cursor).await?;
            let Some(last) = rows.last().filter(|last| last.seq > self.cursor) else {
                return Ok(());
            };
            self.cursor = last.seq;
            self.mail.extend(rows);
        }
    }

    /// Call this once the mail is saved: the home deletes it.
    pub async fn ack(&self, install: &Installation) -> Result<()> {
        ack_rows(&self.transport, &self.bundle, install, self.cursor).await
    }
}

/// A 1:1 peer we can send to after invite-first discovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredContact {
    pub pin: ContactPin,
    pub delivery_capability: [u8; KEY_LEN],
    pub dest_hpke: [u8; KEY_LEN],
    pub last_discovery_unix: u64,
    pub revoked: bool,
    /// HTTP origin of the peer's current home. Empty means this session's transport.
    pub home_origin: String,
}

/// Durable home-server binding: survives vault reopen (I2).
#[derive(Clone, Debug)]
pub struct HomeState {
    pub bundle: ServerBundle,
    pub cursor: u64,
    pub contacts: HashMap<IdentityId, StoredContact>,
    pub groups: Vec<HostGroup>,
    /// HTTP origin for [`HttpHome`]; empty when the transport is in-process.
    pub home_base: String,
    pub privacy: PrivacyMode,
    pub move_todo: MoveTodo,
}

/// Steps of a move that failed and must be retried. Until they succeed,
/// messages keep going to a mailbox nobody reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveTodo {
    /// Groups whose host still fans out to an earlier home, with the delivery
    /// capability minted for the new one. A retry uses it again: the home keeps
    /// every capability it hands out.
    pub groups: Vec<([u8; KEY_LEN], Option<[u8; KEY_LEN]>)>,
    /// Origins of earlier homes that still list the old binding.
    pub homes: Vec<String>,
}

impl HomeState {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut contacts = Vec::new();
        let mut ids: Vec<_> = self.contacts.keys().copied().collect();
        ids.sort();
        for id in ids {
            let c = &self.contacts[&id];
            contacts.push(Value::Map(vec![
                (0, Value::Bytes(id.to_vec())),
                (1, Value::Bytes(c.pin.identity_public_key.to_vec())),
                (2, Value::Bytes(c.pin.revocation_public_key.to_vec())),
                (3, Value::Uint(c.pin.seq)),
                (4, Value::Bytes(c.delivery_capability.to_vec())),
                (5, Value::Bytes(c.dest_hpke.to_vec())),
                (6, Value::Uint(c.last_discovery_unix)),
                (7, Value::Uint(u64::from(c.revoked))),
                (8, Value::Text(c.home_origin.clone())),
            ]));
        }
        let groups = self
            .groups
            .iter()
            .map(|g| {
                Value::Array(vec![
                    Value::Bytes(g.group_id.to_vec()),
                    Value::Bytes(g.cred.credential_id.to_vec()),
                    Value::Bytes(g.cred.credential_secret.to_vec()),
                    Value::Text(g.host_base.clone()),
                ])
            })
            .collect();
        Ok(cbor::encode(&Value::Map(vec![
            (0, Value::Uint(1)),
            (1, Value::Bytes(self.bundle.encode())),
            (2, Value::Uint(self.cursor)),
            (3, Value::Array(contacts)),
            (4, Value::Array(groups)),
            (5, Value::Text(self.home_base.clone())),
            (6, Value::Uint(privacy_to_u64(self.privacy))),
            (
                7,
                Value::Array(
                    self.move_todo
                        .groups
                        .iter()
                        .map(|(id, cap)| {
                            let keys = std::iter::once(id).chain(cap);
                            Value::Array(keys.map(|k| Value::Bytes(k.to_vec())).collect())
                        })
                        .collect(),
                ),
            ),
            (
                8,
                Value::Array(
                    self.move_todo
                        .homes
                        .iter()
                        .map(|h| Value::Text(h.clone()))
                        .collect(),
                ),
            ),
        ])))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let Value::Map(m) = cbor::decode(bytes).map_err(|_| CoreError::VaultCorrupt)? else {
            return Err(CoreError::VaultCorrupt);
        };
        let version = cbor::expect_uint(cbor::map_get(&m, 0).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        if version != 1 {
            return Err(CoreError::VaultCorrupt);
        }
        let bundle = ServerBundle::decode(
            cbor::expect_bytes(cbor::map_get(&m, 1).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?,
        )?;
        let cursor = cbor::expect_uint(cbor::map_get(&m, 2).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?;
        let mut contacts = HashMap::new();
        for item in cbor::expect_array(cbor::map_get(&m, 3).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
        {
            let Value::Map(cm) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            let id = ids::copy_fixed(
                cbor::expect_bytes(cbor::map_get(cm, 0).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            let pk = ids::copy_fixed(
                cbor::expect_bytes(cbor::map_get(cm, 1).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            let rpk = ids::copy_fixed(
                cbor::expect_bytes(cbor::map_get(cm, 2).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            let seq = cbor::expect_uint(cbor::map_get(cm, 3).map_err(|_| CoreError::VaultCorrupt)?)
                .map_err(|_| CoreError::VaultCorrupt)?;
            let cap = ids::copy_fixed(
                cbor::expect_bytes(cbor::map_get(cm, 4).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            let hpke = ids::copy_fixed(
                cbor::expect_bytes(cbor::map_get(cm, 5).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?,
            )?;
            let last =
                cbor::expect_uint(cbor::map_get(cm, 6).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?;
            let revoked =
                cbor::expect_uint(cbor::map_get(cm, 7).map_err(|_| CoreError::VaultCorrupt)?)
                    .map_err(|_| CoreError::VaultCorrupt)?
                    != 0;
            let home_origin = match cbor::map_get_opt(cm, 8) {
                Some(v) => cbor::expect_text(v)
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned(),
                None => String::new(),
            };
            contacts.insert(
                id,
                StoredContact {
                    pin: ContactPin {
                        identity_id: id,
                        identity_public_key: pk,
                        revocation_public_key: rpk,
                        seq,
                    },
                    delivery_capability: cap,
                    dest_hpke: hpke,
                    last_discovery_unix: last,
                    revoked,
                    home_origin,
                },
            );
        }
        let mut groups = Vec::new();
        for item in cbor::expect_array(cbor::map_get(&m, 4).map_err(|_| CoreError::VaultCorrupt)?)
            .map_err(|_| CoreError::VaultCorrupt)?
        {
            let Value::Array(row) = item else {
                return Err(CoreError::VaultCorrupt);
            };
            if row.len() != 3 && row.len() != 4 {
                return Err(CoreError::VaultCorrupt);
            }
            groups.push(HostGroup {
                group_id: ids::copy_fixed(cbor::expect_bytes(&row[0])?)?,
                cred: HostCred {
                    credential_id: ids::copy_fixed(cbor::expect_bytes(&row[1])?)?,
                    credential_secret: ids::copy_fixed(cbor::expect_bytes(&row[2])?)?,
                },
                host_base: if row.len() == 4 {
                    cbor::expect_text(&row[3])
                        .map_err(|_| CoreError::VaultCorrupt)?
                        .to_owned()
                } else {
                    String::new()
                },
            });
        }
        Ok(Self {
            bundle,
            cursor,
            contacts,
            groups,
            home_base: match cbor::map_get_opt(&m, 5) {
                Some(v) => cbor::expect_text(v)
                    .map_err(|_| CoreError::VaultCorrupt)?
                    .to_owned(),
                None => String::new(),
            },
            privacy: match cbor::map_get_opt(&m, 6) {
                Some(v) => {
                    privacy_from_u64(cbor::expect_uint(v).map_err(|_| CoreError::VaultCorrupt)?)?
                }
                None => PrivacyMode::Normal,
            },
            move_todo: MoveTodo {
                groups: match cbor::map_get_opt(&m, 7) {
                    Some(v) => cbor::expect_array(v)
                        .map_err(|_| CoreError::VaultCorrupt)?
                        .iter()
                        .map(|g| {
                            let key = |b: &Value| -> Result<[u8; KEY_LEN]> {
                                Ok(ids::copy_fixed(cbor::expect_bytes(b)?)?)
                            };
                            match cbor::expect_array(g)? {
                                [id] => Ok((key(id)?, None)),
                                [id, cap] => Ok((key(id)?, Some(key(cap)?))),
                                _ => Err(CoreError::VaultCorrupt),
                            }
                        })
                        .collect::<Result<_>>()?,
                    None => Vec::new(),
                },
                homes: match cbor::map_get_opt(&m, 8) {
                    Some(v) => cbor::expect_array(v)
                        .map_err(|_| CoreError::VaultCorrupt)?
                        .iter()
                        .map(|h| Ok(cbor::expect_text(h)?.to_owned()))
                        .collect::<Result<_>>()?,
                    None => Vec::new(),
                },
            },
        })
    }
}

pub struct HomeSession<T> {
    transport: T,
    pub install: Installation,
    pub bundle: ServerBundle,
    pub cursor: u64,
    pub contacts: HashMap<IdentityId, StoredContact>,
    pub groups: Vec<HostGroup>,
    pub home_base: String,
    pub privacy: PrivacyMode,
    move_todo: MoveTodo,
    left: Vec<LeftHome<T>>,
    /// Last look at our own binding on the home. In-memory, so every unlock looks.
    binding_checked_unix: u64,
    pending_outers: Mutex<Vec<OuterEnvelope>>,
    cover_next_ms: Mutex<u64>,
    last_real_ms: Mutex<u64>,
}

impl<T: HomeTransport> HomeSession<T> {
    /// Fetch the host bundle, mint a card, register the mailbox.
    pub async fn register(
        transport: T,
        mut install: Installation,
        now_unix: u64,
    ) -> Result<(Self, ContactCard)> {
        let bundle = fetch_bundle(&transport).await?;
        let card = Self::open_mailbox(&transport, &bundle, &mut install, now_unix).await?;
        Ok((
            Self {
                transport,
                install,
                bundle,
                cursor: 0,
                contacts: HashMap::new(),
                groups: Vec::new(),
                home_base: String::new(),
                privacy: PrivacyMode::Normal,
                move_todo: MoveTodo::default(),
                left: Vec::new(),
                binding_checked_unix: 0,
                pending_outers: Mutex::new(Vec::new()),
                cover_next_ms: Mutex::new(0),
                last_real_ms: Mutex::new(0),
            },
            card,
        ))
    }

    /// Register on a home, or pick up a registration there whose answer was
    /// lost. Leaves `binding_seq` alone on failure: a card signed ahead of what
    /// the home lists is refused by everyone who scans it.
    async fn open_mailbox(
        transport: &T,
        bundle: &ServerBundle,
        install: &mut Installation,
        now_unix: u64,
    ) -> Result<ContactCard> {
        let before = install.binding_seq();
        let expires_at = now_unix.saturating_add(CARD_TTL_SECS);
        let card = install.mint_card(bundle.server_hpke_public_key, &bundle.host, expires_at)?;
        let res = signed_call(
            transport,
            bundle,
            HttpRequest {
                method: "POST",
                path: "/v1/register".into(),
                headers: vec![],
                body: card.encode()?,
            },
        )
        .await
        .and_then(|res| check_empty(&res));
        let opened = match res {
            Ok(()) => Ok(card),
            Err(CoreError::AlreadyRegistered) => {
                Self::resume_mailbox(transport, bundle, install, before, expires_at).await
            }
            Err(e) => Err(e),
        };
        if opened.is_err() {
            install.set_binding_seq(before);
        }
        opened
    }

    /// The home already knows this identity. Use that mailbox if it is still ours.
    async fn resume_mailbox(
        transport: &T,
        bundle: &ServerBundle,
        install: &mut Installation,
        before: u64,
        expires_at: u64,
    ) -> Result<ContactCard> {
        let disc = Self::discovery_on(transport, bundle, install.identity_id()).await?;
        if disc.binding.server_id != bundle.server_id {
            // Moved away earlier; that mailbox is closed for good.
            return Err(CoreError::Denied);
        }
        // Owner-signed, so it also proves the mailbox still answers to us.
        let share = Self::mint_token_on(transport, bundle, install, "/v1/tokens/share").await?;
        // Above the previous home's seq, or that home would ignore the move.
        install.set_binding_seq(disc.binding.seq.max(before + 1));
        let card = install.card_with_share(
            bundle.server_hpke_public_key,
            &bundle.host,
            expires_at,
            share,
        )?;
        Self::post_binding(transport, &card).await?;
        Ok(card)
    }

    /// Same identity, new mailbox on `new_transport` (README §11). Contacts and
    /// groups stay; group **host** migration stays deferred.
    pub async fn rehome(
        &mut self,
        new_transport: T,
        new_base: &str,
        now_unix: u64,
    ) -> Result<ContactCard> {
        // Arm anonymity on the new transport BEFORE the first request to the new
        // (untrusted) home — `fetch_bundle` and `/v1/register` below — so
        // High/Maximum never leak the real IP while moving homes.
        let anon = matches!(self.privacy, PrivacyMode::High | PrivacyMode::Maximum)
            && !crate::tor::is_loopback_origin(new_base);
        new_transport.set_anonymous(anon);
        let bundle = fetch_bundle(&new_transport).await?;
        if bundle.server_id == self.bundle.server_id {
            return Err(CoreError::AlreadyRegistered);
        }
        let card =
            Self::open_mailbox(&new_transport, &bundle, &mut self.install, now_unix).await?;
        // The new mailbox is live, so the move is made. Nothing below may fail
        // it: a retry would only hear that we are already registered.
        let old_base = self.home_base.clone();
        for g in &mut self.groups {
            if g.host_base.is_empty() {
                g.host_base = old_base.clone();
            }
        }
        let old = std::mem::replace(&mut self.transport, new_transport);
        let old_bundle = std::mem::replace(&mut self.bundle, bundle);
        let old_cursor = std::mem::take(&mut self.cursor);
        self.set_home_base(new_base);
        self.binding_checked_unix = now_unix;
        // The new home has no prekeys of ours yet: the caller saves the vault,
        // then restocks.
        self.install.unlist_prekeys();
        self.move_todo.groups = self.groups.iter().map(|g| (g.group_id, None)).collect();
        // Groups first: the old home closes the mailbox once it sees the card.
        self.retry_group_fanout(Some((&old, &old_base))).await;
        let told = self.leave(old, old_bundle, old_cursor, &card).await;
        if told.is_err() && !old_base.is_empty() {
            self.move_todo.homes.push(old_base);
        }
        let new_base = self.home_base.clone();
        self.move_todo.homes.retain(|h| *h != new_base);
        Ok(card)
    }

    /// Tell a home that we moved, and take along what it still has for us.
    async fn leave(
        &mut self,
        transport: T,
        bundle: ServerBundle,
        cursor: u64,
        card: &ContactCard,
    ) -> Result<()> {
        let mut left = LeftHome {
            transport,
            bundle,
            cursor,
            mail: Vec::new(),
        };
        // Up to 0.15.0 a home deletes the mail as soon as it hears of the move.
        let told = match left.fetch_rest(&self.install).await {
            // It is gone. Waiting for it a second time helps nobody.
            Err(e @ CoreError::Transport(_)) => Err(e),
            _ => Self::post_binding(&left.transport, card).await,
        };
        if told.is_ok() {
            // Nothing new comes in there any more, so this is the last of it.
            let _ = left.fetch_rest(&self.install).await;
        }
        if !left.mail.is_empty() {
            self.left.push(left);
        }
        told
    }

    /// Mail from homes that we left, to be read and then acknowledged.
    pub fn take_left(&mut self) -> Vec<LeftHome<T>> {
        std::mem::take(&mut self.left)
    }

    /// Point each group in [`MoveTodo::groups`] at this mailbox. `old` is the
    /// home just left: its transport reaches the groups it hosts.
    async fn retry_group_fanout(&mut self, old: Option<(&T, &str)>) {
        let hpke = self.hpke_public();
        for (group_id, cap) in std::mem::take(&mut self.move_todo.groups) {
            let Some(g) = self.groups.iter().find(|g| g.group_id == group_id).cloned() else {
                continue;
            };
            let cap = match cap {
                Some(cap) => Some(cap),
                None => self.mint_contact().await.ok(),
            };
            let moved = match cap {
                Some(cap) => match old {
                    Some((old, base)) if g.host_base == base => {
                        Self::post_fanout(old, group_id, &g.cred, cap, hpke).await
                    }
                    _ if g.host_base.is_empty() || g.host_base == self.home_base => {
                        Self::post_fanout(&self.transport, group_id, &g.cred, cap, hpke).await
                    }
                    _ => match self.transport.redirect(&g.host_base) {
                        Some(host) => {
                            Self::post_fanout(&host, group_id, &g.cred, cap, hpke).await
                        }
                        None => Err(CoreError::Transport(format!(
                            "no transport for {}",
                            g.host_base
                        ))),
                    },
                },
                None => Err(CoreError::Transport("no capability yet".into())),
            };
            // `Denied` is final: we are no longer in that group. A host that
            // does not know our new home answers 424, and may know it later.
            if moved.is_err() && !matches!(moved, Err(CoreError::Denied)) {
                self.move_todo.groups.push((group_id, cap));
            }
        }
    }

    /// Finish steps left over from a move, then renew our binding when it is
    /// due. Returns true if the session changed and should be saved.
    ///
    /// Safe to call on every poll: a clean session looks at its binding once
    /// per [`DISCOVERY_REFRESH_SECS`].
    pub async fn maintain_home(&mut self, now_unix: u64) -> Result<bool> {
        let wait = if self.move_todo == MoveTodo::default() {
            DISCOVERY_REFRESH_SECS
        } else {
            MOVE_RETRY_SECS
        };
        if now_unix.saturating_sub(self.binding_checked_unix) < wait {
            return Ok(false);
        }
        let disc = match self.discovery(self.identity_id()).await {
            Err(CoreError::Denied) => {
                // This home does not know us. Asking on every poll won't help.
                self.binding_checked_unix = now_unix;
                return Ok(false);
            }
            disc => disc?,
        };
        self.binding_checked_unix = now_unix;
        let before = self.move_todo.clone();
        self.retry_group_fanout(None).await;
        for home in std::mem::take(&mut self.move_todo.homes) {
            let card = self.install.card_with_share(
                self.bundle.server_hpke_public_key,
                &self.bundle.host,
                now_unix.saturating_add(CARD_TTL_SECS),
                [0; KEY_LEN],
            )?;
            let told = match self.transport.redirect(&home) {
                Some(old) => match fetch_bundle(&old).await {
                    Ok(bundle) if bundle.server_id == self.bundle.server_id => Ok(()),
                    // Mail that was read already cannot be read again, so start at the front.
                    Ok(bundle) => self.leave(old, bundle, 0, &card).await,
                    Err(e) => Err(e),
                },
                None => Err(CoreError::Transport(format!("no transport for {home}"))),
            };
            if told.is_err() && !matches!(told, Err(CoreError::Denied)) {
                self.move_todo.homes.push(home);
            }
        }
        let retried = self.move_todo != before;
        let renewed = self.renew_binding(&disc, now_unix).await;
        if retried {
            return Ok(true);
        }
        renewed
    }

    async fn renew_binding(&mut self, disc: &Discovery, now_unix: u64) -> Result<bool> {
        let listed = &disc.binding;
        if disc.revocation.is_some() || listed.server_id != self.bundle.server_id {
            return Ok(false);
        }
        // Check the signature only; an expired binding is what this repairs.
        listed.verify(
            &self.install.verifying_key(),
            now_unix.min(listed.expires_at),
        )?;
        let before = self.install.binding_seq();
        // A renewal whose answer was lost still counted there.
        let current = listed.seq.max(before);
        self.install.set_binding_seq(current);
        if listed.expires_at > now_unix.saturating_add(BINDING_RENEW_BEFORE_SECS) {
            return Ok(current != before);
        }
        let card = self.install.mint_card(
            self.bundle.server_hpke_public_key,
            &self.bundle.host,
            now_unix.saturating_add(CARD_TTL_SECS),
        )?;
        if let Err(e) = Self::post_binding(&self.transport, &card).await {
            self.install.set_binding_seq(current);
            self.binding_checked_unix = 0;
            return Err(e);
        }
        Ok(true)
    }

    pub fn resume(transport: T, install: Installation, state: HomeState) -> Self {
        // Re-arm the anonymity flag from the restored privacy mode. The flag
        // lives on the freshly built transport (which defaults to off), so
        // without this an unlock in High/Maximum would send its first request —
        // and every request until the user re-toggles the setting — directly,
        // leaking the real IP to the untrusted home (ADR-0021 is fail-closed).
        let anonymous = matches!(state.privacy, PrivacyMode::High | PrivacyMode::Maximum)
            && !crate::tor::is_loopback_origin(&state.home_base);
        transport.set_anonymous(anonymous);
        Self {
            transport,
            install,
            bundle: state.bundle,
            cursor: state.cursor,
            contacts: state.contacts,
            groups: state.groups,
            home_base: state.home_base,
            privacy: state.privacy,
            move_todo: state.move_todo,
            left: Vec::new(),
            binding_checked_unix: 0,
            pending_outers: Mutex::new(Vec::new()),
            cover_next_ms: Mutex::new(0),
            last_real_ms: Mutex::new(0),
        }
    }

    pub fn snapshot(&self) -> HomeState {
        HomeState {
            bundle: self.bundle.clone(),
            cursor: self.cursor,
            contacts: self.contacts.clone(),
            groups: self.groups.clone(),
            home_base: self.home_base.clone(),
            privacy: self.privacy,
            move_todo: self.move_todo.clone(),
        }
    }

    pub fn set_privacy(&mut self, mode: PrivacyMode) -> Result<()> {
        self.privacy = mode;
        if let Some(wait) = cover_interval_ms(mode) {
            if let Ok(mut next) = self.cover_next_ms.lock() {
                *next = now_ms().saturating_add(wait);
            }
        }
        let anonymous = matches!(mode, PrivacyMode::High | PrivacyMode::Maximum)
            && !crate::tor::is_loopback_origin(&self.home_base);
        self.transport.set_anonymous(anonymous);
        Ok(())
    }

    pub fn calls_allowed(&self) -> bool {
        calls_allowed(self.privacy)
    }

    pub fn force_cover_now(&self) {
        if let Ok(mut next) = self.cover_next_ms.lock() {
            *next = 0;
        }
        if let Ok(mut last) = self.last_real_ms.lock() {
            *last = 0;
        }
    }

    pub fn set_home_base(&mut self, base: impl Into<String>) {
        self.home_base = base.into().trim_end_matches('/').to_string();
    }

    fn origin_for_binding(&self, binding: &HomeServerBinding) -> String {
        peer_http_origin(
            &binding.host,
            binding.server_id,
            &self.bundle.host,
            self.bundle.server_id,
            &self.home_base,
        )
    }

    async fn call_on(&self, origin: &str, req: HttpRequest) -> Result<HttpResponse> {
        let origin = origin.trim_end_matches('/');
        if origin.is_empty() || origin == self.home_base {
            return signed_call(&self.transport, &self.bundle, req).await;
        }
        match self.transport.redirect(origin) {
            Some(alt) => alt.call(req).await,
            None => Err(CoreError::Transport(format!("no transport for {origin}"))),
        }
    }

    pub async fn discovery_at(&self, origin: &str, identity_id: IdentityId) -> Result<Discovery> {
        let res = self
            .call_on(origin, discovery_request(identity_id))
            .await?;
        decode_discovery(&res)
    }

    async fn discovery_on(
        transport: &T,
        bundle: &ServerBundle,
        identity_id: IdentityId,
    ) -> Result<Discovery> {
        let res = signed_call(transport, bundle, discovery_request(identity_id)).await?;
        decode_discovery(&res)
    }

    pub async fn fetch_prekey_at(
        &self,
        origin: &str,
        share_token: [u8; KEY_LEN],
    ) -> Result<SignedPrekey> {
        let res = self
            .call_on(
                origin,
                HttpRequest {
                    method: "GET",
                    path: "/v1/prekeys".into(),
                    headers: vec![("nemo-token".into(), ids::to_hex(&share_token))],
                    body: vec![],
                },
            )
            .await?;
        Ok(SignedPrekey::decode(check_body(&res)?)?)
    }

    /// Fetch the current binding, start PQXDH, and remember the delivery address.
    pub async fn add_contact(
        &mut self,
        card: &ContactCard,
        delivery_capability: [u8; KEY_LEN],
        now_unix: u64,
    ) -> Result<()> {
        let origin = self.origin_for_binding(&card.binding);
        let disc = self.discovery_at(&origin, card.identity_id()).await?;
        let binding = resolve_contact(card, &disc, now_unix)?;
        let live_origin = self.origin_for_binding(&binding);
        let prekey = self.fetch_prekey_at(&live_origin, card.share_token).await?;
        self.install.start_session(card, &prekey, now_unix).await?;
        let mut pin = ContactPin::from_card(card);
        pin.seq = binding.seq;
        self.contacts.insert(
            card.identity_id(),
            StoredContact {
                pin,
                delivery_capability,
                dest_hpke: binding.server_hpke_public_key,
                last_discovery_unix: now_unix,
                revoked: false,
                home_origin: live_origin,
            },
        );
        Ok(())
    }

    /// Apply an inbound contact capability. With `intro`, upgrade a provisional
    /// sealed-sender peer into a writable `StoredContact` (README §20).
    pub fn apply_contact_capability(
        &mut self,
        session_peer: IdentityId,
        contact_capability: [u8; KEY_LEN],
        intro: Option<crate::CapabilityIntro>,
        now_unix: u64,
    ) -> Result<IdentityId> {
        let Some(intro) = intro else {
            let contact = self
                .contacts
                .get_mut(&session_peer)
                .ok_or(CoreError::UnknownContact)?;
            contact.delivery_capability = contact_capability;
            return Ok(session_peer);
        };

        // The identity claim must be signed by that identity over the
        // libsignal key of the session it arrived on (N-02).
        self.install
            .verify_capability_intro(&session_peer, &contact_capability, &intro)?;
        let real = intro.identity_id;

        if session_peer != real {
            // A different session may not take over an identity we already
            // hold a session with: that would re-route or inject messages.
            if let Some(existing) = self.install.peer_session_identity_key(&real) {
                if existing != intro.session_key {
                    return Err(CoreError::IdentityMismatch);
                }
            }
            self.install.rematerialize_peer(&session_peer, &real);
            if let Some(prev) = self.contacts.remove(&session_peer) {
                self.contacts.entry(real).or_insert(prev);
            }
        }

        // Where to look this identity up. Only a hint: the record found there
        // must still carry the pinned identity's signature.
        let hint = intro
            .home_host
            .as_deref()
            .filter(|h| nemo_wire::card::validate_host(h).is_ok())
            .map(|host| {
                peer_http_origin(
                    host,
                    ids::server_id(&intro.dest_hpke),
                    &self.bundle.host,
                    self.bundle.server_id,
                    &self.home_base,
                )
            });

        // An existing pin keeps its revocation key and binding seq unless the
        // intro moves forward; the identity key must be the pinned one.
        let (home_origin, revocation_public_key, seq) = match self.contacts.get(&real) {
            Some(c) => {
                if c.pin.identity_public_key != intro.identity_public_key {
                    return Err(CoreError::IdentityMismatch);
                }
                // CARD-1 defense-in-depth: the intro's revocation key is
                // identity-signed, and there is no revocation-key rotation, so a
                // pinned revocation key that disagrees with it was never genuine.
                if c.pin.revocation_public_key != intro.revocation_public_key {
                    return Err(CoreError::IdentityMismatch);
                }
                (
                    hint.unwrap_or_else(|| c.home_origin.clone()),
                    c.pin.revocation_public_key,
                    c.pin.seq.max(intro.binding_seq),
                )
            }
            None => (
                hint.unwrap_or_default(),
                intro.revocation_public_key,
                intro.binding_seq,
            ),
        };

        self.contacts.insert(
            real,
            StoredContact {
                pin: ContactPin {
                    identity_id: real,
                    identity_public_key: intro.identity_public_key,
                    revocation_public_key,
                    seq,
                },
                delivery_capability: contact_capability,
                dest_hpke: intro.dest_hpke,
                last_discovery_unix: now_unix,
                revoked: false,
                home_origin,
            },
        );
        Ok(real)
    }

    pub async fn refresh_contact(&mut self, peer: &IdentityId, now_unix: u64) -> Result<()> {
        let origin = self
            .contacts
            .get(peer)
            .map(|c| c.home_origin.clone())
            .unwrap_or_default();
        let mut disc = self.discovery_at(&origin, *peer).await?;
        disc.verify(now_unix)?;
        let own_host = self.bundle.host.clone();
        let own_server = self.bundle.server_id;
        let own_base = self.home_base.clone();
        let contact = self
            .contacts
            .get_mut(peer)
            .ok_or(CoreError::UnknownContact)?;
        if disc.revocation.is_some() {
            // ADR-0004: a revocation must be verifiable independently of the
            // server. `disc.verify` only proves the statement is self-consistent
            // with the keys the server returned, so a malicious home could mint a
            // fresh identity + revocation key and forge a revocation for anyone.
            // Only honour it when it is signed by the *pinned* revocation key for
            // the *pinned* identity of this contact.
            if disc.identity_public_key == contact.pin.identity_public_key
                && disc.revocation_public_key == contact.pin.revocation_public_key
            {
                contact.revoked = true;
                return Err(CoreError::Revoked);
            }
            // L-3: a revocation signed by any other key is not this contact's; a
            // malicious home must not be able to attach one to an honest contact's
            // discovery to hard-fail every refresh and DoS the 1:1 channel. Drop it
            // and refresh the pinned binding as if no revocation were present (the
            // pinned keys are unchanged, so a real revocation is still honoured).
            disc.revocation = None;
        }
        let binding = contact.pin.refresh(&disc, now_unix)?;
        contact.dest_hpke = binding.server_hpke_public_key;
        contact.home_origin = peer_http_origin(
            &binding.host,
            binding.server_id,
            &own_host,
            own_server,
            &own_base,
        );
        contact.last_discovery_unix = now_unix;
        Ok(())
    }

    /// Fetch discovery and refuse a valid revocation.
    ///
    /// Known contacts are checked on their pinned home. Unknown identities are
    /// checked on this home; `Denied` there is not revocation (they may live
    /// elsewhere).
    pub async fn check_discovery_not_revoked(
        &self,
        identity_id: IdentityId,
        now_unix: u64,
    ) -> Result<()> {
        let origin = self
            .contacts
            .get(&identity_id)
            .map(|c| c.home_origin.as_str())
            .filter(|s| !s.is_empty());
        match self.discovery_at(origin.unwrap_or(""), identity_id).await {
            Ok(disc) => {
                disc.verify(now_unix)?;
                match self.contacts.get(&identity_id) {
                    Some(c) => {
                        // A revocation for a pinned contact is only trusted when
                        // it is signed by that contact's pinned revocation key;
                        // otherwise the untrusted home could forge one (see
                        // `refresh_contact`).
                        if disc.revocation.is_some()
                            && (disc.identity_public_key != c.pin.identity_public_key
                                || disc.revocation_public_key != c.pin.revocation_public_key)
                        {
                            return Ok(());
                        }
                        disc.check_not_revoked()
                    }
                    // A3: a non-contact has no pinned revocation key, so any
                    // revocation the home attaches here is unverifiable and
                    // forgeable — the home could fabricate one to abort an admit.
                    // `refresh_mls_identities` already skips non-contacts for
                    // exactly this reason; match it and treat the result as
                    // not-revoked. A real fix needs identity-signed revocation-key
                    // material pinned at the group layer (deferred).
                    None => Ok(()),
                }
            }
            Err(CoreError::Denied) if origin.is_none() => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Stale 1:1 pins (ADR-0004). Returns identities newly marked revoked this pass.
    pub async fn refresh_idle_discovery(&mut self, now_unix: u64) -> Vec<IdentityId> {
        let own = self.identity_id();
        let peers: Vec<_> = self.contacts.keys().copied().collect();
        let mut newly = Vec::new();
        for id in peers {
            if id == own {
                continue;
            }
            let Some(c) = self.contacts.get(&id) else {
                continue;
            };
            if c.revoked {
                continue;
            }
            let stale = now_unix.saturating_sub(c.last_discovery_unix) >= DISCOVERY_REFRESH_SECS;
            if !stale {
                continue;
            }
            match self.refresh_contact(&id, now_unix).await {
                Ok(()) => {}
                Err(CoreError::Revoked) => newly.push(id),
                Err(_) => {}
            }
        }
        newly
    }

    pub fn revoked_contact_ids(&self) -> Vec<IdentityId> {
        self.contacts
            .iter()
            .filter(|(_, c)| c.revoked)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Discovery revoke check for an identity that may not be a 1:1 contact.
    pub async fn identity_is_revoked(&self, identity_id: IdentityId, now_unix: u64) -> bool {
        matches!(
            self.check_discovery_not_revoked(identity_id, now_unix)
                .await,
            Err(CoreError::Revoked)
        )
    }

    /// Same stale window as 1:1 `send_to`. Contacts that are revoked fail closed.
    pub async fn refresh_mls_identities(
        &mut self,
        ids: &[IdentityId],
        now_unix: u64,
    ) -> Result<()> {
        let own = self.identity_id();
        for id in ids {
            if *id == own {
                continue;
            }
            if let Some(c) = self.contacts.get(id) {
                if c.revoked {
                    return Err(CoreError::Revoked);
                }
                let stale =
                    now_unix.saturating_sub(c.last_discovery_unix) >= DISCOVERY_REFRESH_SECS;
                if stale {
                    self.refresh_contact(id, now_unix).await?;
                }
            } else {
                // #3 mitigation: a non-contact has no pin, so a revocation the
                // home reports for it cannot be verified, and a malicious home
                // could forge one to fail-close this call and freeze group
                // operations. Skip non-contacts here instead of trusting the
                // home's answer; a verifiable discovery-to-identity binding is
                // tracked separately. (Pin-verified contacts above still
                // fail-close on a real revocation.)
            }
        }
        Ok(())
    }

    pub async fn issue_turn(&self) -> Result<TurnConfig> {
        let auth = self.owner_header("POST", "/v1/turn", &[])?;
        let res = signed_call(
            &self.transport,
            &self.bundle,
            HttpRequest {
                method: "POST",
                path: "/v1/turn".into(),
                headers: vec![("nemo-owner".into(), auth)],
                body: vec![],
            },
        )
        .await?;
        let m = expect_map(check_body(&res)?)?;
        Ok(TurnConfig {
            url: cbor::expect_text(cbor::map_get(&m, 0)?)?.to_owned(),
            username: cbor::expect_text(cbor::map_get(&m, 1)?)?.to_owned(),
            credential: cbor::expect_text(cbor::map_get(&m, 2)?)?.to_owned(),
            bind: TurnConfig::ice_bind(),
        })
    }

    /// Refresh stale pins, then encrypt `plaintext` into a sealed mailbox
    /// envelope **without** posting it. The Double Ratchet advances here, so the
    /// caller MUST durably persist session state before posting the returned
    /// envelope: a crash between the post and the persist would, on restart,
    /// re-use the same ratchet step for a different message (message-key / nonce
    /// reuse). See the `nemo-ffi` send paths.
    pub async fn prepare_send(
        &mut self,
        peer: &IdentityId,
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
        now_unix: u64,
    ) -> Result<OuterEnvelope> {
        let stale = match self.contacts.get(peer) {
            None => return Err(CoreError::UnknownContact),
            Some(c) if c.revoked => return Err(CoreError::Revoked),
            Some(c) => now_unix.saturating_sub(c.last_discovery_unix) >= DISCOVERY_REFRESH_SECS,
        };
        if stale {
            self.refresh_contact(peer, now_unix).await?;
        }
        let contact = self.contacts.get(peer).ok_or(CoreError::UnknownContact)?;
        if contact.revoked {
            return Err(CoreError::Revoked);
        }
        let dest_hpke = contact.dest_hpke;
        let cap = contact.delivery_capability;
        self.install
            .encrypt_to_mailbox(peer, &dest_hpke, cap, ttl_bucket, plaintext)
            .await
    }

    pub async fn send_to(
        &mut self,
        peer: &IdentityId,
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
        now_unix: u64,
    ) -> Result<EnqueueResult> {
        let outer = self
            .prepare_send(peer, ttl_bucket, plaintext, now_unix)
            .await?;
        self.post_envelope(&outer).await
    }

    /// Like [`send_to`] but never holds the Private batch window (calls, acks).
    pub async fn send_to_now(
        &mut self,
        peer: &IdentityId,
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
        now_unix: u64,
    ) -> Result<EnqueueResult> {
        let outer = self
            .prepare_send_now(peer, ttl_bucket, plaintext, now_unix)
            .await?;
        self.post_envelope_now(&outer).await
    }

    /// Checks + 1:1 encrypt for the no-batch path, without posting, so the
    /// caller can persist the advanced ratchet before the ciphertext goes out.
    pub async fn prepare_send_now(
        &mut self,
        peer: &IdentityId,
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
        now_unix: u64,
    ) -> Result<OuterEnvelope> {
        let stale = match self.contacts.get(peer) {
            None => return Err(CoreError::UnknownContact),
            Some(c) if c.revoked => return Err(CoreError::Revoked),
            Some(c) => now_unix.saturating_sub(c.last_discovery_unix) >= DISCOVERY_REFRESH_SECS,
        };
        if stale {
            self.refresh_contact(peer, now_unix).await?;
        }
        let contact = self.contacts.get(peer).ok_or(CoreError::UnknownContact)?;
        if contact.revoked {
            return Err(CoreError::Revoked);
        }
        let dest_hpke = contact.dest_hpke;
        let cap = contact.delivery_capability;
        self.install
            .encrypt_to_mailbox(peer, &dest_hpke, cap, ttl_bucket, plaintext)
            .await
    }

    /// 1:1 file: same contact path as [`send_to`], padded to an A* DR envelope.
    pub async fn send_attachment(
        &mut self,
        peer: &IdentityId,
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
        now_unix: u64,
    ) -> Result<EnqueueResult> {
        let outer = self
            .prepare_attachment(peer, ttl_bucket, plaintext, now_unix)
            .await?;
        self.post_envelope(&outer).await
    }

    /// Checks + 1:1 attachment encrypt without posting, so the caller can
    /// persist the advanced ratchet before the ciphertext goes out.
    pub async fn prepare_attachment(
        &mut self,
        peer: &IdentityId,
        ttl_bucket: TtlBucket,
        plaintext: &[u8],
        now_unix: u64,
    ) -> Result<OuterEnvelope> {
        let stale = match self.contacts.get(peer) {
            None => return Err(CoreError::UnknownContact),
            Some(c) if c.revoked => return Err(CoreError::Revoked),
            Some(c) => now_unix.saturating_sub(c.last_discovery_unix) >= DISCOVERY_REFRESH_SECS,
        };
        if stale {
            self.refresh_contact(peer, now_unix).await?;
        }
        let contact = self.contacts.get(peer).ok_or(CoreError::UnknownContact)?;
        if contact.revoked {
            return Err(CoreError::Revoked);
        }
        let dest_hpke = contact.dest_hpke;
        let cap = contact.delivery_capability;
        self.install
            .encrypt_attachment_to_mailbox(peer, &dest_hpke, cap, ttl_bucket, plaintext)
            .await
    }

    /// Publish one-time prekeys until the stock is above the restock floor.
    /// With a vault, save between [`Self::mint_restock`] and
    /// [`Self::publish_prekeys`] instead.
    pub async fn restock_publish(&mut self) -> Result<usize> {
        let blobs = self.mint_restock(PREKEY_RESTOCK_BELOW).await?;
        self.publish_prekeys(&blobs).await?;
        Ok(blobs.len())
    }

    /// Mint the one-time prekeys missing for a stock of `target`. Save the
    /// vault before publishing them: a prekey whose private half is lost in a
    /// crash makes the first message of whoever draws it unreadable.
    pub async fn mint_restock(&mut self, target: usize) -> Result<Vec<SignedPrekey>> {
        let _ = self.install.maybe_rotate_signed_prekey(now_unix())?;
        let missing = target.saturating_sub(self.install.unused_one_time_prekeys());
        if missing > 0 {
            // Offline: do not pile up prekeys that cannot be published.
            fetch_bundle(&self.transport).await?;
        }
        (0..missing).map(|_| self.install.mint_prekey()).collect()
    }

    pub async fn publish_prekeys(&mut self, blobs: &[SignedPrekey]) -> Result<()> {
        for blob in blobs {
            self.upload_prekey(blob).await?;
        }
        Ok(())
    }

    pub async fn submit_revocation(&self, stmt: &RevocationStatement) -> Result<()> {
        let res = signed_call(
            &self.transport,
            &self.bundle,
            HttpRequest {
                method: "POST",
                path: "/v1/revocation".into(),
                headers: vec![],
                body: stmt.encode(),
            },
        )
        .await?;
        check_empty(&res)
    }

    pub fn hpke_public(&self) -> [u8; KEY_LEN] {
        self.bundle.server_hpke_public_key
    }

    pub fn identity_id(&self) -> IdentityId {
        self.install.identity_id()
    }

    pub async fn discovery(&self, identity_id: IdentityId) -> Result<Discovery> {
        self.discovery_at(&self.home_base, identity_id).await
    }

    pub async fn publish_prekey(&mut self) -> Result<()> {
        let blob = self.install.mint_prekey()?;
        self.upload_prekey(&blob).await
    }

    async fn upload_prekey(&mut self, blob: &SignedPrekey) -> Result<()> {
        let prekey_id = blob.prekey_id as u32;
        let body = blob.encode();
        let auth = self.owner_header("POST", "/v1/prekeys", &body)?;
        let res = signed_call(
            &self.transport,
            &self.bundle,
            HttpRequest {
                method: "POST",
                path: "/v1/prekeys".into(),
                headers: vec![("nemo-owner".into(), auth)],
                body,
            },
        )
        .await?;
        check_empty(&res)?;
        self.install.prekey_listed(prekey_id);
        Ok(())
    }

    pub async fn fetch_prekey(&self, share_token: [u8; KEY_LEN]) -> Result<SignedPrekey> {
        self.fetch_prekey_at(&self.home_base, share_token).await
    }

    pub async fn mint_contact(&self) -> Result<[u8; KEY_LEN]> {
        self.mint_token("/v1/tokens/contact").await
    }

    pub async fn mint_share(&self) -> Result<[u8; KEY_LEN]> {
        self.mint_token("/v1/tokens/share").await
    }

    /// New `nemo:1:` card whose share token is live on this home (ADR-0007).
    pub async fn mint_share_card(&mut self, now_unix: u64) -> Result<ContactCard> {
        let share_token = self.mint_share().await?;
        self.install.card_with_share(
            self.bundle.server_hpke_public_key,
            &self.bundle.host,
            now_unix.saturating_add(CARD_TTL_SECS),
            share_token,
        )
    }

    /// Fetch, decrypt 1:1 rows against known contacts, ack.
    pub async fn ingest_mailbox(&mut self) -> Result<Vec<(IdentityId, Vec<u8>)>> {
        let rows = self.fetch_mailbox().await?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let contacts: Vec<_> = self.contacts.keys().copied().collect();
        let mut opened = Vec::new();
        for row in &rows {
            match self.install.decrypt_incoming(&row.inner, &contacts).await {
                Ok(item) => opened.push(item),
                Err(CoreError::WrongMailboxType) => {}
                Err(_) => {}
            }
        }
        self.ack().await?;
        Ok(opened)
    }

    async fn mint_token(&self, path: &str) -> Result<[u8; KEY_LEN]> {
        Self::mint_token_on(&self.transport, &self.bundle, &self.install, path).await
    }

    async fn mint_token_on(
        transport: &T,
        bundle: &ServerBundle,
        install: &Installation,
        path: &str,
    ) -> Result<[u8; KEY_LEN]> {
        let auth = owner_header(install, bundle, "POST", path, &[])?;
        let res = signed_call(
            transport,
            bundle,
            HttpRequest {
                method: "POST",
                path: path.into(),
                headers: vec![("nemo-owner".into(), auth)],
                body: vec![],
            },
        )
        .await?;
        let m = expect_map(check_body(&res)?)?;
        read_key(&m, 0)
    }

    pub async fn post_envelope(&self, outer: &OuterEnvelope) -> Result<EnqueueResult> {
        self.post_envelope_maybe_batch(outer, true).await
    }

    /// Call signaling skips Private batching so ringing is not delayed up to 5 s.
    pub async fn post_envelope_now(&self, outer: &OuterEnvelope) -> Result<EnqueueResult> {
        self.post_envelope_maybe_batch(outer, false).await
    }

    async fn post_envelope_maybe_batch(
        &self,
        outer: &OuterEnvelope,
        batch: bool,
    ) -> Result<EnqueueResult> {
        if batch && matches!(self.privacy, PrivacyMode::Private | PrivacyMode::High) {
            self.pending_outers
                .lock()
                .map_err(|_| CoreError::Transport("outbox lock".into()))?
                .push(outer.clone());
            let delay = std::time::Duration::from_millis(private_send_delay_ms());
            tokio::time::sleep(delay).await;
            return self.flush_private_outbox().await;
        }
        self.post_one_envelope(outer, false).await
    }

    async fn flush_private_outbox(&self) -> Result<EnqueueResult> {
        let batch = {
            let mut g = self
                .pending_outers
                .lock()
                .map_err(|_| CoreError::Transport("outbox lock".into()))?;
            std::mem::take(&mut *g)
        };
        if batch.is_empty() {
            return Ok(EnqueueResult::Queued);
        }
        let mut last = EnqueueResult::Queued;
        for outer in batch {
            last = self.post_one_envelope(&outer, false).await?;
        }
        Ok(last)
    }

    async fn post_one_envelope(&self, outer: &OuterEnvelope, cover: bool) -> Result<EnqueueResult> {
        debug_assert!(
            cover || !self.install.persist_tracked() || !self.install.ratchet_unpersisted(),
            "1:1 ciphertext posted before the advanced ratchet was persisted; a crash here would reuse a message key (persist before post)"
        );
        let body = outer.encode();
        let auth = self.owner_header("POST", "/v1/envelopes", &body)?;
        let res = signed_call(
            &self.transport,
            &self.bundle,
            HttpRequest {
                method: "POST",
                path: "/v1/envelopes".into(),
                headers: vec![("nemo-owner".into(), auth)],
                body,
            },
        )
        .await?;
        if !cover {
            if let Ok(mut last) = self.last_real_ms.lock() {
                *last = now_ms();
            }
        }
        let m = expect_map(check_body(&res)?)?;
        match cbor::expect_text(cbor::map_get(&m, 0)?)? {
            "ok" => Ok(EnqueueResult::Local(cbor::expect_uint(cbor::map_get(
                &m, 1,
            )?)?)),
            "queued" => Ok(EnqueueResult::Queued),
            _ => Err(CoreError::HomeHttp(res.status)),
        }
    }

    /// Emit a dummy envelope when High/Maximum is due and a contact exists.
    pub async fn pump_cover(&self) -> Result<usize> {
        let Some(wait) = cover_interval_ms(self.privacy) else {
            return Ok(0);
        };
        let now = now_ms();
        {
            let mut next = self
                .cover_next_ms
                .lock()
                .map_err(|_| CoreError::Transport("cover lock".into()))?;
            if now < *next {
                return Ok(0);
            }
            *next = now.saturating_add(wait);
        }
        if self.privacy == PrivacyMode::Maximum {
            let last = self
                .last_real_ms
                .lock()
                .map_err(|_| CoreError::Transport("cover lock".into()))?;
            if now.saturating_sub(*last) < MAXIMUM_SLOT_MS {
                return Ok(0);
            }
        }
        let Some(contact) = self.contacts.values().find(|c| !c.revoked) else {
            return Ok(0);
        };
        let dummy = dummy_outer(&contact.dest_hpke, contact.delivery_capability)?;
        self.post_one_envelope(&dummy, true).await?;
        Ok(1)
    }

    pub async fn fetch_mailbox(&mut self) -> Result<Vec<MailboxRow>> {
        let rows =
            fetch_rows(&self.transport, &self.bundle, &self.install, self.cursor).await?;
        if let Some(last) = rows.last() {
            self.cursor = last.seq;
        }
        Ok(rows)
    }

    pub async fn ack(&self) -> Result<()> {
        ack_rows(&self.transport, &self.bundle, &self.install, self.cursor).await
    }

    pub async fn create_group(
        &self,
        signing_pk: [u8; KEY_LEN],
        delivery_capability: [u8; KEY_LEN],
    ) -> Result<HostGroup> {
        let body = cbor::encode(&Value::Map(vec![
            (0, Value::Bytes(signing_pk.to_vec())),
            (1, Value::Bytes(delivery_capability.to_vec())),
            (2, Value::Bytes(self.hpke_public().to_vec())),
        ]));
        let auth = self.owner_header("POST", "/v1/groups", &body)?;
        let res = signed_call(
            &self.transport,
            &self.bundle,
            HttpRequest {
                method: "POST",
                path: "/v1/groups".into(),
                headers: vec![("nemo-owner".into(), auth)],
                body,
            },
        )
        .await?;
        let m = expect_map(check_body(&res)?)?;
        Ok(HostGroup {
            group_id: read_key(&m, 0)?,
            cred: HostCred {
                credential_id: read_key(&m, 1)?,
                credential_secret: read_key(&m, 2)?,
            },
            host_base: self.home_base.clone(),
        })
    }

    pub async fn group_append(
        &self,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        type_: MessageType,
        body: Vec<u8>,
    ) -> Result<u64> {
        let payload = cbor::encode(&Value::Map(vec![
            (0, Value::Bytes(cred.credential_id.to_vec())),
            (1, Value::Bytes(cred.credential_secret.to_vec())),
            (2, Value::Uint(u64::from(type_ as u8))),
            (3, Value::Bytes(body)),
        ]));
        let res = self
            .call_group(
                group_id,
                HttpRequest {
                    method: "POST",
                    path: format!("/v1/groups/{}/append", ids::to_hex(&group_id)),
                    headers: vec![],
                    body: payload,
                },
            )
            .await?;
        let m = expect_map(check_body(&res)?)?;
        Ok(cbor::expect_uint(cbor::map_get(&m, 0)?)?)
    }

    pub async fn store_invite(
        &self,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        invite: &GroupInvite,
    ) -> Result<()> {
        let body = cbor::encode(&Value::Map(vec![
            (0, Value::Bytes(cred.credential_id.to_vec())),
            (1, Value::Bytes(cred.credential_secret.to_vec())),
            (2, Value::Bytes(invite.encode())),
        ]));
        let res = self
            .call_group(
                group_id,
                HttpRequest {
                    method: "POST",
                    path: format!("/v1/groups/{}/invites", ids::to_hex(&group_id)),
                    headers: vec![],
                    body,
                },
            )
            .await?;
        check_empty(&res)
    }

    pub async fn accept_invite(
        &self,
        group_id: [u8; KEY_LEN],
        nonce: [u8; KEY_LEN],
    ) -> Result<HostAccept> {
        let body = cbor::encode(&Value::Map(vec![(0, Value::Bytes(nonce.to_vec()))]));
        let res = signed_call(
            &self.transport,
            &self.bundle,
            HttpRequest {
                method: "POST",
                path: format!("/v1/groups/{}/accept", ids::to_hex(&group_id)),
                headers: vec![],
                body,
            },
        )
        .await?;
        let m = expect_map(check_body(&res)?)?;
        let invitee_binding = match cbor::map_get_opt(&m, 3) {
            Some(v) => Some(ids::copy_fixed(cbor::expect_bytes(v)?)?),
            None => None,
        };
        let salt = match cbor::map_get_opt(&m, 4) {
            Some(v) => Some(ids::copy_fixed(cbor::expect_bytes(v)?)?),
            None => None,
        };
        Ok(HostAccept {
            pending_id: read_key(&m, 0)?,
            cred: HostCred {
                credential_id: read_key(&m, 1)?,
                credential_secret: read_key(&m, 2)?,
            },
            invitee_binding,
            salt,
        })
    }

    /// Host-stored pending join: reserved credential id and bound-invite salt.
    /// Admitters MUST use this instead of joiner-supplied binding (N-08).
    pub async fn lookup_pending(
        &self,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        pending_id: [u8; KEY_LEN],
    ) -> Result<PendingLookup> {
        let body = cbor::encode(&Value::Map(vec![
            (0, Value::Bytes(cred.credential_id.to_vec())),
            (1, Value::Bytes(cred.credential_secret.to_vec())),
            (2, Value::Bytes(pending_id.to_vec())),
        ]));
        let res = self
            .call_group(
                group_id,
                HttpRequest {
                    method: "POST",
                    path: format!("/v1/groups/{}/pending-lookup", ids::to_hex(&group_id)),
                    headers: vec![],
                    body,
                },
            )
            .await?;
        let m = expect_map(check_body(&res)?)?;
        Ok(PendingLookup {
            credential_id: read_key(&m, 0)?,
            invitee_binding: match cbor::map_get_opt(&m, 1) {
                Some(v) => Some(ids::copy_fixed(cbor::expect_bytes(v)?)?),
                None => None,
            },
            salt: match cbor::map_get_opt(&m, 2) {
                Some(v) => Some(ids::copy_fixed(cbor::expect_bytes(v)?)?),
                None => None,
            },
        })
    }

    pub async fn admit(
        &self,
        group_id: [u8; KEY_LEN],
        admitter: &HostCred,
        admit: &GroupAdmit,
        joiner_signing_pk: [u8; KEY_LEN],
        joiner_capability: [u8; KEY_LEN],
        joiner_hpke: [u8; KEY_LEN],
    ) -> Result<[u8; KEY_LEN]> {
        let body = cbor::encode(&Value::Map(vec![
            (0, Value::Bytes(admitter.credential_id.to_vec())),
            (1, Value::Bytes(admitter.credential_secret.to_vec())),
            (2, Value::Bytes(admit.encode())),
            (3, Value::Bytes(joiner_signing_pk.to_vec())),
            (4, Value::Bytes(joiner_capability.to_vec())),
            (5, Value::Bytes(joiner_hpke.to_vec())),
        ]));
        let res = self
            .call_group(
                group_id,
                HttpRequest {
                    method: "POST",
                    path: format!("/v1/groups/{}/admit", ids::to_hex(&group_id)),
                    headers: vec![],
                    body,
                },
            )
            .await?;
        let m = expect_map(check_body(&res)?)?;
        read_key(&m, 0)
    }

    pub async fn refresh_fanout(
        &self,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        delivery_capability: [u8; KEY_LEN],
        home_hpke_public: [u8; KEY_LEN],
    ) -> Result<()> {
        let origin = self.group_origin(group_id);
        if let Some(alt) = self.transport.redirect(&origin) {
            Self::post_fanout(&alt, group_id, cred, delivery_capability, home_hpke_public).await
        } else {
            Self::post_fanout(
                &self.transport,
                group_id,
                cred,
                delivery_capability,
                home_hpke_public,
            )
            .await
        }
    }

    async fn post_fanout(
        transport: &T,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        delivery_capability: [u8; KEY_LEN],
        home_hpke_public: [u8; KEY_LEN],
    ) -> Result<()> {
        let body = cbor::encode(&Value::Map(vec![
            (0, Value::Bytes(cred.credential_id.to_vec())),
            (1, Value::Bytes(cred.credential_secret.to_vec())),
            (2, Value::Bytes(delivery_capability.to_vec())),
            (3, Value::Bytes(home_hpke_public.to_vec())),
        ]));
        let res = transport
            .call(HttpRequest {
                method: "POST",
                path: format!("/v1/groups/{}/fanout", ids::to_hex(&group_id)),
                headers: vec![],
                body,
            })
            .await?;
        check_empty(&res)
    }

    async fn post_binding(transport: &T, card: &ContactCard) -> Result<()> {
        let res = transport
            .call(HttpRequest {
                method: "POST",
                path: "/v1/binding".into(),
                headers: vec![],
                body: card.encode()?,
            })
            .await?;
        check_empty(&res)
    }

    pub async fn upload_file(
        &self,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        fetch_token: [u8; KEY_LEN],
        body: Vec<u8>,
    ) -> Result<()> {
        let res = self
            .call_group(
                group_id,
                HttpRequest {
                    method: "POST",
                    path: format!(
                        "/v1/groups/{}/files/{}",
                        ids::to_hex(&group_id),
                        ids::to_hex(&fetch_token)
                    ),
                    headers: vec![
                        ("nemo-cred-id".into(), ids::to_hex(&cred.credential_id)),
                        (
                            "nemo-cred-secret".into(),
                            ids::to_hex(&cred.credential_secret),
                        ),
                    ],
                    body,
                },
            )
            .await?;
        check_empty(&res)
    }

    pub async fn fetch_file(
        &self,
        group_id: [u8; KEY_LEN],
        cred: &HostCred,
        fetch_token: [u8; KEY_LEN],
    ) -> Result<Vec<u8>> {
        let res = self
            .call_group(
                group_id,
                HttpRequest {
                    method: "GET",
                    path: format!(
                        "/v1/groups/{}/files/{}",
                        ids::to_hex(&group_id),
                        ids::to_hex(&fetch_token)
                    ),
                    headers: vec![
                        ("nemo-cred-id".into(), ids::to_hex(&cred.credential_id)),
                        (
                            "nemo-cred-secret".into(),
                            ids::to_hex(&cred.credential_secret),
                        ),
                    ],
                    body: vec![],
                },
            )
            .await?;
        Ok(check_body(&res)?.to_vec())
    }

    /// A group we come back to keeps its place: the vault pairs these with the
    /// MLS groups by position.
    pub fn remember_group(&mut self, group: HostGroup) {
        match self.groups.iter_mut().find(|g| g.group_id == group.group_id) {
            Some(known) => *known = group,
            None => self.groups.push(group),
        }
    }

    fn group_origin(&self, group_id: [u8; KEY_LEN]) -> String {
        self.groups
            .iter()
            .find(|g| g.group_id == group_id)
            .map(|g| g.host_base.clone())
            .unwrap_or_default()
    }

    async fn call_group(&self, group_id: [u8; KEY_LEN], req: HttpRequest) -> Result<HttpResponse> {
        let origin = self.group_origin(group_id);
        if let Some(alt) = self.transport.redirect(&origin) {
            alt.call(req).await
        } else {
            signed_call(&self.transport, &self.bundle, req).await
        }
    }

    fn owner_header(&self, method: &str, path: &str, body: &[u8]) -> Result<String> {
        owner_header(&self.install, &self.bundle, method, path, body)
    }

    /// Carries the durable fetch cursor so the home only wakes us for mail
    /// newer than what this client already consumed.
    fn wakeup_owner_header(&self) -> Result<String> {
        let scope = AuthScope::header(self.bundle.server_id, "GET", "/v1/wakeup", &[]);
        let auth = self
            .install
            .mailbox_owner_auth(self.cursor, 1, now_unix(), scope)?;
        Ok(ids::to_hex(&auth.encode()))
    }
}

impl HomeSession<HttpHome> {
    pub fn wakeup_handle(&self) -> Result<(HttpHome, String)> {
        Ok((self.transport.clone(), self.wakeup_owner_header()?))
    }

    /// Block until the home sends one wakeup frame. Payload MUST be empty (ADR-0020).
    pub async fn wait_wakeup(&self) -> Result<Vec<u8>> {
        let (home, auth) = self.wakeup_handle()?;
        home.wait_wakeup(&auth).await
    }
}

fn owner_header(
    install: &Installation,
    bundle: &ServerBundle,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<String> {
    let scope = AuthScope::header(bundle.server_id, method, path, body);
    let auth = install.mailbox_owner_auth(0, 1, now_unix(), scope)?;
    Ok(ids::to_hex(&auth.encode()))
}

fn discovery_request(identity_id: IdentityId) -> HttpRequest {
    HttpRequest {
        method: "GET",
        path: format!("/v1/discovery/{}", ids::to_hex(&identity_id)),
        headers: vec![],
        body: vec![],
    }
}

fn decode_discovery(res: &HttpResponse) -> Result<Discovery> {
    let rec = DiscoveryRecord::decode(check_body(res)?)?;
    Ok(Discovery {
        identity_public_key: rec.identity_public_key,
        revocation_public_key: rec.revocation_public_key,
        binding: rec.binding,
        revocation: rec.revocation,
    })
}

async fn fetch_bundle<T: HomeTransport>(transport: &T) -> Result<ServerBundle> {
    let mut nonce = [0u8; KEY_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let res = transport
        .call(HttpRequest {
            method: "GET",
            path: "/v1/bundle".into(),
            headers: vec![(RESPONSE_NONCE_HEADER.into(), ids::to_hex(&nonce))],
            body: vec![],
        })
        .await?;
    let bundle = ServerBundle::decode(check_body(&res)?)?;
    bundle.verify()?;
    verify_signed_response(&bundle, &nonce, &res)?;
    Ok(bundle)
}

/// The next page of our mailbox after `cursor`.
async fn fetch_rows<T: HomeTransport>(
    transport: &T,
    bundle: &ServerBundle,
    install: &Installation,
    cursor: u64,
) -> Result<Vec<MailboxRow>> {
    let scope = AuthScope::body(bundle.server_id, "POST", "/v1/mailbox/fetch");
    let auth = install.mailbox_owner_auth(cursor, FETCH_LIMIT, now_unix(), scope)?;
    let res = signed_call(
        transport,
        bundle,
        HttpRequest {
            method: "POST",
            path: "/v1/mailbox/fetch".into(),
            headers: vec![],
            body: auth.encode(),
        },
    )
    .await?;
    let Value::Array(items) = cbor::decode(check_body(&res)?)? else {
        return Err(CoreError::Wire(nemo_wire::WireError::Cbor(
            "fetch must be an array",
        )));
    };
    let mut rows = Vec::new();
    for item in items {
        let Value::Map(m) = item else {
            return Err(CoreError::Wire(nemo_wire::WireError::Cbor("fetch row")));
        };
        let seq = cbor::expect_uint(cbor::map_get(&m, 0)?)?;
        let inner = InnerEnvelope::decode_padded(cbor::expect_bytes(cbor::map_get(&m, 1)?)?)?;
        rows.push(MailboxRow { seq, inner });
    }
    Ok(rows)
}

/// The home deletes everything up to `cursor`.
async fn ack_rows<T: HomeTransport>(
    transport: &T,
    bundle: &ServerBundle,
    install: &Installation,
    cursor: u64,
) -> Result<()> {
    let scope = AuthScope::body(bundle.server_id, "POST", "/v1/mailbox/ack");
    let auth = install.mailbox_owner_auth(cursor, 1, now_unix(), scope)?;
    let res = signed_call(
        transport,
        bundle,
        HttpRequest {
            method: "POST",
            path: "/v1/mailbox/ack".into(),
            headers: vec![],
            body: auth.encode(),
        },
    )
    .await?;
    check_empty(&res)
}

async fn signed_call<T: HomeTransport>(
    transport: &T,
    bundle: &ServerBundle,
    mut req: HttpRequest,
) -> Result<HttpResponse> {
    let mut nonce = [0u8; KEY_LEN];
    rand::rng().fill_bytes(&mut nonce);
    req.headers
        .push((RESPONSE_NONCE_HEADER.into(), ids::to_hex(&nonce)));
    let res = transport.call(req).await?;
    verify_signed_response(bundle, &nonce, &res)?;
    Ok(res)
}

fn verify_signed_response(
    bundle: &ServerBundle,
    nonce: &[u8; KEY_LEN],
    res: &HttpResponse,
) -> Result<()> {
    let Some(sig_hex) = res.header(RESPONSE_SIG_HEADER) else {
        return Err(CoreError::UnsignedResponse);
    };
    let sig = ids::from_hex(sig_hex).map_err(|_| CoreError::UnsignedResponse)?;
    let sig: [u8; 64] = ids::copy_fixed(&sig).map_err(|_| CoreError::UnsignedResponse)?;
    let pk = VerifyingKey::from_bytes(&bundle.server_sign_public_key)
        .map_err(|_| CoreError::UnsignedResponse)?;
    verify_response(&pk, nonce, res.status, &res.body, &sig)
        .map_err(|_| CoreError::UnsignedResponse)?;
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_millis() as u64
}

fn check_empty(res: &HttpResponse) -> Result<()> {
    check_status(res).map(|_| ())
}

fn check_body(res: &HttpResponse) -> Result<&[u8]> {
    check_status(res)?;
    Ok(&res.body)
}

fn check_status(res: &HttpResponse) -> Result<()> {
    match res.status {
        200 | 204 => Ok(()),
        401 | 403 => Err(CoreError::Denied),
        409 => Err(CoreError::AlreadyRegistered),
        other => Err(CoreError::HomeHttp(other)),
    }
}

fn expect_map(bytes: &[u8]) -> Result<Vec<(u64, Value)>> {
    match cbor::decode(bytes)? {
        Value::Map(m) => Ok(m),
        _ => Err(CoreError::Wire(nemo_wire::WireError::Cbor("expected map"))),
    }
}

fn read_key(m: &[(u64, Value)], k: u64) -> Result<[u8; KEY_LEN]> {
    Ok(ids::copy_fixed(cbor::expect_bytes(cbor::map_get(m, k)?)?)?)
}

/// Outbound HTTPS/HTTP to a home server. TLS identity is the bundle, not Web PKI.
#[derive(Clone)]
pub struct HttpHome {
    client: reqwest::Client,
    tls: Arc<rustls::ClientConfig>,
    base: String,
    anonymous: Arc<AtomicBool>,
    /// [`STALL_TIMEOUT`], except in tests.
    stall: std::time::Duration,
}

/// Longest silence from a home that is still accepted.
const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Slowest upload that is still given time to finish.
const MIN_UPLOAD_BYTES_SEC: u64 = 16 * 1024;

impl HttpHome {
    pub fn new(base: impl Into<String>) -> Result<Self> {
        let base = base.into().trim_end_matches('/').to_string();
        if base.starts_with("http://") && !crate::tor::allow_cleartext_http(&base) {
            return Err(CoreError::Transport(
                "cleartext HTTP is only allowed on loopback".into(),
            ));
        }
        let tls = tls_config_bundle_is_identity()?;
        // Caddy `tls internal` (and any other Web PKI) is transport, not identity
        // (ADR-0033). Clients authenticate the home via ServerBundle HPKE.
        //
        // Bounded waits: with no timeouts an unreachable home (off-LAN,
        // dead host) hangs every send/fetch — which holds the engine lock
        // and stalls the shell — until TCP gives up minutes later. Fail fast
        // so the UI can report "server unreachable" instead of freezing.
        // `call` bounds the rest: how long a reply may stall, not how long a
        // large one may take.
        let client = reqwest::Client::builder()
            .http1_only()
            .connect_timeout(std::time::Duration::from_secs(8))
            .use_preconfigured_tls(tls.as_ref().clone())
            .build()
            .map_err(|e| CoreError::Transport(e.to_string()))?;
        Ok(Self {
            client,
            tls,
            base,
            anonymous: Arc::new(AtomicBool::new(false)),
            stall: STALL_TIMEOUT,
        })
    }

    /// Long-lived `/v1/wakeup`. Returns the next binary frame (must be empty).
    ///
    /// The frame wait is bounded by [WAKEUP_IDLE_TIMEOUT_SECS]: an idle socket
    /// must not outlive interest in it. Callers only hold the connection while
    /// a given vault is unlocked; after wipe/lock the old call would otherwise
    /// block forever on a dead mailbox and strand its thread (reconnects also
    /// keep NAT bindings warm). Every caller already retries errors, so a
    /// timeout is just a prompt reconnect.
    pub async fn wait_wakeup(&self, owner_header: &str) -> Result<Vec<u8>> {
        if self.anonymous.load(Ordering::Relaxed) && !crate::tor::is_loopback_origin(&self.base) {
            // High/Maximum privacy: the wakeup WebSocket has no SOCKS/Tor path and
            // would carry the owner identity (`nemo-owner`) over a direct TCP
            // connection, revealing the real IP to the untrusted home. Fail closed
            // — callers fall back to polling, which goes through the anonymized
            // `call` path (ADR-0021). Pace like a normal idle wait (rather than
            // returning instantly) so a caller that immediately retries cannot
            // busy-loop on the error.
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            return Err(CoreError::Transport(
                "wakeup disabled in anonymous mode".into(),
            ));
        }
        use futures::StreamExt;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        use tokio_tungstenite::tungstenite::Message as WsMsg;
        use tokio_tungstenite::{connect_async, connect_async_tls_with_config, Connector};

        let ws_url = wakeup_url(&self.base);
        let use_tls = ws_url.starts_with("wss://");
        let mut req = ws_url
            .into_client_request()
            .map_err(|e| CoreError::Transport(e.to_string()))?;
        req.headers_mut().insert(
            "nemo-owner",
            owner_header
                .parse()
                .map_err(|e| CoreError::Transport(format!("{e}")))?,
        );
        let (mut ws, _) = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            async {
                if use_tls {
                    connect_async_tls_with_config(
                        req,
                        None,
                        false,
                        Some(Connector::Rustls(self.tls.clone())),
                    )
                    .await
                } else {
                    connect_async(req).await
                }
            },
        )
        .await
        .map_err(|_| CoreError::Transport("home connect timed out".into()))?
        .map_err(|e| CoreError::Transport(e.to_string()))?;
        loop {
            let next = tokio::time::timeout(
                std::time::Duration::from_secs(WAKEUP_IDLE_TIMEOUT_SECS),
                ws.next(),
            )
            .await
            .map_err(|_| CoreError::Transport("wakeup idle-timeout".into()))?;
            match next {
                Some(Ok(WsMsg::Binary(b))) => {
                    if !b.is_empty() {
                        return Err(CoreError::Transport("wakeup frame must be empty".into()));
                    }
                    return Ok(b.to_vec());
                }
                Some(Ok(WsMsg::Ping(_) | WsMsg::Pong(_) | WsMsg::Frame(_))) => {}
                Some(Ok(WsMsg::Close(_))) | None => {
                    return Err(CoreError::Transport("wakeup closed".into()));
                }
                Some(Err(e)) => return Err(CoreError::Transport(e.to_string())),
                Some(Ok(WsMsg::Text(_))) => {
                    return Err(CoreError::Transport("wakeup must be binary".into()));
                }
            }
        }
    }
}

/// HTTP origin for a peer home. Same `server_id` stays on this session's
/// transport (`own_base`, empty in-process). Otherwise `NEMO_HOST_ORIGINS`
/// (`host=http://127.0.0.1:1,other=http://…`) or `{http|https}://{host}`.
pub fn peer_http_origin(
    peer_host: &str,
    peer_server: ServerId,
    own_host: &str,
    own_server: ServerId,
    own_base: &str,
) -> String {
    if peer_server == own_server {
        return own_base.trim_end_matches('/').to_string();
    }
    if let Some(over) = host_origin_override(peer_host) {
        return over;
    }
    let _ = own_host;
    let host = peer_host.trim_end_matches('/');
    let loopback = crate::tor::is_loopback_origin(&format!("http://{host}"))
        || crate::tor::is_loopback_origin(&format!("https://{host}"));
    // Cleartext only for loopback, or in debug when this session is already
    // on http (in-process tests). Release builds always use https off-loopback.
    if own_base.starts_with("http://") && (loopback || cfg!(debug_assertions)) {
        format!("http://{host}")
    } else {
        format!("https://{host}")
    }
}

/// Debug-only origin map. Ignored in release. Cleartext URLs are refused
/// unless they point at loopback.
fn host_origin_override(host: &str) -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let raw = std::env::var("NEMO_HOST_ORIGINS").ok()?;
    for part in raw.split(',') {
        let (h, url) = part.split_once('=')?;
        if h.trim() != host {
            continue;
        }
        let url = url.trim().trim_end_matches('/');
        if url.starts_with("http://") && !crate::tor::is_loopback_origin(url) {
            continue;
        }
        return Some(url.to_string());
    }
    None
}

pub(crate) fn wakeup_url(base: &str) -> String {
    if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}/v1/wakeup")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}/v1/wakeup")
    } else {
        format!("{base}/v1/wakeup")
    }
}

/// Web PKI is not server identity (ADR-0002 / ADR-0033). Accept Caddy `tls internal`.
fn tls_config_bundle_is_identity() -> Result<Arc<rustls::ClientConfig>> {
    let provider = rustls::crypto::ring::default_provider();
    let cfg = rustls::ClientConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .map_err(|e| CoreError::Transport(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(WebPkiIsNotIdentity))
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

#[derive(Debug)]
struct WebPkiIsNotIdentity;

impl rustls::client::danger::ServerCertVerifier for WebPkiIsNotIdentity {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl HomeTransport for HttpHome {
    fn redirect(&self, origin: &str) -> Option<Self> {
        let origin = origin.trim_end_matches('/');
        if origin.is_empty() {
            return None;
        }
        let home = HttpHome::new(origin).ok()?;
        let anon =
            self.anonymous.load(Ordering::Relaxed) && !crate::tor::is_loopback_origin(origin);
        home.anonymous.store(anon, Ordering::Relaxed);
        Some(home)
    }

    fn set_anonymous(&self, on: bool) {
        self.anonymous.store(on, Ordering::Relaxed);
    }

    async fn call(&self, req: HttpRequest) -> Result<HttpResponse> {
        if self.anonymous.load(Ordering::Relaxed) && !crate::tor::is_loopback_origin(&self.base) {
            return crate::tor::call(&self.base, &req, Arc::clone(&self.tls)).await;
        }
        let method = req
            .method
            .parse::<reqwest::Method>()
            .map_err(|e| CoreError::Transport(e.to_string()))?;
        let url = format!("{}{}", self.base, req.path);
        let mut builder = self.client.request(method, url);
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if req.method == "POST" {
            builder = builder.header("content-type", "application/cbor");
        }
        // The answer starts after the whole request is up.
        let upload = std::time::Duration::from_secs(req.body.len() as u64 / MIN_UPLOAD_BYTES_SEC);
        let mut res = within(self.stall + upload, builder.body(req.body).send()).await?;
        let status = res.status().as_u16();
        let mut headers = Vec::new();
        for (k, v) in res.headers() {
            if let Ok(v) = v.to_str() {
                headers.push((k.as_str().to_string(), v.to_string()));
            }
        }
        let mut body = Vec::new();
        while let Some(chunk) = within(self.stall, res.chunk()).await? {
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse {
            status,
            body,
            headers,
        })
    }
}

async fn within<T>(
    limit: std::time::Duration,
    step: impl Future<Output = reqwest::Result<T>>,
) -> Result<T> {
    tokio::time::timeout(limit, step)
        .await
        .map_err(|_| CoreError::Transport("home timed out".into()))?
        .map_err(|e| CoreError::Transport(e.to_string()))
}

fn privacy_to_u64(mode: PrivacyMode) -> u64 {
    match mode {
        PrivacyMode::Normal => 0,
        PrivacyMode::Private => 1,
        PrivacyMode::High => 2,
        PrivacyMode::Maximum => 3,
    }
}

fn privacy_from_u64(v: u64) -> Result<PrivacyMode> {
    match v {
        0 => Ok(PrivacyMode::Normal),
        1 => Ok(PrivacyMode::Private),
        2 => Ok(PrivacyMode::High),
        3 => Ok(PrivacyMode::Maximum),
        _ => Err(CoreError::VaultCorrupt),
    }
}

#[cfg(test)]
mod wakeup_url_tests {
    use super::{peer_http_origin, wakeup_url};

    #[test]
    fn https_home_wakeup_is_wss() {
        assert_eq!(
            wakeup_url("https://localhost:8443"),
            "wss://localhost:8443/v1/wakeup"
        );
        assert_eq!(
            wakeup_url("http://127.0.0.1:8787"),
            "ws://127.0.0.1:8787/v1/wakeup"
        );
    }

    #[test]
    fn http_home_cleartext_only_loopback_or_android_emulator() {
        assert!(super::HttpHome::new("http://127.0.0.1:8787").is_ok());
        assert!(super::HttpHome::new("http://localhost:8787").is_ok());
        assert!(super::HttpHome::new("http://example.invalid:8787").is_err());
        assert!(super::HttpHome::new("https://example.invalid:8443").is_ok());
        let emulator = super::HttpHome::new("http://10.0.2.2:18787");
        assert_eq!(emulator.is_ok(), cfg!(target_os = "android"));
    }

    #[test]
    fn peer_origin_stays_on_own_home_when_server_matches() {
        let sid = [1u8; 32];
        assert_eq!(
            peer_http_origin("other.example", sid, "local", sid, "http://127.0.0.1:9"),
            "http://127.0.0.1:9"
        );
    }

    #[test]
    fn peer_origin_uses_https_host_when_homes_differ() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert_eq!(
            peer_http_origin(
                "bob.example",
                b,
                "alice.example",
                a,
                "https://alice.example"
            ),
            "https://bob.example"
        );
        assert_eq!(
            peer_http_origin("home-b", b, "home-a", a, "http://home-a"),
            if cfg!(debug_assertions) {
                "http://home-b"
            } else {
                "https://home-b"
            }
        );
    }
}

#[cfg(test)]
mod stall_tests {
    use super::{HomeTransport, HttpHome, HttpRequest};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // In real time: a paused clock also jumps while a socket is still busy, and
    // then a slow machine reports a timeout that never happened.
    #[tokio::test]
    async fn slow_download_finishes_but_a_stalled_one_does_not() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut home = HttpHome::new(format!("http://{}", listener.local_addr().unwrap())).unwrap();
        home.stall = Duration::from_secs(2);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap();
                    let stall = buf[..n].starts_with(b"GET /stall");
                    let head = b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\n";
                    sock.write_all(head).await.unwrap();
                    // Longer than the limit in all, but never silent for that long.
                    for _ in 0..5 {
                        if stall {
                            std::future::pending::<()>().await;
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        sock.write_all(b"x").await.unwrap();
                    }
                });
            }
        });
        let get = |path: &str| HttpRequest {
            method: "GET",
            path: path.into(),
            headers: vec![],
            body: vec![],
        };
        let (slow, stalled) = tokio::join!(home.call(get("/slow")), home.call(get("/stall")));
        assert_eq!(slow.unwrap().body, b"xxxxx");
        let err = stalled.unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
    }
}
