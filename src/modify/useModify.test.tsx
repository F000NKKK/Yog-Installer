// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { api, type Selection, type PlanView } from "../api";
import { useModify } from "./useModify";

it("keeps component reasons during a version replan but blocks stale plans", async () => {
  const box = document.createElement("div");
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  const initial: Selection = { workloads: [], checked: ["sdk"], unchecked: [], versions: { sdk: ["1.0", "2.0"] } };
  const result: PlanView = { fingerprint: "test-preview", changes: [], selectionChanged: true, downloadBytes: 0, conflicts: [], reasons: { sdk: { kind: "chosen" } } };
  vi.spyOn(api, "selectionOf").mockResolvedValue(initial);
  vi.spyOn(api, "plan").mockResolvedValue(result);
  let current: ReturnType<typeof useModify> | undefined;
  function Probe() { current = useModify("stable"); return null; }
  try {
    await act(async () => { root.render(<Probe />); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(current?.plan).toEqual(result);
    await act(async () => { current?.setVersion("sdk", "2.0", false, "2.0"); });
    expect(current?.plan).toBeNull();
    expect(current?.reasons).toEqual(result.reasons);
    expect(current?.selection?.versions.sdk).toEqual(["1.0"]);
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(current?.plan).toEqual(result);
    expect(api.plan).toHaveBeenLastCalledWith("stable", { ...initial, versions: { sdk: ["1.0"] } });
  } finally {
    await act(async () => { root.unmount(); });
    vi.restoreAllMocks();
    vi.useRealTimers();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});

it("retains derived pins when choosing an additional independent version", async () => {
  const box = document.createElement("div");
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  const initial: Selection = { workloads: [], checked: ["sdk"], unchecked: [], versions: {} };
  const result: PlanView = {
    fingerprint: "derived-preview", changes: [], selectionChanged: true, downloadBytes: 0, conflicts: [],
    reasons: { compiler: { kind: "requiredBy", component: "sdk" } },
    resolvedInstances: { compiler: ["1.0.0", "2.0.0"] },
    derivedVersions: { compiler: ["1.0.0", "2.0.0"] },
  };
  vi.spyOn(api, "selectionOf").mockResolvedValue(initial);
  vi.spyOn(api, "plan").mockResolvedValue(result);
  let current: ReturnType<typeof useModify> | undefined;
  function Probe() { current = useModify("stable"); return null; }
  try {
    await act(async () => { root.render(<Probe />); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    await act(async () => { current?.setVersion("compiler", "3.0.0", true, "2.0.0"); });
    expect(current?.selection?.versions.compiler).toEqual(["1.0.0", "2.0.0", "3.0.0"]);
    expect(current?.selection?.derivedVersions?.compiler).toEqual(["1.0.0", "2.0.0"]);
  } finally {
    await act(async () => { root.unmount(); });
    vi.restoreAllMocks();
    vi.useRealTimers();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});

it("marks a manually edited component as exact while retaining other automatic choices", async () => {
  const box = document.createElement("div");
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  const initial: Selection = { workloads: [], checked: ["sdk", "runtime"], unchecked: [],
    versions: { sdk: ["1.0.0"], runtime: ["2.0.0"] },
    automaticVersions: { sdk: ["1.0.0"], runtime: ["2.0.0"] } };
  const result: PlanView = {
    fingerprint: "automatic-preview", changes: [], selectionChanged: true, downloadBytes: 0, conflicts: [],
    reasons: { sdk: { kind: "chosen" }, runtime: { kind: "chosen" } },
    resolvedInstances: initial.versions, automaticVersions: initial.automaticVersions,
  };
  vi.spyOn(api, "selectionOf").mockResolvedValue(initial);
  vi.spyOn(api, "plan").mockResolvedValue(result);
  let current: ReturnType<typeof useModify> | undefined;
  function Probe() { current = useModify("stable"); return null; }
  try {
    await act(async () => { root.render(<Probe />); });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    await act(async () => { current?.setVersion("sdk", "3.0.0", true, "1.0.0"); });
    expect(current?.selection?.versions.sdk).toEqual(["1.0.0", "3.0.0"]);
    expect(current?.selection?.automaticVersions).toEqual({ runtime: ["2.0.0"] });
    await act(async () => { await vi.advanceTimersByTimeAsync(150); });
    expect(api.plan).toHaveBeenLastCalledWith("stable", expect.objectContaining({
      automaticVersions: { runtime: ["2.0.0"] }, versions: { sdk: ["1.0.0", "3.0.0"], runtime: ["2.0.0"] },
    }));
  } finally {
    await act(async () => { root.unmount(); });
    vi.restoreAllMocks();
    vi.useRealTimers();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});
