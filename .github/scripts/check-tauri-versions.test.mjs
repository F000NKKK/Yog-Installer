import assert from "node:assert/strict";
import { readFileSync, mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const guard = fileURLToPath(new URL("./check-tauri-versions.mjs", import.meta.url));
const root = fileURLToPath(new URL("../../", import.meta.url));
const cargo = readFileSync(join(root, "Cargo.lock"), "utf8").replace(/\r\n/g, "\n");
const npm = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));

function check(lock, packages) {
  const temp = mkdtempSync(join(tmpdir(), "tauri-lines-"));
  try {
    writeFileSync(join(temp, "Cargo.lock"), lock);
    writeFileSync(join(temp, "package-lock.json"), JSON.stringify(packages));
    return spawnSync(process.execPath, [guard, temp], { encoding: "utf8" });
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}

test("LF and CRLF cargo lockfiles have identical release lines", () => {
  for (const lock of [cargo, cargo.replaceAll("\n", "\r\n")]) {
    const result = check(lock, npm);
    assert.equal(result.status, 0, result.stderr);
  }
});

test("independent npm upgrades fail for both Tauri and dialog", () => {
  for (const pkg of ["@tauri-apps/api", "@tauri-apps/plugin-dialog"]) {
    const changed = structuredClone(npm);
    const entry = changed.packages[`node_modules/${pkg}`];
    const [major, minor] = entry.version.split(".").map(Number);
    entry.version = `${major}.${minor + 1}.0`;
    const result = check(cargo.replaceAll("\n", "\r\n"), changed);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Tauri release line mismatch/);
    assert.ok(result.stderr.includes(pkg), result.stderr);
  }
});
