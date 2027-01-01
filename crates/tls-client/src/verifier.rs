//! The proof that the server is the one asked for (design D1, D1b).
//!
//! `rustls-webpki` finds the path from the server's certificate to a known authority and checks
//! names, dates, constraints and usage, and computes the signatures of the path. It may ask for a
//! hundred of them in one call, which cannot be interrupted: after [`MAX_SIGNATURES`] the
//! algorithms answer "invalid" without computing.

use core::fmt::Debug;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use core::time::Duration;

use embedded_tls::{
    embassy_crypto::Sha256, Aes128GcmSha256, CertificateEntryRef, CertificateRef,
    CertificateVerifyRef, SignatureScheme, TlsVerifier,
};
use pki_types::{
    alg_id, AlgorithmIdentifier, CertificateDer, InvalidSignature, ServerName,
    SignatureVerificationAlgorithm, TrustAnchor, UnixTime,
};
use tls_verify::{der, Hash};
use webpki::{EndEntityCert, KeyUsage};

use crate::TlsError;

/// Signatures of certificates computed for one connection (design D1b).
const MAX_SIGNATURES: u8 = 3;
/// Certificates looked at after the server's own, which come in the order of the path (RFC 8446,
/// section 4.4.2). More would need more signatures than [`MAX_SIGNATURES`], and webpki takes about
/// 1,500 bytes of stack for each one it goes through (design D5).
const MAX_INTERMEDIATES: usize = 2;
/// The largest key taken: RSA of 4096 bits is 526 bytes.
const MAX_KEY: usize = 540;

/// Which servers are accepted.
#[derive(Debug, Clone, Copy)]
pub struct Trust<'a> {
    /// The authorities whose servers are accepted, by name and date.
    pub authorities: &'a [TrustAnchor<'a>],
    /// A server that presents this very certificate (DER) is accepted without looking at its
    /// name or its dates. It has to prove that it holds the key, like any other.
    pub certificate: Option<&'a [u8]>,
}

/// The authority of a certificate (DER), for [`Trust::authorities`].
pub fn authority<'a>(certificate: &'a CertificateDer<'a>) -> Option<TrustAnchor<'a>> {
    webpki::anchor_from_trusted_cert(certificate).ok()
}

impl<'a> Trust<'a> {
    /// The trust of a certificate that the user stored (`m6-mqtt-tls` D1): it alone, as an
    /// authority or as the very certificate of the server. `authority` is [`authority`] of it.
    pub fn stored(certificate: &'a [u8], authority: &'a Option<TrustAnchor<'a>>) -> Self {
        Self {
            authorities: authority.as_slice(),
            certificate: Some(certificate),
        }
    }
}

/// Whether `certificate` is one X.509 certificate in DER, and nothing more, whose key Nova can
/// check signatures with: RSA of 2048 to 4096 bits, ECDSA P-256 or P-384.
pub fn usable_certificate(certificate: &[u8]) -> bool {
    let mut input = certificate;
    let Some(mut outer) = der::read(&mut input, der::SEQUENCE) else {
        return false;
    };
    // The signed part, the signature algorithm, the signature.
    let whole = [der::SEQUENCE, der::SEQUENCE, der::BIT_STRING]
        .into_iter()
        .all(|tag| der::read(&mut outer, tag).is_some());
    whole
        && input.is_empty()
        && outer.is_empty()
        && public_key(certificate).is_some_and(|(algorithm, key)| {
            let is = |id: AlgorithmIdentifier| id.as_ref() == algorithm;
            if is(alg_id::RSA_ENCRYPTION) {
                tls_verify::rsa_key_usable(key)
            } else if is(alg_id::ECDSA_P256) {
                p256::ecdsa::VerifyingKey::from_sec1_bytes(key).is_ok()
            } else {
                // Uncompressed, the only form that the check takes.
                is(alg_id::ECDSA_P384) && key.len() == 97 && key.starts_with(&[4])
            }
        })
}

