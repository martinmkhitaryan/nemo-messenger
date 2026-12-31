use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error(transparent)]
    Wire(#[from] nemo_wire::WireError),
    #[error(transparent)]
    Signal(#[from] libsignal_protocol::SignalProtocolError),
    #[error("revocation mnemonic is invalid")]
    Mnemonic,
    #[error("no one-time PQXDH prekey; refuse new 1:1")]
    EmptyPrekeyStock,
    #[error("libsignal identity does not match the pinned contact")]
    IdentityMismatch,
    #[error("invalid libsignal key material")]
    BadKey,
    #[error("ciphertext is not a PQXDH or Double Ratchet message")]
    BadCiphertext,
    #[error("application text exceeds 8192 UTF-8 bytes")]
    TextTooLong,
    #[error("reaction emoji exceeds 32 UTF-8 bytes")]
    EmojiTooLong,
    #[error("ICE candidate is not relay-only")]
    DirectIceForbidden,
    #[error("DTLS fingerprint does not match the E2EE signaling claim")]
    DtlsFingerprintMismatch,
    #[error("call: {0}")]
    Call(String),
    #[error("mls: {0}")]
    Mls(String),
    #[error("MLS message epoch does not match the local group")]
    MlsWrongEpoch,
    #[error("own MLS Update is older than 72 hours; Update first")]
    StaleMlsUpdate,
    #[error("unframed MLS Remove is forbidden; use RemoveBundle")]
    UnframedRemove,
    #[error("external MLS join or External Commit is forbidden")]
    ExternalMlsJoin,
    #[error("MLS ReInit is forbidden")]
    MlsReinit,
    #[error("ciphersuite must be 0x0003")]
    WrongCiphersuite,
    #[error("RemoveBundle does not remove exactly the named credential_id")]
    BadRemoveBundle,
    #[error("an own MLS Commit is still waiting for the host to echo it")]
    PendingCommit,
    #[error("MLS leaf extension 0xF001/0xF002 missing, malformed, or changed")]
    LeafExtensionViolation,
    #[error("MLS leaf signature key changed without a SigningKeyReplace")]
    UnannouncedSignerChange,
    #[error("KeyPackage credential_id does not equal the host-reserved id")]
    CredentialIdMismatch,
    #[error("contact intro is unsigned or does not match the session key")]
    BadIntro,
    #[error("home response is unsigned or its signature does not verify")]
    UnsignedResponse,
    #[error("home server identity changed since it was pinned")]
    ServerPinMismatch,
    #[error("mailbox inner type is not what this path decrypts")]
    WrongMailboxType,
    #[error("Maximum privacy mode is not shipped")]
    MaximumNotShipped,
    #[error("cover traffic is not shipped in this mode")]
    CoverNotShipped,
    #[error("calls are unavailable in Maximum privacy mode")]
    CallsUnavailable,
    #[error("contact is revoked")]
    Revoked,
    #[error("bound invite requires the inviter and a valid invitee proof")]
    BoundInvite,
    #[error("group join is missing a valid invitee identity proof")]
    MissingInviteeProof,
    #[error("home-server binding seq went backwards")]
    BindingDowngrade,
    #[error("home server denied the request")]
    Denied,
    #[error("identity already registered on this home")]
    AlreadyRegistered,
    #[error("home HTTP status {0}")]
    HomeHttp(u16),
    #[error("home transport: {0}")]
    Transport(String),
    #[error("unknown contact")]
    UnknownContact,
    #[error("not registered with a home server")]
    NotRegistered,
    #[error("vault passphrase is too short")]
    WeakPassphrase,
    #[error("vault already exists")]
    VaultExists,
    #[error("vault is missing")]
    VaultMissing,
    #[error("vault passphrase is wrong or the file is corrupt")]
    VaultLocked,
    #[error("vault snapshot is corrupt")]
    VaultCorrupt,
    #[error("vault I/O: {0}")]
    VaultIo(String),
    #[error("no vault is attached")]
    VaultDetached,
}

impl CoreError {
    /// Failures that must not be transport-acked: the ciphertext is for a
    /// live group we cannot apply yet (N-09). Terminal 1:1 AEAD / unknown
    /// session are not retryable.
    pub fn mls_retryable(&self) -> bool {
        // Only genuinely transient conditions retry: an epoch a later row will
        // advance past, and our own pending commit that an echo resolves. Every
        // other MLS variant is a deterministic policy violation — retrying it
        // reprocesses the same bytes and fails identically, so a malicious member
        // could otherwise make a victim retry one bad row MAILBOX_MLS_RETRIES
        // times and stall the whole mailbox, 1:1 delivery included (M-1). Those
        // are terminal; the caller drops the row at once.
        matches!(self, Self::MlsWrongEpoch | Self::PendingCommit)
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

pub(crate) fn mls_err<E: std::fmt::Display>(err: E) -> CoreError {
    CoreError::Mls(err.to_string())
}
