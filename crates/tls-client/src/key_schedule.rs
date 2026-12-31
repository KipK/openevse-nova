// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use aes_gcm::{aead::AeadInPlace, Aes128Gcm, KeyInit};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::TlsError;

pub(crate) const TAG_LEN: usize = 16;
pub(crate) type HashArray = [u8; 32];

pub(crate) fn transcript_hash(transcript: &Sha256) -> HashArray {
    transcript.clone().finalize().into()
}

/// HKDF-Expand-Label (RFC 8446, section 7.1).
fn make_expanded_hkdf_label<const N: usize>(
    secret: &HashArray,
    label: &[u8],
    context: &[u8],
) -> Result<[u8; N], TlsError> {
    let mut okm = [0; N];
    let info: [&[u8]; 6] = [
        &(N as u16).to_be_bytes(),
        &[6 + label.len() as u8],
        b"tls13 ",
        label,
        &[context.len() as u8],
        context,
    ];
    Hkdf::<Sha256>::from_prk(secret)
        .map_err(|_| TlsError::Internal)?
        .expand_multi_info(&info, &mut okm)
        .map_err(|_| TlsError::Internal)?;
    Ok(okm)
}

/// The key of the records in one direction.
pub(crate) struct RecordKeys {
    key: [u8; 16],
    iv: [u8; 12],
    counter: u64,
}

impl RecordKeys {
    /// The nonce of the next record. Each is given once.
    fn take_nonce(&mut self) -> Result<[u8; 12], TlsError> {
        let mut nonce = self.iv;
        let counter = self.counter.to_be_bytes();
        for (byte, count) in nonce.iter_mut().rev().zip(counter.iter().rev()) {
            *byte ^= count;
        }
        self.counter = self.counter.checked_add(1).ok_or(TlsError::Internal)?;
        Ok(nonce)
    }

    pub(crate) fn encrypt(
        &mut self,
        header: &[u8],
        content: &mut [u8],
    ) -> Result<[u8; TAG_LEN], TlsError> {
        let nonce = self.take_nonce()?;
        Aes128Gcm::new(&self.key.into())
            .encrypt_in_place_detached(&nonce.into(), header, content)
            .map(Into::into)
            .map_err(|_| TlsError::Internal)
    }

    pub(crate) fn decrypt(
        &mut self,
        header: &[u8],
        content: &mut [u8],
        tag: &[u8; TAG_LEN],
    ) -> Result<(), TlsError> {
        let nonce = self.take_nonce()?;
        Aes128Gcm::new(&self.key.into())
            .decrypt_in_place_detached(&nonce.into(), header, content, tag.into())
            .map_err(|_| TlsError::BadRecordMac)
    }
}

/// The secret of one direction, from which come its record keys and its end of handshake.
pub(crate) struct TrafficSecret(HashArray);

impl TrafficSecret {
    pub(crate) fn record_keys(&self) -> Result<RecordKeys, TlsError> {
        Ok(RecordKeys {
            key: make_expanded_hkdf_label(&self.0, b"key", b"")?,
            iv: make_expanded_hkdf_label(&self.0, b"iv", b"")?,
            counter: 0,
        })
    }

    fn finished(&self, transcript: &HashArray) -> Result<Hmac<Sha256>, TlsError> {
        let key: HashArray = make_expanded_hkdf_label(&self.0, b"finished", b"")?;
        let mac = <Hmac<Sha256> as Mac>::new_from_slice(&key).map_err(|_| TlsError::Internal)?;
        Ok(mac.chain_update(transcript))
    }

    pub(crate) fn create_client_finished(
        &self,
        transcript: &HashArray,
    ) -> Result<HashArray, TlsError> {
        Ok(self.finished(transcript)?.finalize().into_bytes().into())
    }

    pub(crate) fn verify_server_finished(
        &self,
        transcript: &HashArray,
        verify: &[u8],
    ) -> Result<(), TlsError> {
        self.finished(transcript)?
            .verify_slice(verify)
            .map_err(|_| TlsError::InvalidSignature)
    }
}

