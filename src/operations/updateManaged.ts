import { api, type Mode, type Product } from "../api";

/** Upgrade reconciles the dependency profile; Modify keeps explicit pins. */
export async function updateManagedProduct(
  product: Product,
  mode: Mode,
  keepDownloads: boolean,
  refresh: () => void,
): Promise<void> {
  const selection = await api.selectionOf(product.id);
  const plan = await api.plan(product.id, selection, "update");
  const change = plan.changes.find((item) => item.id === product.id);
  if (change?.kind !== "update" || change.to !== product.latest) {
    refresh();
    throw new Error("The installation plan changed. Review it and try again.");
  }
  await api.apply(product.id, selection, mode, keepDownloads, plan.fingerprint, "update");
}
