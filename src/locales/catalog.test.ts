import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import ts from "typescript";
import { afterEach, describe, expect, it } from "vitest";
import { availableLocales, resolvedLocale, setLocale, t } from "substrate-platform-ui";

import { installerError } from "./installerError";
import { ru } from "./ru";
import { zh } from "./zh";

function* files(dir: string, match: RegExp): Iterable<string> {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* files(path, match);
    else if (match.test(path)) yield path;
  }
}

function collect(node: ts.Node, keys: Set<string>) {
  if (ts.isStringLiteralLike(node)) keys.add(node.text);
  if (ts.isConditionalExpression(node)) {
    collect(node.whenTrue, keys);
    collect(node.whenFalse, keys);
  }
}

function appKeys() {
  const keys = new Set<string>();
  for (const path of files("src", /(?<!\.test)\.tsx?$/)) {
    const input = ts.createSourceFile(path, readFileSync(path, "utf8"), ts.ScriptTarget.Latest, true);
    function walk(node: ts.Node) {
      if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) &&
          ["t", "tn", "withShortcut"].includes(node.expression.text)) {
        const first = node.expression.text === "tn" ? 1 : 0;
        for (const arg of node.arguments.slice(first, node.expression.text === "tn" ? 3 : first + 1)) {
          collect(arg, keys);
        }
      }
      ts.forEachChild(node, walk);
    }
    walk(input);
  }
  return keys;
}

function placeholders(value: string) {
  return [...value.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
}

afterEach(() => setLocale(null));

describe("language parity", () => {
  it("keeps English as the source and offers Russian and Simplified Chinese", () => {
    expect(availableLocales().map((entry) => entry.id).sort()).toEqual(["en", "ru", "zh-CN"]);
    for (const [locale, expected, text] of [
      ["en", "en", "Check for updates"],
      ["ru-RU", "ru", "Проверить наличие обновлений"],
      ["zh", "zh-CN", "检查更新"],
      ["zh-CN", "zh-CN", "检查更新"],
      ["zh-Hans", "zh-CN", "检查更新"],
      ["zh-SG", "zh-CN", "检查更新"],
      ["zh-Hant", "en", "Check for updates"],
    ]) {
      setLocale(locale);
      expect(t("Check for updates")).toBe(text);
      expect(resolvedLocale()).toBe(expected);
    }
  });

  it("has the same nonempty keys and placeholders in both translation catalogs", () => {
    expect(Object.keys(zh).sort()).toEqual(Object.keys(ru).sort());
    for (const key of Object.keys(ru) as (keyof typeof ru)[]) {
      for (const value of [ru[key], zh[key]]) {
        expect(value.trim()).not.toBe("");
        expect(placeholders(value), key).toEqual(placeholders(key));
      }
    }
  });

  it("translates every static application message", () => {
    const keys = appKeys();
    const missing = [...keys].filter((key) => !Object.prototype.hasOwnProperty.call(ru, key));
    expect(missing.sort()).toEqual([]);
  });

  it("translates static application errors from the Rust commands and installer core", () => {
    const keys = new Set<string>();
    for (const dir of ["src-tauri/src", "crates/yog-installer-core/src"]) {
      for (const path of files(dir, /\.rs$/)) {
        const code = readFileSync(path, "utf8").split("#[cfg(test)]")[0];
        for (const result of code.matchAll(/(?:Err|ok_or)\(\s*"([^"]+)"/g)) keys.add(result[1]);
      }
    }
    expect([...keys].filter((key) => !Object.prototype.hasOwnProperty.call(ru, key)).sort()).toEqual([]);
  });

  it("translates Rust catalog errors directly and inside channel refresh diagnostics", () => {
    const error = "catalog: Rust toolchain and targets must use the same channel";
    const wrapped = "The channel's catalog couldn't be refreshed: " + error;
    for (const [locale, message] of [
      ["ru", "Каталог: набор инструментов Rust и целевые платформы должны использовать один и тот же канал."],
      ["zh", "目录：Rust 工具链和编译目标必须使用同一发行渠道。"],
    ]) {
      setLocale(locale);
      expect(installerError(error)).toBe(message);
      expect(installerError(wrapped)).toContain(message);
      expect(installerError("The channel's catalog couldn't be refreshed: network status 503")).toContain("network status 503");
    }
  });

  it("localizes service lifecycle failures without hiding their meaning", () => {
    const keys = [
      "Invalid maintenance profile.",
      "Invalid service executable identity.",
      "Maintenance directory is not the selected profile directory.",
      "Maintenance lock is not a regular file.",
      "Missing lifecycle contract.",
      "Service lifecycle profile is not a catalog product.",
      "Service lifecycle target does not match its own profile.",
      "The service profile does not match the installation plan.",
      "The service profile has no resolved target.",
      "service version verification: excessive output",
    ] as const;
    for (const [locale, catalog] of [["ru", ru], ["zh-CN", zh]] as const) {
      setLocale(locale);
      for (const key of keys) {
        expect(installerError(key)).toBe(catalog[key]);
        expect(installerError(key)).not.toBe(key);
      }
    }
    setLocale("en");
    for (const key of keys) expect(installerError(key)).toBe(key);
  });

  it("localizes installer errors and leaves external diagnostic details readable", () => {
    setLocale("zh-CN");
    expect(installerError("The installed version changed. Refresh and try again.")).toContain("请刷新");
    expect(installerError("APT upgrade failed (exit status: 100): dpkg detail")).toBe("APT 更新失败（exit status: 100）：dpkg detail");
    setLocale("ru");
    expect(installerError(new Error("network detail"))).toBe("Технические сведения: network detail");
    expect(installerError("Cargo component tool 2.0.0 requires Rust 1.100 or newer; selected Rust 1.99.0.")).toBe("tool 2.0.0 требует Rust 1.100 или новее; выбран Rust 1.99.0.");
    expect(installerError("Cargo install root is missing")).toBe("Каталог установки Cargo не найден.");
    expect(installerError("Cargo did not install /home/user/bin/yog")).toBe("Cargo не установил исполняемый файл /home/user/bin/yog.");
    expect(installerError("/home/user/bin/yog did not report the expected yog 0.58.1")).toBe("Файл /home/user/bin/yog не сообщил ожидаемую версию yog 0.58.1.");
    expect(installerError("/home/user/bin/tool did not report the expected toolkit 2.0.0")).toBe("Файл /home/user/bin/tool не сообщил ожидаемую версию toolkit 2.0.0.");

    setLocale("en");
    expect(installerError("No product update is available.")).toBe("No product update is available.");
  });
});