pub(crate) struct TrafficSecrets {
    pub(crate) client: TrafficSecret,
    pub(crate) server: TrafficSecret,
}

/// The chain of secrets of RFC 8446, section 7.1, without a shared key. Holds the salt of the
/// next step.
pub(crate) struct KeySchedule(HashArray);

impl KeySchedule {
    pub(crate) fn initialize_early_secret() -> Result<Self, TlsError> {
        Self::derived(&HashArray::default(), &HashArray::default()).map(|(_, next)| next)
    }

    /// HKDF-Extract, and the salt that follows.
    fn derived(salt: &HashArray, ikm: &[u8]) -> Result<(HashArray, Self), TlsError> {
        let secret = Hkdf::<Sha256>::extract(Some(salt), ikm).0.into();
        let empty: HashArray = Sha256::digest(b"").into();
        let next = make_expanded_hkdf_label(&secret, b"derived", &empty)?;
        Ok((secret, Self(next)))
    }

    pub(crate) fn initialize_handshake_secret(
        self,
        shared: &[u8],
        transcript: &HashArray,
    ) -> Result<(TrafficSecrets, Self), TlsError> {
        let (secret, next) = Self::derived(&self.0, shared)?;
        let secrets =
            Self::calculate_traffic_secrets(&secret, b"c hs traffic", b"s hs traffic", transcript)?;
        Ok((secrets, next))
    }

    pub(crate) fn initialize_master_secret(
        self,
        transcript: &HashArray,
    ) -> Result<TrafficSecrets, TlsError> {
        let (secret, _) = Self::derived(&self.0, &HashArray::default())?;
        Self::calculate_traffic_secrets(&secret, b"c ap traffic", b"s ap traffic", transcript)
    }

    fn calculate_traffic_secrets(
        secret: &HashArray,
        client_label: &[u8],
        server_label: &[u8],
        transcript: &HashArray,
    ) -> Result<TrafficSecrets, TlsError> {
        let secret = |label| make_expanded_hkdf_label(secret, label, transcript).map(TrafficSecret);
        Ok(TrafficSecrets {
            client: secret(client_label)?,
            server: secret(server_label)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> HashArray {
        core::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    }

    /// The first trace of RFC 8448, section 3.
    #[test]
    fn rfc_8448() {
        let shared = hex("8bd4054fb55b9d63fdfbacf9f04b9f0d35e6d63f537563efd46272900f89492d");
        let hello = hex("860c06edc07858ee8e78f0e7428c58edd6b43f2ca3e6e95f02ed063cf0e1cad8");
        let (secrets, _) = KeySchedule::initialize_early_secret()
            .unwrap()
            .initialize_handshake_secret(&shared, &hello)
            .unwrap();
        assert_eq!(
            secrets.client.0,
            hex("b3eddb126e067f35a780b3abf45e2d8f3b1a950738f52e9600746a0e27a55a21")
        );
        assert_eq!(
            secrets.server.0,
            hex("b67b7d690cc16c4e75e54213cb2d37b4e9c912bcded9105d42befd59d391ad38")
        );
        let keys = secrets.server.record_keys().unwrap();
        assert_eq!(keys.key[..4], [0x3f, 0xce, 0x51, 0x60]);
        assert_eq!(keys.iv[..4], [0x5d, 0x31, 0x3e, 0xb2]);
    }

    /// The nonces of two records differ, and the last one is never used twice.
    #[test]
    fn counter() {
        let mut keys = RecordKeys {
            key: [0; 16],
            iv: [0; 12],
            counter: 1,
        };
        assert_eq!(keys.take_nonce().unwrap()[11], 1);
        assert_eq!(keys.take_nonce().unwrap()[11], 2);
        keys.counter = u64::MAX;
        assert!(keys.take_nonce().is_err());
        assert!(keys.take_nonce().is_err());
    }
}
