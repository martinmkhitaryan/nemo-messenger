//! Client discovery checks. Servers are untrusted; verify every row.

use nemo_wire::card::{ContactCard, HomeServerBinding};
use nemo_wire::ids::{IdentityId, ServerId, KEY_LEN};
use nemo_wire::{RevocationStatement, VerifyingKey};

use crate::error::{CoreError, Result};

/// MUST refresh at least this often (phase 2 §8).
pub const DISCOVERY_REFRESH_SECS: u64 = 12 * 3600;
/// SHOULD refresh this often.
pub const DISCOVERY_REFRESH_SHOULD_SECS: u64 = 4 * 3600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub identity_public_key: [u8; KEY_LEN],
    pub revocation_public_key: [u8; KEY_LEN],
    pub binding: HomeServerBinding,
    pub revocation: Option<RevocationStatement>,
}

impl Discovery {
    pub fn identity_id(&self) -> IdentityId {
        nemo_wire::identity_id(&self.identity_public_key)
    }

    pub fn verify(&self, now_unix: u64) -> Result<()> {
        let pk = VerifyingKey::from_bytes(&self.identity_public_key)
            .map_err(|_| CoreError::Wire(nemo_wire::WireError::Signature))?;
        self.binding.verify(&pk, now_unix)?;
        if let Some(stmt) = &self.revocation {
            let rpk = RevocationStatement::verifying_key(&self.revocation_public_key)?;
            stmt.verify(&rpk)?;
            if stmt.identity_id != self.identity_id() {
                return Err(CoreError::IdentityMismatch);
            }
        }
        Ok(())
    }

    pub fn check_not_revoked(&self) -> Result<()> {
        if self.revocation.is_some() {
            Err(CoreError::Revoked)
        } else {
            Ok(())
        }
    }
}

