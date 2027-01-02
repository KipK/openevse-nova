//! Sessions against the server of OpenSSL, which shares no code with the client or its tests.
//! Skipped, with a message, where the `openssl` program is not installed.

mod common;

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::block_on;
use tls_client::{authority, CertificateError, TlsConnection, TlsError, Trust, Verifier};

const DAY_S: u64 = 86_400;

fn openssl_is_missing() -> bool {
    let missing = Command::new("openssl").arg("version").output().is_err();
    if missing {
        eprintln!("SKIPPED: no openssl program here");
    }
    missing
}

/// A directory of its own for the keys of one test, removed at the end.
struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let name = format!("tls-client-{name}-{}", std::process::id());
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn openssl(&self, arguments: &str) {
        let output = Command::new("openssl")
            .args(arguments.split_whitespace())
            .current_dir(&self.0)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "openssl {arguments}: {errors}");
    }

    fn key(&self, name: &str, kind: &str) {
        let kind = match kind {
            "P-256" => "EC -pkeyopt ec_paramgen_curve:P-256",
            "P-384" => "EC -pkeyopt ec_paramgen_curve:P-384",
            "RSA-2048" => "RSA -pkeyopt rsa_keygen_bits:2048",
            "RSA-4096" => "RSA -pkeyopt rsa_keygen_bits:4096",
            _ => panic!("{kind}"),
        };
        self.openssl(&format!("genpkey -algorithm {kind} -out {name}.key"));
    }

    fn certificates(&self, root: &str, server: &str) {
        self.certificates_with(root, server, "-sha256");
    }

    /// An authority and a server for `broker.test` and 127.0.0.1, valid for 30 days. `digest` is
    /// an option, or nothing for the default of OpenSSL.
    fn certificates_with(&self, root: &str, server: &str, digest: &str) {
        self.key("root", root);
        self.key("server", server);
        self.openssl(&format!(
            "req -x509 -new -key root.key {digest} -days 3650 -subj /CN=Root -out root.pem \
             -addext keyUsage=critical,keyCertSign"
        ));
        self.openssl("req -new -key server.key -subj /CN=Server -out server.csr");
        std::fs::write(
            self.0.join("server.ext"),
            "subjectAltName=DNS:broker.test,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n",
        )
        .unwrap();
        self.openssl(&format!(
            "x509 -req -in server.csr -CA root.pem -CAkey root.key {digest} -days 30 \
             -set_serial 2 -extfile server.ext -out server.pem"
        ));
        self.openssl("x509 -in root.pem -outform DER -out root.der");
        self.openssl("x509 -in server.pem -outform DER -out server.der");
    }

    fn der(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }

    /// A server that sends each line back in reverse.
    fn serve(&self, options: &str) -> Server {
        let mut child = Command::new("openssl")
            .args(["s_server", "-accept", "127.0.0.1:0", "-rev"])
            .args(["-key", "server.key", "-cert", "server.pem"])
            .args(options.split_whitespace())
            .current_dir(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // "ACCEPT 127.0.0.1:PORT", once it listens.
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        while !line.starts_with("ACCEPT") {
            line.clear();
            assert_ne!(output.read_line(&mut line).unwrap(), 0, "openssl ended");
        }
        let port = line.trim().rsplit(':').next().unwrap().parse().unwrap();
        // Kept open and empty, or the server could wait for its output to be read.
        std::thread::spawn(move || std::io::copy(&mut output, &mut std::io::sink()));
        Server { child, port }
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Tcp(TcpStream);

impl embedded_io_async::ErrorType for Tcp {
    type Error = Broken;
}

#[derive(Debug)]
struct Broken;

impl core::fmt::Display for Broken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("transport")
    }
}

impl core::error::Error for Broken {}

impl embedded_io_async::Error for Broken {
    fn kind(&self) -> embedded_io_async::ErrorKind {
        embedded_io_async::ErrorKind::ConnectionReset
    }
}

impl embedded_io_async::Read for Tcp {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Broken> {
        self.0.read(buf).map_err(|error| {
            assert_ne!(error.kind(), ErrorKind::WouldBlock, "no answer for 20 s");
            Broken
        })
    }
}

impl embedded_io_async::Write for Tcp {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Broken> {
        self.0.write(buf).map_err(|_| Broken)
    }

    async fn flush(&mut self) -> Result<(), Broken> {
        self.0.flush().map_err(|_| Broken)
    }
}

fn urandom(random: &mut [u8; 64]) -> bool {
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(random))
        .is_ok()
}

