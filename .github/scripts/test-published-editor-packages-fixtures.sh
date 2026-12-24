#!/usr/bin/env bash
# Test the public-asset validation boundary offline; the final call is a spy,
# not a native IDLE execution. CI separately exercises the actual packages.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/scripts" "$tmp/assets"
cp "$(dirname "$0")/test-published-editor-packages.sh" "$(dirname "$0")/read-published-sdk.py" "$tmp/scripts/"
export MOCK_ROOT="$tmp" YOG_NATIVE_CLI=/bin/true
export MOCK_SHA=1234567890123456789012345678901234567890
export MOCK_STABLE=v2.9.0 MOCK_NIGHTLY=nightly-20261223-092102
# Synthetic tag and SHA values used only by this isolated mock.
export MOCK_LOADER=9.8.7-beta.1 MOCK_LOADER_SHA=0123456789012345678901234567890123456789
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
    loader="/Yog-Mod-Loader/" in route
    if "/git/ref/tags/" in route:
        tag=route.split("/tags/")[1]
        print(json.dumps({"ref":"refs/tags/"+tag,"object":{"type":"commit","sha":("0"*40 if mode==("loader-wrong-ref" if loader else "wrong-ref") else os.environ["MOCK_LOADER_SHA" if loader else "MOCK_SHA"])}}))
    elif "/releases/tags/" in route:
        tag=route.split("/tags/")[1]
        assets=[{"name":p.name,"state":"uploaded","size":p.stat().st_size,"digest":"sha256:"+hashlib.sha256(p.read_bytes()).hexdigest()} for p in (root/"assets"/tag).iterdir()]
        special = mode.removeprefix("loader-") if loader and mode.startswith("loader-") else (mode if not loader else "")
        if special=="missing": assets.pop()
        if special=="no-digest": assets[0].pop("digest")
        if special=="duplicate": assets.append(assets[0])
        if loader and special=="oversize": assets[0]["size"]=1048577
        print(json.dumps({"tag_name":tag,"draft":special=="draft","prerelease":loader or tag==os.environ["MOCK_NIGHTLY"],"assets":assets}))
    elif "/contents/installer/catalog.toml?" in route:
        data=(root/"assets"/os.environ["MOCK_LOADER" if loader else "MOCK_STABLE"]/"installer-catalog.toml").read_bytes()
        if mode==("loader-catalog-mismatch" if loader else "catalog-mismatch"): data=b"other"
        print(json.dumps({"content":base64.b64encode(data).decode()}))
    else: raise SystemExit("unexpected API "+route)
elif args[:2]==["release","download"]:
    tag=args[2]
    file=args[args.index("--pattern")+1]
    target=pathlib.Path(args[args.index("--dir")+1])/file
    shutil.copyfile(root/"assets"/tag/file,target)
    if mode==("loader-corrupt" if tag==os.environ["MOCK_LOADER"] else "corrupt"): target.write_bytes(b"tampered")
