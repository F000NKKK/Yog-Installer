// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { notify, setLocale } from "substrate-platform-ui";
import App from "./App";
import { api, type Snapshot } from "./api";

vi.mock("./TitleBar", () => ({ TitleBar: () => null }));
vi.mock("substrate-platform-ui", async (importOriginal) => {
  const real = await importOriginal<typeof import("substrate-platform-ui")>();
  return { ...real, notify: vi.fn() };
});

it("uses the optional account connection entrypoint and refreshes only on a verified connection", async () => {
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  const settings = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  settings.IS_REACT_ACT_ENVIRONMENT = true;
  setLocale("en");
  const snapshot: Snapshot = { version: "2.1.3", home: "/home/dev/.yog", cache: "/tmp", products: [], components: [], groups: [], workloads: [], productWorkloads: [], installerUpdate: null, pending: null, news: [], problems: [] };
  const read = vi.spyOn(api, "snapshot").mockResolvedValue(snapshot);
  vi.spyOn(api, "onProgress").mockResolvedValue(() => {});
  const auth = vi.spyOn(api, "githubAuthStatus").mockResolvedValueOnce("insecure").mockResolvedValueOnce("unsupportedCli").mockResolvedValueOnce("storeUnavailable").mockResolvedValueOnce("reauthenticate").mockResolvedValueOnce("checkFailed").mockResolvedValueOnce("connected");
  try {
    await act(async () => root.render(<App />));
    const connect = Array.from(box.querySelectorAll<HTMLButtonElement>("button")).find((button) => button.textContent === "Connect GitHub account")!;
    expect(connect.disabled).toBe(false);
    expect(auth).not.toHaveBeenCalled();
    expect(read).toHaveBeenCalledWith(false);
    await act(async () => connect.click());
    expect(auth).toHaveBeenCalledOnce();
    expect(read).not.toHaveBeenCalledWith(true);
    expect(notify).toHaveBeenCalledWith({ message: "GitHub credentials are not in the system credential store. Public access remains active." });
    for (const message of [
      "This GitHub CLI version cannot be checked safely. Update the official GitHub CLI and reconnect.",
      "The GitHub account is verified, but its secure credential store could not be opened. Unlock the system credential store and reconnect.",
      "The GitHub CLI account needs reauthentication. Run gh auth status --hostname github.com in your terminal, then reconnect.",
      "GitHub CLI could not check the account. Check your connection and run gh auth status --hostname github.com in your terminal.",
    ]) {
      await act(async () => connect.click());
      expect(notify).toHaveBeenCalledWith({ message });
      expect(read).not.toHaveBeenCalledWith(true);
    }
    await act(async () => connect.click());
    expect(auth).toHaveBeenCalledTimes(6);
    expect(read).toHaveBeenLastCalledWith(true);
    expect(notify).toHaveBeenCalledWith({ message: "GitHub secure account connected." });
  } finally {
    await act(async () => root.unmount());
    box.remove();
    setLocale(null);
    vi.restoreAllMocks();
    delete settings.IS_REACT_ACT_ENVIRONMENT;
  }
});
