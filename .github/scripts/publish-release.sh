#!/usr/bin/env bash
set -euo pipefail
[[ "$(git rev-parse HEAD)" == "$SOURCE_SHA" ]]
[[ "v$(jq -er .version src-tauri/tauri.conf.json)" == "$RELEASE_TAG" ]]
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
# Match the packages the Installer catalog actually consumes on each platform.
jq -e --arg tag "$RELEASE_TAG" '.tag_name == $tag and any(.assets[]; .name | endswith("_amd64.AppImage")) and any(.assets[]; .name | endswith("_x64-setup.exe")) and any(.assets[]; .name | endswith("_universal.app.tar.gz")) and any(.assets[]; .name | endswith("catalog.toml"))' <<< "$release" >/dev/null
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
gh release view "$RELEASE_TAG" --json isDraft,tagName,assets | jq -e --arg tag "$RELEASE_TAG" '.isDraft == false and .tagName == $tag and (.assets | length > 0)'
