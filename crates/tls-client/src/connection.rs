// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

//! The handshake, read from top to bottom: each message of the server is asked for by its type,
//! in the only order there is.

use embedded_io_async::{Error, Read, Write};
use p256::ecdh::{diffie_hellman, SharedSecret};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

use crate::content_types::ContentType;
use crate::handshake::certificate::CertificateRef;
use crate::handshake::certificate_verify::CertificateVerifyRef;
use crate::handshake::client_hello::ClientHello;
use crate::handshake::server_hello::ServerHello;
use crate::handshake::{encrypted_extensions, HandshakeType};
use crate::key_schedule::{transcript_hash, HashArray, KeySchedule, RecordKeys};
use crate::record_reader::RecordReader;
use crate::verifier::Verifier;
use crate::write_buffer::WriteBuffer;
use crate::{yield_now, TlsError};

/// The keys of an open connection.
pub(crate) struct Keys {
    pub(crate) read: RecordKeys,
    pub(crate) write: RecordKeys,
}

/// Opens the connection. Returns keys only for a server that `verifier` holds for proven.
///
/// The long computations (each key exchange step and each signature) leave the other tasks a turn
/// in between.
pub(crate) async fn handshake(
    transport: &mut (impl Read + Write),
    reader: &mut RecordReader<'_>,
    writer: &mut WriteBuffer<'_>,
    verifier: &mut Verifier<'_>,
    now_s: Option<u64>,
    fill_random: fn(&mut [u8; 64]) -> bool,
) -> Result<Keys, TlsError> {
    verifier.start(now_s)?;
    let mut transcript = Sha256::new();

    let secret = client_hello(writer, verifier, fill_random, &mut transcript)?;
    respond(writer, transport).await?;

    reader.read_clear(transport).await?;
    let shared = process_server_hello(reader, &secret, &mut transcript)?;
    drop(secret);
    let schedule = KeySchedule::initialize_early_secret()?;
    let (handshake_secrets, schedule) = schedule
        .initialize_handshake_secret(shared.raw_secret_bytes(), &transcript_hash(&transcript))?;
    drop(shared);
    let mut server_keys = handshake_secrets.server.record_keys()?;
    yield_now().await;

    let mut change_cipher = true;
    let message = reader
        .message(
            transport,
            &mut server_keys,
            &mut change_cipher,
            HandshakeType::EncryptedExtensions,
        )
        .await?;
    encrypted_extensions::parse(message.body)?;
    transcript.update(message.raw);

    let message = reader
        .message(
            transport,
            &mut server_keys,
            &mut change_cipher,
            HandshakeType::Certificate,
        )
        .await?;
    let certificates = CertificateRef::parse(message.body)?;
    transcript.update(message.raw);
    verifier.verify_certificate(&certificates).await?;

    let message = reader
        .message(
            transport,
            &mut server_keys,
            &mut change_cipher,
            HandshakeType::CertificateVerify,
        )
        .await?;
    let verify = CertificateVerifyRef::parse(message.body)?;
    verifier.verify_signature(&transcript_hash(&transcript), &verify)?;
    transcript.update(message.raw);
    yield_now().await;

    let message = reader
        .message(
            transport,
            &mut server_keys,
            &mut change_cipher,
            HandshakeType::Finished,
        )
        .await?;
    handshake_secrets
        .server
        .verify_server_finished(&transcript_hash(&transcript), message.body)?;
    transcript.update(message.raw);
    // What follows is encrypted with other keys.
    reader.end()?;

    if !verifier.is_proven() {
        return Err(TlsError::InvalidSignature);
    }
    let transcript = transcript_hash(&transcript);
    let verify = handshake_secrets
        .client
        .create_client_finished(&transcript)?;
    client_finished(
        writer,
        &mut handshake_secrets.client.record_keys()?,
        &verify,
    )?;
    let secrets = schedule.initialize_master_secret(&transcript)?;
    let keys = Keys {
        read: secrets.server.record_keys()?,
        write: secrets.client.record_keys()?,
    };
    respond(writer, transport).await?;
    Ok(keys)
}

async fn respond(writer: &mut WriteBuffer<'_>, transport: &mut impl Write) -> Result<(), TlsError> {
    writer.send(transport).await?;
    transport
        .flush()
        .await
        .map_err(|error| TlsError::Io(error.kind()))
}

/// Draws new random bytes: the first half is sent as it is, the second is the secret key of the
/// exchange.
#[inline(never)]
fn client_hello(
    writer: &mut WriteBuffer<'_>,
    verifier: &Verifier<'_>,
    fill_random: fn(&mut [u8; 64]) -> bool,
    transcript: &mut Sha256,
) -> Result<SecretKey, TlsError> {
    let mut random = [0; 64];
    if !fill_random(&mut random) {
        return Err(TlsError::Random);
    }
    let (Some((random, _)), Some((_, secret))) = (
        random.split_first_chunk::<32>(),
        random.split_last_chunk::<32>(),
    ) else {
        return Err(TlsError::Random);
    };
    // Zero or too large: all but impossible, unless the generator gave nothing.
    let secret = SecretKey::from_slice(secret).map_err(|_| TlsError::Random)?;
    let public_key = secret.public_key().to_encoded_point(false);
    let hello = ClientHello {
        server_name: verifier.server_name(),
        limit_certificates: verifier.limits_certificates(),
        random,
        public_key: public_key.as_bytes(),
    };
    transcript.update(writer.write_clear(|buf| hello.encode(buf))?);
    Ok(secret)
}

#[inline(never)]
fn process_server_hello(
    reader: &mut RecordReader<'_>,
    secret: &SecretKey,
    transcript: &mut Sha256,
) -> Result<SharedSecret, TlsError> {
    let message = reader.take_message(HandshakeType::ServerHello)?;
    let hello = ServerHello::parse(message.body)?;
    transcript.update(message.raw);
    let public_key =
        PublicKey::from_sec1_bytes(hello.key_share).map_err(|_| TlsError::IllegalParameter)?;
    // What follows is encrypted.
    reader.end()?;
    Ok(diffie_hellman(
        secret.to_nonzero_scalar(),
        public_key.as_affine(),
    ))
}

fn client_finished(
    writer: &mut WriteBuffer<'_>,
    keys: &mut RecordKeys,
    verify: &HashArray,
) -> Result<(), TlsError> {
    let header = [HandshakeType::Finished as u8, 0, 0, verify.len() as u8];
    if writer.append(&header) + writer.append(verify) != header.len() + verify.len() {
        return Err(TlsError::InsufficientSpace);
    }
    writer.close_record(keys, ContentType::Handshake)
}
