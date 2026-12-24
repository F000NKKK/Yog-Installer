#!/usr/bin/env bash
# Exact draft/retry guard without any network side effects.
set -euo pipefail
script=$(realpath "$(dirname "$0")/upload-macos-bundle.sh")
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
cd "$temporary"
mkdir bin src-tauri packages
printf '{"version":"1.2.3","productName":"Test Installer"}\n' > src-tauri/tauri.conf.json
git init -q
git init -q --bare "$temporary/origin"
git remote add origin "$temporary/origin"
git add src-tauri
git -c user.name=test -c user.email=test@example.invalid commit -qm source
export SOURCE_SHA=$(git rev-parse HEAD)
export RELEASE_TAG=v1.2.3 RELEASE_ID=123 GITHUB_REPOSITORY=example/app
export MOCK_ASSET=Test.Installer_universal.app.tar.gz MOCK_STATE="$temporary/uploaded"
printf 'archive fixture' > "packages/$MOCK_ASSET"
export MOCK_DIGEST="sha256:$(sha256sum "packages/$MOCK_ASSET" | awk '{print $1}')"
export MOCK_SIZE=$(stat -c %s "packages/$MOCK_ASSET")
cat > bin/gh <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
  'api repos/example/app/releases/123')
    assets='[]'
    if [[ -e "$MOCK_STATE" ]]; then
      assets=$(jq -nc --arg name "$MOCK_ASSET" --arg digest "${WRONG_DIGEST:-$MOCK_DIGEST}" --argjson size "$MOCK_SIZE" '[{name:$name,digest:$digest,size:$size,state:"uploaded"}]')
    fi
    if [[ ${DUPLICATE:-0} == 1 ]]; then assets=$(jq -c '. + .' <<<"$assets"); fi
    jq -nc --arg tag "${WRONG_TAG:-$RELEASE_TAG}" --arg sha "${WRONG_SHA:-$SOURCE_SHA}" --argjson draft "${DRAFT:-true}" --argjson assets "$assets" '{id:123,tag_name:$tag,target_commitish:$sha,draft:$draft,assets:$assets}'
    ;;
  "release upload $RELEASE_TAG packages/$MOCK_ASSET")
    test ! -e "$MOCK_STATE" || exit 99
    touch "$MOCK_STATE"
    ;;
  *) exit 99 ;;
esac
MOCK
chmod +x bin/gh
export PATH="$temporary/bin:$PATH"
if WRONG_SHA=wrong bash "$script" packages; then echo 'wrong draft target accepted' >&2; exit 1; fi
if WRONG_TAG=wrong bash "$script" packages; then echo 'wrong tag accepted' >&2; exit 1; fi
if DRAFT=false bash "$script" packages; then echo 'published release mutation accepted' >&2; exit 1; fi
test ! -e "$MOCK_STATE"
bash "$script" packages
test -e "$MOCK_STATE"
# An identical already-uploaded asset is idempotent and invokes no write.
bash "$script" packages
if WRONG_SHA=wrong bash "$script" packages; then echo 'wrong draft target accepted on retry' >&2; exit 1; fi
if WRONG_DIGEST=sha256:wrong bash "$script" packages; then echo 'wrong existing digest accepted' >&2; exit 1; fi
if DUPLICATE=1 bash "$script" packages; then echo 'duplicate existing asset accepted' >&2; exit 1; fi
echo 'macOS upload gate: wrong tag/target/publication/digest/duplicate refused; exact retry accepted'
