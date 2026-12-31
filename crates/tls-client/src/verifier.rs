//! The proof that the server is the one asked for (design D1, D1b).
//!
//! `rustls-webpki` finds the path from the server's certificate to a known authority and checks
//! names, dates, constraints and usage. The signatures are not computed inside its walk, which
//! may ask for a hundred of them in one call: the walk stops at the first one not checked yet,
//! this one is computed outside of it, the other tasks get their turn, and the walk starts again.

use core::fmt::Debug;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use core::time::Duration;

use pki_types::{
    alg_id, AlgorithmIdentifier, CertificateDer, InvalidSignature, ServerName,
    SignatureVerificationAlgorithm, TrustAnchor, UnixTime,
};
use tls_verify::{der, Hash};
use webpki::{EndEntityCert, KeyUsage};

use crate::handshake::certificate::{CertificateRef, MAX_INTERMEDIATES};
use crate::handshake::certificate_verify::CertificateVerifyRef;
use crate::key_schedule::HashArray;
use crate::{yield_now, TlsError};

/// Signatures of certificates checked for one connection: the server's and four intermediates.
const MAX_SIGNATURES: usize = MAX_INTERMEDIATES + 1;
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

/// Why the certificate of a server is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateError {
    /// It names another host, or names it only outside of the alternative names.
    WrongName,
    Expired,
    NotYetValid,
    /// Only an exact certificate is trusted, and the server has another one.
    NotTheStoredCertificate,
    /// No path leads to a known authority.
    UnknownAuthority,
    /// A signature on the path is wrong.
    WrongSignature,
    /// A signature or a key of a kind that Nova does not check.
    Unsupported,
    /// It is limited to another use than a server.
    WrongUsage,
    /// More than 4 intermediate authorities.
    ChainTooLong,
    /// More than 5 signatures would have to be checked.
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

/// The signatures that Nova can check. `CERTIFICATE_SCHEMES` of the ClientHello says the same.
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
    fn of_handshake(code: u16) -> Option<Self> {
        match code {
            0x0403 => Some(Self::EcdsaP256Sha256),
            0x0503 => Some(Self::EcdsaP384Sha384),
            0x0804 => Some(Self::RsaPssSha256),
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

/// One signature to check: the scheme, then the address and the length of the key, of the
/// message and of the signature.
///
/// They are addresses because webpki lends its slices only for the time of the call. All of them
/// are inside the certificates and the authorities, which do not move while a chain is verified:
/// the same addresses are the same bytes, and [`find`] gives the bytes back.
type Work = [usize; 7];

fn work(scheme: Scheme, key: &[u8], message: &[u8], signature: &[u8]) -> Work {
    let [a, b, c] = [key, message, signature].map(|bytes| (bytes.as_ptr().addr(), bytes.len()));
    [scheme as usize, a.0, a.1, b.0, b.1, c.0, c.1]
}

/// The bytes at this address, if they are inside one of `regions`.
fn find<'b>(
    mut regions: impl Iterator<Item = &'b [u8]>,
    address: usize,
    len: usize,
) -> Option<&'b [u8]> {
    regions.find_map(|region| {
        let start = address.checked_sub(region.as_ptr().addr())?;
        region.get(start..start.checked_add(len)?)
    })
}

/// The first signature that a walk needed and did not find among the checked ones. Atomics only
/// because webpki wants its algorithms `Sync`.
#[derive(Debug, Default)]
struct Wanted {
    some: AtomicUsize,
    work: [AtomicUsize; 7],
}

impl Wanted {
    fn note(&self, work: &Work) {
        if self.some.load(Relaxed) == 0 {
            self.some.store(1, Relaxed);
            for (to, from) in self.work.iter().zip(work) {
                to.store(*from, Relaxed);
            }
        }
    }

    fn take(&self) -> Option<Work> {
        (self.some.load(Relaxed) != 0).then(|| self.work.each_ref().map(|x| x.load(Relaxed)))
    }
}

/// The signatures computed so far, and whether they are right.
#[derive(Debug, Default)]
struct Checked([Option<(Work, bool)>; MAX_SIGNATURES]);

impl Checked {
    fn get(&self, work: &Work) -> Option<bool> {
        self.0
            .iter()
            .flatten()
            .find_map(|(checked, valid)| (checked == work).then_some(*valid))
    }
}

