#!/usr/bin/env bash
# The rules of a publication (change m6-github-update, design D1 to D1d). The workflows release.yml, nightly.yml
# and site.yml only call it; tools/release-test.sh tests it without network.
#   release.sh name <text>                       the channel of a name: stable, beta or development
#   release.sh check <version> <commit>          the refusals before a build; prints the commit in full
#   release.sh built <version> <build.log>       the build printed `help: <version>`
#   release.sh development <image>               the image built from HEAD is the development image of HEAD
#   release.sh publish <version> <commit> <dir>  the release page, and with it the tag
#   release.sh site <out>                        the whole Pages site, from the releases, the test runs and,
#                                                for the languages, the version tags and the commit checked out
# `check`, `publish` and `site` ask GitHub through `gh` (GH_TOKEN, GITHUB_REPOSITORY).
set -euo pipefail
export LC_ALL=C

# The names that a charger asks for: `Version::parse` (crates/api/src/firmware_update/site.rs). Change them together.
number='(0|[1-9][0-9]{0,4})'
stable="^v$number\.$number\.$number$"
beta="^v$number\.$number\.$number-beta\.([1-9][0-9]?)$"
development='^[0-9a-f]{7}$'
# The artifact of development.yml, called by nightly.yml or started by hand, that holds the development image.
artifact=nova-development-esp32

fail() { echo "::error::$*" >&2; exit 1; }
api() { gh api --paginate "repos/$GITHUB_REPOSITORY/$1" "${@:2}"; }

kind() {
  if [[ $1 =~ $stable ]]; then echo stable
  elif [[ $1 =~ $beta ]]; then echo beta
  elif [[ $1 =~ $development ]]; then echo development
  else fail "'$1' is not a name that a charger asks for"
  fi
}

# stdin: one name a line. Prints the versions among them, highest first: numbers, not text, and a beta below the
# version that it prepares.
versions() {
  local v n
  while read -r v || [ -n "$v" ]; do
    if [[ $v =~ $stable ]]; then n=100; elif [[ $v =~ $beta ]]; then n=${BASH_REMATCH[4]}; else continue; fi
    echo "${BASH_REMATCH[1]} ${BASH_REMATCH[2]} ${BASH_REMATCH[3]} $n $v"
  done | sort -u -k1,1nr -k2,2nr -k3,3nr -k4,4nr | cut -d' ' -f5
}

# The tags of the releases that are published: a draft is not, and a deleted release is not listed.
published() { api "releases?per_page=100" --jq '.[] | select(.draft | not) | .tag_name'; }

# stdin: the existing tags. A new number is above every one, that of a withdrawn version included.
higher() {
  local tags
  tags=$(cat)
  ! grep -Fxq -- "$1" <<<"$tags" || fail "the tag $1 exists already: its number is never used again"
  [ "$(printf '%s\n' "$tags" "$1" | versions | sed -n 1p)" = "$1" ] || fail "$1 is not higher than every version tag"
}

# A stable version is a beta that did well: a published beta of its number, on the very same commit.
tried() { # <version> <commit>
  local releases b
  releases=$(published)
  for b in $releases; do
    [[ $b =~ $beta && ${b%-beta.*} == "$1" ]] || continue
    [ "$(api "commits/tags/$b" --jq .sha)" != "$2" ] || return 0
  done
  fail "no published beta of $1 on this commit: release $1-beta.1 there, try it, then release $1"
}

