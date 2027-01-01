"""What the TLS scenarios share (change `m6-tls-client`, tasks 3.1 and 3.2): the servers on the host and the call of
`POST /debug/tls` (test images only).

Three kinds of server, each a thread per connection on a free port of the host's loopback, which the guest reaches at
10.0.2.1:
- `tls_server`: Python's `ssl` (OpenSSL), with the chains of `fixtures/tls/` or made at run time (`Issuer`, with
  `cryptography`);
- `RawSession` under `Server`: a TLS 1.3 server of raw bytes, for what OpenSSL refuses to say (a proof with another
  key, no certificate, records in clear or out of place, changed or cut streams, a recording played back). Its key
  schedule is written here (RFC 8446 section 7.1); `cryptography` gives P-256 and AES-GCM;
- `silent`: reads and never answers.

L2 evidence only.
"""
import datetime
import hashlib
import hmac
import ipaddress
import os
import socket
import ssl
import threading
import time
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric import ed25519 as ed25519_key
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID

from console_support import api

FIXTURES = Path(__file__).parent / "fixtures" / "tls"
GATEWAY = "10.0.2.1"
HOST = "tls.test"
LETS_ENCRYPT, RSA_ROOT, P384_ROOT = 0, 1, 2  # `authority` of the route
ROUTE = "/debug/tls"
# Application data of the servers: it must never reach the log.
PAYLOAD = b"L2-TLS-SECRET-DATA."
RECORD = 4096  # of the answers: a record has to fit the unit's 6,144 B
CHANGE_CIPHER, ALERT, HANDSHAKE, DATA = 20, 21, 22, 23


def fixture(name: str) -> tuple[Path, Path]:
    """(chain the server sends, its key) of `fixtures/tls/<name>`."""
    chain = FIXTURES / f"{name}.chain.pem"
    return (chain if chain.exists() else FIXTURES / f"{name}.pem"), FIXTURES / f"{name}.key"


def body(port: int, *, host: str = HOST, authority: int = RSA_ROOT, send: int = 16, read: int = 16,
         address: str = GATEWAY) -> dict:
    return {"address": address, "port": port, "host": host, "authority": authority, "send": send, "read": read}


def boots(text: str) -> int:
    """How many times the unit of this console log started: a panic writes nothing else there."""
    return text.count("watchdog: reset cause:")


def connect(unit, port: int, **kw) -> dict:
    """One connection of the unit to `port` of the host, its answer."""
    status, doc = api(unit, "POST", ROUTE, body(port, **kw), timeout=unit.get("route_timeout", 90))
    assert status == 200, (status, doc)
    return doc


# --- servers ------------------------------------------------------------------------------------------------------

class Server:
    """A listener on a free port; `handle(sock, seen)` in a thread per connection. `seen` is that connection's dict
    of `connections`, `handle` notes there what it received. A handler's `OSError` ends its connection only."""

    def __init__(self, handle, address: str = "127.0.0.1", port: int = 0):
        self.handle = handle
        self.connections: list[dict] = []
        self.listener = socket.create_server((address, port), backlog=16)
        self.port = self.listener.getsockname()[1]
        self.thread = threading.Thread(target=self._accept, daemon=True)
        self.thread.start()

    def _accept(self) -> None:
        while True:
            try:
                sock, _ = self.listener.accept()
            except OSError:
                return
            seen = {"at": time.monotonic(), "done": threading.Event(), "error": None, "data": b""}
            self.connections.append(seen)
            threading.Thread(target=self._one, args=(sock, seen), daemon=True).start()

    def _one(self, sock, seen) -> None:
        try:
            sock.settimeout(40)
            self.handle(sock, seen)
        except (OSError, EOFError, ssl.SSLError) as e:
            seen["error"] = repr(e)
        finally:
            sock.close()
            seen["done"].set()

    def last(self, timeout_s: float = 45) -> dict:
        """What the last connection saw, once it is over."""
        seen = self.connections[-1]
        assert seen["done"].wait(timeout_s), "the server's connection did not end"
        return seen

    def close(self) -> None:
        self.listener.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


def _drain(sock) -> None:
    """Until the client closes or resets."""
    try:
        while sock.recv(4096):
            pass
    except (OSError, ssl.SSLError):
        pass