else: raise SystemExit("unexpected CLI "+str(args))
PY
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"
cat > "$tmp/scripts/test-native-packages.sh" <<'SPY'
#!/usr/bin/env bash
set -euo pipefail
[[ -f "$1" && -f "$2" && $# == 2 ]]
if [[ -f "$MOCK_ROOT/cargo-called" ]]; then
  [[ -f "$YOG_NATIVE_LOADER_CATALOG" && -f "$YOG_NATIVE_IDLE_CATALOG" && -f "$YOG_NATIVE_MANIFEST" ]]
  [[ "$("$YOG_NATIVE_CLI" --version)" == "yog 7.6.5" ]]
  [[ "$("$YOG_NATIVE_ANALYZER" --version)" == "yog-script-analyzer 3.2.1" ]]
  [[ "$("$(dirname "$YOG_NATIVE_CLI")/yog-script-generator" --version)" == "yog-script-generator 1.2.3" ]]
  [[ "$("$(dirname "$YOG_NATIVE_CLI")/yog-script-compiler" --version)" == "yog-script-compiler 2.3.4" ]]
  [[ "$(wc -l < "$MOCK_ROOT/cargo-called")" == 4 ]]
fi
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

# Current release: use the exact SDK descriptor and downloaded owner catalog.
# The Cargo spy tests the install command and the resulting binary bindings,
# not the published crates; the real CI invocation builds those crates.
rm "$tmp/engine-called"
python3 - <<'PYFIX'
import json, os, pathlib, zipfile
root=pathlib.Path(os.environ["MOCK_ROOT"])
out=root/"assets"/os.environ["MOCK_LOADER"]
out.mkdir()
tools={"yog.cli":("yog-cli","yog","7.6.5"),
       "yog.script.analyzer":("yog-script-analyzer","yog-script-analyzer","3.2.1"),
       "yog.script.compiler":("yog-script-compiler","yog-script-compiler","2.3.4"),
       "yog.script.generator":("yog-script-generator","yog-script-generator","1.2.3")}
versions={"rust.toolchain":"1.100.0", **{id:version for id,(_,_,version) in tools.items()}}
catalog=["schema = 1", "", "[[component]]", 'id = "rust.toolchain"', 'source = {kind="rustup"}', "",
         "[[component]]", 'id = "yog.sdk.toolchain"', "parallel_versions = true", "version_scoped_requirements = true",
         "requires = "+json.dumps(list(versions))]
for id,(package,executable,_) in tools.items():
    catalog += ["", "[[component]]", f'id = "{id}"',
                f'source = {{kind="crate",name="{package}",executable={{name="{executable}",version_prefix="{executable} "}}}}']
(out/"installer-catalog.toml").write_text("\n".join(catalog)+"\n")
descriptor={"components":{"yog.sdk.toolchain":{"requires":{id:"="+v for id,v in versions.items()}}}}
(out/"yog-release.json").write_text(json.dumps(descriptor))
manifest="schema = 1\nversion = "+json.dumps(os.environ["MOCK_LOADER"])+"\nprotocol = 1\n\n[components]\n"
manifest+="\n".join(json.dumps(id)+" = "+json.dumps(v) for id,v in versions.items())+"\n"
member=zipfile.ZipInfo("yog-toolchain-sdk/sdk.toml")
member.external_attr=0o100644 << 16
with zipfile.ZipFile(out/"yog-toolchain-sdk.zip", "w") as archive: archive.writestr(member,manifest)
(root/"sdk-manifest.toml").write_text(manifest)
(root/"sdk-descriptor.json").write_text(json.dumps(descriptor))
for tag in [os.environ["MOCK_STABLE"],os.environ["MOCK_NIGHTLY"]]:
    (root/"assets"/tag/"yog-release.json").write_text(json.dumps({"requires":{id:"="+v for id,v in versions.items()}}))
PYFIX
cat > "$tmp/bin/rustc" <<'MOCKRUST'
#!/usr/bin/env bash
[[ "$*" == --version ]] || exit 99
echo 'rustc 1.100.0 fixture'
MOCKRUST
cat > "$tmp/bin/cargo" <<'MOCKCARGO'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == install && "$2" == --debug && "$3" == --locked && "$4" == --registry && "$5" == crates-io && "$6" == --version && "$8" == --root && "${10}" == --bin && $# == 12 ]]
version=${7#=}
[[ "$7" == "=$version" ]]
root=$9
executable=${11}
package=${12}
case "$package:$executable:$version" in
  yog-cli:yog:7.6.5|yog-script-analyzer:yog-script-analyzer:3.2.1|yog-script-generator:yog-script-generator:1.2.3|yog-script-compiler:yog-script-compiler:2.3.4) ;;
  *) exit 99 ;;
esac
mkdir -p "$root/bin"
reported="$version"
if [[ ${MOCK_MODE:-} == wrong-binary-version ]]; then reported=0.0.0; fi
printf '#!/usr/bin/env bash\necho "%s %s"\n' "$executable" "$reported" > "$root/bin/$executable"
chmod +x "$root/bin/$executable"
printf '%s %s\n' "$package" "$version" >> "$MOCK_ROOT/cargo-called"
MOCKCARGO
chmod +x "$tmp/bin/rustc" "$tmp/bin/cargo"
run_sdk() {
  bash "$tmp/scripts/test-published-editor-packages.sh" "$MOCK_STABLE" "$MOCK_NIGHTLY" "$MOCK_SHA" "$MOCK_LOADER" "$MOCK_LOADER_SHA"
}
if run; then echo "Standalone release accepted without exact Loader release" >&2; exit 1; fi
for mode in loader-wrong-ref loader-missing loader-no-digest loader-duplicate loader-draft loader-corrupt loader-catalog-mismatch loader-oversize; do
  if MOCK_MODE="$mode" run_sdk; then echo "Bad Loader release accepted: $mode" >&2; exit 1; fi
  [[ ! -e "$tmp/engine-called" && ! -e "$tmp/cargo-called" ]]
done
# Metadata can have valid publication digests and still disagree semantically.
printf '%s\n' '{"components":{"yog.sdk.toolchain":{"requires":{"rust.toolchain":"=1.99.0"}}}}' >"$tmp/assets/$MOCK_LOADER/yog-release.json"
if run_sdk; then echo "Inconsistent SDK versions accepted" >&2; exit 1; fi
[[ ! -e "$tmp/engine-called" && ! -e "$tmp/cargo-called" ]]
cp "$tmp/sdk-descriptor.json" "$tmp/assets/$MOCK_LOADER/yog-release.json"
# Reject unexpected paths even when the archive has a valid published digest.
cp "$tmp/assets/$MOCK_LOADER/yog-toolchain-sdk.zip" "$tmp/sdk-good.zip"
python3 - "$tmp/assets/$MOCK_LOADER/yog-toolchain-sdk.zip" <<'PYFIX'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1],"w") as archive: archive.writestr("../sdk.toml","unsafe")
PYFIX
if run_sdk; then echo "Unsafe SDK path accepted" >&2; exit 1; fi
[[ ! -e "$tmp/engine-called" && ! -e "$tmp/cargo-called" ]]
cp "$tmp/sdk-good.zip" "$tmp/assets/$MOCK_LOADER/yog-toolchain-sdk.zip"
if MOCK_MODE=wrong-binary-version run_sdk; then echo "Incorrect tool version accepted" >&2; exit 1; fi
[[ ! -e "$tmp/engine-called" && -e "$tmp/cargo-called" ]]
rm "$tmp/cargo-called"
run_sdk
[[ -e "$tmp/engine-called" && -e "$tmp/cargo-called" ]]
echo "Exact SDK acceptance guard: Loader release failures, inconsistent SDK and unsafe paths rejected; four exact tool installs delegated."
