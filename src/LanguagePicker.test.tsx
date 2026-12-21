// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { resolvedLocale, setLocale } from "substrate-platform-ui";

import { LanguagePicker } from "./LanguagePicker";
import "./locales/ru";
import "./locales/zh";

afterEach(() => setLocale(null));

it("switches all three languages through the shared menu and restores focus", async () => {
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  try {
    await act(async () => { root.render(<LanguagePicker />); });
    const trigger = box.querySelector<HTMLButtonElement>(".sp-icon-btn")!;
    expect(trigger.querySelector('svg[aria-hidden="true"]')).not.toBeNull();
    for (const [locale, label, name] of [["ru", "Язык", "Русский"], ["zh-CN", "语言", "简体中文"], ["en", "Language", "English"]]) {
      await act(async () => { trigger.click(); });
      const items = [...box.querySelectorAll<HTMLButtonElement>(".sp-contextmenu button")];
      expect(items).toHaveLength(4);
      expect(items.filter((item) => item.textContent?.includes("简体中文"))).toHaveLength(1);
      expect(items.find((item) => item.textContent?.includes("简体中文"))?.querySelector("span[lang]")?.getAttribute("lang")).toBe("zh-CN");
      expect(trigger.getAttribute("aria-expanded")).toBe("true");
      expect(items.find((item) => item.querySelector('[aria-current="true"]'))).toBe(document.activeElement);
      await act(async () => { items.find((item) => item.textContent?.includes(name))!.click(); });
      expect(resolvedLocale()).toBe(locale);
      expect(trigger.getAttribute("aria-label")).toBe(label);
      expect(localStorage.getItem("substrate.locale")).toBe(locale);
      expect(document.activeElement).toBe(trigger);
    }
    await act(async () => { trigger.click(); });
    const last = document.activeElement!;
    await act(async () => { last.dispatchEvent(new KeyboardEvent("keydown", { key: "Home", bubbles: true })); });
    const system = document.activeElement as HTMLButtonElement;
    expect(system.textContent).toContain("Follow system language");
    await act(async () => { system.click(); });
    expect(localStorage.getItem("substrate.locale")).toBeNull();

    await act(async () => { trigger.click(); });
    await act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(trigger);
  } finally {
    await act(async () => { root.unmount(); });
    box.remove();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});