def tls_server(chain: Path, key: Path, *, send: int = 16, reply: int = 16, end: str = "wait",
               tls12: bool = False, address: str = "127.0.0.1", hello: threading.Event | None = None,
               answer: threading.Event | None = None) -> Server:
    """`hello` is set when the ClientHello arrives, and the server then waits for `answer`. OpenSSL: `send` bytes read, `reply` bytes of `PAYLOAD` written in records of `RECORD`, then `end`: `wait` for
    the client's close, `notify` a close_notify, `cut` the TCP connection with no close_notify."""
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    # Signatures that OpenSSL itself would not offer (SHA-1) are what one test sends.
    context.set_ciphers("DEFAULT:@SECLEVEL=0")
    if tls12:
        context.maximum_version = ssl.TLSVersion.TLSv1_2
    else:
        context.minimum_version = ssl.TLSVersion.TLSv1_3
    context.load_cert_chain(str(chain), str(key))

    def handle(sock, seen):
        if hello:
            sock.recv(1, socket.MSG_PEEK)
            hello.set()
        if answer:
            answer.wait(30)
        tls = context.wrap_socket(sock, server_side=True)
        while len(seen["data"]) < send:
            chunk = tls.recv(4096)
            if not chunk:
                return
            seen["data"] += chunk
        data = (PAYLOAD * (reply // len(PAYLOAD) + 1))[:reply]
        for at in range(0, len(data), RECORD):
            tls.sendall(data[at:at + RECORD])
        if end == "wait":
            _drain(tls)
        elif end == "notify":
            tls.unwrap()
        else:  # the socket under TLS, closed without a word
            os.close(tls.detach())

    return Server(handle, address)


def silent(sock, seen) -> None:
    """Reads and never answers."""
    try:
        while chunk := sock.recv(4096):
            seen["data"] += chunk
    finally:  # a reset ends it as well as a close
        seen["closed_after_s"] = time.monotonic() - seen["at"]


# --- a TLS 1.3 server of raw bytes --------------------------------------------------------------------------------

def _hmac(key: bytes, data: bytes) -> bytes:
    return hmac.new(key, data, hashlib.sha256).digest()


def _expand(secret: bytes, label: str, context: bytes, length: int) -> bytes:
    name = b"tls13 " + label.encode()
    info = length.to_bytes(2, "big") + bytes([len(name)]) + name + bytes([len(context)]) + context
    return _hmac(secret, info + b"\x01")[:length]  # one block: nothing here is longer


def message(kind: int, content: bytes) -> bytes:
    return bytes([kind]) + len(content).to_bytes(3, "big") + content


def record(kind: int, content: bytes) -> bytes:
    return bytes([kind, 3, 3]) + len(content).to_bytes(2, "big") + content


class _Direction:
    def __init__(self, secret: bytes):
        self.secret = secret
        self.aead = AESGCM(_expand(secret, "key", b"", 16))
        self.iv = int.from_bytes(_expand(secret, "iv", b"", 12), "big")
        self.count = 0

    def _nonce(self) -> bytes:
        nonce = (self.iv ^ self.count).to_bytes(12, "big")
        self.count += 1
        return nonce

    def seal(self, inner: bytes) -> bytes:
        header = bytes([DATA, 3, 3]) + (len(inner) + 16).to_bytes(2, "big")
        return header + self.aead.encrypt(self._nonce(), inner, header)

    def open(self, rec: bytes) -> bytes:
        return self.aead.decrypt(self._nonce(), rec[5:], rec[:5])


class RawSession:
    """The server's side of one connection, message by message. What is said goes to `out`; `send()` puts it on the
    wire (all of it at once, so a test can change or cut it first)."""

    def __init__(self, sock):
        self.sock = sock
        self.out = bytearray()
        hello = self._read_record()
        assert hello[0] == HANDSHAKE and hello[5] == 1, hello[:8]
        self.transcript = bytearray(hello[5:])
        self.session_id, self.share = self._parse(hello[9:])
        self.writing: _Direction | None = None
        self.finished_hash: bytes | None = None

    def _exactly(self, count: int) -> bytes:
        data = b""
        while len(data) < count:
            chunk = self.sock.recv(count - len(data))
            if not chunk:
                raise EOFError("the client closed")
            data += chunk
        return data

    def _read_record(self) -> bytes:
        header = self._exactly(5)
        return header + self._exactly(int.from_bytes(header[3:5], "big"))

    @staticmethod
    def _parse(hello: bytes) -> tuple[bytes, bytes]:
        at = 2 + 32
        session_id = hello[at + 1:at + 1 + hello[at]]
        at += 1 + hello[at]
        at += 2 + int.from_bytes(hello[at:at + 2], "big")  # cipher suites
        at += 1 + hello[at]  # compression
        end = at + 2 + int.from_bytes(hello[at:at + 2], "big")
        at += 2
        while at < end:
            kind = int.from_bytes(hello[at:at + 2], "big")
            length = int.from_bytes(hello[at + 2:at + 4], "big")
            if kind == 51:  # key_share: list length, group, key length, point
                entry = hello[at + 6:at + 4 + length]
                assert entry[:2] == b"\x00\x17", "no P-256 share"
                return session_id, entry[4:4 + int.from_bytes(entry[2:4], "big")]
            at += 4 + length
        raise AssertionError("no key_share")

    def say(self, content: bytes) -> bytes:
        self.transcript += content
        return content

    def _hash(self) -> bytes:
        return hashlib.sha256(self.transcript).digest()

    def server_hello(self) -> None:
        secret = ec.generate_private_key(ec.SECP256R1())
        point = secret.public_key().public_bytes(serialization.Encoding.X962,
                                                 serialization.PublicFormat.UncompressedPoint)
        extensions = (b"\x00\x2b\x00\x02\x03\x04"  # supported_versions
                      + b"\x00\x33" + (len(point) + 4).to_bytes(2, "big") + b"\x00\x17"
                      + len(point).to_bytes(2, "big") + point)
        hello = message(2, b"\x03\x03" + os.urandom(32) + bytes([len(self.session_id)]) + self.session_id
                        + b"\x13\x01\x00" + len(extensions).to_bytes(2, "big") + extensions)
        self.out += record(HANDSHAKE, self.say(hello))
        shared = secret.exchange(ec.ECDH(), ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), self.share))
        empty = hashlib.sha256(b"").digest()
        early = _hmac(bytes(32), bytes(32))
        handshake = _hmac(_expand(early, "derived", empty, 32), shared)
        self.writing = _Direction(_expand(handshake, "s hs traffic", self._hash(), 32))
        self.reading = _Direction(_expand(handshake, "c hs traffic", self._hash(), 32))
        self.master = _hmac(_expand(handshake, "derived", empty, 32), bytes(32))

    def encrypted_extensions(self) -> bytes:
        return self.say(message(8, b"\x00\x00"))

    def certificate(self, chain: Path) -> bytes:
        entries = b""
        for certificate in x509.load_pem_x509_certificates(chain.read_bytes()):
            der = certificate.public_bytes(serialization.Encoding.DER)
            entries += len(der).to_bytes(3, "big") + der + b"\x00\x00"
        return self.say(message(11, b"\x00" + len(entries).to_bytes(3, "big") + entries))

    def certificate_verify(self, key: Path | None) -> bytes:
        """The proof with `key` (P-256), or with a key of nobody's."""
        secret = ec.generate_private_key(ec.SECP256R1()) if key is None else \
            serialization.load_pem_private_key(key.read_bytes(), None)
        signed = b" " * 64 + b"TLS 1.3, server CertificateVerify\x00" + self._hash()
        signature = secret.sign(signed, ec.ECDSA(hashes.SHA256()))
        return self.say(message(15, b"\x04\x03" + len(signature).to_bytes(2, "big") + signature))

    def finished(self) -> bytes:
        key = _expand(self.writing.secret, "finished", b"", 32)
        said = self.say(message(20, _hmac(key, self._hash())))
        self.finished_hash = self._hash()  # as a server: its data's keys follow its Finished
        return said

    def seal(self, kind: int, content: bytes) -> None:
        self.seal_inner(content + bytes([kind]))

    def seal_inner(self, inner: bytes) -> None:
        """A record with this inside, the content type and the padding included."""
        self.out += self.writing.seal(inner)

    def clear(self, kind: int, content: bytes) -> None:
        self.out += record(kind, content)

    def open_session(self) -> None:
        """The keys of the data: after the server's Finished."""
        upto = self.finished_hash or self._hash()
        self.client = _Direction(_expand(self.master, "c ap traffic", upto, 32))
        self.writing = _Direction(_expand(self.master, "s ap traffic", upto, 32))

    def flight(self, chain: Path, key: Path) -> None:
        """A good handshake up to the server's Finished, in one record."""
        self.server_hello()
        messages = self.encrypted_extensions() + self.certificate(chain)
        messages += self.certificate_verify(key)
        messages += self.finished()
        self.seal(HANDSHAKE, messages)
        self.open_session()

    def send(self, data: bytes | None = None) -> None:
        self.sock.sendall(bytes(self.out) if data is None else data)
        self.out.clear()

    def client_finished(self) -> None:
        """The client's Finished: the handshake is done on its side too."""
        while True:
            rec = self._read_record()
            if rec[0] != CHANGE_CIPHER:
                inner = self.reading.open(rec)
                assert inner[-1] == HANDSHAKE and inner[0] == 20, inner[:4]
                return

    def received_data(self) -> bytes:
        """The application data the client sends from now until it closes (`client_finished` first, or a client that
        refused: then none is expected, whatever it sends)."""
        data = b""
        try:
            while True:
                rec = self._read_record()
                for keys in [k for k in (getattr(self, "client", None), getattr(self, "reading", None)) if k]:
                    try:
                        inner = keys.open(rec)
                    except Exception:  # noqa: BLE001 - another key's record
                        keys.count -= 1
                        continue
                    if inner and inner[-1] == DATA:
                        data += inner[:-1]
                    break
                else:
                    if rec[0] == DATA:
                        raise AssertionError(f"a record of the client no key opens: {rec[:5].hex()}")
        except (OSError, EOFError):
            return data