# The version in the descriptor of an image (32 B at offset 48) has the name after its `+`.
carries() { # <name> <image>
  local version
  version=$(dd if="$2" bs=1 skip=48 count=32 status=none | tr -d '\0')
  [[ $version == *+* && ${version#*+} == "$1" ]] || fail "$2 carries the version '$version', not $1"
}

# An image refuses every time earlier than that of its own commit (design B29).
not_future() {
  [ "$(git log -1 --format=%ct "$1")" -le "$(date +%s)" ] || fail "the time of commit $1 is later than now"
}

# Prints "<run> <commit>" for the runs of a workflow that count (design D1d). Those of `nightly` passed every test,
# those of `development` only built the image.
good_runs() { # <workflow> <query>
  api "actions/workflows/$1.yml/runs?$2&per_page=100" \
    | jq -r --arg repo "$GITHUB_REPOSITORY" --arg path ".github/workflows/$1.yml" '.workflow_runs[] | select(
    .path == $path and .head_repository.full_name == $repo and .head_branch == "main"
    and (.event == "schedule" or .event == "workflow_dispatch") and .conclusion == "success" and .run_attempt <= 2
  ) | "\(.id) \(.head_sha)"'
}

check() {
  local version=$1 commit=$2 main=refs/remotes/origin/main sha tags highest runs
  [ "${GITHUB_REF:-}" = refs/heads/main ] || fail "start the release on the branch main"
  [[ $version =~ $stable || $version =~ $beta ]] \
    || fail "'$version' is not a version that a charger asks for: vX.Y.Z or vX.Y.Z-beta.N (N from 1 to 99)"
  [[ $commit =~ ^[0-9a-f]{7,40}$ ]] && sha=$(git rev-parse -q --verify "$commit^{commit}") \
    || fail "'$commit' is not a commit of this repository"
  git merge-base --is-ancestor "$sha" "$main" || fail "$commit is not on main"
  not_future "$sha"
  git diff --quiet "$sha" "$main" -- .github/workflows \
    || fail "the workflows of $commit differ from those of main, so GitHub would refuse the release: test a newer commit"
  tags=$(git tag --list 'v*')
  higher "$version" <<<"$tags"
  highest=$(versions <<<"$tags" | sed -n 1p)
  [ -z "$highest" ] || git merge-base --is-ancestor "refs/tags/$highest^{commit}" "$sha" \
    || fail "$commit does not hold $highest: every version comes from main"
  if [[ $version =~ $stable ]]; then tried "$version" "$sha"; fi
  runs=$(good_runs nightly "head_sha=$sha")
  grep -q " $sha$" <<<"$runs" || fail "no successful run of all the tests on $commit (nightly, two attempts at most)"
  echo "$sha"
}

built() {
  grep -Fxq -- "help: $1" "$2" \
    || fail "the build did not print 'help: $1' (tree not clean, or another version tag on the commit). Nothing is published"
}

development_image() {
  local sha
  sha=$(git rev-parse HEAD)
  not_future "$sha"
  carries "${sha:0:7}" "$1"
}

whole_flash() { # <file> <MB>
  [ -s "$1" ] || fail "$1 is missing"
  [ "$(stat -c %s "$1")" = $(($2 * 1048576)) ] || fail "$1 is not a whole flash of $2 MB"
}

# A draft, completed then published: publishing makes the tag, so it comes last and a refusal leaves none.
publish() {
  local version=$1 commit=$2 app="$3/nova-esp32-$1.bin" usb="$3/nova-esp32-$1-usb" refs releases
  local mark=() latest=--latest
  carries "$version" "$app"
  # Each is the whole flash of its board: one in the place of the other shows by its length.
  whole_flash "$usb-4mb.bin" 4
  whole_flash "$usb-16mb.bin" 16
  # Again, right before writing: a tag may have been pushed, or the beta withdrawn, during the build.
  refs=$(api git/matching-refs/tags/v --jq '.[].ref')
  higher "$version" <<<"${refs//refs\/tags\//}"
  releases=$(api "releases?per_page=100" --jq '.[].tag_name')
  ! grep -Fxq -- "$version" <<<"$releases" \
    || fail "a release or a draft $version exists already. Delete a leftover draft, then run again"
  if [[ $version =~ $beta ]]; then mark=(--prerelease) latest=--latest=false; else tried "$version" "$commit"; fi
  gh release create "$version" "$app" "$usb-4mb.bin" "$usb-16mb.bin" --repo "$GITHUB_REPOSITORY" --target "$commit" --draft "${mark[@]}" \
    --title "$version" --notes "- \`nova-esp32-$version.bin\`: update file, for the Firmware page, whatever the board.
- \`nova-esp32-$version-usb-4mb.bin\`: first installation by USB, board with 4 MB.
- \`nova-esp32-$version-usb-16mb.bin\`: first installation by USB, board with 16 MB.

A first installation by USB erases every setting. Which board you have, and how to do it: see [Install Nova by USB](https://github.com/$GITHUB_REPOSITORY/blob/$version/docs/en/install-usb.md)."
  gh release edit "$version" --repo "$GITHUB_REPOSITORY" --draft=false "$latest"
}

# With what the page of usb-page/ reads: the sums of the files and, from the USB files, the start of each flash.
place() { # <name> <image> <site> [<USB file, 4 MB> <USB file, 16 MB>]
  carries "$1" "$2"
  mkdir -p "$3/firmware/$1"
  cp "$2" "$3/firmware/$1/nova-esp32.bin"
  "$(dirname "$0")/../usb-page/site-files.sh" "$3/firmware/$1" "${@:4}"
}

site() {
  local out=$1 releases tags v runs by_hand run sha found files usb dev='' kept=0 json
  [ ! -e "$out" ] || fail "$out exists already"
  work=$(mktemp -d) # global: the trap runs after this function
  trap 'rm -rf "$work"' EXIT
  mkdir "$work/site"

  # The two highest stable versions and the two highest betas.
  releases=$(published | versions)
  for v in $(grep -E "$stable" <<<"$releases" | sed -n 1,2p) $(grep -E "$beta" <<<"$releases" | sed -n 1,2p); do
    gh release download "$v" --repo "$GITHUB_REPOSITORY" --dir "$work/$v" \
      --pattern "nova-esp32-$v.bin" --pattern "nova-esp32-$v-usb-*.bin"
    files="$work/$v/nova-esp32-$v"
    place "$v" "$files.bin" "$work/site" "$files-usb-4mb.bin" "$files-usb-16mb.bin"
  done

  # The last two images, after the tests or by hand: found through their run, never by their name alone. The
  # highest run number is the newest.
  runs=$(good_runs nightly "branch=main&status=success")
  by_hand=$(good_runs development "branch=main&status=success")
  runs=$(sort -rn <<<"$runs"$'\n'"$by_hand")
  while [ "$kept" -lt 2 ] && read -r run sha <&3 && [ -n "$run" ]; do
    found=$(api "actions/runs/$run/artifacts" --jq ".artifacts[] | select(.name == \"$artifact\" and (.expired | not)) | .id")
    [ -n "$found" ] || continue
    [ ! -e "$work/site/firmware/${sha:0:7}" ] || continue # a commit built twice takes one place
    gh run download "$run" --repo "$GITHUB_REPOSITORY" --name "$artifact" --dir "$work/run-$run"
    files="$work/run-$run/nova-release-esp32"
    usb=()
    # The images made before the USB page have no USB files: they can be an update only.
    [ ! -e "$files.merged.bin" ] || usb=("$files.merged.bin" "$files.merged-16mb.bin")
    place "${sha:0:7}" "$files.bin" "$work/site" "${usb[@]}"
    dev=${dev:-${sha:0:7}}
    kept=$((kept + 1))
  done 3<<<"$runs"

  # The packs of the languages (change m6-language-packs, design D9): those of every version tag, a withdrawn
  # version included, and those of main. A file that cannot be read stops here: the site is left as it is.
  tags=$(git tag --list 'v*' | versions)
  # shellcheck disable=SC2086 # one argument a tag, and a version name holds no space
  node "$(dirname "$0")/../web-ui/scripts/locales.mjs" --pack "$work/site/lang" main $tags

  # A channel with nothing is left out. Beta is the highest of all versions, stable ones included.
  json=$(jq -cn --arg s "$(grep -E "$stable" <<<"$releases" | sed -n 1p)" --arg b "$(sed -n 1p <<<"$releases")" --arg d "$dev" \
    '{stable: $s, beta: $b, development: $d} | with_entries(select(.value != ""))')
  [ "$json" != '{}' ] \
    || fail "nothing to publish: no release and no development image. The site is left as it is (Settings > Pages to unpublish it)"
  echo "$json" >"$work/site/latest.json"
  mv "$work/site" "$out"
}

case "${1:-}" in
  name) kind "${2-}" ;;
  check) check "${2-}" "${3-}" ;;
  built) built "${2:?version}" "${3:?build log}" ;;
  development) development_image "${2:?image}" ;;
  publish) publish "${2:?version}" "${3:?commit}" "${4:?directory of the files}" ;;
  site) site "${2:?output directory}" ;;
  *) echo "usage: release.sh name|check|built|development|publish|site ... (see the head of this file)" >&2; exit 2 ;;
esac
