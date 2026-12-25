import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { Component } from "../api";
import { ComponentsTab } from "./ComponentsTab";

vi.mock("substrate-platform-ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("substrate-platform-ui")>();
  return { ...actual, SearchField: () => null, useT: () => (key: string) => key };
});

const component: Component = {
  id: "custom.sdk", name: "Custom SDK", description: "Development kit", group: "sdk",
  installed: "1.0.0", latest: "2.0.0", managed: true, requiredVersion: null, size: null,
  versions: [
    { version: "2.0.0", installed: false, published: true, minimumRust: "1.100" },
    { version: "1.0.0", installed: true, published: true },
  ],
};

describe("independently versioned components", () => {
  it("shows both installed and published versions, including multiple selections", () => {
    const html = renderToStaticMarkup(<ComponentsTab components={[component]} groups={[{ id: "sdk", name: "SDKs" }]}
      reasons={{ [component.id]: { kind: "chosen" } }} onSet={() => {}}
      versions={{ [component.id]: ["1.0.0", "2.0.0"] }} onSetVersion={() => {}} />);
    expect(html).toContain('aria-label="Component versions"');
    expect(html).toContain("2.0.0");
    expect(html).toContain("Rust {version} or newer");
    expect(html).toContain("1.0.0");
    expect(html.match(/checked=""/g)).toHaveLength(3);
  });
  it("locks only the versions derived from a selected SDK", () => {
    const html = renderToStaticMarkup(<ComponentsTab components={[component]} groups={[{ id: "sdk", name: "SDKs" }]}
      reasons={{ [component.id]: { kind: "chosen" } }} onSet={() => {}}
      versions={{ [component.id]: ["1.0.0", "2.0.0"] }}
      requiredVersions={{ [component.id]: ["1.0.0"] }} onSetVersion={() => {}} />);
    expect(html.match(/checked=""/g)).toHaveLength(3);
    expect(html.match(/disabled=""/g)).toHaveLength(1);
  });

  it("keeps all offered majors, installed legacy rows, and exact SDK pins without exposing other patches", () => {
    const versions = [
      { version: "3.6.1", installed: false, published: true },
      { version: "3.6.0", installed: false, published: true },
      { version: "2.9.3", installed: false, published: true },
      { version: "2.2.0", installed: true, published: false },
      { version: "1.5.7", installed: false, published: true },
      { version: "1.2.4", installed: false, published: true },
      { version: "0.8.1", installed: false, published: true },
    ];
    const html = renderToStaticMarkup(<ComponentsTab components={[{ ...component, versions, installed: "2.2.0" }]}
      groups={[{ id: "sdk", name: "SDKs" }]} reasons={{ [component.id]: { kind: "chosen" } }}
      onSet={() => {}} onSetVersion={() => {}}
      versions={{ [component.id]: ["1.2.4", "0.6.5"] }}
      requiredVersions={{ [component.id]: ["1.2.4", "0.6.5"] }}
      choices={{ [component.id]: { offered: ["3.6.1", "2.9.3", "1.5.7"], compatible: ["3.6.1", "2.9.3", "1.5.7", "1.2.4", "0.6.5"] } }} />);
    for (const version of ["3.6.1", "2.9.3", "2.2.0", "1.5.7", "1.2.4", "0.6.5"]) {
      expect(html).toContain(version);
    }
    for (const version of ["3.6.0", "0.8.1"]) expect(html).not.toContain(version);
    expect(html).toContain("Not supported for this product");
    expect(html).toContain("Not available for new installation");
    expect(html.match(/checked=""/g)).toHaveLength(3);
    expect(html.match(/disabled=""/g)).toHaveLength(3);
  });

  it("offers an explicit pin action even when the automatic default is the only checked version", () => {
    const html = renderToStaticMarkup(<ComponentsTab components={[component]} groups={[{ id: "sdk", name: "SDKs" }]}
      reasons={{ [component.id]: { kind: "chosen" } }} onSet={() => {}}
      versions={{ [component.id]: ["2.0.0"] }}
      automaticVersions={{ [component.id]: ["2.0.0"] }}
      choices={{ [component.id]: { offered: ["2.0.0"], compatible: ["1.0.0", "2.0.0"] } }}
      onSetVersion={() => {}} />);
    expect(html).toContain("Follows updates");
    expect(html).toContain("Pin version");
  });

  it("retains the incomplete installed archive and shows available replacements", () => {
    const versions = [
      { version: "2.0.0", installed: false, published: true },
      { version: "1.0.0", installed: true, published: false, archiveIssue: "Missing lib/api.jar" },
    ];
    const html = renderToStaticMarkup(<ComponentsTab components={[{ ...component, versions }]}
      groups={[{ id: "sdk", name: "SDKs" }]} reasons={{ [component.id]: { kind: "chosen" } }}
      onSet={() => {}} onSetVersion={() => {}}
      versions={{ [component.id]: ["1.0.0"] }}
      choices={{ [component.id]: { offered: ["2.0.0"], compatible: ["1.0.0", "2.0.0"] } }} />);
    expect(html).toContain("Incomplete installation — repair or choose an available version");
    expect(html).toContain("Missing lib/api.jar");
    expect(html).toContain("1.0.0");
    expect(html).toContain("2.0.0");
  });

});
