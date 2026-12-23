#!/usr/bin/env bash
set -euo pipefail
[[ "$(git rev-parse HEAD)" == "$SOURCE_SHA" ]]
version=$(jq -er .version src-tauri/tauri.conf.json)
[[ "v$version" == "$RELEASE_TAG" ]]
product=$(jq -er .productName src-tauri/tauri.conf.json)
base="${product// /.}"
prefix="${base}_${version}_"
# Tauri's updater archive on macOS is named after the app, not its version.
validate_assets() {
  jq -e --arg tag "$RELEASE_TAG" --argjson id "$RELEASE_ID" --arg prefix "$prefix" --arg base "$base" \
    --argjson pinned "${EXPECTED_RELEASE_ASSETS:-null}" '
      . as $release
      | .id == $id and .tag_name == $tag
      and all([($prefix + "amd64.AppImage"), ($prefix + "x64-setup.exe"), ($base + "_universal.app.tar.gz"), "registry.toml"][];
        . as $name | [$release.assets[] | select(.name == $name)]
        | length == 1 and all(.[]; .state == "uploaded"
          and (.size | type == "number" and . > 0)
          and (.digest | type == "string" and test("^sha256:[0-9a-f]{64}$"))))
      and ($pinned == null or ($release.assets | map({name,size,digest}) | sort_by(.name)) == ($pinned | sort_by(.name)))' >/dev/null
}
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
validate_assets <<< "$release"
if jq -e '.draft == true' <<< "$release" >/dev/null; then
  jq -e --arg sha "$SOURCE_SHA" '.target_commitish == $sha' <<< "$release" >/dev/null
fi
# Remember every accepted artifact's identity, including any optional assets.
snapshot=$(jq -c '.assets | map({name,size,digest}) | sort_by(.name)' <<< "$release")
remote=$(git ls-remote --tags origin "refs/tags/$RELEASE_TAG" "refs/tags/$RELEASE_TAG^{}")
if [[ -n "$remote" ]]; then
  [[ "$(awk '{print $1}' <<< "$remote" | tail -1)" == "$SOURCE_SHA" ]]
else
  jq -e --arg sha "$SOURCE_SHA" '.draft == true and .target_commitish == $sha' <<< "$release" >/dev/null
  git push origin "$SOURCE_SHA:refs/tags/$RELEASE_TAG"
fi
# Recheck by ID immediately before releasing, without recreating a draft.
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
validate_assets <<< "$release"
[[ "$(jq -c '.assets | map({name,size,digest}) | sort_by(.name)' <<< "$release")" == "$snapshot" ]]
if jq -e '.draft == true' <<< "$release" >/dev/null; then
  jq -e --arg sha "$SOURCE_SHA" '.target_commitish == $sha' <<< "$release" >/dev/null
  gh api --method PATCH "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID" -F draft=false >/dev/null
fi
actual=$(git ls-remote --tags origin "refs/tags/$RELEASE_TAG" "refs/tags/$RELEASE_TAG^{}" | awk '{print $1}' | tail -1)
[[ "$actual" == "$SOURCE_SHA" ]]
published=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
jq -e '.draft == false' <<< "$published" >/dev/null
validate_assets <<< "$published"
[[ "$(jq -c '.assets | map({name,size,digest}) | sort_by(.name)' <<< "$published")" == "$snapshot" ]]
