#!/usr/bin/env bash
set -euo pipefail
[[ "$(git rev-parse HEAD)" == "$SOURCE_SHA" ]]
version=$(jq -er .version src-tauri/tauri.conf.json)
[[ "v$version" == "$RELEASE_TAG" ]]
product=$(jq -er .productName src-tauri/tauri.conf.json)
prefix="${product// /.}_${version}_"
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
# Match the packages the Installer catalog actually consumes on each platform.
validate_assets() {
  jq -e --arg tag "$RELEASE_TAG" --argjson id "$RELEASE_ID" --arg prefix "$prefix" '
    . as $release
    | .id == $id and .tag_name == $tag
    and all(["amd64.AppImage", "x64-setup.exe", "universal.app.tar.gz"] | map($prefix + .) | . + ["registry.toml"] | .[];
      . as $name | any($release.assets[];
        .name == $name and .state == "uploaded"
        and (.size | type == "number" and . > 0)))' >/dev/null
}
validate_assets <<< "$release"
if jq -e '.draft == true' <<< "$release" >/dev/null; then
  jq -e --arg sha "$SOURCE_SHA" '.target_commitish == $sha' <<< "$release" >/dev/null
fi
remote=$(git ls-remote --tags origin "refs/tags/$RELEASE_TAG" "refs/tags/$RELEASE_TAG^{}")
if [[ -n "$remote" ]]; then
  [[ "$(awk '{print $1}' <<< "$remote" | tail -1)" == "$SOURCE_SHA" ]]
else
  jq -e --arg sha "$SOURCE_SHA" '.draft == true and .target_commitish == $sha' <<< "$release" >/dev/null
  # Pin the tag before making the draft public; GitHub's built-in token will
  # not retrigger tag workflows. A concurrent mismatched tag cannot be moved.
  git push origin "$SOURCE_SHA:refs/tags/$RELEASE_TAG"
fi
if jq -e '.draft == true' <<< "$release" >/dev/null; then
  gh release edit "$RELEASE_TAG" --draft=false
fi
actual=$(git ls-remote --tags origin "refs/tags/$RELEASE_TAG" "refs/tags/$RELEASE_TAG^{}" | awk '{print $1}' | tail -1)
[[ "$actual" == "$SOURCE_SHA" ]]
published=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
jq -e '.draft == false' <<< "$published" >/dev/null
validate_assets <<< "$published"
