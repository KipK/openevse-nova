//! Certificates made for the tests, field by field, so that each can be wrong in one place.

use std::sync::OnceLock;

use rand_chacha::rand_core::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rsa::pkcs8::EncodePublicKey;
use rsa::signature::{hazmat::PrehashSigner, RandomizedSigner, SignatureEncoding, Signer};
use rsa::{pkcs1v15, pss, RsaPrivateKey};
use sha2::{Digest, Sha256, Sha384, Sha512};

/// 2027-01-15, inside of the default dates.
pub const NOW: u64 = 1_800_000_000;

pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let len = content.len();
    let header = match len {
        0..0x80 => vec![tag, len as u8],
        0x80..0x100 => vec![tag, 0x81, len as u8],
        _ => vec![tag, 0x82, (len >> 8) as u8, len as u8],
    };
    [&header, content].concat()
}

fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

const OID_ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 2];
const OID_ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 3];
const OID_ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 4];
const OID_RSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 11];
const OID_RSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 12];
const OID_RSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 13];
const OID_RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 10];
const OID_RSA_SHA1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 5];
const OID_ED25519: &[u8] = &[0x2b, 0x65, 0x70];
pub const OID_SERVER_AUTH: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 3, 1];
pub const OID_CLIENT_AUTH: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 3, 2];

/// How a certificate is signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signing {
    /// SHA-384 for a P-384 key, SHA-256 for the others.
    Usual,
    Sha256,
    Sha384,
    Sha512,
    /// With SHA-256. For RSA keys.
    Pss,
}

/// The parameters of RSASSA-PSS with SHA-256 and a salt of 32 bytes (RFC 4055, section 3.1).
fn pss_parameters() -> Vec<u8> {
    let sha256 = sequence(&[&tlv(6, &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1]), &[5, 0]]);
    let mgf1 = tlv(6, &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 8]);
    sequence(&[
        &tlv(0xa0, &sha256),
        &tlv(0xa1, &sequence(&[&mgf1, &sha256])),
        &tlv(0xa2, &[2, 1, 32]),
    ])
}

fn ec_public_key(curve: &[u8], point: &[u8]) -> Vec<u8> {
    let algorithm = sequence(&[
        &tlv(6, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1]),
        &tlv(6, curve),
    ]);
    sequence(&[&algorithm, &tlv(3, &[&[0], point].concat())])
}

pub enum Key {
    P256(p256_13::ecdsa::SigningKey),
    P384(p384::ecdsa::SigningKey),
    Rsa(Box<RsaPrivateKey>),
}

impl Key {
    pub fn p256(seed: u64) -> Self {
        Self::P256(p256_13::ecdsa::SigningKey::random(
            &mut ChaCha8Rng::seed_from_u64(seed),
        ))
    }

    pub fn p384(seed: u64) -> Self {
        Self::P384(p384::ecdsa::SigningKey::random(
            &mut ChaCha8Rng::seed_from_u64(seed),
        ))
    }

    /// Always the same one: it is slow to find.
    pub fn rsa() -> &'static Self {
        static KEY: OnceLock<Key> = OnceLock::new();
        KEY.get_or_init(|| {
            let mut rng = ChaCha8Rng::seed_from_u64(2048);
            Self::Rsa(Box::new(RsaPrivateKey::new(&mut rng, 2048).unwrap()))
        })
    }

    fn public(&self) -> Vec<u8> {
        match self {
            Self::P256(key) => {
                let point = key.verifying_key().to_encoded_point(false);
                ec_public_key(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7], point.as_bytes())
            }
            Self::P384(key) => {
                let point = key.verifying_key().to_encoded_point(false);
                ec_public_key(&[0x2b, 0x81, 4, 0, 0x22], point.as_bytes())
            }
            Self::Rsa(key) => key.to_public_key().to_public_key_der().unwrap().into_vec(),
        }
    }

    /// The signature of a certificate, and its algorithm.
    fn sign_certificate(&self, message: &[u8], signing: Signing) -> (Vec<u8>, Vec<u8>) {
        let signing = match (signing, self) {
            (Signing::Usual, Self::P384(_)) => Signing::Sha384,
            (Signing::Usual, _) => Signing::Sha256,
            (signing, _) => signing,
        };
        let digest = match signing {
            Signing::Sha384 => Sha384::digest(message).to_vec(),
            Signing::Sha512 => Sha512::digest(message).to_vec(),
            _ => Sha256::digest(message).to_vec(),
        };
        let ecdsa = || {
            sequence(&[&match signing {
                Signing::Sha256 => tlv(6, OID_ECDSA_SHA256),
                Signing::Sha384 => tlv(6, OID_ECDSA_SHA384),
                Signing::Sha512 => tlv(6, OID_ECDSA_SHA512),
                _ => panic!("PSS with a key that is not RSA"),
            }])
        };
        match self {
            Self::P256(key) => {
                let signature: p256_13::ecdsa::Signature = key.sign_prehash(&digest).unwrap();
                (ecdsa(), signature.to_der().as_bytes().to_vec())
            }
            Self::P384(key) => {
                let signature: p384::ecdsa::Signature = key.sign_prehash(&digest).unwrap();
                (ecdsa(), signature.to_der().as_bytes().to_vec())
            }
            Self::Rsa(key) => {
                let key = key.as_ref().clone();
                let (oid, signature) = match signing {
                    Signing::Sha384 => (
                        OID_RSA_SHA384,
                        pkcs1v15::SigningKey::<Sha384>::new(key).sign(message),
                    ),
                    Signing::Sha512 => (
                        OID_RSA_SHA512,
                        pkcs1v15::SigningKey::<Sha512>::new(key).sign(message),
                    ),
                    Signing::Pss => {
                        let algorithm = sequence(&[&tlv(6, OID_RSA_PSS), &pss_parameters()]);
                        return (algorithm, self.prove(message).1);
                    }
                    _ => (
                        OID_RSA_SHA256,
                        pkcs1v15::SigningKey::<Sha256>::new(key).sign(message),
                    ),
                };
                (sequence(&[&tlv(6, oid), &[5, 0]]), signature.to_vec())
            }
        }
    }

    /// The signature of a handshake, and its scheme.
    pub fn prove(&self, message: &[u8]) -> (u16, Vec<u8>) {
        match self {
            Self::P256(key) => {
                let signature: p256_13::ecdsa::Signature = key.sign(message);
                (0x0403, signature.to_der().as_bytes().to_vec())
            }
            Self::P384(key) => {
                let signature: p384::ecdsa::Signature = key.sign(message);
                (0x0503, signature.to_der().as_bytes().to_vec())
            }
            Self::Rsa(key) => {
                let key = pss::SigningKey::<Sha256>::new(key.as_ref().clone());
                let mut rng = ChaCha8Rng::seed_from_u64(1);
                (0x0804, key.sign_with_rng(&mut rng, message).to_vec())
            }
        }
    }

    /// RSA PKCS#1 v1.5, which TLS 1.3 forbids as the proof of the key.
    pub fn prove_pkcs1(&self, message: &[u8]) -> (u16, Vec<u8>) {
        (0x0401, self.sign_certificate(message, Signing::Sha256).1)
    }
}

