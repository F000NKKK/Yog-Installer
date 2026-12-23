import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { Component } from "../api";
import { DetailsPanel } from "./DetailsPanel";

vi.mock("substrate-platform-ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("substrate-platform-ui")>();
  return { ...actual, useT: () => (key: string) => key };
});

const component: Component = {
  id: "custom.sdk", name: "Custom SDK", description: "Development kit", group: "sdk",
  installed: "1.0.0", latest: "2.0.0", managed: true, requiredVersion: null, size: null,
  versions: [
    { version: "2.0.0", installed: false, published: true },
    { version: "1.0.0", installed: true, published: true },
  ],
};

describe("installation details", () => {
  it("shows all selected versions, not just the latest", () => {
    const html = renderToStaticMarkup(<DetailsPanel workloads={[]} components={[component]}
      reasons={{ [component.id]: { kind: "chosen" } }}
      versions={{ [component.id]: ["1.0.0", "2.0.0"] }} onSet={() => {}} />);
    expect(html).toContain("1.0.0, 2.0.0");
  });
});
