#!/usr/bin/env bash
# Finalize one already-built release. Never rebuild or create a release draft.
set -euo pipefail
scripts=$(cd "$(dirname "$0")" && pwd)
request="$(realpath binary-release-finalize.json)"
[[ "$GITHUB_REF_TYPE" == branch && "$GITHUB_REF_NAME" == master ]]
[[ "$(git rev-list --parents -n1 HEAD | wc -w)" == 2 ]]
[[ "$(git diff --name-only HEAD^ HEAD)" == binary-release-finalize.json ]]
jq -e 'keys == ["assets","release_id","release_run_id","request_sha","source_sha","tag","verify_run_id"]
  and all([.source_sha,.request_sha][]; type == "string" and test("^[0-9a-f]{40}$"))
  and all([.release_id,.release_run_id,.verify_run_id][]; type == "number" and . > 0 and . == floor)
  and (.tag | type == "string" and test("^v[0-9]+\\.[0-9]+\\.[0-9]+$"))' "$request" >/dev/null
source=$(jq -er .source_sha "$request")
prior=$(jq -er .request_sha "$request")
release_run=$(jq -er .release_run_id "$request")
verify_run=$(jq -er .verify_run_id "$request")
release_id=$(jq -er .release_id "$request")
tag=$(jq -er .tag "$request")
# The original release request was itself an exact one-file approval of the source.
[[ "$(git rev-list --parents -n1 "$prior")" == "$prior $source" ]]
[[ "$(git diff --name-only "$source" "$prior")" == binary-release-request.json ]]
git merge-base --is-ancestor "$prior" HEAD
tmp=$(mktemp -d)
cleanup() {
  git worktree remove --force "$tmp/source" 2>/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT
git show "$prior:binary-release-request.json" > "$tmp/prior.json"
git show "$source:src-tauri/tauri.conf.json" > "$tmp/tauri.json"
gh api "repos/$GITHUB_REPOSITORY/actions/runs/$release_run" > "$tmp/run.json"
attempt=$(jq -er '.run_attempt | select(type == "number" and . > 0 and . == floor)' "$tmp/run.json")
gh api "repos/$GITHUB_REPOSITORY/actions/runs/$release_run/attempts/$attempt/jobs?per_page=100" > "$tmp/jobs.json"
gh api "repos/$GITHUB_REPOSITORY/actions/runs/$verify_run" > "$tmp/verify.json"
gh api "repos/$GITHUB_REPOSITORY/releases/$release_id" > "$tmp/draft.json"
python3 "$scripts/validate-finalize-release.py" "$request" "$tmp/prior.json" "$tmp/run.json" "$tmp/jobs.json" "$tmp/verify.json" "$tmp/draft.json" "$tmp/tauri.json"
git worktree add --detach "$tmp/source" "$source"
export SOURCE_SHA="$source" RELEASE_TAG="$tag" RELEASE_ID="$release_id"
export EXPECTED_RELEASE_ASSETS="$(jq -c .assets "$request")"
# Corrected script is from the reviewed recovery commit; source content is
# from the original verified build commit (and only this commit may be tagged).
(cd "$tmp/source"; bash "$scripts/publish-release.sh")
