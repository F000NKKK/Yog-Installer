#!/usr/bin/env bash
# Complete metadata of an already-public exact release; never change binaries or tags.
set -euo pipefail
request=${1:-release-registry-repair.json}
jq -e 'keys == ["binary_assets","expected_sha","release_id","release_run","tag"] and (.binary_assets | length == 3)' "$request" >/dev/null
tag=$(jq -er '.tag | strings' "$request")
source=$(jq -er '.expected_sha | strings' "$request")
release_id=$(jq -er '.release_id | numbers | select(. > 0 and . == floor)' "$request")
run_id=$(jq -er '.release_run | numbers | select(. > 0 and . == floor)' "$request")
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ && "$source" =~ ^[0-9a-f]{40}$ ]]
check_tag() {
  [[ "$(git rev-parse "refs/tags/$tag^{commit}")" == "$source" ]]
  remote=$(git ls-remote --tags origin "refs/tags/$tag" "refs/tags/$tag^{}")
  [[ -n "$remote" && "$(awk '{print $1}' <<<"$remote" | tail -1)" == "$source" ]]
}
check_tag
# The exact application source must already have passed Verify.
gh api --method GET "repos/$GITHUB_REPOSITORY/actions/workflows/verify.yml/runs" -f head_sha="$source" -f branch=master -f status=success \
  | jq -e --arg sha "$source" '.workflow_runs | any(.head_sha == $sha and .conclusion == "success" and .event == "push")' >/dev/null
# This exact release run used the approved source as the request's parent.
run=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run_id")
request_sha=$(jq -er '.head_sha | select(test("^[0-9a-f]{40}$"))' <<<"$run")
[[ "$(git rev-parse "$request_sha^")" == "$source" ]]
jq -e --arg sha "$source" --arg version "${tag#v}" '.expected_sha == $sha and .version == $version and .publish == true' < <(git show "$request_sha:binary-release-request.json") >/dev/null
jobs=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run_id/jobs")
jq -e '["release","build (ubuntu-22.04)","build (windows-latest)","build (macos-latest, --target universal-apple-darwin)"] | all(.[]; . as $name | any($jobs.jobs[]; .name == $name and .conclusion == "success"))' --argjson jobs "$jobs" <<<"$jobs" >/dev/null
verify_release() {
  local data
  data=$(gh api "repos/$GITHUB_REPOSITORY/releases/$release_id") || return 1
  jq -e --arg tag "$tag" --arg sha "$source" --argjson id "$release_id" --slurpfile request "$request" '
    . as $r | .id == $id and .tag_name == $tag and (.draft == false) and (.prerelease == false) and .target_commitish == $sha
    and all($request[0].binary_assets[]; . as $expected | any($r.assets[]; .name == $expected.name and .digest == $expected.digest and .size == $expected.size and .state == "uploaded"))' <<<"$data" >/dev/null || return 1
  printf '%s\n' "$data"
}
verify_release >/dev/null
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
mkdir "$temp/verified"
git show "$source:catalog/registry.toml" > "$temp/registry.toml"
test -s "$temp/registry.toml"
[[ "v$(git show "$source:src-tauri/tauri.conf.json" | jq -er .version)" == "$tag" ]]
check_tag
release=$(verify_release)
if ! jq -e '.assets | any(.name == "registry.toml")' <<<"$release" >/dev/null; then
  if ! gh release upload "$tag" "$temp/registry.toml" --repo "$GITHUB_REPOSITORY"; then
    release=$(verify_release)
    jq -e '.assets | any(.name == "registry.toml")' <<<"$release" >/dev/null
  fi
fi
gh release download "$tag" --repo "$GITHUB_REPOSITORY" --pattern registry.toml --dir "$temp/verified"
cmp "$temp/registry.toml" "$temp/verified/registry.toml"
sha256sum "$temp/verified/registry.toml"
check_tag
verify_release >/dev/null
