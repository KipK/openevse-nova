#!/usr/bin/env bash
# The rules of a publication (change m6-github-update, design D1, D1b), without any network.
# Used by .github/workflows/release.yml and site.yml; tested by tools/release-test.sh.
#   release.sh check <tag>        succeeds for a version that a charger asks for
#   release.sh newest             stdin: one tag a line. Prints the 3 highest versions, highest first
#   release.sh site <in> <out>    <in>/<tag>/nova-esp32-<tag>.bin gives <out>, the whole Pages site
set -euo pipefail
export LC_ALL=C

# The rule of `Version::parse` (crates/api/src/firmware_update/site.rs): change them together.
number='(0|[1-9][0-9]{0,4})'
accepted() { [[ $1 =~ ^v$number\.$number\.$number$ ]]; }

fail() { echo "::error::$*" >&2; exit 1; }

# Numbers, not text: v1.10.0 is higher than v1.9.0. Other tags are left out.
newest() {
  local tag
  while read -r tag || [ -n "$tag" ]; do
    if accepted "$tag"; then echo "${tag#v}"; fi
  done | sort -u -t. -k1,1nr -k2,2nr -k3,3nr | sed -n '1,3s/^/v/p'
}

site() {
  local in=$1 out=$2 tags tag
  [ ! -e "$out" ] || fail "$out exists already"
  tags=$({ ls "$in" 2>/dev/null || true; } | newest)
  [ -n "$tags" ] || fail "no published release with a version vX.Y.Z: the site is left as it is"
  for tag in $tags; do
    mkdir -p "$out/firmware/$tag"
    cp "$in/$tag/nova-esp32-$tag.bin" "$out/firmware/$tag/nova-esp32.bin"
  done
  printf '{"version":"%s"}\n' "${tags%%$'\n'*}" >"$out/latest.json"
}

case "${1:-}" in
  check)
    accepted "${2:-}" || fail "'${2:-}' is not a version that a charger asks for: vX.Y.Z, three numbers of one to five digits without a leading zero. Nothing is published"
    ;;
  newest) newest ;;
  site) site "${2:?input directory}" "${3:?output directory}" ;;
  *) echo "usage: release.sh check <tag> | newest | site <in> <out>" >&2; exit 2 ;;
esac
