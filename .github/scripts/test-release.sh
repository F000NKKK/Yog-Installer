#!/usr/bin/env bash
# Exercise the release gate locally without network or GitHub credentials.
set -euo pipefail
scripts=$(cd "$(dirname "$0")" && pwd)
base=$(mktemp -d)
trap 'rm -rf "$base"' EXIT
mkdir "$base/bin"
cat > "$base/bin/gh" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
  'api --method GET '*'/actions/workflows/'*'/runs '*)
    printf '{"workflow_runs":[{"head_sha":"%s","conclusion":"%s","event":"push"}]}\n' "$MOCK_SHA" "${MOCK_CI:-success}";;
  'api --paginate '*'/releases')
    if [[ -e "$MOCK_STATE" ]]; then
      reads=$(cat "$MOCK_STATE.reads" 2>/dev/null || echo 0)
      reads=$((reads + 1))
      printf '%s\n' "$reads" > "$MOCK_STATE.reads"
      if [[ "$reads" -le "${MOCK_DELAY:-0}" ]]; then printf '[]\n'; exit 0; fi
      printf '[{"id":123,"tag_name":"v1.2.3","draft":true,"target_commitish":"%s"}]\n' "$MOCK_SHA"
    else
      printf '[]\n'
    fi;;
  'release create v1.2.3 --draft --target '*)
    [[ ! -e "$MOCK_STATE" ]] || { echo 'duplicate draft creation' >&2; exit 99; }
    touch "$MOCK_STATE";;
  'api '*'/releases/123')
    if [[ ${MOCK_MISSING_ASSET:-0} == 1 ]]; then
      printf '{"id":123,"tag_name":"v1.2.3","draft":true,"target_commitish":"%s","assets":[]}\n' "$MOCK_SHA"; exit 0
    fi
    printf '{"id":123,"tag_name":"v1.2.3","draft":true,"target_commitish":"%s","assets":[{"name":"app_1.2.3_amd64.AppImage","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"app_1.2.3_x64-setup.exe","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"app_universal.app.tar.gz","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"app_1.2.3_amd64.deb","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"registry.toml","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"}]}\n' "$MOCK_SHA" | jq --argjson size "${MOCK_SIZE:-1}" --argjson draft "$( [[ -e "$MOCK_PUBLISHED" ]] && echo false || echo true )" --arg wrong "${MOCK_WRONG_ASSET:-0}" --arg bad_digest "${MOCK_BAD_DIGEST:-0}" --arg wrong_mac "${MOCK_WRONG_MAC:-0}" --arg duplicate "${MOCK_DUPLICATE_ASSET:-0}" '.assets[0].size=$size | .draft=$draft | if $wrong == "1" then .assets[0].name = "app_0.0.1_amd64.AppImage" else . end | if $bad_digest == "1" then del(.assets[0].digest) else . end | if $wrong_mac == "1" then .assets[2].name = "app_1.2.3_universal.app.tar.gz" else . end | if $duplicate == "1" then .assets += [.assets[0]] else . end';;
  'api --method PATCH '*'/releases/123 -F draft=false') touch "$MOCK_PUBLISHED";;
  'release view v1.2.3 --json isDraft,tagName,assets')
    printf '{"isDraft":false,"tagName":"v1.2.3","assets":[{"name":"app_1.2.3_amd64.AppImage","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"app_1.2.3_x64-setup.exe","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"app_universal.app.tar.gz","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"app_1.2.3_amd64.deb","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},{"name":"registry.toml","state":"uploaded","size":1,"digest":"sha256:1111111111111111111111111111111111111111111111111111111111111111"}]}\n';;
  *) printf 'Unexpected gh invocation: %s\n' "$*" >&2; exit 99;;
