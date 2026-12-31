#!/usr/bin/env bash
# The certificates of the TLS tests (change `m6-tls-client` D11). TEST FIXTURES: their private keys are public,
# committed here, and prove nothing to anyone. Nothing of them but the two root certificates (`root-*.der`,
# public) is built into the firmware, and only into test images.
#
# Run it again only to replace every file: a test image holds the roots it was built with.
#   root-rsa    RSA 4096, the authority number 1 of `POST /debug/tls`
#   inter-rsa   RSA 4096, under root-rsa
#   server-rsa  RSA 2048, under inter-rsa: the longest chain of RSA signatures, `tls.test` or 10.0.2.1
#   root-p384   P-384, the authority number 2
#   server-p256 P-256, signed with SHA-384 by root-p384, the same names
# and, under the same two roots, the chains that a server sends (`<name>.chain.pem`, key `<name>.key`):
#   server-p384    P-384 under inter2-p384 under inter-p384: three P-384 signatures and a P-384 proof
#   server-rsa     (above)
#   server-long    server-rsa's chain and a certificate that pads the message to about 9,000 B
#   server-forged  a leaf and 4 intermediates that bear the name of root-rsa, none signed by it
#   server-expired as server-rsa, its dates past
#   server-sha1    as server-rsa, signed with SHA-1
set -euo pipefail
cd "$(dirname "$0")"
days=9000
ext=$(mktemp -p .)
trap 'rm -f "$ext" ./*.csr ./*.srl' EXIT

key() { # <file> <openssl genpkey arguments...>
  local file=$1; shift
  { echo "TEST FIXTURE: a private key of the L2 tests, public and worthless (see generate.sh)."
    openssl genpkey "$@" 2>/dev/null; } > "$file.key"
}
root() { # <name> <subject> <digest> (a self-signed authority)
  openssl req -x509 -new -key "$1.key" -"$3" -days $days -subj "/CN=$2" \
    -addext 'basicConstraints=critical,CA:TRUE' -addext 'keyUsage=critical,keyCertSign,cRLSign' -out "$1.pem"
  openssl x509 -in "$1.pem" -outform DER -out "$1.der"
}
issue() { # <name> <subject> <issuer> <digest> <extension lines> [<dates as x509 options>]
  printf '%b\n' "$5" > "$ext"
  openssl req -new -key "$1.key" -subj "/CN=$2" -out "$1.csr"
  # shellcheck disable=SC2086
  openssl x509 -req -in "$1.csr" -CA "$3.pem" -CAkey "$3.key" -"$4" ${6:--days $days} -extfile "$ext" -out "$1.pem" \
    -set_serial "0x$(openssl rand -hex 8)" 2>/dev/null
}
rsa() { key "$1" -algorithm RSA -pkeyopt rsa_keygen_bits:"$2"; }
ec() { key "$1" -algorithm EC -pkeyopt ec_paramgen_curve:"$2"; }
ca='basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign'
server='basicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:tls.test,IP:10.0.2.1'

rsa root-rsa 4096
rsa inter-rsa 4096
rsa server-rsa 2048
ec root-p384 P-384
ec server-p256 P-256
root root-rsa "Nova L2 RSA root (test)" sha256
root root-p384 "Nova L2 P-384 root (test)" sha384
issue inter-rsa "Nova L2 RSA intermediate (test)" root-rsa sha256 "$ca"
issue server-rsa tls.test inter-rsa sha256 "$server"
issue server-p256 tls.test root-p384 sha384 "$server"
# What a server sends: its certificate, then the intermediates.
cat server-rsa.pem inter-rsa.pem > server-rsa.chain.pem
openssl verify -CAfile root-rsa.pem -untrusted inter-rsa.pem server-rsa.pem
openssl verify -CAfile root-p384.pem server-p256.pem

ec inter-p384 P-384
ec inter2-p384 P-384
ec server-p384 P-384
issue inter-p384 "Nova L2 P-384 intermediate 1 (test)" root-p384 sha384 "$ca"
issue inter2-p384 "Nova L2 P-384 intermediate 2 (test)" inter-p384 sha384 "$ca"
issue server-p384 tls.test inter2-p384 sha384 "$server"
cat server-p384.pem inter2-p384.pem inter-p384.pem > server-p384.chain.pem
openssl verify -CAfile root-p384.pem -untrusted <(cat inter-p384.pem inter2-p384.pem) server-p384.pem

# A certificate that belongs to no path, only long: its comment is 6,400 characters.
ec padding P-256
openssl req -x509 -new -key padding.key -sha256 -days $days -subj "/CN=padding (test)" \
  -addext "nsComment=$(printf 'x%.0s' $(seq 6400))" -out padding.pem
cp server-rsa.key server-long.key
cat server-rsa.chain.pem padding.pem > server-long.chain.pem
rm padding.key padding.pem

# A key of nobody's, under the name of root-rsa: it signs the leaf, and each false authority signs itself.
# RSA like root-rsa's, or that key would not even be tried on them.
rsa liar 2048
ec server-forged P-256
openssl req -x509 -new -key liar.key -sha256 -days $days -subj "/CN=Nova L2 RSA root (test)" \
  -addext 'basicConstraints=critical,CA:TRUE' -out liar.pem
issue server-forged tls.test liar sha256 "$server"
cp server-forged.pem server-forged.chain.pem
rm liar.key liar.pem
for i in 1 2 3 4; do
  rsa "false$i" 2048
  openssl req -x509 -new -key "false$i.key" -sha256 -days $days -subj "/CN=Nova L2 RSA root (test)" \
    -addext 'basicConstraints=critical,CA:TRUE' -addext 'keyUsage=critical,keyCertSign' -out "false$i.pem"
  cat "false$i.pem" >> server-forged.chain.pem
  rm "false$i.pem" "false$i.key"
done

cp server-rsa.key server-expired.key
issue server-expired tls.test inter-rsa sha256 "$server" '-not_before 20200101000000Z -not_after 20210101000000Z'
cat server-expired.pem inter-rsa.pem > server-expired.chain.pem

cp server-rsa.key server-sha1.key
issue server-sha1 tls.test inter-rsa sha1 "$server"
cat server-sha1.pem inter-rsa.pem > server-sha1.chain.pem
