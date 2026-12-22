#!/usr/bin/env bash
set -euo pipefail
[[ "$(git rev-parse HEAD)" == "$SOURCE_SHA" ]]
[[ "v$(jq -er .version src-tauri/tauri.conf.json)" == "$RELEASE_TAG" ]]
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
# Match the packages the Installer catalog actually consumes on each platform.
validate_assets() {
  jq -e --arg tag "$RELEASE_TAG" --argjson id "$RELEASE_ID" '
    . as $release
    | .id == $id and .tag_name == $tag
    and all(["_amd64.AppImage", "_x64-setup.exe", "_universal.app.tar.gz", "registry.toml"][];
      . as $suffix | any($release.assets[];
        (.name | endswith($suffix)) and .state == "uploaded"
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
