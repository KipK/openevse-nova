#!/usr/bin/env python3
"""Reduces the Wycheproof files the tests use to one line per case. No case is dropped.

Usage: python3 -I convert.py <checkout of github.com/C2SP/wycheproof> <output directory>

Output: `K <key>` starts a group (DER RSAPublicKey, or the uncompressed point), then
`<tcId> <valid|invalid|acceptable> <msg> <sig> <flags>` per case; hex, `-` when empty.
"""
import json
import pathlib
import sys

SHA256 = {"sha": "SHA-256", "mgf": "MGF1", "mgfSha": "SHA-256", "sLen": 32}
FILES = {
    **{
        f"rsa_signature_{bits}_sha{sha}": {"sha": f"SHA-{sha}"}
        for bits in (2048, 3072, 4096)
        for sha in (256, 384, 512)
    },
    "rsa_pss_2048_sha256_mgf1_32": SHA256,
    "rsa_pss_3072_sha256_mgf1_32": SHA256,
    "rsa_pss_4096_sha256_mgf1_32": SHA256,
    "ecdsa_secp384r1_sha256": {"sha": "SHA-256"},
    "ecdsa_secp384r1_sha384": {"sha": "SHA-384"},
}

source, out = map(pathlib.Path, sys.argv[1:])
for name, expected in FILES.items():
    data = json.loads((source / "testvectors_v1" / f"{name}_test.json").read_text())
    lines = []
    count = 0
    for group in data["testGroups"]:
        for field, value in expected.items():
            assert group[field] == value, (name, field, group[field])
        if "publicKeyAsn" in group:
            key = group["publicKeyAsn"]
        else:
            key = group["publicKey"]["uncompressed"]
        lines.append(f"K {key}")
        for case in group["tests"]:
            flags = ",".join(case["flags"]) or "-"
            fields = (case["tcId"], case["result"], case["msg"] or "-", case["sig"] or "-", flags)
            lines.append(" ".join(map(str, fields)))
            count += 1
    assert count == data["numberOfTests"], name
    (out / f"{name}.txt").write_text("\n".join(lines) + "\n")
    print(name, count)
