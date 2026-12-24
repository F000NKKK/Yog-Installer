#!/usr/bin/env python3
"""Resolve an exact test toolchain only from the verified Loader release metadata."""

import argparse
import json
from pathlib import Path
import re
import stat
import tomllib
import zipfile

MAX_METADATA = 1024 * 1024
SDK_ID = "yog.sdk.toolchain"
RUST_ID = "rust.toolchain"
TOOL_IDS = {"yog.cli", "yog.script.analyzer", "yog.script.generator", "yog.script.compiler"}
MEMBER = "yog-toolchain-sdk/sdk.toml"
SEMVER = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?")
NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]*")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read_metadata(path):
    require(path.is_file() and 0 < path.stat().st_size <= MAX_METADATA, f"{path}: invalid metadata size")
    return path.read_bytes()


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key {key}")
        result[key] = value
    return result


def read_json(path):
    return json.loads(read_metadata(path), object_pairs_hook=unique_object)


def read_sdk(path):
    require(path.is_file() and 0 < path.stat().st_size <= MAX_METADATA, "invalid SDK archive size")
    with zipfile.ZipFile(path) as archive:
        members = archive.infolist()
        require(len(members) == 1, "unexpected SDK archive entries")
        member = members[0]
        require(member.filename == MEMBER and
                stat.S_IFMT(member.external_attr >> 16) == stat.S_IFREG and
                0 < member.file_size <= MAX_METADATA, "unsafe SDK manifest entry")
        with archive.open(member) as stream:
            content = stream.read(MAX_METADATA + 1)
        require(len(content) == member.file_size, "invalid SDK manifest size")
        return tomllib.loads(content.decode("utf-8"))


def exact_version(version):
    require(isinstance(version, str) and SEMVER.fullmatch(version), f"non-exact SDK version: {version}")
    return version


def resolve(loader, tag, editor_manifest):
    sdk = read_sdk(loader / "yog-toolchain-sdk.zip")
    require(set(sdk) == {"schema", "version", "protocol", "components"} and sdk["schema"] == 1,
            "unknown SDK manifest schema")
    require(exact_version(sdk["version"]) == exact_version(tag), "SDK version does not identify Loader release")
    require(type(sdk["protocol"]) is int and 0 < sdk["protocol"] <= 65535, "invalid SDK protocol")
    versions = sdk["components"]
    require(isinstance(versions, dict) and set(versions) == TOOL_IDS | {RUST_ID},
            "SDK must identify the full exact tool set")
    versions = {key: exact_version(value) for key, value in versions.items()}
    descriptor = read_json(loader / "yog-release.json")
    declared = descriptor["components"][SDK_ID]["requires"]
    require(declared == {key: "=" + value for key, value in versions.items()},
            "Loader release descriptor and SDK manifest disagree")
    catalog = tomllib.loads(read_metadata(loader / "installer-catalog.toml").decode("utf-8"))
    require(catalog["schema"] == 1, "unknown Loader catalog schema")
    components = {}
    for component in catalog["component"]:
        identifier = component["id"]
        require(identifier not in components, f"duplicate catalog component {identifier}")
        components[identifier] = component
    sdk_component = components[SDK_ID]
    require(sdk_component["parallel_versions"] and sdk_component["version_scoped_requirements"] and
            set(sdk_component["requires"]) == set(versions),
            "SDK catalog and published exact dependencies disagree")
    require(components[RUST_ID]["source"]["kind"] == "rustup", "SDK compiler is not a Rust toolchain")
    requires = read_json(editor_manifest)["requires"]
    require(TOOL_IDS | {RUST_ID} <= set(requires), "Editor does not require the complete SDK tool set")
    # Compatibility ranges are evaluated by the same Rust engine as a real
    # installation; this parser never interprets a range as an exact version.
    tools = []
    for identifier in sorted(TOOL_IDS):
        source = components[identifier]["source"]
        require(source["kind"] == "crate", f"{identifier}: expected a published crate")
        package, executable = source["name"], source["executable"]["name"]
        require(NAME.fullmatch(package) and NAME.fullmatch(executable), f"{identifier}: unsafe crate or executable name")
        prefix = source["executable"]["version_prefix"]
        require(isinstance(prefix, str) and len(prefix) <= 128 and bool(prefix.strip()) and
                all(" " <= character <= "~" for character in prefix), f"{identifier}: unsafe version probe")
        tools.append({"id": identifier, "package": package, "executable": executable,
                      "version": versions[identifier], "version_prefix": prefix})
    require(len({tool["package"] for tool in tools}) == len(tools)
            and len({tool["executable"] for tool in tools}) == len(tools), "duplicate SDK tools")
    return {"rust_version": versions[RUST_ID], "tools": tools}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("loader", type=Path)
    parser.add_argument("tag")
    parser.add_argument("editor_manifest", type=Path)
    args = parser.parse_args()
    print(json.dumps(resolve(args.loader, args.tag, args.editor_manifest)))


if __name__ == "__main__":
    main()