def raw_server(script, *, wait_finished: bool = False) -> Server:
    """A `RawSession` per connection: `script(session, seen)` says what to answer."""

    def handle(sock, seen):
        session = RawSession(sock)
        script(session, seen)
        if session.out:
            session.send()
        if wait_finished:
            session.client_finished()
        seen["data"] = session.received_data()

    return Server(handle)


# --- certificates made at run time --------------------------------------------------------------------------------

SERVER_NAMES = (x509.DNSName(HOST), x509.IPAddress(ipaddress.ip_address(GATEWAY)))
# Far in the past: the unit's clock, set by the responder, falls behind the host's when esp-emu runs slower.
NOT_BEFORE = datetime.datetime(2025, 1, 1, tzinfo=datetime.timezone.utc)


class Issuer:
    """Certificates under the authorities of the fixtures, for the cases they do not hold, written to `directory`."""

    def __init__(self, directory: Path):
        self.directory = directory
        directory.mkdir(parents=True, exist_ok=True)

    def _path(self, name: str, suffix: str) -> Path:
        here = self.directory / f"{name}{suffix}"
        return here if here.exists() else FIXTURES / f"{name}{suffix}"

    def issue(self, name: str, issuer: str, *, digest=hashes.SHA384(), authority: bool = False,
              names: tuple = SERVER_NAMES, ed25519: bool = False, subject: str | None = None) -> None:
        """`<name>.pem` and `<name>.key` (P-256, or Ed25519), signed by `issuer` (a fixture's name, or one issued
        here). `digest` is None under an Ed25519 issuer."""
        key = ed25519_key.Ed25519PrivateKey.generate() if ed25519 else ec.generate_private_key(ec.SECP256R1())
        above = x509.load_pem_x509_certificate(self._path(issuer, ".pem").read_bytes())
        signer = serialization.load_pem_private_key(self._path(issuer, ".key").read_bytes(), None)
        builder = (x509.CertificateBuilder()
                   .subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, subject or name)]))
                   .issuer_name(above.subject).public_key(key.public_key())
                   .serial_number(x509.random_serial_number())
                   .not_valid_before(NOT_BEFORE).not_valid_after(NOT_BEFORE + datetime.timedelta(days=3650))
                   .add_extension(x509.BasicConstraints(ca=authority, path_length=None), critical=True))
        if authority:
            usage = dict.fromkeys(("digital_signature", "content_commitment", "key_encipherment",
                                   "data_encipherment", "key_agreement", "crl_sign", "encipher_only",
                                   "decipher_only"), False)
            builder = builder.add_extension(x509.KeyUsage(key_cert_sign=True, **usage), critical=True)
        else:
            builder = builder.add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
            if names:
                builder = builder.add_extension(x509.SubjectAlternativeName(names), critical=False)
        certificate = builder.sign(signer, digest)
        (self.directory / f"{name}.pem").write_bytes(certificate.public_bytes(serialization.Encoding.PEM))
        (self.directory / f"{name}.key").write_bytes(key.private_bytes(
            serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))

    def chain(self, leaf: str, *above: str) -> tuple[Path, Path]:
        """(what the server sends: `leaf` and `above`, the leaf's key)."""
        path = self.directory / f"{leaf}.chain.pem"
        path.write_text("".join(self._path(n, ".pem").read_text() for n in (leaf, *above)))
        return path, self.directory / f"{leaf}.key"
