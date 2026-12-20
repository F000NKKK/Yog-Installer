import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { Product } from "../api";
import { ProductCard, type ProductActions } from "./ProductCard";

vi.mock("substrate-platform-ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("substrate-platform-ui")>();
  const { createElement } = await import("react");
  return {
    ...actual,
    Button: ({ children }: { children: React.ReactNode }) => createElement("button", null, children),
    ContextMenu: () => null,
    Icon: () => null,
    useContextMenu: () => ({ target: null, openAtAnchor: vi.fn(), close: vi.fn() }),
    openLink: vi.fn(),
    useT: () => (key: string) => key,
  };
});

const action = () => undefined;
const actions: ProductActions = {
  onModify: action, onLaunch: action, onUpdate: action, onUninstall: action,
  onRepair: action, onPause: action, onCancel: action, onDismiss: action,
};

function card(latest: string | null, aptManaged = true, aptFromGithub = false) {
  const product: Product = {
    id: "yog.idle", name: "Yog IDLE", description: "IDE",
    installed: "2.5.0", latest, updateAvailable: latest !== null,
    aptManaged, aptFromGithub, notesUrl: null, program: "/usr/bin/yog-idle", size: null, icon: null,
  };
  return renderToStaticMarkup(<ProductCard product={product} op={null} busy={false} actions={actions} />);
}

describe("system Yog IDLE", () => {
  it("can launch without offering a second install, repair or removal", () => {
    const html = card(null);
    expect(html).toContain("Managed by APT");
    expect(html).toContain(">Launch</button>");
    expect(html).not.toContain(">Install</button>");
    expect(html).not.toContain(">Update</button>");
    expect(html).not.toContain(">More");
  });

  it("offers an update only when there is an APT candidate", () => {
    expect(card("2.5.1-1")).toContain(">Update</button>");
    expect(card(null, false)).toContain(">More");
    expect(card("2.6.1", true, true)).toContain(">Update from GitHub</button>");
  });
});