/// Who asks, and what it trusts.
struct Client {
    host: &'static str,
    root: Option<Vec<u8>>,
    certificate: Option<Vec<u8>>,
    now_s: Option<u64>,
    small_records: bool,
    /// The lines it sends.
    lines: &'static [usize],
}

impl Client {
    fn of(directory: &Directory) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        Self {
            host: "broker.test",
            root: Some(directory.der("root.der")),
            certificate: None,
            now_s: Some(now.as_secs() + 60),
            small_records: false,
            lines: &[1, 5, 1002, 1003, 3000],
        }
    }

    /// Opens, exchanges lines of several sizes, and closes.
    fn talk(&self, server: &Server) -> Result<(), TlsError> {
        let socket = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let root = self.root.as_deref().map(Into::into);
        let authorities: Vec<_> = root.iter().map(|der| authority(der).unwrap()).collect();
        let trust = Trust {
            authorities: &authorities,
            certificate: self.certificate.as_deref(),
        };
        block_on(async {
            let mut verifier = Verifier::new(self.host, trust)?;
            let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
            let mut connection = TlsConnection::new(Tcp(socket), &mut reception, &mut emission);
            if self.small_records {
                connection.ask_small_records();
            }
            connection.open(&mut verifier, self.now_s, urandom).await?;
            for &len in self.lines {
                let line: Vec<u8> = (0..len).map(|i| b'a' + (i % 26) as u8).collect();
                let mut left = &[&line[..], b"\n"].concat()[..];
                while !left.is_empty() {
                    let taken = connection.write(left).await?;
                    left = &left[taken..];
                }
                connection.flush().await?;
                let mut answer = Vec::new();
                while answer.last() != Some(&b'\n') {
                    let mut buf = [0; 700];
                    let len = connection.read(&mut buf).await?;
                    answer.extend(&buf[..len]);
                }
                answer.pop();
                answer.reverse();
                assert_eq!(answer, line);
            }
            connection.close().await
        })
    }
}

fn refused(error: CertificateError) -> Result<(), TlsError> {
    Err(TlsError::Certificate(error))
}

/// Every kind of authority and of server, by name and by address.
#[test]
fn sessions() {
    if openssl_is_missing() {
        return;
    }
    for (root, server, digest) in [
        ("P-256", "P-256", "-sha256"),
        ("P-256", "P-256", "-sha384"),
        ("P-256", "RSA-2048", "-sha256"),
        ("RSA-4096", "P-256", "-sha256"),
        ("RSA-4096", "RSA-2048", "-sha384"),
        ("RSA-4096", "P-256", "-sha512"),
        ("P-384", "P-256", "-sha384"),
        ("P-384", "P-384", "-sha384"),
        // The default options, that is SHA-256 whatever the key.
        ("P-384", "P-256", ""),
        ("P-384", "P-384", ""),
        (
            "RSA-2048",
            "RSA-2048",
            "-sha256 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:32",
        ),
    ] {
        let name = format!("{root}-{server}{}", digest.split(' ').next().unwrap());
        let directory = Directory::new(&name.replace("RSA-2048-RSA-2048-sha256", "pss"));
        directory.certificates_with(root, server, digest);
        let running = directory.serve("-tls1_3");
        let mut client = Client::of(&directory);
        assert_eq!(client.talk(&running), Ok(()), "{root} {server} {digest}");
        client.host = "127.0.0.1";
        assert_eq!(client.talk(&running), Ok(()), "{root} {server} {digest}");
    }
}

#[test]
fn refusals() {
    if openssl_is_missing() {
        return;
    }
    let (directory, other) = (Directory::new("refusals"), Directory::new("other"));
    directory.certificates("P-256", "P-256");
    other.certificates("P-256", "P-256");
    let server = directory.serve("-tls1_3");
    let mut client = Client::of(&directory);
    assert_eq!(client.talk(&server), Ok(()));
    let now_s = client.now_s.unwrap();

    client.now_s = Some(now_s + 31 * DAY_S);
    assert_eq!(client.talk(&server), refused(CertificateError::Expired));
    client.now_s = Some(now_s - 2 * DAY_S);
    assert_eq!(client.talk(&server), refused(CertificateError::NotYetValid));
    client.now_s = None;
    assert_eq!(client.talk(&server), Err(TlsError::ClockNotSet));
    client.now_s = Some(now_s);

    for host in ["other.test", "127.0.0.2", "Server"] {
        client.host = host;
        assert_eq!(client.talk(&server), refused(CertificateError::WrongName));
    }
    client.host = "broker.test";

    // An authority of the same name, with another key.
    client.root = Some(other.der("root.der"));
    let wrong = refused(CertificateError::WrongSignature);
    assert_eq!(client.talk(&server), wrong);
    other.openssl("req -x509 -new -key root.key -sha256 -subj /CN=Other -outform DER -out o.der");
    client.root = Some(other.der("o.der"));
    let unknown = refused(CertificateError::UnknownAuthority);
    assert_eq!(client.talk(&server), unknown);
    // The server has seen nothing that stops it.
    client.root = Some(directory.der("root.der"));
    assert_eq!(client.talk(&server), Ok(()));
}

