#!/usr/bin/env bash
# Tests of tools/release.sh: a scratch git repository, and `gh` replaced by a script that gives recorded answers
# of GitHub's API and notes what would be written. No network, nothing written outside a temporary directory.
# Run: tools/release-test.sh
set -uo pipefail
release="$(cd "$(dirname "$0")" && pwd)/release.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
status=0
expect() { # <what> <expected> <got>
  if [ "$2" != "$3" ]; then echo "FAIL $1: expected '$2', got '$3'" >&2; status=1; fi
}
accepted() { # <what> <command...>
  local out
  out=$("${@:2}" 2>&1) || { echo "FAIL $1: refused: $out" >&2; status=1; }
}
refused() { # <what> <part of the reason> <command...>
  local out
  if out=$("${@:3}" 2>&1); then echo "FAIL $1: accepted" >&2; status=1
  elif ! grep -qF -- "$2" <<<"$out"; then echo "FAIL $1: refused for another reason: $out" >&2; status=1
  fi
}

# ---- the three forms of a name: the same lists as the tests of `Version::parse` (task 2.6) ------
for v in v1.2.0 v0.0.0 v10.20.30 v99999.99999.99999; do
  expect "name $v" stable "$("$release" name "$v" 2>&1)"
done
for v in v1.3.0-beta.1 v1.3.0-beta.10 v99999.99999.99999-beta.99; do
  expect "name $v" beta "$("$release" name "$v" 2>&1)"
done
for v in 1a2b3c4 0000000 abcdef0; do
  expect "name $v" development "$("$release" name "$v" 2>&1)"
done
for v in '' v 1.2.0 V1.2.0 v1.2 v1.2. v1..0 v1.2.0. v1.2.0.4 v01.2.0 v1.02.0 v1.2.00 v+1.2.0 v1.-2.0 'v1.2.0 ' ' v1.2.0' \
  v1.2.0-rc1 v1.2.100000 $'v1.2.0\r\n' $'v1.2.0\n' v1.2.٣ ../v1.2.0 https://example.org/a.bin \
  v1.2.0-beta v1.2.0-beta. v1.2.0-beta.0 v1.2.0-beta.01 v1.2.0-beta.100 v1.2.0-beta1 v1.2.0-Beta.1 'v1.2.0-beta.1 ' \
  v1.2-beta.1 1a2b3c 1a2b3c4d 1A2B3C4 1a2b3cg 1a2b3c4/x; do
  refused "name '$v'" 'not a name that a charger asks for' "$release" name "$v"
done

