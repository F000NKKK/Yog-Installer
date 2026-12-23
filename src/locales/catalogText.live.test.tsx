// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { setLocale, t } from "substrate-platform-ui";
import { ComponentsTab } from "../modify/ComponentsTab";
import type { Component } from "../api";
import "./ru";
import "./zh";

it("updates repository-owned component and group labels on a live language switch", async () => {
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  const component: Component = {
    id: "external.kit", name: "Install", description: "External kit", group: "external",
    installed: null, latest: "1.0", managed: false, requiredVersion: null, size: null, versions: [],
    localized: { ru: { name: "Внешний комплект", description: "Инструменты" }, "zh-CN": { name: "外部套件" } },
  };
  try {
    setLocale("en");
    await act(async () => { root.render(<ComponentsTab components={[component]}
      groups={[{ id: "external", name: "External tools", localized: { ru: { name: "Внешние инструменты" }, "zh-CN": { name: "外部工具" } } }]}
      reasons={{}} versions={{}} onSet={() => {}} onSetVersion={() => {}} />); });
    expect(box.textContent).toContain("External tools");
    await act(async () => { setLocale("ru-RU"); });
    expect(box.textContent).toContain("Внешние инструменты");
    expect(box.textContent).toContain("Внешний комплект");
    expect(t("Install")).not.toBe("Внешний комплект");
    await act(async () => { setLocale("zh-CN"); });
    expect(box.textContent).toContain("外部工具");
    expect(box.textContent).toContain("外部套件");
  } finally {
    await act(async () => { root.unmount(); });
    box.remove();
    setLocale(null);
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});
