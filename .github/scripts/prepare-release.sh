#!/usr/bin/env bash
set -euo pipefail
product=$1
ci_workflow=$2
source_sha=$(git rev-parse HEAD)
if [[ "$GITHUB_REF_TYPE" == branch ]]; then
  request=binary-release-request.json
  [[ $(git rev-list --parents -n1 HEAD | wc -w) == 2 ]]
  [[ "$GITHUB_REF_NAME" == master ]]
  [[ "$(git diff --name-only HEAD^ HEAD)" == "$request" ]]
  expected=$(jq -er 'select(keys == ["expected_sha", "publish", "version"] and .publish == true) | .expected_sha | select(test("^[0-9a-f]{40}$"))' "$request")
  requested_version=$(jq -er '.version | select(test("^[0-9]+\\.[0-9]+\\.[0-9]+$"))' "$request")
  [[ "$(git rev-parse HEAD^)" == "$expected" ]]
  source_sha=$expected
  version=$(git show "$source_sha:src-tauri/tauri.conf.json" | jq -er .version)
  [[ "$requested_version" == "$version" ]]
  tag="v$version"
  # The request is reviewed only against a completed successful CI run of its source.
  gh api --method GET "repos/$GITHUB_REPOSITORY/actions/workflows/$ci_workflow/runs" -f head_sha="$source_sha" -f branch=master -f status=success \
    | jq -e --arg sha "$source_sha" '.workflow_runs | any(.head_sha == $sha and .conclusion == "success" and .event == "push")' >/dev/null
elif [[ "$GITHUB_REF_TYPE" == tag ]]; then
  version=$(jq -er .version src-tauri/tauri.conf.json)
  tag=$GITHUB_REF_NAME
  [[ "$tag" == "v$version" ]]
else
  exit 1
fi
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
notes="docs/releases/$version.md"
[[ -s "$notes" ]]
# An existing tag must dereference to the approved source. Never move a tag.
remote=$(git ls-remote --tags origin "refs/tags/$tag" "refs/tags/$tag^{}")
if [[ -n "$remote" ]]; then
  actual=$(awk '{print $1}' <<< "$remote" | tail -1)
  [[ "$actual" == "$source_sha" ]]
fi
# Retrying can reuse the same draft. No public release is created until all bundles succeed.
release=$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases" | jq -s -c --arg tag "$tag" '[.[][] | select(.tag_name == $tag)] | first // empty')
if [[ -z "$release" ]]; then
  gh release create "$tag" --draft --target "$source_sha" --title "$product $tag" --notes-file "$notes"
  release=$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases" | jq -s -c --arg tag "$tag" '[.[][] | select(.tag_name == $tag)] | first')
fi
release_id=$(jq -er .id <<< "$release")
if [[ -z "$remote" ]]; then
  jq -e --arg sha "$source_sha" '.draft == true and .target_commitish == $sha' <<< "$release" >/dev/null
fi
printf 'tag=%s\nsource_sha=%s\nrelease_id=%s\n' "$tag" "$source_sha" "$release_id" >> "$GITHUB_OUTPUT"
