// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { setLocale } from "substrate-platform-ui";
import { ModifyWindow } from "./ModifyWindow";
import { api, type Component, type Product, type Snapshot } from "../api";

it("keeps component choices visible and Apply disabled until the compiler conflict is resolved", async () => {
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  setLocale("en");
  const product: Product = { id: "editor", name: "Editor", description: "", installed: "1.0", latest: "1.0", updateAvailable: false, aptManaged: false, aptFromGithub: false, notesUrl: null, program: null, size: null, icon: null };
  const compiler: Component = { id: "compiler", name: "Compiler", description: "", group: "tools", installed: "1.99.0", latest: "1.100.0", managed: true, requiredVersion: null, size: null, versions: [
    { version: "1.100.0", installed: false, published: true },
    { version: "1.99.0", installed: true, published: true },
  ]};
  const tool: Component = { ...compiler, id: "tool", name: "Tool", installed: null, latest: "2.0.0", versions: [{ version: "2.0.0", installed: false, published: true, minimumRust: "1.100" }] };
  const snapshot: Snapshot = { version: "1.8.1", home: "/home/dev/.yog", cache: "/tmp", products: [product], components: [compiler, tool], groups: [{ id: "tools", name: "Tools" }], workloads: [], productWorkloads: [], installerUpdate: null, pending: null, news: [], problems: [] };
  vi.spyOn(api, "selectionOf").mockResolvedValue({ workloads: [], checked: ["compiler", "tool"], unchecked: [], versions: { compiler: ["1.99.0"], tool: ["2.0.0"] } });
  let metadataAvailable = false;
  let revision = "first";
  vi.spyOn(api, "plan").mockImplementation(async (_, selection) => ({
    fingerprint: revision + ":" + selection.versions.compiler.join(","),
    changes: [{kind:"install",id:"tool",version:"2.0.0"}], selectionChanged: true, downloadBytes: 0,
    reasons: { compiler: { kind: "chosen" }, tool: { kind: "chosen" } },
    versionChoices: {
      compiler: { offered: ["1.100.0", "1.99.0"], compatible: ["1.100.0", "1.99.0"] },
      tool: { offered: ["2.0.0"], compatible: ["2.0.0"] },
    },
    compatibilityError: selection.versions.compiler.includes("1.100.0") && !metadataAvailable ? "Could not read release compatibility metadata: offline" : null,
    conflicts: selection.versions.compiler.includes("1.100.0") ? [] : [{ component: "tool", version: "2.0.0", needs: "compiler", requirement: ">=1.100", found: "1.99.0" }],
  }));
  const apply = vi.fn().mockRejectedValueOnce("The installation plan changed. Review it and try again.").mockResolvedValue(undefined);
  try {
    await act(async () => { root.render(<ModifyWindow product={product} snapshot={snapshot}
      settings={{ mode: "installWhileDownloading", keepDownloads: false }} onSettings={() => {}} onApply={apply} onClose={() => {}} />); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    await act(async () => { box.querySelectorAll<HTMLButtonElement>(".yi-modify-tabs button")[1].click(); });
    expect(box.querySelector(".yi-conflicts")?.textContent).toContain("Tool 2.0.0 needs Compiler >=1.100");
    expect(box.querySelectorAll(".yi-component-versions input")).toHaveLength(3);
    const button = box.querySelector<HTMLButtonElement>(".yi-modify-go")!;
    expect(button.disabled).toBe(true);
    await act(async () => { box.querySelector<HTMLInputElement>(".yi-component-versions input")!.click(); });
    expect(button.disabled).toBe(true);
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(box.querySelector(".yi-conflicts")).toBeNull();
    expect(box.querySelector(".yi-op-error")?.textContent).toContain("offline");
    expect(box.querySelectorAll(".yi-component-versions input")).toHaveLength(3);
    expect(button.disabled).toBe(true);
    metadataAvailable = true;
    await act(async () => { box.querySelectorAll<HTMLInputElement>(".yi-component-versions input")[1].click(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(box.querySelector(".yi-op-error")).toBeNull();
    expect(button.disabled).toBe(false);
    await act(async () => { button.click(); });
    expect(apply).toHaveBeenCalledOnce();
    expect(apply).toHaveBeenCalledWith(expect.anything(), "first:1.100.0");
    expect(box.querySelector(".yi-op-error")?.textContent).toContain("The installation plan changed");
    expect(button.disabled).toBe(true);
    revision = "second";
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(button.disabled).toBe(false);
    await act(async () => { button.click(); });
    expect(apply).toHaveBeenCalledWith(expect.anything(), "second:1.100.0");
  } finally {
    await act(async () => { root.unmount(); });
    box.remove();
    setLocale(null);
    vi.restoreAllMocks();
    vi.useRealTimers();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});

it("shows the exact release's resolved CLI version, not the global latest, and its mandatory components", async () => {
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  setLocale("en");
  const product: Product = { id: "editor", name: "Editor", description: "", installed: "2.9.0", latest: "2.9.0", updateAvailable: false, aptManaged: true, aptFromGithub: false, notesUrl: null, program: null, size: null, icon: null };
  const cli: Component = { id: "cli", name: "CLI", description: "", group: "tools", installed: "0.61.0", latest: "0.61.0", managed: true, requiredVersion: null, size: null, versions: [
    { version: "0.61.0", installed: true, published: true },
    { version: "0.60.2", installed: false, published: true },
    { version: "0.60.1", installed: false, published: true },
    { version: "0.60.0", installed: false, published: true },
  ]};
  const snapshot: Snapshot = { version: "2.0.0", home: "/home/dev/.yog", cache: "/tmp", products: [product], components: [cli, { ...cli, id: "unsupported", name: "Unsupported component", installed: null, versions: [] },
    { ...cli, id: "legacy", name: "Legacy installed component", installed: "0.61.0", versions: [{ version: "0.61.0", installed: true, published: false }] }], groups: [{ id: "tools", name: "Tools" }], workloads: [], productWorkloads: [], installerUpdate: null, pending: null, news: [], problems: [] };
  vi.spyOn(api, "selectionOf").mockResolvedValue({ workloads: [], checked: [], unchecked: [], versions: {} });
  vi.spyOn(api, "plan").mockResolvedValue({
    fingerprint: "old-release",
    changes: [{kind:"install",id:"cli",version:"0.60.0"}],
    selectionChanged: true, downloadBytes: 0,
    reasons: { cli: { kind: "requiredBy", component: "editor" } },
    resolvedVersions: { cli: "0.60.0" },
    supportedComponents: { cli: ">=0.60.0, <0.61.0" },
    versionChoices: { cli: { offered: ["0.60.2"], compatible: ["0.60.0", "0.60.2"] } },
    conflicts: [],
  });
  try {
    await act(async () => { root.render(<ModifyWindow product={product} snapshot={snapshot}
      settings={{ mode: "installWhileDownloading", keepDownloads: false }} onSettings={() => {}} onApply={async () => {}} onClose={() => {}} />); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    await act(async () => { box.querySelectorAll<HTMLButtonElement>(".yi-modify-tabs button")[1].click(); });
    expect(box.textContent).not.toContain("Unsupported component");
    expect(box.textContent).toContain("Legacy installed component");
    expect(box.querySelectorAll<HTMLInputElement>(".yi-component input")[1].disabled).toBe(true);
    const legacy = box.querySelectorAll(".yi-component-versions")[1];
    expect(legacy?.textContent).toContain("Not available for new installation");
    expect(legacy?.querySelector("input")?.disabled).toBe(true);
    const versions = box.querySelector(".yi-component-versions")!.querySelectorAll<HTMLInputElement>("input");
    expect(versions).toHaveLength(3);
    expect(versions[0].checked).toBe(false);
    expect(versions[0].disabled).toBe(true);
    expect(box.textContent).toContain("Not supported for this product");
    expect(box.textContent).not.toContain("0.60.1");
    expect(versions[2].checked).toBe(true);
    expect(box.querySelector<HTMLInputElement>(".yi-component input")?.disabled).toBe(true);
    await act(async () => { versions[0].click(); });
    await act(async () => { versions[1].click(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(api.plan).toHaveBeenLastCalledWith("editor", expect.objectContaining({ versions: { cli: ["0.60.0", "0.60.2"] } }));
  } finally {
    await act(async () => { root.unmount(); });
    box.remove();
    setLocale(null);
    vi.restoreAllMocks();
    vi.useRealTimers();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});