#[test]
fn the_exact_certificate() {
    if openssl_is_missing() {
        return;
    }
    let directory = Directory::new("exact");
    directory.certificates("P-256", "RSA-2048");
    // The usual private broker: signed by itself, no alternative name.
    directory.openssl("req -x509 -new -key server.key -sha256 -subj /CN=mosquitto -out server.pem");
    directory.openssl("x509 -in server.pem -outform DER -out server.der");
    let server = directory.serve("-tls1_3");
    let mut client = Client::of(&directory);
    client.certificate = Some(directory.der("server.der"));
    client.root = None;
    client.now_s = None;
    assert_eq!(client.talk(&server), Ok(()));
    client.certificate = Some(directory.der("root.der"));
    let other = refused(CertificateError::NotTheStoredCertificate);
    assert_eq!(client.talk(&server), other);
    client.now_s = Client::of(&directory).now_s;
    assert_eq!(client.talk(&server), other);
}

/// The signature of an exact certificate may be one that Nova cannot check: OpenSSL sends it,
/// though the ClientHello of the library cannot say that it is accepted.
#[test]
fn the_exact_certificate_with_another_signature() {
    if openssl_is_missing() {
        return;
    }
    let directory = Directory::new("exact-sha512");
    directory.certificates_with("P-256", "P-256", "-sha512");
    let server = directory.serve("-tls1_3");
    let mut client = Client::of(&directory);
    // Not through its authority.
    assert_eq!(client.talk(&server), refused(CertificateError::Unsupported));
    client.certificate = Some(directory.der("server.der"));
    assert_eq!(client.talk(&server), Ok(()));
    client.root = None;
    client.now_s = None;
    assert_eq!(client.talk(&server), Ok(()));
}

/// Servers that Nova cannot talk to give an error, and never a wait.
#[test]
fn unsupported_servers() {
    if openssl_is_missing() {
        return;
    }
    let directory = Directory::new("unsupported");
    directory.certificates("P-256", "P-256");
    let client = Client::of(&directory);
    let talk = |options: &str| client.talk(&directory.serve(options));
    assert_eq!(talk("-tls1_3"), Ok(()));
    // Alerts 70 (protocol version) and 40 (no common parameter).
    assert_eq!(talk("-tls1_2"), Err(TlsError::Alert(70)));
    assert_eq!(
        talk("-tls1_3 -ciphersuites TLS_AES_256_GCM_SHA384"),
        Err(TlsError::Alert(40))
    );
    assert_eq!(talk("-tls1_3 -groups X25519"), Err(TlsError::Alert(40)));
    // Client certificates: an empty one is sent. Refused, when required, after the handshake.
    assert_eq!(talk("-tls1_3 -verify 1"), Ok(()));
    assert_eq!(talk("-tls1_3 -Verify 1"), Err(TlsError::Protocol));
    assert_eq!(talk("-tls1_3 -num_tickets 0"), Ok(()));
    assert_eq!(talk("-tls1_3 -record_padding 512"), Ok(()));
    // Data in small records is fine. A message split over two records is not (fact A8): the
    // certificate of an RSA key does not fit in 512 bytes.
    let small = "-tls1_3 -split_send_frag 512 -max_send_frag 512";
    assert_eq!(talk(small), Ok(()));
    let directory = Directory::new("split");
    directory.certificates("P-256", "RSA-2048");
    let client = Client::of(&directory);
    assert_eq!(client.talk(&directory.serve("-tls1_3")), Ok(()));
    let split = client.talk(&directory.serve(small));
    assert_eq!(split, Err(TlsError::Protocol));
}

/// A server that obeys sends a long answer in records of 4,096 bytes, which fit. Without the request it
/// sends one record, larger than the buffer: the connection ends with an error.
#[test]
fn small_records() {
    if openssl_is_missing() {
        return;
    }
    let directory = Directory::new("small-records");
    directory.certificates("P-256", "P-256");
    let server = directory.serve("-tls1_3");
    let mut client = Client::of(&directory);
    client.lines = &[10_000];
    assert_eq!(client.talk(&server), Err(TlsError::InsufficientSpace));
    client.small_records = true;
    assert_eq!(client.talk(&server), Ok(()));
}
