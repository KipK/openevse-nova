#!/usr/bin/env python3
"""Writes `src/authorities.rs`: the names and the keys of the Let's Encrypt roots.

Usage: python3 -I authorities.py, then `cargo fmt -p tls-client`.

The certificates come from https://letsencrypt.org/certificates/, whose links are the paths
below. `tests/real_chains.rs` compares the result with other sources.
"""
import hashlib
import pathlib
import urllib.request

SOURCE = "https://letsencrypt.org/certs/"
ROOTS = {
    "ISRG Root X1": "isrgrootx1.der",
    "ISRG Root X2": "isrg-root-x2.der",
    "Root YR": "gen-y/root-yr.der",
    "Root YE": "gen-y/root-ye.der",
}


def read(data):
    """The tag and the content of the first DER element, and what follows it."""
    length, start = data[1], 2
    if length >= 0x80:
        start += length & 0x7F
        length = int.from_bytes(data[2:start], "big")
    assert len(data) >= start + length
    return data[0], data[start : start + length], data[start + length :]


def fields(certificate):
    """The contents of the subject and of the public key (RFC 5280, section 4.1)."""
    tag, certificate, rest = read(certificate)
    assert (tag, rest) == (0x30, b"")
    _, rest, _ = read(certificate)
    contents = []
    while rest:
        tag, content, rest = read(rest)
        contents.append((tag, content))
    # Version, serial number, signature algorithm, issuer, dates, subject, key.
    tags = [tag for tag, _ in contents[:7]]
    assert tags == [0xA0, 0x02, 0x30, 0x30, 0x30, 0x30, 0x30], tags
    issuer, subject, key = (contents[i][1] for i in (3, 5, 6))
    assert issuer == subject, "not a root"
    return subject, key


def rust(data):
    return "&[" + ", ".join(f"0x{byte:02x}" for byte in data) + "]"


out = [
    "//! The authorities of Let's Encrypt (design D6): GitHub and many brokers use them.",
    "//!",
    "//! Written by `authorities.py` from the certificates of <https://letsencrypt.org/certificates/>:",
    "//! do not edit.",
    "",
    "use pki_types::{Der, TrustAnchor};",
    "",
]
names = []
for name, path in ROOTS.items():
    with urllib.request.urlopen(SOURCE + path, timeout=30) as answer:
        certificate = answer.read()
    subject, key = fields(certificate)
    assert name.encode() in subject
    constant = name.replace("ISRG ", "").replace(" ", "_").upper()
    names.append(constant)
    out += [
        f"/// {name}, `{path}`. SHA-256 of the certificate:",
        f"/// `{hashlib.sha256(certificate).hexdigest()}`.",
        f"const {constant}: TrustAnchor<'static> = TrustAnchor {{",
        f"    subject: Der::from_slice({rust(subject)}),",
        f"    subject_public_key_info: Der::from_slice({rust(key)}),",
        "    name_constraints: None,",
        "};",
        "",
    ]
    print(name, len(subject), len(key))
out.append("/// ISRG Root X1 and X2, Root YR and Root YE.")
out.append(
    f"pub static LETS_ENCRYPT: [TrustAnchor<'static>; {len(names)}] = [{', '.join(names)}];"
)
target = pathlib.Path(__file__).parent / "src" / "authorities.rs"
target.write_text("\n".join(out) + "\n")
