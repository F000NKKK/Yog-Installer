#!/usr/bin/env bash
# Attach only to the exact draft; never overwrite a release or move a tag.
set -euo pipefail
[[ "$(git rev-parse HEAD)" == "$SOURCE_SHA" ]]
version=$(jq -er .version src-tauri/tauri.conf.json)
[[ "v$version" == "$RELEASE_TAG" ]]
product=$(jq -er .productName src-tauri/tauri.conf.json)
name="${product// /.}_universal.app.tar.gz"
archive="$1/$name"
test -s "$archive"
digest="sha256:$(sha256sum "$archive" | awk '{print $1}')"
size=$(stat -c %s "$archive")
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
jq -e --arg tag "$RELEASE_TAG" --argjson id "$RELEASE_ID" \
  '.id == $id and .tag_name == $tag' <<<"$release" >/dev/null
verify_target() {
  if jq -e '.draft == true' >/dev/null <<<"$1"; then
    jq -e --arg sha "$SOURCE_SHA" '.target_commitish == $sha' <<<"$1" >/dev/null
  else
    # An already published release may only be inspected, never modified.
    actual=$(git ls-remote --tags origin "refs/tags/$RELEASE_TAG" "refs/tags/$RELEASE_TAG^{}" | awk '{print $1}' | tail -1)
    [[ "$actual" == "$SOURCE_SHA" ]]
  fi
}
verify_target "$release"
count=$(jq --arg name "$name" '[.assets[] | select(.name == $name)] | length' <<<"$release")
verify_asset() {
  jq -e --arg name "$name" --arg digest "$digest" --argjson size "$size" \
    '[.assets[] | select(.name == $name)] | length == 1 and
      all(.[]; .state == "uploaded" and .size == $size and .digest == $digest)' >/dev/null
}
if [[ "$count" == 0 ]]; then
  jq -e --arg sha "$SOURCE_SHA" '.draft and .target_commitish == $sha' <<<"$release" >/dev/null
  gh release upload "$RELEASE_TAG" "$archive"
else
  verify_asset <<<"$release"
fi
release=$(gh api "repos/$GITHUB_REPOSITORY/releases/$RELEASE_ID")
jq -e --arg tag "$RELEASE_TAG" --argjson id "$RELEASE_ID" \
  '.id == $id and .tag_name == $tag' <<<"$release" >/dev/null
verify_target "$release"
verify_asset <<<"$release"