/// What webpki sees of a scheme: it looks the answer up, and never computes.
#[derive(Debug)]
struct Lookup<'a> {
    scheme: Scheme,
    checked: &'a Checked,
    wanted: &'a Wanted,
}

impl SignatureVerificationAlgorithm for Lookup<'_> {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        let work = work(self.scheme, public_key, message, signature);
        match self.checked.get(&work) {
            Some(true) => Ok(()),
            Some(false) => Err(InvalidSignature),
            None => {
                self.wanted.note(&work);
                Err(InvalidSignature)
            }
        }
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.scheme.public_key_alg_id()
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.scheme.signature_alg_id()
    }
}

/// The key of the server, kept from its certificate to its proof: the buffer that holds the
/// certificate receives the next record meanwhile.
struct ServerKey {
    algorithm: AlgorithmIdentifier,
    len: usize,
    bytes: [u8; MAX_KEY],
}

/// Verifies the server of one connection. About 600 bytes, needed for the handshake only.
pub struct Verifier<'a> {
    trust: Trust<'a>,
    host: Option<ServerName<'a>>,
    /// Given for each connection, `None` while the clock is not set.
    now_s: Option<u64>,
    signatures: u8,
    /// Set by the certificate, taken by the proof of the key.
    key: Option<ServerKey>,
    proven: bool,
}

impl<'a> Verifier<'a> {
    /// `host` is the name or the address the connection was asked for. It may be anything when
    /// only an exact certificate is trusted.
    pub fn new(host: &'a str, trust: Trust<'a>) -> Result<Self, TlsError> {
        let host = ServerName::try_from(host).ok();
        if host.is_none() && !trust.authorities.is_empty() {
            return Err(TlsError::InvalidHost);
        }
        Ok(Self {
            trust,
            host,
            now_s: None,
            signatures: 0,
            key: None,
            proven: false,
        })
    }

    /// Whether the certificate is accepted and the server proved that it holds its key. Not
    /// public: the handshake has to end well too, and only `open` says so.
    pub(crate) fn is_proven(&self) -> bool {
        self.proven
    }

    /// Signatures of certificates computed for this connection, right or wrong.
    pub fn signatures(&self) -> u8 {
        self.signatures
    }

    /// Forgets the previous server. Without the time, only an exact certificate can be accepted.
    pub(crate) fn start(&mut self, now_s: Option<u64>) -> Result<(), TlsError> {
        self.now_s = now_s;
        self.signatures = 0;
        self.key = None;
        self.proven = false;
        if now_s.is_none() && self.trust.certificate.is_none() {
            return Err(TlsError::ClockNotSet);
        }
        Ok(())
    }

    /// The name to announce: none for an address, and no final dot (RFC 6066, section 3).
    pub(crate) fn server_name(&self) -> Option<&str> {
        match &self.host {
            Some(ServerName::DnsName(name)) => {
                let name = name.as_ref();
                Some(name.strip_suffix('.').unwrap_or(name))
            }
            _ => None,
        }
    }

    /// Whether the server is told which signatures its certificates may have. An exact certificate
    /// may have any, since nobody looks at it: a server that obeys would not send it.
    pub(crate) fn limits_certificates(&self) -> bool {
        self.trust.certificate.is_none()
    }

    pub(crate) async fn verify_certificate(
        &mut self,
        certificates: &CertificateRef<'_>,
    ) -> Result<(), TlsError> {
        if self.trust.certificate != Some(certificates.server) {
            if self.trust.authorities.is_empty() && self.trust.certificate.is_some() {
                let error = CertificateError::NotTheStoredCertificate;
                return Err(TlsError::Certificate(error));
            }
            self.verify_chain(certificates).await?;
        }
        self.keep_key(certificates.server)
    }

    /// The proof of the key: a signature of the handshake up to the certificate.
    #[inline(never)]
    pub(crate) fn verify_signature(
        &mut self,
        transcript: &HashArray,
        verify: &CertificateVerifyRef<'_>,
    ) -> Result<(), TlsError> {
        let key = self.key.take().ok_or(TlsError::UnexpectedMessage)?;
        let scheme =
            Scheme::of_handshake(verify.signature_scheme).ok_or(TlsError::IllegalParameter)?;
        if scheme.public_key_alg_id() != key.algorithm {
            return Err(TlsError::IllegalParameter);
        }
        const CONTEXT: &[u8; 34] = b"TLS 1.3, server CertificateVerify\0";
        let mut message = [0x20; 64 + CONTEXT.len() + 32];
        for (to, from) in message[64..]
            .iter_mut()
            .zip(CONTEXT.iter().chain(transcript))
        {
            *to = *from;
        }
        let bytes = key.bytes.get(..key.len).ok_or(TlsError::Internal)?;
        self.proven = scheme.verify(bytes, &message, verify.signature);
        if self.proven {
            Ok(())
        } else {
            Err(TlsError::InvalidSignature)
        }
    }