/// Why the certificate of a server is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateError {
    /// It names another host, or names it only outside of the alternative names.
    WrongName,
    Expired,
    NotYetValid,
    /// Only an exact certificate is trusted, and the server has another one.
    NotTheStoredCertificate,
    /// No path leads to a known authority, or it goes through more than 2 others.
    UnknownAuthority,
    /// A signature on the path is wrong.
    WrongSignature,
    /// A signature or a key of a kind that Nova does not check.
    Unsupported,
    /// It is limited to another use than a server.
    WrongUsage,
    /// More than 3 signatures would have to be checked.
    TooManySignatures,
    /// Anything else: not well formed, a constraint not met, an authority used as a server.
    Invalid,
}

impl From<webpki::Error> for CertificateError {
    fn from(error: webpki::Error) -> Self {
        use webpki::Error;
        match error {
            Error::CertNotValidForName(_) => Self::WrongName,
            Error::CertExpired { .. } => Self::Expired,
            Error::CertNotValidYet { .. } => Self::NotYetValid,
            Error::UnknownIssuer => Self::UnknownAuthority,
            Error::InvalidSignatureForPublicKey => Self::WrongSignature,
            Error::UnsupportedSignatureAlgorithmContext(_)
            | Error::UnsupportedSignatureAlgorithmForPublicKeyContext(_) => Self::Unsupported,
            Error::RequiredEkuNotFoundContext(_) => Self::WrongUsage,
            _ => Self::Invalid,
        }
    }
}

/// The signatures that Nova can check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scheme {
    RsaPkcs1Sha256,
    RsaPkcs1Sha384,
    RsaPkcs1Sha512,
    RsaPssSha256,
    EcdsaP256Sha256,
    EcdsaP256Sha384,
    EcdsaP384Sha256,
    EcdsaP384Sha384,
}

impl Scheme {
    const ALL: [Self; 8] = [
        Self::RsaPkcs1Sha256,
        Self::RsaPkcs1Sha384,
        Self::RsaPkcs1Sha512,
        Self::RsaPssSha256,
        Self::EcdsaP256Sha256,
        Self::EcdsaP256Sha384,
        Self::EcdsaP384Sha256,
        Self::EcdsaP384Sha384,
    ];

    /// The proof of a key in TLS 1.3 (RFC 8446, section 4.2.3): one hash for each kind of key, and
    /// no PKCS#1 v1.5.
    fn of_handshake(scheme: SignatureScheme) -> Option<Self> {
        match scheme {
            SignatureScheme::EcdsaSecp256r1Sha256 => Some(Self::EcdsaP256Sha256),
            SignatureScheme::EcdsaSecp384r1Sha384 => Some(Self::EcdsaP384Sha384),
            SignatureScheme::RsaPssRsaeSha256 => Some(Self::RsaPssSha256),
            _ => None,
        }
    }

    fn public_key_alg_id(self) -> AlgorithmIdentifier {
        match self {
            Self::RsaPkcs1Sha256
            | Self::RsaPkcs1Sha384
            | Self::RsaPkcs1Sha512
            | Self::RsaPssSha256 => alg_id::RSA_ENCRYPTION,
            Self::EcdsaP256Sha256 | Self::EcdsaP256Sha384 => alg_id::ECDSA_P256,
            Self::EcdsaP384Sha256 | Self::EcdsaP384Sha384 => alg_id::ECDSA_P384,
        }
    }

    fn signature_alg_id(self) -> AlgorithmIdentifier {
        match self {
            Self::RsaPkcs1Sha256 => alg_id::RSA_PKCS1_SHA256,
            Self::RsaPkcs1Sha384 => alg_id::RSA_PKCS1_SHA384,
            Self::RsaPkcs1Sha512 => alg_id::RSA_PKCS1_SHA512,
            Self::RsaPssSha256 => alg_id::RSA_PSS_SHA256,
            Self::EcdsaP256Sha256 | Self::EcdsaP384Sha256 => alg_id::ECDSA_SHA256,
            Self::EcdsaP256Sha384 | Self::EcdsaP384Sha384 => alg_id::ECDSA_SHA384,
        }
    }

