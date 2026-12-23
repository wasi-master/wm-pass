//! Handing one entry to someone in the same room, without pairing or a shared vault.
//!
//! Two ways. For an entry that fits in a QR code, the receiver shows an offer holding a
//! throwaway public key, and the sender shows back a code only that key can open, so a
//! photograph of either code is useless. Nothing here opens a connection, so browsers have it
//! too. A larger entry goes over the network, with the QR holding the secret for one
//! connection, which is `ShareInvite`.

use wmpass_core::crypto;
use wmpass_core::model::{Entry, Lww};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

#[cfg(feature = "net")]
pub use crate::invite::ShareInvite;
use crate::{LanError, Result, decode, encode};

/// How long a code stays good.
pub const SHARE_TTL_MS: u64 = 120_000;
/// Allowance for clocks disagreeing when the sender checks an offer.
pub(crate) const SKEW_MS: u64 = 600_000;
/// What fits a QR code that phone cameras read reliably.
pub const MAX_QR_BYTES: usize = 2_000;
const OFFER: &str = "wmpass-offer:1:";
const SEALED: &str = "wmpass-share:1:";

/// A copy safe to hand over: no history, no attachments or their keys, a new id, nothing
/// that says where it lived.
pub fn shareable(entry: &Entry) -> Entry {
    let mut copy = entry.clone();
    copy.id = String::new();
    copy.history.clear();
    copy.common.attachments = Lww::default();
    copy.common.folder = Lww::default();
    copy.common.links = Lww::default();
    copy.common.tags = Lww::default();
    copy.common.hidden = Lww::default();
    copy.common.pinned = Lww::default();
    copy.common.favourite = Lww::default();
    copy
}

/// The receiving end of a QR handover. It holds the only key that can open what comes back,
/// and opening consumes it.
pub struct ShareReceiver {
    secret: StaticSecret,
    public: PublicKey,
    expires_ms: u64,
}

impl std::fmt::Debug for ShareReceiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareReceiver").field("expires_ms", &self.expires_ms).finish_non_exhaustive()
    }
}

fn share_key(shared: &[u8; 32], sender: &[u8; 32], receiver: &[u8; 32]) -> Result<crypto::Key> {
    let mut salt = sender.to_vec();
    salt.extend_from_slice(receiver);
    Ok(crypto::hkdf(shared, &salt, "wmpass/share/v1")?)
}

impl ShareReceiver {
    /// A new offer.
    pub fn new(now_ms: u64) -> Result<Self> {
        let secret = StaticSecret::from(crypto::random_array::<32>()?);
        let public = PublicKey::from(&secret);
        Ok(Self { secret, public, expires_ms: now_ms.saturating_add(SHARE_TTL_MS) })
    }

    /// The text to draw as a QR code.
    pub fn offer_text(&self) -> String {
        format!("{OFFER}{}:{}", encode(self.public.as_bytes()), self.expires_ms)
    }

    /// Opens what the sender showed back.
    pub fn open(self, text: &str, now_ms: u64) -> Result<Entry> {
        if now_ms > self.expires_ms {
            return Err(LanError::Expired);
        }
        let body = decode(text.strip_prefix(SEALED).ok_or(LanError::BadCode)?)?;
        let (sender, sealed) = body.split_at_checked(32).ok_or(LanError::BadCode)?;
        let sender: [u8; 32] = sender.try_into().map_err(|_| LanError::BadCode)?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(sender));
        if !shared.was_contributory() {
            return Err(LanError::BadCode);
        }
        let key = share_key(shared.as_bytes(), &sender, self.public.as_bytes())?;
        let plain = crypto::open(&key, sealed, b"wmpass/share/v1").ok_or(LanError::BadCode)?;
        rmp_serde::from_slice(&plain).map_err(|_| LanError::Decode)
    }
}

