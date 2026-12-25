import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type Product, type Selection, type PlanView } from "../api";
import { updateManagedProduct } from "./updateManaged";

vi.mock("../api", () => ({
  api: { selectionOf: vi.fn(), plan: vi.fn(), apply: vi.fn() },
}));

const product: Product = {
  id: "editor", name: "Editor", description: "", installed: "1.0.0", latest: "2.0.0",
  updateAvailable: true, aptManaged: false, aptFromGithub: false,
  notesUrl: null, program: null, size: null, icon: null,
};
const selection: Selection = { workloads: [], unchecked: [], checked: ["cli"], versions: { cli: ["1.0.0"] } };
const plan: PlanView = {
  fingerprint: "verified", selectionChanged: true, reasons: {}, conflicts: [], downloadBytes: 0,
  changes: [
    { kind: "install", id: "cli", version: "2.0.0" },
    { kind: "update", id: "editor", from: "1.0.0", to: "2.0.0" },
    { kind: "remove", id: "cli", version: "1.0.0" },
  ],
};

describe("Update on the installed card", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.selectionOf).mockResolvedValue(selection);
    vi.mocked(api.plan).mockResolvedValue(plan);
    vi.mocked(api.apply).mockResolvedValue(undefined);
  });

  it("requests and applies the reconciled update without opening Modify", async () => {
    const refresh = vi.fn();
    await updateManagedProduct(product, "installWhileDownloading", false, refresh);
    expect(api.plan).toHaveBeenCalledWith("editor", selection, "update");
    expect(api.apply).toHaveBeenCalledWith("editor", selection, "installWhileDownloading", false, "verified", "update");
    expect(refresh).not.toHaveBeenCalled();
  });

  it("never applies a different product version than the card advertised", async () => {
    vi.mocked(api.plan).mockResolvedValue({ ...plan, changes: [{ kind: "update", id: "editor", from: "1.0.0", to: "3.0.0" }] });
    const refresh = vi.fn();
    await expect(updateManagedProduct(product, "installWhileDownloading", false, refresh)).rejects.toThrow("The installation plan changed.");
    expect(refresh).toHaveBeenCalledOnce();
    expect(api.apply).not.toHaveBeenCalled();
  });
});