esac
MOCK
chmod +x "$base/bin/gh"
printf '#!/usr/bin/env bash\nexit 0\n' > "$base/bin/sleep"
chmod +x "$base/bin/sleep"
export PATH="$base/bin:$PATH"
export GITHUB_REPOSITORY=example/app GITHUB_REF_TYPE=branch GITHUB_REF_NAME=master GITHUB_OUTPUT="$base/output"
export MOCK_STATE="$base/draft" MOCK_PUBLISHED="$base/published"
git init --quiet --bare "$base/remote"
mkdir "$base/source"
cd "$base/source"
git init --quiet
git config user.name test
git config user.email test@example.invalid
git remote add origin "$base/remote"
mkdir -p src-tauri docs/releases
printf '{"version":"1.2.3","productName":"app"}\n' > src-tauri/tauri.conf.json
printf '# Release notes\n' > docs/releases/1.2.3.md
git add .
git commit --quiet -m source
export MOCK_SHA=$(git rev-parse HEAD)
git push --quiet origin HEAD:refs/heads/master
printf '{"expected_sha":"%s","version":"1.2.3","publish":true}\n' "$MOCK_SHA" > binary-release-request.json
git add .
git commit --quiet -m request
gate() { bash "$scripts/prepare-release.sh" "Test App" ci.yml; }
# A missing or failing CI run cannot create a draft.
if MOCK_CI=failure gate; then echo 'CI failure accepted' >&2; exit 1; fi
[[ ! -e "$MOCK_STATE" ]]
# A mismatched source SHA cannot create a draft.
if MOCK_SHA=0000000000000000000000000000000000000000 gate; then echo 'wrong CI commit accepted' >&2; exit 1; fi
[[ ! -e "$MOCK_STATE" ]]
# A directly pushed tag must also pass the same exact-CI gate.
git push --quiet origin "$MOCK_SHA:refs/tags/v1.2.3"
git checkout --quiet --detach "$MOCK_SHA"
if GITHUB_REF_TYPE=tag GITHUB_REF_NAME=v1.2.3 MOCK_CI=failure gate; then echo 'unverified direct tag accepted' >&2; exit 1; fi
[[ ! -e "$MOCK_STATE" ]]
git push --quiet origin :refs/tags/v1.2.3
git checkout --quiet -
# The valid request creates one draft despite two stale list responses.
MOCK_DELAY=2 gate
[[ "$(cat "$MOCK_STATE.reads")" == 3 ]]
grep -Fx "source_sha=$MOCK_SHA" "$GITHUB_OUTPUT"
grep -Fx 'release_id=123' "$GITHUB_OUTPUT"
[[ -e "$MOCK_STATE" && -z "$(git ls-remote --tags origin)" ]]
# Reuse the same draft safely; then publish after all builds.
gate
request_sha=$(git rev-parse HEAD)
git checkout --quiet --detach "$MOCK_SHA"
export SOURCE_SHA="$MOCK_SHA" RELEASE_TAG=v1.2.3 RELEASE_ID=123
if MOCK_MISSING_ASSET=1 bash "$scripts/publish-release.sh"; then echo 'incomplete package matrix accepted' >&2; exit 1; fi
[[ ! -e "$MOCK_PUBLISHED" && -z "$(git ls-remote --tags origin)" ]]
if MOCK_SIZE=0 bash "$scripts/publish-release.sh"; then echo 'empty package accepted' >&2; exit 1; fi
[[ ! -e "$MOCK_PUBLISHED" && -z "$(git ls-remote --tags origin)" ]]
if MOCK_WRONG_ASSET=1 bash "$scripts/publish-release.sh"; then echo 'wrong-version package accepted' >&2; exit 1; fi
[[ ! -e "$MOCK_PUBLISHED" && -z "$(git ls-remote --tags origin)" ]]
for invalid in MOCK_BAD_DIGEST MOCK_WRONG_MAC MOCK_DUPLICATE_ASSET; do
  if env "$invalid=1" bash "$scripts/publish-release.sh"; then echo "$invalid accepted" >&2; exit 1; fi
  [[ ! -e "$MOCK_PUBLISHED" && -z "$(git ls-remote --tags origin)" ]]
done
bash "$scripts/publish-release.sh"
[[ -e "$MOCK_PUBLISHED" ]]
[[ "$(git ls-remote --tags origin refs/tags/v1.2.3 | cut -f1)" == "$MOCK_SHA" ]]
# A tag at a different source cannot be republished or moved.
git push --quiet origin :refs/tags/v1.2.3
git push --quiet origin "$request_sha:refs/tags/v1.2.3"
if bash "$scripts/publish-release.sh"; then echo 'wrong tag accepted' >&2; exit 1; fi
[[ "$(git ls-remote --tags origin refs/tags/v1.2.3 | cut -f1)" == "$request_sha" ]]

python3 "$scripts/test-finalize-release.py"