/// A certificate to be signed. The defaults make a good server certificate.
#[derive(Clone)]
pub struct Certificate {
    pub subject: String,
    pub issuer: String,
    pub names: Vec<String>,
    pub addresses: Vec<[u8; 4]>,
    pub from: &'static str,
    pub to: &'static str,
    pub authority: Option<bool>,
    pub usage: Option<&'static [u8]>,
    pub version_1: bool,
    /// Another signature algorithm written in place of the real one.
    pub algorithm: Option<Vec<u8>>,
    pub signing: Signing,
    /// More bytes, to make it large.
    pub padding: usize,
}

impl Certificate {
    pub fn server(name: &str, issuer: &str) -> Self {
        Self {
            subject: name.into(),
            issuer: issuer.into(),
            names: vec![name.into()],
            addresses: vec![],
            from: "260101000000Z",
            to: "280101000000Z",
            authority: None,
            usage: Some(OID_SERVER_AUTH),
            version_1: false,
            algorithm: None,
            signing: Signing::Usual,
            padding: 0,
        }
    }

    pub fn authority(name: &str, issuer: &str) -> Self {
        Self {
            names: vec![],
            authority: Some(true),
            usage: None,
            ..Self::server(name, issuer)
        }
    }

    pub fn sha1() -> Vec<u8> {
        sequence(&[&tlv(6, OID_RSA_SHA1), &[5, 0]])
    }

    pub fn ecdsa_sha384() -> Vec<u8> {
        sequence(&[&tlv(6, OID_ECDSA_SHA384)])
    }

    pub fn ed25519() -> Vec<u8> {
        sequence(&[&tlv(6, OID_ED25519)])
    }

    pub fn sign(&self, key: &Key, signer: &Key) -> Vec<u8> {
        let name = |text: &str| {
            let common_name = sequence(&[&tlv(6, &[0x55, 4, 3]), &tlv(0x0c, text.as_bytes())]);
            sequence(&[&tlv(0x31, &common_name)])
        };
        let extension =
            |id: u8, value: &[u8]| sequence(&[&tlv(6, &[0x55, 0x1d, id]), &tlv(4, value)]);
        let mut extensions = Vec::new();
        if !self.names.is_empty() || !self.addresses.is_empty() {
            let names = self.names.iter().map(|name| tlv(0x82, name.as_bytes()));
            let addresses = self.addresses.iter().map(|address| tlv(0x87, address));
            let all: Vec<u8> = names.chain(addresses).flatten().collect();
            extensions.extend(extension(17, &tlv(0x30, &all)));
        }
        if let Some(authority) = self.authority {
            let content: &[u8] = if authority { &[1, 1, 0xff] } else { &[] };
            extensions.extend(extension(19, &tlv(0x30, content)));
        }
        if let Some(usage) = self.usage {
            extensions.extend(extension(37, &sequence(&[&tlv(6, usage)])));
        }
        if self.padding > 0 {
            extensions.extend(extension(14, &tlv(4, &vec![0; self.padding])));
        }
        let extensions = tlv(0xa3, &tlv(0x30, &extensions));
        let algorithm = self
            .algorithm
            .clone()
            .unwrap_or_else(|| signer.sign_certificate(b"", self.signing).0);
        let dates = [
            tlv(0x17, self.from.as_bytes()),
            tlv(0x17, self.to.as_bytes()),
        ]
        .concat();
        let version: &[u8] = &[0xa0, 3, 2, 1, 2];
        let to_sign = sequence(&[
            if self.version_1 { &[] } else { version },
            &[2, 1, 7],
            &algorithm,
            &name(&self.issuer),
            &tlv(0x30, &dates),
            &name(&self.subject),
            &key.public(),
            if self.version_1 { &[] } else { &extensions },
        ]);
        let (_, signature) = signer.sign_certificate(&to_sign, self.signing);
        let signature = [&[0], &signature[..]].concat();
        sequence(&[&to_sign, &algorithm, &tlv(3, &signature)])
    }
}