/// Seals an entry to a scanned offer, giving the text to show back. Refuses one too large
/// for a code, which then goes over the network instead.
pub fn seal_to_offer(offer: &str, entry: &Entry, now_ms: u64) -> Result<String> {
    let body = offer.strip_prefix(OFFER).ok_or(LanError::BadCode)?;
    let (public, expires) = body.split_once(':').ok_or(LanError::BadCode)?;
    let expires: u64 = expires.parse().map_err(|_| LanError::BadCode)?;
    if now_ms > expires.saturating_add(SKEW_MS) {
        return Err(LanError::Expired);
    }
    let receiver: [u8; 32] = decode(public)?.as_slice().try_into().map_err(|_| LanError::BadCode)?;
    let secret = StaticSecret::from(crypto::random_array::<32>()?);
    let sender = PublicKey::from(&secret);
    let shared = secret.diffie_hellman(&PublicKey::from(receiver));
    if !shared.was_contributory() {
        return Err(LanError::BadCode);
    }
    let key = share_key(shared.as_bytes(), sender.as_bytes(), &receiver)?;
    let plain = Zeroizing::new(rmp_serde::to_vec_named(&shareable(entry)).map_err(|_| LanError::Decode)?);
    let sealed = crypto::seal(&key, &plain, b"wmpass/share/v1")?;
    let mut out = sender.as_bytes().to_vec();
    out.extend_from_slice(&sealed);
    let text = format!("{SEALED}{}", encode(&out));
    if text.len() > MAX_QR_BYTES {
        return Err(LanError::TooLarge);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver() -> ShareReceiver {
        let secret = StaticSecret::from([7; 32]);
        let public = PublicKey::from(&secret);
        ShareReceiver { secret, public, expires_ms: 121_000 }
    }

    /// Both texts as version 0.1.1 wrote them. Devices on that version have to go on
    /// understanding this one, and the other way round, with or without the network features.
    #[test]
    fn the_texts_are_the_ones_other_versions_know() {
        const OFFERED: &str = "wmpass-offer:1:E75P6uryBMf9M1j8nAByGIHRdCeBKCJ-xnTzf3_pe20:121000";
        const ANSWERED: &str = "wmpass-share:1:DKQJs1dAlurpL_DO6xXXARih1hW9fLDaQ7U2eS2P0g7B1tbbPRF6hMVmzDilaL5pQmAUUZqD03CiH-UTaSmkB0hnCGQADsSbfCJmhwj8lfr6SuuBQda6EacTU0wC1hZSfgL8s-psjhE6g-wU9hnUCXbqbyjwtO4Ym1XfLd9H2-O0pV7jYxz7zQa9lH-w3MrElcupqnh-R3_QD0NdaUlm2hT-6AigPMj5OZfs5hwE_keSD8vhN9KjssQDxuYkmqNdWXYKhjX8vfpJWi1JuUm1oXlospmTcXpXLr5K5OBQXcPmqV68NLCDisqcGmYQH6Nbv5IQTLo1-R09tHBpr8ynZhvat1niT7v0zKj2D2ZQHPFZWAWTk9lz5NlfUnuVeJnEVQbbV3tdhlc9eHuQ_-6VktaHehmeVZrpGKW98dZklcj5ivQ9-O2w3WOCdK4Et65FbSHo_MndpOQ9wKRJ_GEgpi5nn8FTSVmD41KCFirNgrQQHJo0CB2cm88CWdSq43Iv-xTJy5s181B55ftyjlc8wEwMQYi6nT1CEbv2_lxen5j0i57ZHp10cGNNhLVx67kSmWyFBI8eaR77-iIBYl9YvNFbm6nc3XlNHLqE9xTHbjk-thyFk7BrWHmUKtWmr6NOieCnir5zEvo19143Zxqcf6X480BJkjFLjrG67CIZzOgSHrEX9-yrJVZr2lwZvZ-jPBFPZaY_rlntGrzDqtNIEGNCkZKRo724mTwyAdxs3rd-p2eNGnqp4XPpDnY_d7Drj63lbgt4PXAW8d2KoDB3JfZ25GcECEOYxcVT44oigVHkQ7DpX07Fq5TMQWTNAfgINk5ds9i0nYE1Z3Y7milTkG4vImbRW4kp2-Of7cLlydB2HXwL-BnXNAOcZ1InsB5MgOfKtHPWPf8c_nbPnyTrgSN-H1B10zF1ZOgGQiON7mic4Nl42rMzdAUh1hIfiSP3XbLms7p3m5OMY2sYBjQa_Lpf50WCxMw-ejbWfS5bU4EJeqrFVa1I1f_rgXdW8ltfgkWlUdv5puz49cFRBY-65K2mHR37wiSsZylVxR5zR9m1CEhkQA7nMPNRzjgE43cU9qemAIijLEtfBdBVr8vz4Gg1oyAs1_JX2PynJuhmIn76r3XjTj-f8XuV5w1yUAytcozkBaugMCbQB2eKyK1MOaLKFtO7_hgvZQ9ilHPHigZrKXpW4BtaQ50nyhP-6SzGM8iZaLgeKDAM7zU1v3mr4HWZSMJQHisEgRVLGbO9HxTVUyXEHmCIWMUGGfOvjepVbL2I63h8Mtb0rT8tpOeuKfVyaegjUCLzMU4nj23M_zUV3xBxqkXvHiR7sOrkIadNaqw";
        assert_eq!(receiver().offer_text(), OFFERED);
        let got = receiver().open(ANSWERED, 2000).unwrap();
        assert_eq!(got.common.title.v, "Wi-Fi at home");
        assert_eq!(got.login().unwrap().password.v.expose(), "hunter2");

        let answer = seal_to_offer(OFFERED, &got, 2000).unwrap();
        assert!(answer.starts_with(SEALED));
        assert_eq!(receiver().open(&answer, 2000).unwrap().login().unwrap().password.v.expose(), "hunter2");
    }
}