/// First contact: current binding comes from discovery, not the card snapshot.
pub fn resolve_contact(
    card: &ContactCard,
    discovery: &Discovery,
    now_unix: u64,
) -> Result<HomeServerBinding> {
    card.verify(now_unix)?;
    discovery.verify(now_unix)?;
    if discovery.identity_public_key != card.identity_public_key {
        return Err(CoreError::IdentityMismatch);
    }
    if discovery.revocation_public_key != card.revocation_public_key {
        return Err(CoreError::IdentityMismatch);
    }
    discovery.check_not_revoked()?;
    if discovery.binding.seq < card.binding.seq {
        return Err(CoreError::BindingDowngrade);
    }
    Ok(discovery.binding.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactPin {
    pub identity_id: IdentityId,
    pub identity_public_key: [u8; KEY_LEN],
    pub revocation_public_key: [u8; KEY_LEN],
    pub seq: u64,
}

impl ContactPin {
    pub fn from_card(card: &ContactCard) -> Self {
        Self {
            identity_id: card.identity_id(),
            identity_public_key: card.identity_public_key,
            revocation_public_key: card.revocation_public_key,
            seq: card.binding.seq,
        }
    }

    /// Pin the highest accepted seq. A lower discovery seq is an alert, not a downgrade.
    pub fn refresh(&mut self, discovery: &Discovery, now_unix: u64) -> Result<HomeServerBinding> {
        discovery.verify(now_unix)?;
        if discovery.identity_public_key != self.identity_public_key {
            return Err(CoreError::IdentityMismatch);
        }
        discovery.check_not_revoked()?;
        if discovery.binding.seq < self.seq {
            return Err(CoreError::BindingDowngrade);
        }
        self.seq = discovery.binding.seq;
        Ok(discovery.binding.clone())
    }
}

/// How a `binding_gossip` application message compares to a pinned contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingGossipCheck {
    Match,
    Ahead,
    Conflict,
}

pub fn classify_binding_gossip(
    pin_seq: u64,
    pin_server: ServerId,
    gossip_seq: u64,
    gossip_server: ServerId,
) -> BindingGossipCheck {
    if gossip_seq == pin_seq && gossip_server == pin_server {
        BindingGossipCheck::Match
    } else if gossip_seq > pin_seq {
        BindingGossipCheck::Ahead
    } else if gossip_seq < pin_seq && gossip_server == pin_server {
        // Sent before the peer renewed the same home. Old news, not a split.
        BindingGossipCheck::Match
    } else {
        BindingGossipCheck::Conflict
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nemo_wire::ids;
    use nemo_wire::SigningKey;

    fn signed_pair(sk: &SigningKey, rev_pk: [u8; 32], seq: u64) -> (ContactCard, Discovery) {
        let hpke = [9u8; 32];
        let binding = HomeServerBinding::sign(
            sk,
            HomeServerBinding {
                server_id: ids::server_id(&hpke),
                server_hpke_public_key: hpke,
                host: "nemo.example".into(),
                seq,
                expires_at: 1_800_000_000,
                signature: [0; 64],
            },
        )
        .unwrap();
        let card = ContactCard {
            identity_public_key: sk.verifying_key().to_bytes(),
            revocation_public_key: rev_pk,
            share_token: [1u8; 32],
            binding: binding.clone(),
        };
        let discovery = Discovery {
            identity_public_key: card.identity_public_key,
            revocation_public_key: card.revocation_public_key,
            binding,
            revocation: None,
        };
        (card, discovery)
    }

    #[test]
    fn resolve_uses_discovery_binding() {
        let sk = SigningKey::generate(&mut rand::rng());
        let rev = SigningKey::generate(&mut rand::rng());
        let (card, discovery) = signed_pair(&sk, rev.verifying_key().to_bytes(), 1);
        let b = resolve_contact(&card, &discovery, 1_700_000_000).unwrap();
        assert_eq!(b.seq, 1);
    }

    #[test]
    fn lower_seq_is_downgrade() {
        let sk = SigningKey::generate(&mut rand::rng());
        let rev = SigningKey::generate(&mut rand::rng());
        let pk = rev.verifying_key().to_bytes();
        let (card, _) = signed_pair(&sk, pk, 2);
        let (_, discovery) = signed_pair(&sk, pk, 1);
        assert!(matches!(
            resolve_contact(&card, &discovery, 1_700_000_000),
            Err(CoreError::BindingDowngrade)
        ));
    }

    #[test]
    fn revoked_refuses_session_and_admit() {
        let sk = SigningKey::generate(&mut rand::rng());
        let rev = SigningKey::generate(&mut rand::rng());
        let (card, mut discovery) = signed_pair(&sk, rev.verifying_key().to_bytes(), 1);
        discovery.revocation =
            Some(RevocationStatement::sign(&rev, card.identity_id(), 1_700_000_000).unwrap());
        assert!(matches!(
            resolve_contact(&card, &discovery, 1_700_000_000),
            Err(CoreError::Revoked)
        ));
        let mut pin = ContactPin::from_card(&card);
        assert!(matches!(
            pin.refresh(&discovery, 1_700_000_000),
            Err(CoreError::Revoked)
        ));
    }

    #[test]
    fn pin_accepts_higher_seq() {
        let sk = SigningKey::generate(&mut rand::rng());
        let rev = SigningKey::generate(&mut rand::rng());
        let pk = rev.verifying_key().to_bytes();
        let (card, _) = signed_pair(&sk, pk, 1);
        let (_, newer) = signed_pair(&sk, pk, 3);
        let mut pin = ContactPin::from_card(&card);
        pin.refresh(&newer, 1_700_000_000).unwrap();
        assert_eq!(pin.seq, 3);
    }

    #[test]
    fn gossip_classifies_match_ahead_and_split() {
        let server_a = [1u8; 32];
        let server_b = [2u8; 32];
        assert_eq!(
            classify_binding_gossip(2, server_a, 2, server_a),
            BindingGossipCheck::Match
        );
        assert_eq!(
            classify_binding_gossip(2, server_a, 3, server_a),
            BindingGossipCheck::Ahead
        );
        assert_eq!(
            classify_binding_gossip(2, server_a, 2, server_b),
            BindingGossipCheck::Conflict
        );
        assert_eq!(
            classify_binding_gossip(2, server_a, 1, server_a),
            BindingGossipCheck::Match
        );
        assert_eq!(
            classify_binding_gossip(2, server_a, 1, server_b),
            BindingGossipCheck::Conflict
        );
    }
}
