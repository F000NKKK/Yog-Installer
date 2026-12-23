"""Read-only validation of a recovery request and the previously built draft."""
import json
import re
import sys
from pathlib import Path


def require(condition, message):
    if not condition:
        raise ValueError(message)


def validate(request, prior, run, jobs, verify, draft, tauri):
    source = request["source_sha"]
    tag = request["tag"]
    version = tauri["version"]
    product = tauri["productName"].replace(" ", ".")
    require(tag == f"v{version}", "wrong target version")
    require(prior == {"expected_sha": source, "publish": True, "version": version},
            "original request does not approve this source")

    def completed(data, workflow, sha, expected_id, result):
        return (
            data["id"] == expected_id
            and data["path"].split("@", 1)[0] == f".github/workflows/{workflow}.yml"
            and data["head_sha"] == sha
            and data["head_branch"] == "master"
            and data["event"] == "push"
            and data["status"] == "completed"
            and data["conclusion"] == result
        )

    require(completed(run, "release", request["request_sha"], request["release_run_id"], "failure"),
            "wrong or unfinished original Release run")
    require(completed(verify, "verify", source, request["verify_run_id"], "success"),
            "exact source Verify did not succeed")
    required_jobs = {
        "release": "success",
        "build (ubuntu-22.04)": "success",
        "build (windows-latest)": "success",
        "build (macos-latest, --target universal-apple-darwin)": "success",
        "catalog": "success",
        "publish": "failure",
    }
    names = {job["name"]: job["conclusion"] for job in jobs["jobs"] if job["status"] == "completed"}
    require(jobs["total_count"] == len(jobs["jobs"]) == len(required_jobs)
            and names == required_jobs, "original run did not finish all platform builds and catalog")
    require(draft["id"] == request["release_id"] and draft["tag_name"] == tag
            and draft["draft"] is True and draft["target_commitish"] == source,
            "wrong draft identity")
    expected_names = {
        "registry.toml",
        f"{product}_{version}_amd64.AppImage",
        f"{product}_{version}_x64-setup.exe",
        f"{product}_universal.app.tar.gz",
    }
    pinned = request["assets"]
    require(len(pinned) == len(expected_names)
            and {asset["name"] for asset in pinned} == expected_names
            and all(type(asset["size"]) is int and asset["size"] > 0
                    and re.fullmatch(r"sha256:[0-9a-f]{64}", asset["digest"])
                    and set(asset) == {"name", "size", "digest"} for asset in pinned),
            "invalid asset pins")
    actual = draft["assets"]
    require(all(asset["state"] == "uploaded" for asset in actual)
            and sorted(({key: asset[key] for key in ("name", "size", "digest")} for asset in actual),
                       key=lambda asset: asset["name"])
            == sorted(pinned, key=lambda asset: asset["name"]),
            "draft assets differ from the approved names, sizes or digests")


if __name__ == "__main__":
    try:
        validate(*(json.loads(Path(path).read_text()) for path in sys.argv[1:]))
    except (ValueError, KeyError, TypeError) as error:
        raise SystemExit(f"Recovery refused: {error}") from error
