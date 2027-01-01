"""Exercise APT's dpkg frontend lock in a disposable, empty package database."""
import fcntl
from pathlib import Path
import subprocess
import tempfile
import time


def check_lock_behavior(root: Path) -> None:
    (root / "status").touch()
    (root / "lists/partial").mkdir(parents=True)
    (root / "archives/partial").mkdir(parents=True)
    (root / "empty.list").touch()
    base = [
        "/usr/bin/apt-get",
        "-o", f"Dir::State={root}",
        "-o", f"Dir::Cache={root}",
        "-o", "Dir::Etc::parts=-",
        "-o", f"Dir::State::status={root}/status",
        "-o", f"Dir::State::lists={root}/lists",
        "-o", f"Dir::Cache::archives={root}/archives",
        "-o", "Dir::Cache::pkgcache=",
        "-o", "Dir::Cache::srcpkgcache=",
        "-o", f"Dir::Etc::sourcelist={root}/empty.list",
        "-o", "Dir::Etc::sourceparts=-",
        "-o", "APT::Get::List-Cleanup=false",
    ]

    def start(timeout: int) -> subprocess.Popen:
        # This package cannot exist in the empty isolated package database.
        return subprocess.Popen(
            base + ["-o", f"DPkg::Lock::Timeout={timeout}",
                    "--only-upgrade", "--no-remove", "--assume-yes", "install",
                    "yog-installer-isolated-lock-probe-does-not-exist=0"],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
            env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
        )

    with (root / "lock-frontend").open("w") as lock:
        fcntl.lockf(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        begun = time.monotonic()
        with start(2) as process:
            _, error = process.communicate(timeout=10)
            assert process.returncode == 100 and "lock-frontend" in error, error
            assert time.monotonic() - begun >= 1.8
        print("PASS APT waits for the lock and reports a bounded timeout")
        with start(5) as process:
            time.sleep(1.2)
            assert process.poll() is None, "APT failed before lock release"
            fcntl.lockf(lock, fcntl.LOCK_UN)
            _, error = process.communicate(timeout=10)
            assert process.returncode == 100, error
            assert "Unable to locate package" in error, error
            assert "Unable to acquire the dpkg frontend lock" not in error, error
        print("PASS APT acquires the lock and reaches package resolution")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="yog-apt-lock-") as directory:
        check_lock_behavior(Path(directory))