    /// The long computation. `key` is the content of the key's BIT STRING.
    #[inline(never)]
    fn verify(self, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        let hash = match self {
            Self::RsaPkcs1Sha256
            | Self::RsaPssSha256
            | Self::EcdsaP256Sha256
            | Self::EcdsaP384Sha256 => Hash::Sha256,
            Self::RsaPkcs1Sha384 | Self::EcdsaP256Sha384 | Self::EcdsaP384Sha384 => Hash::Sha384,
            Self::RsaPkcs1Sha512 => Hash::Sha512,
        };
        match self {
            Self::RsaPkcs1Sha256 | Self::RsaPkcs1Sha384 | Self::RsaPkcs1Sha512 => {
                tls_verify::rsa_pkcs1(hash, key, message, signature)
            }
            Self::RsaPssSha256 => tls_verify::rsa_pss_sha256(key, message, signature),
            Self::EcdsaP256Sha256 | Self::EcdsaP256Sha384 => {
                ecdsa_p256(hash, key, message, signature)
            }
            Self::EcdsaP384Sha256 | Self::EcdsaP384Sha384 => {
                tls_verify::ecdsa_p384(hash, key, message, signature)
            }
        }
    }
}

// Never inlined: its numbers take 4,800 B of stack, which the other algorithms must not pay.
#[inline(never)]
fn ecdsa_p256(hash: Hash, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    use p256::ecdsa::{signature::hazmat::PrehashVerifier, Signature, VerifyingKey};
    let (Ok(key), Ok(signature)) = (
        VerifyingKey::from_sec1_bytes(key),
        Signature::from_der(signature),
    ) else {
        return false;
    };
    // Of a digest longer than the key, the first bits count (FIPS 186-5, section 6.4.2).
    key.verify_prehash(hash.digest(message).as_bytes(), &signature)
        .is_ok()
}

/// What webpki sees of a scheme. The trait must be `Sync`, hence atomics, though one walk alone
/// uses them: they are on its stack, and the count they start from is the connection's.
#[derive(Debug)]
struct Counted<'a> {
    scheme: Scheme,
    computed: &'a AtomicU8,
    /// One signature too many was asked for.
    too_many: &'a AtomicBool,
}

impl SignatureVerificationAlgorithm for Counted<'_> {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        let computed = self.computed.load(Relaxed);
        if computed >= MAX_SIGNATURES {
            self.too_many.store(true, Relaxed);
            return Err(InvalidSignature);
        }
        self.computed.store(computed + 1, Relaxed);
        if self.scheme.verify(public_key, message, signature) {
            Ok(())
        } else {
            Err(InvalidSignature)
        }
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.scheme.public_key_alg_id()
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.scheme.signature_alg_id()
    }
}

/// Where the server stands with its proof.
// Nothing to box the key into without `alloc`, and there is one verifier per connection.
#[allow(clippy::large_enum_variant)]
enum Proof {
    /// No certificate accepted yet.
    None,
    /// Its certificate is accepted. The key and the handshake up to it are kept until the server
    /// signs them: the buffer that holds the certificate receives the next record meanwhile.
    Awaited {
        algorithm: AlgorithmIdentifier,
        len: usize,
        key: [u8; MAX_KEY],
        transcript: Sha256,
    },
    /// It signed them with that key.
    Given,
}

/// Verifies the server of one connection. About 700 bytes, needed for the handshake only.
pub struct Verifier<'a> {
    trust: Trust<'a>,
    host: Option<ServerName<'a>>,
    /// The name to announce: none for an address, and no final dot (RFC 6066, section 3).
    name: Option<&'a str>,
    /// Given for each connection, `None` while the clock is not set.
    now_s: Option<u64>,
    signatures: u8,
    proof: Proof,
    /// Why this verifier ended the handshake: the library's own errors cannot say it.
    refusal: Option<TlsError>,
}

impl<'a> Verifier<'a> {
    /// `host` is the name or the address the connection was asked for. It may be anything when
    /// only an exact certificate is trusted.
    pub fn new(host: &'a str, trust: Trust<'a>) -> Result<Self, TlsError> {
        let parsed = ServerName::try_from(host).ok();
        if parsed.is_none() && !trust.authorities.is_empty() {
            return Err(TlsError::InvalidHost);
        }
        let name = matches!(parsed, Some(ServerName::DnsName(_)))
            .then(|| host.strip_suffix('.').unwrap_or(host));
        Ok(Self {
            trust,
            host: parsed,
            name,
            now_s: None,
            signatures: 0,
            proof: Proof::None,
            refusal: None,
        })
    }