# ---- GitHub, recorded -------------------------------------------------------------------------
export FAKE="$tmp/gh" GITHUB_REPOSITORY=KipK/openevse-nova GITHUB_REF=refs/heads/main
mkdir -p "$tmp/bin" "$FAKE"
cat >"$tmp/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  "api --paginate")
    path=${3#"repos/$GITHUB_REPOSITORY/"}
    case $path in
      releases\?*) file=releases.json ;;
      git/matching-refs/tags/v) file=refs.json ;;
      commits/tags/*) file=commit-${path#commits/tags/}.json ;;
      actions/workflows/nightly.yml/runs\?*) file=runs.json ;;
      actions/workflows/development.yml/runs\?*) file=by-hand.json ;;
      actions/runs/*/artifacts) run=${path#actions/runs/}; file=artifacts-${run%/artifacts}.json ;;
      *) echo "unexpected call: $*" >&2; exit 1 ;;
    esac
    if [ "${4:-}" = --jq ]; then jq -r "$5" "$FAKE/$file"; else cat "$FAKE/$file"; fi ;;
  # release download <tag> --repo <r> --dir <dir> --pattern <file> --pattern <glob>
  "release download") mkdir -p "$7"; cp "$FAKE/assets/$9" "$7/"; cp "$FAKE"/assets/${11} "$7/" ;;
  # run download <run> --repo <r> --name <artifact> --dir <dir>
  "run download") mkdir -p "$9"; cp "$FAKE/development/$3"/* "$9/" ;;
  "release create" | "release edit") printf '%s ' "$@" | tr '\n' ' ' >>"$FAKE/writes"; echo >>"$FAKE/writes" ;;
  *) echo "unexpected call: $*" >&2; exit 1 ;;
esac
EOF
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"

image() { # <file> <version in its descriptor>
  mkdir -p "$(dirname "$1")"
  { head -c 48 /dev/zero; printf %s "$2"; head -c $((32 - ${#2})) /dev/zero; echo "rest of $2"; } >"$1"
}
run() { # <id> <commit> [jq change]: one run of the night workflow, as the API gives it
  jq -cn --argjson id "$1" --arg sha "$2" '{id: $id, name: "nightly", path: ".github/workflows/nightly.yml",
    head_branch: "main", head_sha: $sha, event: "schedule", status: "completed", conclusion: "success",
    run_attempt: 1, head_repository: {full_name: "KipK/openevse-nova"}}' | jq -c "${3:-.}"
}
echo '{"workflow_runs": []}' >"$FAKE/by-hand.json" # the runs of development.yml
runs() { jq -s '{total_count: length, workflow_runs: .}' >"$FAKE/runs.json"; } # stdin: runs, newest first
releases() { # <tag or draft:tag>...
  printf '%s\n' "$@" | jq -Rn '[inputs | select(. != "") | {tag_name: ltrimstr("draft:"), draft: startswith("draft:")}]' \
    >"$FAKE/releases.json"
}
on_commit() { jq -n --arg sha "$2" '{sha: $sha}' >"$FAKE/commit-$1.json"; } # <tag> <commit>

# ---- the checks before a build ----------------------------------------------------------------
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.org GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.org
git init -q -b main "$tmp/repo"
cd "$tmp/repo" || exit 1
commit() { echo "$1" >>file; git add -A; git commit -qm "$1"; git rev-parse HEAD; }
main_is() { git update-ref refs/remotes/origin/main "${1:-HEAD}"; }
beta_on() { git tag "$1" "$2"; on_commit "$1" "$2"; } # <tag> <commit>
mkdir -p .github/workflows
echo one >.github/workflows/nightly.yml
old=$(commit old)
good=$(commit good)
main_is
git switch -qc side
side=$(commit side)
git switch -q main
run 1 "$good" | runs
beta_on v1.0.0-beta.1 "$good"
releases v1.0.0-beta.1

expect "version on a tested commit" "$good" "$("$release" check v1.0.0 "${good:0:7}" 2>&1)"
expect "beta, full hash" "$good" "$("$release" check v1.0.0-beta.2 "$good" 2>&1)"
run 1 "$good" '.run_attempt = 2' | runs
accepted "second attempt" "$release" check v1.0.0 "$good"
run 1 "$good" '.event = "workflow_dispatch"' | runs
accepted "run started by hand" "$release" check v1.0.0 "$good"
run 1 "$good" | runs

refused "not started on main" 'on the branch main' env GITHUB_REF=refs/heads/side "$release" check v1.0.0 "$good"
refused "form that no charger asks for" 'not a version' "$release" check v1.0.0-rc1 "$good"
refused "a commit is not a version" 'not a version' "$release" check "${good:0:7}" "$good"
refused "no such commit" 'not a commit' "$release" check v1.0.0 0123456
refused "a branch is not a commit" 'not a commit' "$release" check v1.0.0 main
run 1 "$side" | runs
refused "commit not on main" 'is not on main' "$release" check v1.0.0 "$side"

# What the runs must be (design D1d).
for case in 'pull request|.event = "pull_request"' 'push|.event = "push"' \
  'fork whose branch is called main|.event = "pull_request" | .head_repository.full_name = "x/openevse-nova"' \
  'fork started otherwise|.head_repository.full_name = "x/openevse-nova"' 'other branch|.head_branch = "side"' \
  'failed run|.conclusion = "failure"' 'run in progress|.conclusion = null' 'third attempt|.run_attempt = 3' \
  'other workflow of the same name|.path = ".github/workflows/other.yml"'; do
  run 1 "$good" "${case#*|}" | runs
  refused "${case%%|*}" 'no successful run' "$release" check v1.0.0 "$good"
done
run 1 "$old" | runs
refused "run of another commit" 'no successful run' "$release" check v1.0.0-beta.2 "$good"
: | runs
refused "no run at all" 'no successful run' "$release" check v1.0.0 "$good"

future=$(GIT_COMMITTER_DATE="@$(($(date +%s) + 3600)) +0000" commit future)
main_is
run 1 "$future" | runs
refused "commit from the future" 'later than now' "$release" check v1.0.0 "$future"
git reset -q --hard "$good"

echo two >.github/workflows/nightly.yml
changed=$(commit workflows)
main_is
run 1 "$good" | runs
refused "main changed its workflows" 'workflows' "$release" check v1.0.0 "$good"
run 1 "$changed" | runs
accepted "newer commit, same workflows as main" "$release" check v1.0.0-beta.2 "$changed"

# A stable version needs a published beta of its number on the very commit.
refused "stable whose beta is on another commit" 'no published beta of v1.0.0' "$release" check v1.0.0 "$changed"
releases
refused "stable without a beta" 'no published beta of v1.1.0' "$release" check v1.1.0 "$changed"
beta_on v1.1.0-beta.1 "$changed"
refused "beta tag without a release, as after a withdrawal" 'no published beta' "$release" check v1.1.0 "$changed"
releases draft:v1.1.0-beta.1
refused "beta still a draft" 'no published beta' "$release" check v1.1.0 "$changed"
releases v1.1.0-beta.1
refused "beta of another number" 'no published beta' "$release" check v1.2.0 "$changed"
accepted "stable after its beta, same commit" "$release" check v1.1.0 "$changed"

# Numbers against the tags, those of withdrawn versions included.
git tag v1.2.0 "$good"
beta_on v1.3.0-beta.1 "$changed"
releases v1.3.0-beta.1
git tag v9.0.0-rc1 "$changed" # pushed by hand: no charger asks for it
refused "number of a tag" 'exists already' "$release" check v1.2.0 "$changed"
refused "lower number" 'not higher' "$release" check v1.2.1 "$changed"
refused "beta below a published one" 'not higher' "$release" check v1.2.9-beta.1 "$changed"
accepted "stable above its beta.1" "$release" check v1.3.0 "$changed"
accepted "beta.2 above beta.1" "$release" check v1.3.0-beta.2 "$changed"
git tag v1.3.0-beta.10 "$changed"
refused "beta.2 below beta.10" 'not higher' "$release" check v1.3.0-beta.2 "$changed"
accepted "v1.3.0 above beta.10" "$release" check v1.3.0 "$changed"
newer=$(commit newer)
main_is
git tag v1.4.0 "$newer"
run 1 "$changed" | runs
refused "commit without the highest version" 'does not hold v1.4.0' "$release" check v1.5.0-beta.1 "$changed"
expect "a check writes nothing" no "$([ -e "$FAKE/writes" ] && echo yes || echo no)"

# ---- the build --------------------------------------------------------------------------------
printf 'app image: 1 B\nhelp: v1.2.0\n' >"$tmp/build.log"
accepted "build names the version" "$release" built v1.2.0 "$tmp/build.log"
refused "build names another version" "did not print 'help: v1.3.0'" "$release" built v1.3.0 "$tmp/build.log"
echo 'help: main' >"$tmp/build.log"
refused "build names no version" 'did not print' "$release" built v1.2.0 "$tmp/build.log"
echo 'help: v1.2.0-beta.1' >"$tmp/build.log"
refused "build names its beta" 'did not print' "$release" built v1.2.0 "$tmp/build.log"

image "$tmp/dev.bin" "0.0.0+${newer:0:7}"
accepted "development image of HEAD" "$release" development "$tmp/dev.bin"
image "$tmp/dev.bin" "0.0.0+v1.4.0"
refused "development image named after a tag" 'carries' "$release" development "$tmp/dev.bin"
image "$tmp/dev.bin" "0.0.0+${newer:0:7}-dirty"
refused "development image of a changed tree" 'carries' "$release" development "$tmp/dev.bin"
future=$(GIT_COMMITTER_DATE="@$(($(date +%s) + 3600)) +0000" commit future)
image "$tmp/dev.bin" "0.0.0+${future:0:7}"
refused "development image from the future" 'later than now' "$release" development "$tmp/dev.bin"

# ---- the release page ---------------------------------------------------------------------------
files() { # <version> [version in the image]
  rm -rf "$tmp/files"
  image "$tmp/files/nova-esp32-$1.bin" "0.0.0+${2:-$1}"
  truncate -s 4M "$tmp/files/nova-esp32-$1-usb-4mb.bin"
  truncate -s 16M "$tmp/files/nova-esp32-$1-usb-16mb.bin"
}
refs() { printf '%s\n' "$@" | jq -Rn '[inputs | select(. != "") | {ref: ("refs/tags/" + .)}]' >"$FAKE/refs.json"; }
writes() { cat "$FAKE/writes" 2>/dev/null; rm -f "$FAKE/writes"; }
publish() { "$release" publish "$1" "$good" "$tmp/files"; }
written() { # <what> <part>...: each part is in what was written, kept in $out
  local part
  for part in "${@:2}"; do
    grep -qF -- "$part" <<<"$out" || { echo "FAIL $1: no '$part' in: $out" >&2; status=1; }
  done
}

refs v1.1.0
releases v1.1.0 v1.2.0-beta.1
on_commit v1.2.0-beta.1 "$good"
files v1.2.0
accepted "publish" publish v1.2.0
out=$(writes)
expect "two writes, the draft first" "create edit" "$(awk '{ print $2 }' <<<"$out" | paste -sd' ')"
written publish "create v1.2.0 $tmp/files/nova-esp32-v1.2.0.bin $tmp/files/nova-esp32-v1.2.0-usb-4mb.bin $tmp/files/nova-esp32-v1.2.0-usb-16mb.bin " \
  "--target $good --draft " 'edit v1.2.0 --repo KipK/openevse-nova --draft=false --latest '
grep -qF -- --prerelease <<<"$out" && { echo "FAIL publish: a stable version marked as a prerelease" >&2; status=1; }

files v1.3.0-beta.1
accepted "publish a beta" publish v1.3.0-beta.1
out=$(writes)
written "publish a beta" '--draft --prerelease ' '--draft=false --latest=false'

# Each of these writes nothing, so leaves no tag.
files v1.2.0 v1.1.0
refused "publish another version's image" 'carries' publish v1.2.0
files v1.2.0
for size in 4 16; do
  rm "$tmp/files/nova-esp32-v1.2.0-usb-${size}mb.bin"
  refused "publish without the USB file of $size MB" "usb-${size}mb.bin is missing" publish v1.2.0
  cp "$tmp/files/nova-esp32-v1.2.0-usb-$((20 - size))mb.bin" "$tmp/files/nova-esp32-v1.2.0-usb-${size}mb.bin"
  refused "publish the USB file of the other board" "is not a whole flash of $size MB" publish v1.2.0
  files v1.2.0
done
refs v1.1.0 v1.2.0
refused "tag pushed during the build" 'exists already' publish v1.2.0
refs v1.3.0
refused "higher tag pushed during the build" 'not higher' publish v1.2.0
refs v1.1.0
releases v1.1.0
refused "beta withdrawn during the build" 'no published beta' publish v1.2.0
releases v1.1.0 v1.2.0-beta.1 draft:v1.2.0
refused "draft left over" 'exists already' publish v1.2.0
expect "refusals write nothing" "" "$(writes)"

# ---- the site -----------------------------------------------------------------------------------
for size in 4 16; do head -c ${size}M /dev/zero | tr '\0' '\377' >"$tmp/blank-$size"; done
usb_file() { # <file> <MB> <image>: the whole flash of a board, its first 64 KiB named after its size
  cp "$tmp/blank-$2" "$1"
  echo "start of $2 MB" | dd of="$1" conv=notrunc status=none
  dd if="$3" of="$1" bs=65536 seek=1 conv=notrunc status=none
}
site_releases() { # <tag or draft:tag>...: releases, each with its three files
  local tag file
  releases "$@"
  rm -rf "$FAKE/assets"
  for tag in "$@"; do
    tag=${tag#draft:}
    [ -n "$tag" ] || continue
    file="$FAKE/assets/nova-esp32-$tag"
    image "$file.bin" "0.0.0+$tag"
    usb_file "$file-usb-4mb.bin" 4 "$file.bin"
    usb_file "$file-usb-16mb.bin" 16 "$file.bin"
  done
}
tested_runs() { # <id:commit[:gone|none]>...: successful runs, the newest first, with their artifacts
  local spec id sha state
  rm -rf "$FAKE/development" "$FAKE"/artifacts-*.json
  for spec in "$@"; do
    [ -n "$spec" ] || continue
    IFS=: read -r id sha state <<<"$spec"
    run "$id" "$sha"
    jq -n --argjson id "$id" --arg state "$state" '{artifacts: ([{id: $id, name: "nightly-images-test-esp32s3", expired: false},
      {id: ($id + 1000), name: "nova-development-esp32", expired: ($state == "gone")}]
      | if $state == "none" then .[:1] else . end)}' >"$FAKE/artifacts-$id.json"
    [ -n "$state" ] || image "$FAKE/development/$id/nova-release-esp32.bin" "0.0.0+${sha:0:7}"
  done | runs
}
site() { rm -rf "$tmp/site"; "$release" site "$tmp/site"; }
tree() { (cd "$tmp/site/firmware" && find . -name nova-esp32.bin | sed 's|^\./||; s|/nova-esp32.bin$||' | LC_ALL=C sort | paste -sd' '); }
latest() { cat "$tmp/site/latest.json"; }
a=aaaaaaa000000000000000000000000000000000 b=bbbbbbb000000000000000000000000000000000
c=ccccccc000000000000000000000000000000000

site_releases v1.0.0 v1.10.0 v1.9.0 v1.10.1-beta.2 v1.10.1-beta.10 v1.10.1-beta.1 v2.0.0-rc1 draft:v3.0.0
tested_runs "3:$c" "2:$b" "1:$a"
accepted "site" site
expect "two of each kind" "bbbbbbb ccccccc v1.10.0 v1.10.1-beta.10 v1.10.1-beta.2 v1.9.0" "$(tree)"
expect "latest.json" '{"stable":"v1.10.0","beta":"v1.10.1-beta.10","development":"ccccccc"}' "$(latest)"
cmp -s "$FAKE/assets/nova-esp32-v1.10.0.bin" "$tmp/site/firmware/v1.10.0/nova-esp32.bin"
expect "same bytes" 0 $?

# What the USB page reads.
in_site() { (cd "$tmp/site/firmware/$1" && printf '%s\n' * | paste -sd' '); }
expect "files of a release" "files.json nova-esp32.bin usb-head-16mb.bin usb-head-4mb.bin" "$(in_site v1.10.0)"
expect "start of the 4 MB board" "start of 4 MB" "$(head -n 1 "$tmp/site/firmware/v1.10.0/usb-head-4mb.bin" | tr -d '\0')"
expect "start of the 16 MB board" "start of 16 MB" "$(head -n 1 "$tmp/site/firmware/v1.10.0/usb-head-16mb.bin" | tr -d '\0')"
expect "sums of a release" "$(cd "$tmp/site/firmware/v1.10.0" && sha256sum -- *.bin | awk '{ print $2, $1 }')" \
  "$(jq -r 'to_entries[] | "\(.key) \(.value)"' "$tmp/site/firmware/v1.10.0/files.json" | LC_ALL=C sort)"
expect "development image without USB files" "files.json nova-esp32.bin" "$(in_site ccccccc)"
dev="$FAKE/development/3/nova-release-esp32"
usb_file "$dev.merged.bin" 4 "$dev.bin"
usb_file "$dev.merged-16mb.bin" 16 "$dev.bin"
accepted "development image with USB files" site
expect "development image with USB files" "files.json nova-esp32.bin usb-head-16mb.bin usb-head-4mb.bin" "$(in_site ccccccc)"

site_releases v1.9.0 v1.10.0-beta.10 v1.10.0
tested_runs
accepted "stable after its beta" site
expect "stable after its beta" '{"stable":"v1.10.0","beta":"v1.10.0"}' "$(latest)"

site_releases v1.0.0-beta.1
accepted "first beta" site
expect "first beta" '{"beta":"v1.0.0-beta.1"}' "$(latest)"

site_releases v1.2.0 v1.3.0-beta.1 v1.3.0-beta.2 v1.3.0-beta.3
accepted "several betas after a stable version" site
expect "stable stays" "v1.2.0 v1.3.0-beta.2 v1.3.0-beta.3" "$(tree)"

site_releases v1.1.0
tested_runs "3:$c"
accepted "release deleted" site
expect "a withdrawn version is gone" '{"stable":"v1.1.0","beta":"v1.1.0","development":"ccccccc"}' "$(latest)"

site_releases
tested_runs "3:$c:gone" "2:$b:none" "1:$a"
accepted "artifact gone" site
expect "artifact gone: the run before" '{"development":"aaaaaaa"}' "$(latest)"

tested_runs "4:$c" "3:$c" "2:$b"
accepted "two runs of one commit" site
expect "a commit built twice takes one place" "bbbbbbb ccccccc" "$(tree)"

# A run that does not count gives no image, even listed first with one.
tested_runs "9:$c" "1:$a"
{ run 9 "$c" '.event = "pull_request" | .head_repository.full_name = "x/openevse-nova"'; run 1 "$a"; } | runs
accepted "run of a fork" site
expect "run of a fork not read" "aaaaaaa" "$(tree)"

# An image asked for by hand, between two runs of the tests.
tested_runs "3:$c" "2:$b" "1:$a"
by_hand='.path = ".github/workflows/development.yml" | .event = "workflow_dispatch"'
{ run 3 "$c"; run 1 "$a"; } | runs
run 2 "$b" "$by_hand" | jq -s '{workflow_runs: .}' >"$FAKE/by-hand.json"
accepted "image by hand" site
expect "image by hand, older than the last run" "bbbbbbb ccccccc" "$(tree)"
expect "the newest run names the channel" '{"development":"ccccccc"}' "$(latest)"
run 1 "$a" | runs
accepted "image by hand, the newest" site
expect "the image by hand names the channel" '{"development":"bbbbbbb"}' "$(latest)"
echo '{"workflow_runs": []}' >"$FAKE/by-hand.json"

tested_runs "3:$c:gone"
refused "nothing to publish" 'nothing to publish' site
expect "nothing to deploy" no "$([ -e "$tmp/site" ] && echo yes || echo no)"

site_releases v1.2.0
image "$FAKE/assets/nova-esp32-v1.2.0.bin" 0.0.0+v1.1.0
tested_runs
refused "release file of another version" 'carries' site
site_releases v1.2.0
tested_runs "1:$a"
image "$FAKE/development/1/nova-release-esp32.bin" 0.0.0+v1.2.0
refused "development file of another version" 'carries' site
expect "no partial site" no "$([ -e "$tmp/site" ] && echo yes || echo no)"
site_releases v1.2.0
rm "$FAKE/assets/nova-esp32-v1.2.0.bin"
tested_runs
refused "release without its file" 'nova-esp32-v1.2.0.bin' site
site_releases v1.2.0
rm "$FAKE/assets/nova-esp32-v1.2.0-usb-16mb.bin"
refused "release without a USB file" 'usb-16mb.bin' site
site_releases v1.2.0
image "$tmp/other.bin" 0.0.0+v1.2.1
usb_file "$FAKE/assets/nova-esp32-v1.2.0-usb-4mb.bin" 4 "$tmp/other.bin"
refused "USB file of another image" 'are not the start of' site

# ---- the languages of the site ----------------------------------------------------------------
git init -q -b main "$tmp/langs"
cd "$tmp/langs" || exit 1
texts() { # <code> <content>
  mkdir -p web-ui/src/locales
  printf '%s\n' "$2" >"web-ui/src/locales/$1.json"
}
saved() { git add -A; git commit -qm "$1"; [ -z "${2:-}" ] || git tag "$2"; }
packs() { (cd "$tmp/site/lang" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | paste -sd' '); }
pack() { gzip -dc "$tmp/site/lang/$1.json.gz"; }

echo x >file
saved 'before the languages' v0.9.0
texts en '{"a": "Title"}'
texts fr '{"a": "Titre",  "lcd.full": "Charge finie"}'
texts pt '{"a": "Título"}'
saved first v1.0.0
texts fr '{"a": "Intitulé"}'
saved second v1.1.0-beta.1
git tag v9.0.0-rc1 # no charger asks for it
texts fr '{"a": "Nom"}'
saved main

site_releases v1.0.0 v1.1.0-beta.1
tested_runs
accepted "site with languages" site
# v0.9.0 has no file, English has no pack, v9.0.0-rc1 is no version.
expect "packs" "main/fr.json.gz main/pt.json.gz v1.0.0/fr.json.gz v1.0.0/pt.json.gz v1.1.0-beta.1/fr.json.gz v1.1.0-beta.1/pt.json.gz" \
  "$(packs)"
expect "first tag, compact, without the screen words" '{"a":"Titre"}' "$(pack v1.0.0/fr)"
expect "second tag, its own text" '{"a":"Intitulé"}' "$(pack v1.1.0-beta.1/fr)"
expect "main, its own text" '{"a":"Nom"}' "$(pack main/fr)"
expect "no time in the gzip header" "00000000" "$(od -An -tx1 -j4 -N4 "$tmp/site/lang/main/fr.json.gz" | tr -d ' ')"
expect "latest.json, byte for byte" "$(printf '{"stable":"v1.0.0","beta":"v1.1.0-beta.1"}\n' | od -An -c)" \
  "$(od -An -c "$tmp/site/latest.json")"
cp -r "$tmp/site/lang" "$tmp/lang-before"
sleep 1
accepted "site made again" site
accepted "the same bytes again" diff -r "$tmp/lang-before" "$tmp/site/lang"

site_releases v1.0.0
accepted "beta withdrawn, tag kept" site
expect "a withdrawn version is no longer named" '{"stable":"v1.0.0","beta":"v1.0.0"}' "$(latest)"
accepted "its packs stay" diff -r "$tmp/lang-before" "$tmp/site/lang"

git clone -q --depth 1 "file://$tmp/langs" "$tmp/shallow"
cd "$tmp/shallow" || exit 1
refused "shallow checkout" 'shallow checkout' site
cd "$tmp/langs" || exit 1

for broken in '{"a": ' '["Titre"]' 'null'; do
  texts fr "$broken"
  saved broken
  refused "broken file $broken" 'main: web-ui/src/locales/fr.json' site
  expect "broken file $broken: nothing to deploy" no "$([ -e "$tmp/site" ] && echo yes || echo no)"
done
texts fr '{"a": "Nom"}'
saved mended
texts fr '{'
saved 'broken tag' v1.2.0
texts fr '{"a": "Nom"}'
saved 'mended again'
refused "broken file at a tag" 'v1.2.0: web-ui/src/locales/fr.json' site

[ "$status" = 0 ] && echo "release.sh: all tests pass"
exit "$status"
