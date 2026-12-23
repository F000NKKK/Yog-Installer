"""Offline recovery validator regressions, using the observed 2.0.1 asset form."""
import copy
import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("validator", Path(__file__).with_name("validate-finalize-release.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def fixture():
    source, prior_sha = "a" * 40, "b" * 40
    names = ["registry.toml", "Yog.Installer_2.0.1_amd64.AppImage",
             "Yog.Installer_2.0.1_x64-setup.exe", "Yog.Installer_universal.app.tar.gz"]
    assets = [{"name": name, "size": size, "digest": "sha256:" + str(i + 1) * 64}
              for i, (name, size) in enumerate(zip(names, [835, 85711352, 5489581, 14517788]))]
    request = dict(source_sha=source, request_sha=prior_sha, release_run_id=51357362395,
                   verify_run_id=51355667723, release_id=494723292, tag="v2.0.1", assets=assets)
    prior = dict(expected_sha=source, publish=True, version="2.0.1")
    run = dict(id=request["release_run_id"], path=".github/workflows/release.yml",
               head_sha=prior_sha, head_branch="master", event="push", status="completed", conclusion="failure")
    verify = dict(run, id=request["verify_run_id"], path=".github/workflows/verify.yml",
                  head_sha=source, conclusion="success")
    names = ["release", "build (ubuntu-22.04)", "build (windows-latest)",
             "build (macos-latest, --target universal-apple-darwin)", "catalog", "publish"]
    jobs = {"total_count": len(names), "jobs": [
        {"name": name, "status": "completed", "conclusion": "failure" if name == "publish" else "success"}
        for name in names]}
    draft = dict(id=request["release_id"], target_commitish=source, tag_name=request["tag"], draft=True,
                 assets=[dict(asset, state="uploaded") for asset in assets])
    tauri = dict(productName="Yog Installer", version="2.0.1")
    return request, prior, run, jobs, verify, draft, tauri


class Recovery(unittest.TestCase):
    def test_exact_completed_build_is_accepted(self):
        module.validate(*fixture())

    def test_incompatible_recovery_is_refused(self):
        mutations = [
            (1, lambda prior: prior.update(publish=False)),
            (2, lambda run: run.update(id=1)),
            (2, lambda run: run.update(head_sha="c" * 40)),
            (2, lambda run: run.update(status="in_progress")),
            (3, lambda jobs: jobs["jobs"][3].update(conclusion="failure")),
            (3, lambda jobs: jobs["jobs"].pop(3)),
            (3, lambda jobs: jobs["jobs"][3].update(name="unexpected build")),
            (4, lambda run: run.update(head_sha="c" * 40)),
            (4, lambda run: run.update(conclusion="failure")),
            (5, lambda draft: draft.update(id=123)),
            (5, lambda draft: draft.update(target_commitish="c" * 40)),
            (5, lambda draft: draft.update(draft=False)),
            (5, lambda draft: draft["assets"][3].update(name="Yog.Installer_2.0.1_universal.app.tar.gz")),
            (5, lambda draft: draft["assets"][3].update(size=1)),
            (5, lambda draft: draft["assets"][3].update(digest="sha256:" + "f" * 64)),
            (5, lambda draft: draft["assets"][3].update(state="new")),
            (5, lambda draft: draft["assets"].append(copy.deepcopy(draft["assets"][0]))),
        ]
        for index, mutate in mutations:
            with self.subTest(index=index, mutate=mutate):
                inputs = fixture()
                mutate(inputs[index])
                with self.assertRaises(ValueError):
                    module.validate(*inputs)


if __name__ == "__main__":
    unittest.main()
