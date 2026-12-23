#!/usr/bin/env bash
# Test the public-asset validation boundary offline; the final call is a spy,
# not a native IDLE execution. CI separately exercises the actual packages.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/scripts" "$tmp/assets"
cp "$(dirname "$0")/test-published-editor-packages.sh" "$tmp/scripts/"
export MOCK_ROOT="$tmp" YOG_NATIVE_CLI=/bin/true
export MOCK_SHA=1234567890123456789012345678901234567890
export MOCK_STABLE=v2.9.0 MOCK_NIGHTLY=nightly-20261223-092102
python3 - <<'PY'
import os, pathlib, subprocess
root=pathlib.Path(os.environ["MOCK_ROOT"])
for tag, version, prefix, package in [
    (os.environ["MOCK_STABLE"], "2.9.0", "Yog.IDLE_2.9.0_", "yog-idle"),
    (os.environ["MOCK_NIGHTLY"], "2.9.0-nightly.20261223.92102", "Yog.IDLE.Nightly_2.9.0-nightly.20261223.92102_", "yog-idle-nightly"),
]:
    out=root/"assets"/tag
    out.mkdir()
    pkg=root/package
    (pkg/"DEBIAN").mkdir(parents=True)
    (pkg/"DEBIAN"/"control").write_text(f"Package: {package}\nVersion: {version}\nArchitecture: amd64\nMaintainer: Test <test@example.invalid>\nDescription: fixture\n")
    subprocess.run(["dpkg-deb","--build","--root-owner-group",str(pkg), str(out/(prefix+"amd64.deb"))],check=True,stdout=subprocess.DEVNULL)
    for suffix in ["amd64.AppImage","x64-setup.exe","universal.app.tar.gz"]:
        (out/(prefix+suffix)).write_bytes(b"fixture")
    (out/"installer-catalog.toml").write_text("schema = 1\n")
    (out/"yog-release.json").write_text('{"requires":{"example.cli":">=1.0.0"}}\n')
PY
cat >"$tmp/bin/gh" <<'PY'
#!/usr/bin/env python3
import base64, hashlib, json, os, pathlib, shutil, sys
root=pathlib.Path(os.environ["MOCK_ROOT"])
args=sys.argv[1:]
mode=os.environ.get("MOCK_MODE","ok")
if args[0]=="api":
    route=args[1]
    if "/git/ref/tags/" in route:
        tag=route.split("/tags/")[1]
        print(json.dumps({"ref":"refs/tags/"+tag,"object":{"type":"commit","sha":("0"*40 if mode=="wrong-ref" else os.environ["MOCK_SHA"])}}))
    elif "/releases/tags/" in route:
        tag=route.split("/tags/")[1]
        assets=[{"name":p.name,"state":"uploaded","size":p.stat().st_size,"digest":"sha256:"+hashlib.sha256(p.read_bytes()).hexdigest()} for p in (root/"assets"/tag).iterdir()]
        if mode=="missing": assets.pop()
        if mode=="no-digest": assets[0].pop("digest")
        if mode=="duplicate": assets.append(assets[0])
        print(json.dumps({"tag_name":tag,"draft":mode=="draft","prerelease":tag==os.environ["MOCK_NIGHTLY"],"assets":assets}))
    elif "/contents/installer/catalog.toml?" in route:
        data=(root/"assets"/os.environ["MOCK_STABLE"]/"installer-catalog.toml").read_bytes()
        if mode=="catalog-mismatch": data=b"other"
        print(json.dumps({"content":base64.b64encode(data).decode()}))
    else: raise SystemExit("unexpected API "+route)
elif args[:2]==["release","download"]:
    tag=args[2]
    file=args[args.index("--pattern")+1]
    target=pathlib.Path(args[args.index("--dir")+1])/file
    shutil.copyfile(root/"assets"/tag/file,target)
    if mode=="corrupt": target.write_bytes(b"tampered")
else: raise SystemExit("unexpected CLI "+str(args))
PY
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"
cat > "$tmp/scripts/test-native-packages.sh" <<'SPY'
#!/usr/bin/env bash
set -euo pipefail
[[ -f "$1" && -f "$2" && $# == 2 ]]
touch "$MOCK_ROOT/engine-called"
SPY
run() { bash "$tmp/scripts/test-published-editor-packages.sh" "$MOCK_STABLE" "$MOCK_NIGHTLY" "$MOCK_SHA"; }
for mode in wrong-ref missing no-digest duplicate draft corrupt catalog-mismatch; do
  if MOCK_MODE="$mode" run; then echo "Bad release accepted: $mode" >&2; exit 1; fi
  [[ ! -e "$tmp/engine-called" ]]
done
run
[[ -e "$tmp/engine-called" ]]
echo "Public artifact guard: 7 failures rejected; valid pair accepted."

# A standalone-analyzer descriptor must not reach the engine without its
# own executable and the matching Loader owner fragment.
rm "$tmp/engine-called"
for tag in "$MOCK_STABLE" "$MOCK_NIGHTLY"; do
  printf '%s\n' '{"requires":{"example.cli":">=1.0.0","yog.script.analyzer":">=0.1.0"}}' >"$tmp/assets/$tag/yog-release.json"
done
if (unset YOG_NATIVE_ANALYZER YOG_NATIVE_LOADER_CATALOG; run); then
  echo "Standalone release accepted without analyzer fixtures" >&2
  exit 1
fi
[[ ! -e "$tmp/engine-called" ]]
YOG_NATIVE_ANALYZER=/bin/true YOG_NATIVE_LOADER_CATALOG="$tmp/assets/$MOCK_STABLE/installer-catalog.toml" run
[[ -e "$tmp/engine-called" ]]
echo "Standalone acceptance guard: missing analyzer rejected; supplied executable/catalog accepted."
