import { beforeEach, describe, expect, it, vi } from "vitest";
import { invokeCommand } from "substrate-platform-ui";
import { api, type Selection } from "./api";
import { installer } from "./host.generated";

vi.mock("substrate-platform-ui", () => ({ invokeCommand: vi.fn() }));

describe("apply request contract", () => {
  const selection: Selection = { workloads: ["basic"], unchecked: [], checked: [], versions: {} };

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(invokeCommand).mockResolvedValue(undefined);
  });

  it("sends a single typed update request with its verified fingerprint", async () => {
    await api.apply("editor", selection, "installWhileDownloading", false, "verified", "update");
    expect(invokeCommand).toHaveBeenCalledWith(installer.installer.apply, {
      request: { product: "editor", selection, mode: "installWhileDownloading", keepDownloads: false, expectedFingerprint: "verified", intent: "update" },
    });
  });

  it("defaults ordinary installation and modification to modify intent", async () => {
    await api.apply("editor", selection, "installWhileDownloading", true, "selected");
    expect(invokeCommand).toHaveBeenCalledWith(installer.installer.apply, {
      request: { product: "editor", selection, mode: "installWhileDownloading", keepDownloads: true, expectedFingerprint: "selected", intent: "modify" },
    });
  });
  it("requests only the non-secret GitHub status contract", async () => {
    vi.mocked(invokeCommand).mockResolvedValue("connected");
    expect(await api.githubAuthStatus()).toBe("connected");
    expect(invokeCommand).toHaveBeenCalledWith(installer.installer.githubAuthStatus);
  });

});