    async fn verify_chain(&mut self, certificates: &CertificateRef<'_>) -> Result<(), TlsError> {
        let now_s = self.now_s.ok_or(TlsError::ClockNotSet)?;
        let mut checked = Checked::default();
        loop {
            let Some(work) = self
                .walk(certificates, now_s, &checked)
                .map_err(TlsError::Certificate)?
            else {
                return Ok(());
            };
            let Some(free) = checked.0.iter_mut().find(|slot| slot.is_none()) else {
                return Err(TlsError::Certificate(CertificateError::TooManySignatures));
            };
            *free = Some((work, self.compute(certificates, &work)));
            self.signatures += 1;
            yield_now().await;
        }
    }

    /// Looks for a path with the signatures already checked. Returns the next one to check, or
    /// `None` when the server is accepted.
    #[inline(never)]
    fn walk(
        &self,
        certificates: &CertificateRef<'_>,
        now_s: u64,
        checked: &Checked,
    ) -> Result<Option<Work>, CertificateError> {
        let server = CertificateDer::from(certificates.server);
        let server = EndEntityCert::try_from(&server)?;
        let host = self.host.as_ref().ok_or(CertificateError::WrongName)?;
        server.verify_is_valid_for_subject_name(host)?;

        let count = certificates
            .intermediates
            .iter()
            .take_while(|der| !der.is_empty())
            .count();
        let intermediates = certificates.intermediates.map(CertificateDer::from);
        let wanted = Wanted::default();
        let algorithms = Scheme::ALL.map(|scheme| Lookup {
            scheme,
            checked,
            wanted: &wanted,
        });
        let algorithms = algorithms
            .each_ref()
            .map(|algorithm| algorithm as &dyn SignatureVerificationAlgorithm);
        let result = server.verify_for_usage(
            &algorithms,
            self.trust.authorities,
            intermediates.get(..count).unwrap_or_default(),
            UnixTime::since_unix_epoch(Duration::from_secs(now_s)),
            KeyUsage::server_auth(),
            None,
            None,
        );
        match (result, wanted.take()) {
            (Ok(_), _) => Ok(None),
            (Err(_), Some(work)) => Ok(Some(work)),
            (Err(error), None) => Err(error.into()),
        }
    }

    fn compute(&self, certificates: &CertificateRef<'_>, work: &Work) -> bool {
        let regions = || {
            let authorities = self.trust.authorities.iter();
            core::iter::once(certificates.server)
                .chain(certificates.intermediates)
                .chain(authorities.map(|authority| authority.subject_public_key_info.as_ref()))
        };
        let [scheme, a, a_len, b, b_len, c, c_len] = *work;
        let (Some(scheme), Some(key), Some(message), Some(signature)) = (
            Scheme::ALL.into_iter().find(|s| *s as usize == scheme),
            find(regions(), a, a_len),
            find(regions(), b, b_len),
            find(regions(), c, c_len),
        ) else {
            return false;
        };
        scheme.verify(key, message, signature)
    }

    #[inline(never)]
    fn keep_key(&mut self, certificate: &[u8]) -> Result<(), TlsError> {
        let (algorithm, key) =
            public_key(certificate).ok_or(TlsError::Certificate(CertificateError::Invalid))?;
        let algorithm = Scheme::ALL
            .into_iter()
            .map(Scheme::public_key_alg_id)
            .find(|known| known.as_ref() == algorithm);
        let mut bytes = [0; MAX_KEY];
        let (Some(algorithm), Some(to)) = (algorithm, bytes.get_mut(..key.len())) else {
            return Err(TlsError::Certificate(CertificateError::Unsupported));
        };
        to.copy_from_slice(key);
        self.key = Some(ServerKey {
            algorithm,
            len: key.len(),
            bytes,
        });
        Ok(())
    }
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