    /// Signatures of certificates computed for this connection, right or wrong.
    pub fn signatures(&self) -> u8 {
        self.signatures
    }

    /// Whether the certificate is accepted and the server proved that it holds its key. Not
    /// public: the handshake has to end well too, and only `open` says so.
    pub(crate) fn is_proven(&self) -> bool {
        matches!(self.proof, Proof::Given)
    }

    pub(crate) fn refusal(&self) -> Option<TlsError> {
        self.refusal
    }

    pub(crate) fn server_name(&self) -> Option<&'a str> {
        self.name
    }

    /// Forgets the previous server. Without the time, only an exact certificate can be accepted.
    pub(crate) fn start(&mut self, now_s: Option<u64>) -> Result<(), TlsError> {
        self.now_s = now_s;
        self.signatures = 0;
        self.proof = Proof::None;
        self.refusal = None;
        if now_s.is_none() && self.trust.certificate.is_none() {
            return Err(TlsError::ClockNotSet);
        }
        Ok(())
    }

    fn refuse(&mut self, refusal: TlsError) -> embedded_tls::TlsError {
        self.refusal = Some(refusal);
        embedded_tls::TlsError::InvalidCertificate
    }

    #[inline(never)]
    fn accept_certificate(
        &mut self,
        transcript: &Sha256,
        certificates: &CertificateRef<'_>,
    ) -> Result<(), TlsError> {
        // A server has one certificate message.
        if !matches!(self.proof, Proof::None) {
            return Err(TlsError::Protocol);
        }
        let mut entries = certificates.entries.iter().map(|entry| match entry {
            CertificateEntryRef::X509(der) | CertificateEntryRef::RawPublicKey(der) => *der,
        });
        let server = entries
            .next()
            .ok_or(TlsError::Certificate(CertificateError::Invalid))?;
        if self.trust.certificate != Some(server) {
            if self.trust.authorities.is_empty() && self.trust.certificate.is_some() {
                let error = CertificateError::NotTheStoredCertificate;
                return Err(TlsError::Certificate(error));
            }
            let mut intermediates: [&[u8]; MAX_INTERMEDIATES] = [&[]; MAX_INTERMEDIATES];
            let mut count = 0;
            for (slot, der) in intermediates.iter_mut().zip(entries) {
                *slot = der;
                count += 1;
            }
            let intermediates = intermediates.map(CertificateDer::from);
            self.verify_chain(server, intermediates.get(..count).unwrap_or_default())?;
        }
        self.proof = awaited(server, transcript).map_err(TlsError::Certificate)?;
        Ok(())
    }

    #[inline(never)]
    fn verify_chain(
        &mut self,
        server: &[u8],
        intermediates: &[CertificateDer<'_>],
    ) -> Result<(), TlsError> {
        let now_s = self.now_s.ok_or(TlsError::ClockNotSet)?;
        let computed = AtomicU8::new(self.signatures);
        let too_many = AtomicBool::new(false);
        let algorithms = Scheme::ALL.map(|scheme| Counted {
            scheme,
            computed: &computed,
            too_many: &too_many,
        });
        let algorithms = algorithms
            .each_ref()
            .map(|algorithm| algorithm as &dyn SignatureVerificationAlgorithm);
        let result = (|| {
            let server = CertificateDer::from(server);
            let server = EndEntityCert::try_from(&server)?;
            // The name first: it costs nothing.
            let host = self.host.as_ref().ok_or(CertificateError::WrongName)?;
            server.verify_is_valid_for_subject_name(host)?;
            server
                .verify_for_usage(
                    &algorithms,
                    self.trust.authorities,
                    intermediates,
                    UnixTime::since_unix_epoch(Duration::from_secs(now_s)),
                    KeyUsage::server_auth(),
                    None,
                    None,
                )
                .map(|_| ())
                .map_err(CertificateError::from)
        })();
        self.signatures = computed.load(Relaxed);
        result.map_err(|error| {
            TlsError::Certificate(if too_many.load(Relaxed) {
                CertificateError::TooManySignatures
            } else {
                error
            })
        })
    }

    /// The proof of the key: a signature of the handshake up to the certificate.
    #[inline(never)]
    fn accept_proof(&mut self, verify: &CertificateVerifyRef<'_>) -> Result<(), TlsError> {
        let Proof::Awaited {
            algorithm,
            len,
            key,
            transcript,
        } = core::mem::replace(&mut self.proof, Proof::None)
        else {
            return Err(TlsError::Protocol);
        };
        let scheme = Scheme::of_handshake(verify.signature_scheme)
            .filter(|scheme| scheme.public_key_alg_id() == algorithm)
            .ok_or(TlsError::InvalidSignature)?;
        const CONTEXT: &[u8; 34] = b"TLS 1.3, server CertificateVerify\0";
        let transcript = transcript.finalize();
        let mut message = [0x20; 64 + CONTEXT.len() + 32];
        for (to, from) in message[64..]
            .iter_mut()
            .zip(CONTEXT.iter().chain(&transcript))
        {
            *to = *from;
        }
        let key = key.get(..len).ok_or(TlsError::InvalidSignature)?;
        if !scheme.verify(key, &message, verify.signature) {
            return Err(TlsError::InvalidSignature);
        }
        self.proof = Proof::Given;
        Ok(())
    }
}

