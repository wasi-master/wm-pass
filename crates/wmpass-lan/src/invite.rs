//! Handing one entry over the network, for one too large for a QR code.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use wmpass_core::crypto;
use wmpass_core::model::Entry;
use zeroize::Zeroizing;

use crate::channel::Channel;
use crate::share::{SHARE_TTL_MS, SKEW_MS, shareable};
use crate::{Identity, LanError, Result, Role, decode, encode};

const INVITE: &str = "wmpass-invite:1:";

/// A one-connection invitation for entries too large for a QR code.
#[derive(Clone, PartialEq, Eq)]
pub struct ShareInvite {
    secret: Zeroizing<[u8; 32]>,
    /// Where the sender listens.
    pub address: String,
    /// When it stops working.
    pub expires_ms: u64,
}

impl std::fmt::Debug for ShareInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareInvite").field("address", &self.address).field("expires_ms", &self.expires_ms).finish_non_exhaustive()
    }
}

impl ShareInvite {
    /// A new invitation.
    pub fn new(address: &str, now_ms: u64) -> Result<Self> {
        Ok(Self {
            secret: Zeroizing::new(crypto::random_array()?),
            address: address.to_owned(),
            expires_ms: now_ms.saturating_add(SHARE_TTL_MS),
        })
    }

    /// The text to draw as a QR code.
    pub fn text(&self) -> String {
        format!("{INVITE}{}:{}:{}", encode(&self.secret[..]), self.expires_ms, encode(self.address.as_bytes()))
    }

    /// Reads a scanned invitation.
    pub fn parse(text: &str, now_ms: u64) -> Result<Self> {
        let body = text.strip_prefix(INVITE).ok_or(LanError::BadCode)?;
        let mut parts = body.split(':');
        let secret: [u8; 32] = decode(parts.next().ok_or(LanError::BadCode)?)?.as_slice().try_into().map_err(|_| LanError::BadCode)?;
        let expires_ms: u64 = parts.next().ok_or(LanError::BadCode)?.parse().map_err(|_| LanError::BadCode)?;
        let address = String::from_utf8(decode(parts.next().ok_or(LanError::BadCode)?)?).map_err(|_| LanError::BadCode)?;
        if now_ms > expires_ms.saturating_add(SKEW_MS) {
            return Err(LanError::Expired);
        }
        Ok(Self { secret: Zeroizing::new(secret), address, expires_ms })
    }

    /// Sends the entry to whoever connected. Consumes the invitation, so it works once.
    pub fn serve<S: Read + Write>(self, stream: S, entry: &Entry, now_ms: u64) -> Result<()> {
        if now_ms > self.expires_ms {
            return Err(LanError::Expired);
        }
        let identity = Identity::generate()?;
        let mut channel = Channel::handshake(stream, &identity, Role::Responder, Some(&self.secret))?;
        channel.send_value(&Handover { entry: shareable(entry) })
    }

    /// Fetches the entry.
    pub fn fetch<S: Read + Write>(self, stream: S) -> Result<Entry> {
        let identity = Identity::generate()?;
        let mut channel = Channel::handshake(stream, &identity, Role::Initiator, Some(&self.secret))?;
        let handover: Handover = channel.recv_value()?;
        Ok(handover.entry)
    }
}

#[derive(Serialize, Deserialize)]
struct Handover {
    entry: Entry,
}
