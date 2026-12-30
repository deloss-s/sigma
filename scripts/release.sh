#!/usr/bin/env bash
# Publishes installers/ as release v<version>: on the Forgejo of the remote origin and, if there is
# a remote origin-gh, on GitHub (needs gh, signed in). The commit must be pushed.
# The older releases are removed only when every file has arrived whole. Tags stay.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tag="v$version"
shopt -s nullglob
files=(installers/Sigma-"$version"-*)
[ ${#files[@]} -gt 0 ] || { echo "No installers of $version: run scripts/installers.sh first" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Commit the changes first" >&2; exit 1; }
git fetch -q origin
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "Push main first" >&2; exit 1; }
notes=$(git log -1 --format=%B | sed '/^Co-Authored-By/d')

remote=$(git remote get-url origin)
server=$(printf '%s' "$remote" | sed -E 's#^https://([^/]+)/.*#\1#')
repo=$(printf '%s' "$remote" | sed -E 's#^https://[^/]+/##; s#\.git$##')

# The API of Forgejo with the login that git uses.
api() {
  local method=$1 path=$2 creds user pass
  shift 2
  creds=$(printf 'protocol=https\nhost=%s\n\n' "$server" | git credential fill)
  user=$(printf '%s\n' "$creds" | sed -n 's/^username=//p')
  pass=$(printf '%s\n' "$creds" | sed -n 's/^password=//p')
  # On stdin, so that the password is not in the list of processes.
  printf 'user = "%s:%s"\n' "$user" "$pass" |
    curl -sS --fail-with-body -K - -X "$method" "https://$server/api/v1/repos/$repo$path" "$@"
}

forgejo() {
  local id body file name old size
  if ! id=$(api GET "/releases/tags/$tag" 2>/dev/null | jq -er .id); then
    body=$(jq -n --arg tag "$tag" --arg sha "$(git rev-parse HEAD)" --arg notes "$notes" \
      '{tag_name: $tag, target_commitish: $sha, name: $tag, body: $notes}')
    id=$(api POST /releases -H 'Content-Type: application/json' -d "$body" | jq -er .id)
    git fetch -q --tags origin
  fi
  for file in "${files[@]}"; do
    name=$(basename "$file")
    old=$(api GET "/releases/$id/assets" | jq -r --arg n "$name" '.[] | select(.name == $n) | .id')
    [ -z "$old" ] || api DELETE "/releases/$id/assets/$old" >/dev/null
    size=$(api POST "/releases/$id/assets?name=$name" -F "attachment=@$file" | jq -r .size)
    [ "$size" = "$(stat -f %z "$file")" ] || { echo "$name did not arrive whole" >&2; exit 1; }
    echo "Uploaded $name"
  done
  for old in $(api GET "/releases?limit=50" | jq -r --arg tag "$tag" '.[] | select(.tag_name != $tag) | .id'); do
    api DELETE "/releases/$old" >/dev/null
    echo "Removed the older release $old"
  done
}

github() {
  local gh_repo file name size old
  gh_repo=$(git remote get-url origin-gh 2>/dev/null | sed -nE 's#\.git$##; s#^https://github\.com/##p')
  [ -n "$gh_repo" ] || return 0
  git push -q origin-gh "$tag"
  if gh release view "$tag" -R "$gh_repo" >/dev/null 2>&1; then
    gh release upload "$tag" "${files[@]}" -R "$gh_repo" --clobber
  else
    printf '%s\n' "$notes" | gh release create "$tag" "${files[@]}" -R "$gh_repo" --verify-tag --title "$tag" --notes-file - >/dev/null
  fi
  for file in "${files[@]}"; do
    name=$(basename "$file")
    size=$(gh release view "$tag" -R "$gh_repo" --json assets -q ".assets[] | select(.name == \"$name\") | .size")
    [ "$size" = "$(stat -f %z "$file")" ] || { echo "$name did not arrive whole on GitHub" >&2; exit 1; }
  done
  echo "Uploaded to GitHub"
  for old in $(gh release list -R "$gh_repo" --limit 50 --json tagName -q ".[] | select(.tagName != \"$tag\") | .tagName"); do
    gh release delete "$old" -R "$gh_repo" --yes
    echo "Removed the older GitHub release $old"
  done
}

forgejo
github
