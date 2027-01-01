#!/usr/bin/env bash
# Tests of tools/release.sh. No network, nothing written outside a temporary directory.
# Run: tools/release-test.sh
set -uo pipefail
release="$(cd "$(dirname "$0")" && pwd)/release.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
status=0
expect() { # <what> <expected> <got>
  if [ "$2" != "$3" ]; then echo "FAIL $1: expected '$2', got '$3'" >&2; status=1; fi
}
newest() { printf '%s\n' "$@" | "$release" newest | tr '\n' ' '; }

# The lists of `a_version_is_three_plain_numbers` (crates/api/src/firmware_update/site/tests.rs).
for tag in v1.2.0 v0.0.0 v10.20.30 v99999.99999.99999; do
  "$release" check "$tag" 2>/dev/null
  expect "check '$tag'" 0 $?
done
for tag in '' v 1.2.0 V1.2.0 v1.2 v1.2. v1..0 v1.2.0. v1.2.0.4 v01.2.0 v1.02.0 v1.2.00 v+1.2.0 v1.-2.0 \
  'v1.2.0 ' ' v1.2.0' v1.2.0-rc1 v1.2.100000 $'v1.2.0\r\n' $'v1.2.0\n' v1.2.٣ ../v1.2.0 https://example.org/a.bin; do
  "$release" check "$tag" 2>/dev/null
  expect "check '$tag'" 1 $?
done

expect "numeric order" "v10.0.0 v9.10.0 v9.9.0 " "$(newest v9.9.0 v10.0.0 v1.0.0 v9.10.0)"
expect "correction of an older version" "v1.2.0 v1.1.1 v1.1.0 " "$(newest v1.0.0 v1.1.0 v1.2.0 v1.1.1)"
expect "other tags left out" "v1.2.0 " "$(newest v1.3.0-rc1 test v1.02.0 v1.2.0)"
expect "fewer than three" "v1.1.0 v1.0.0 " "$(newest v1.0.0 v1.1.0)"
expect "no release" "" "$(printf '' | "$release" newest)"
expect "no final newline" "v1.0.0" "$(printf v1.0.0 | "$release" newest)"

for tag in v1.0.0 v1.9.0 v1.10.0 v1.2.0; do
  mkdir -p "$tmp/in/$tag"
  echo "image $tag" >"$tmp/in/$tag/nova-esp32-$tag.bin"
done
"$release" site "$tmp/in" "$tmp/site"
expect "site" 0 $?
expect "site tree" "firmware/v1.10.0/nova-esp32.bin firmware/v1.2.0/nova-esp32.bin firmware/v1.9.0/nova-esp32.bin latest.json " \
  "$(cd "$tmp/site" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | tr '\n' ' ')"
expect "latest.json" '{"version":"v1.10.0"}' "$(cat "$tmp/site/latest.json")"
cmp -s "$tmp/in/v1.10.0/nova-esp32-v1.10.0.bin" "$tmp/site/firmware/v1.10.0/nova-esp32.bin"
expect "same bytes" 0 $?

mkdir "$tmp/none"
"$release" site "$tmp/none" "$tmp/empty" 2>/dev/null
expect "no release: site fails" 1 $?
"$release" site "$tmp/absent" "$tmp/empty" 2>/dev/null
expect "nothing downloaded: site fails" 1 $?
expect "nothing to deploy" no "$([ -e "$tmp/empty" ] && echo yes || echo no)"

rm "$tmp/in/v1.9.0/nova-esp32-v1.9.0.bin"
"$release" site "$tmp/in" "$tmp/partial" 2>/dev/null
expect "missing file: site fails" 1 $?

[ "$status" = 0 ] && echo "release.sh: all tests pass"
exit "$status"