impl TlsVerifier<Aes128GcmSha256> for Verifier<'_> {
    /// The host was given to [`Verifier::new`].
    fn set_hostname_verification(&mut self, _host: &str) -> Result<(), embedded_tls::TlsError> {
        Ok(())
    }

    fn verify_certificate(
        &mut self,
        transcript: &Sha256,
        certificates: CertificateRef<'_>,
    ) -> Result<(), embedded_tls::TlsError> {
        self.accept_certificate(transcript, &certificates)
            .map_err(|refusal| self.refuse(refusal))
    }

    fn verify_signature(
        &mut self,
        verify: CertificateVerifyRef<'_>,
    ) -> Result<(), embedded_tls::TlsError> {
        self.accept_proof(&verify)
            .map_err(|refusal| self.refuse(refusal))
    }
}

/// Keeps the key of an accepted certificate.
#[inline(never)]
fn awaited(certificate: &[u8], transcript: &Sha256) -> Result<Proof, CertificateError> {
    let (algorithm, bytes) = public_key(certificate).ok_or(CertificateError::Invalid)?;
    let algorithm = Scheme::ALL
        .into_iter()
        .map(Scheme::public_key_alg_id)
        .find(|known| known.as_ref() == algorithm);
    let mut key = [0; MAX_KEY];
    let (Some(algorithm), Some(to)) = (algorithm, key.get_mut(..bytes.len())) else {
        return Err(CertificateError::Unsupported);
    };
    to.copy_from_slice(bytes);
    Ok(Proof::Awaited {
        algorithm,
        len: bytes.len(),
        key,
        transcript: transcript.clone(),
    })
}

/// The algorithm and the key of a certificate (RFC 5280, section 4.1). Also reads version 1
/// certificates, which webpki refuses: many private brokers have one, and an installer may trust
/// it as an exact certificate.
fn public_key(certificate: &[u8]) -> Option<(&[u8], &[u8])> {
    const VERSION: u8 = 0xa0;
    let mut input = certificate;
    let mut fields = der::read(&mut input, der::SEQUENCE)?;
    let mut fields = der::read(&mut fields, der::SEQUENCE)?;
    let _absent_in_version_1 = der::read(&mut fields, VERSION);
    let _serial_number = der::read(&mut fields, der::INTEGER)?;
    // Signature algorithm, issuer, dates, subject.
    for _ in 0..4 {
        der::read(&mut fields, der::SEQUENCE)?;
    }
    let mut fields = der::read(&mut fields, der::SEQUENCE)?;
    let algorithm = der::read(&mut fields, der::SEQUENCE)?;
    // The first byte counts the unused bits at the end.
    let key = der::read(&mut fields, der::BIT_STRING)?.strip_prefix(&[0])?;
    Some((algorithm, key))
}
