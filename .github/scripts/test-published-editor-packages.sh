#!/usr/bin/env bash
# Release acceptance test only; neither catalog discovery nor normal installs
# are tied to the fixture tags passed here.
set -euo pipefail
[[ $# == 3 ]] || { echo "Usage: $0 STABLE_TAG NIGHTLY_TAG EXPECTED_COMMIT" >&2; exit 2; }
stable=$1
nightly=$2
sha=$3
[[ "$stable" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]] || exit 2
version=${BASH_REMATCH[1]}
[[ "$nightly" =~ ^nightly-([0-9]{8})-([0-9]{6})$ ]] || exit 2
nightly_version="$version-nightly.${BASH_REMATCH[1]}.$((10#${BASH_REMATCH[2]}))"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || exit 2
repo=F000NKKK/Yog-IDLE
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
accept() {
  local tag=$1 prefix=$2 pre=$3 out=$4 release file digest
  mkdir -p "$out"
  gh api "repos/$repo/git/ref/tags/$tag" | jq -e --arg sha "$sha" --arg ref "refs/tags/$tag" '
    .ref == $ref and .object.type == "commit" and .object.sha == $sha' >/dev/null
  release=$(gh api "repos/$repo/releases/tags/$tag")
  jq -e --arg tag "$tag" --argjson pre "$pre" --arg prefix "$prefix" '
    . as $release | .tag_name == $tag and .draft == false and .prerelease == $pre
    and all(["amd64.AppImage","amd64.deb","x64-setup.exe","universal.app.tar.gz"] | map($prefix + .) | . + ["installer-catalog.toml","yog-release.json"] | .[];
      . as $name | [$release.assets[] | select(.name == $name)] | length == 1
      and all(.[]; .state == "uploaded" and (.size | type == "number" and . > 0) and (.digest | type == "string" and test("^sha256:[0-9a-f]{64}$"))))
  ' <<<"$release" >/dev/null
  # Only the Linux bundle and metadata are needed for actual native engine tests.
  # Other platform bundles are checked for presence and upload identity above.
  for file in "${prefix}amd64.deb" installer-catalog.toml yog-release.json; do
    digest=$(jq -er --arg name "$file" '.assets[] | select(.name == $name) | .digest | sub("^sha256:";"")' <<<"$release")
    gh release download "$tag" --repo "$repo" --pattern "$file" --dir "$out"
    printf '%s  %s\n' "$digest" "$out/$file" | sha256sum --check --strict
  done
  mv "$out/${prefix}amd64.deb" "$out/editor.deb"
}
accept "$stable" "Yog.IDLE_${version}_" false "$tmp/stable"
accept "$nightly" "Yog.IDLE.Nightly_${nightly_version}_" true "$tmp/nightly"
cmp "$tmp/stable/installer-catalog.toml" "$tmp/nightly/installer-catalog.toml"
cmp "$tmp/stable/yog-release.json" "$tmp/nightly/yog-release.json"
gh api "repos/$repo/contents/installer/catalog.toml?ref=$sha" | jq -er .content | base64 --decode >"$tmp/catalog-source.toml"
cmp "$tmp/catalog-source.toml" "$tmp/stable/installer-catalog.toml"
jq -e '.requires | type == "object" and length > 0 and all(.[]; type == "string" and length > 0)' "$tmp/stable/yog-release.json" >/dev/null
[[ "$(dpkg-deb -f "$tmp/stable/editor.deb" Package)" == yog-idle ]]
[[ "$(dpkg-deb -f "$tmp/nightly/editor.deb" Package)" == yog-idle-nightly ]]
[[ "$(dpkg-deb -f "$tmp/stable/editor.deb" Version)" == "$version" ]]
[[ "$(dpkg-deb -f "$tmp/nightly/editor.deb" Version)" == "$nightly_version" ]]
: "${YOG_NATIVE_CLI:?Set YOG_NATIVE_CLI to the actual published CLI executable}"
[[ -x "$YOG_NATIVE_CLI" ]]
export YOG_NATIVE_MANIFEST="$tmp/stable/yog-release.json"
if jq -e '.requires | has("yog.script.analyzer")' "$YOG_NATIVE_MANIFEST" >/dev/null; then
  : "${YOG_NATIVE_ANALYZER:?Set YOG_NATIVE_ANALYZER to the actual published analyzer executable}"
  : "${YOG_NATIVE_LOADER_CATALOG:?Set YOG_NATIVE_LOADER_CATALOG to the matching Loader owner catalog}"
  [[ -x "$YOG_NATIVE_ANALYZER" && -f "$YOG_NATIVE_LOADER_CATALOG" ]]
  export YOG_NATIVE_IDLE_CATALOG="$tmp/stable/installer-catalog.toml"
fi
bash "$(dirname "$0")/test-native-packages.sh" "$tmp/stable/editor.deb" "$tmp/nightly/editor.deb"
