// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { resolvedLocale, setLocale } from "substrate-platform-ui";

import { LanguagePicker } from "./LanguagePicker";
import "./locales/ru";
import "./locales/zh";

afterEach(() => setLocale(null));

it("switches the live picker between all three languages and persists the selection", async () => {
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  try {
    await act(async () => { root.render(<LanguagePicker />); });
    const picker = box.querySelector("select")!;
    expect(picker.classList.contains("sp-form-select")).toBe(true);
    expect([...picker.options].map((option) => option.value)).toEqual(["", "en", "ru", "zh"]);
    for (const [locale, label] of [["ru", "Язык"], ["zh", "语言"], ["en", "Language"]]) {
      await act(async () => {
        picker.value = locale;
        picker.dispatchEvent(new Event("change", { bubbles: true }));
      });
      expect(resolvedLocale()).toBe(locale);
      expect(picker.getAttribute("aria-label")).toBe(label);
      expect(localStorage.getItem("substrate.locale")).toBe(locale);
    }
    await act(async () => {
      picker.value = "";
      picker.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(localStorage.getItem("substrate.locale")).toBeNull();
  } finally {
    await act(async () => { root.unmount(); });
    box.remove();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});
