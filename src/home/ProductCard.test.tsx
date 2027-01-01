import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { Product } from "../api";
import { ProductCard, type ProductActions } from "./ProductCard";

vi.mock("substrate-platform-ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("substrate-platform-ui")>();
  const { createElement } = await import("react");
  return {
    ...actual,
    Button: ({ children, disabled }: { children: React.ReactNode; disabled?: boolean }) => createElement("button", { disabled }, children),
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

function card(latest: string | null, aptManaged = true, aptFromGithub = false, updatingApt = false) {
  const product: Product = {
    id: "yog.idle", name: "Yog IDLE", description: "IDE",
    installed: "2.5.0", latest, updateAvailable: latest !== null,
    aptManaged, aptFromGithub, notesUrl: null, program: "/usr/bin/yog-idle", size: null, icon: null,
  };
  return renderToStaticMarkup(<ProductCard product={product} op={null} busy={updatingApt} updatingApt={updatingApt} actions={actions} />);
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

  it("shows a concise status while APT is updating", () => {
    const html = card("2.5.1-1", true, false, true);
    expect(html).toContain('<p role="status">Updating through APT…</p>');
    expect(html).not.toContain("5 minutes");
    expect(html).toContain('<button disabled="">Update</button>');
    expect(html).toContain('<button disabled="">Launch</button>');
  });

  it("offers an update only when there is an APT candidate", () => {
    expect(card("2.5.1-1")).toContain(">Update</button>");
    expect(card(null, false)).toContain(">More");
    expect(card("2.6.1", true, true)).toContain(">Update from GitHub</button>");
  });
});


describe("unpublished delivery channels", () => {
  it("does not offer installation until the channel has a compatible release", () => {
    const product: Product = {
      id: "custom.preview", name: "Custom Preview", description: "IDE",
      installed: null, latest: null, updateAvailable: false,
      aptManaged: false, aptFromGithub: false, notesUrl: null, program: null, size: null, icon: null,
    };
    const render = (p: Product) => renderToStaticMarkup(<ProductCard product={p} op={null} busy={false} actions={actions} />);
    expect(render(product)).toContain('<button disabled="">Install</button>');
    expect(render(product)).toContain("No compatible product release is available.");
    expect(render({ ...product, latest: "nightly-20261223-031020" })).toContain('<button>Install</button>');
  });
});
