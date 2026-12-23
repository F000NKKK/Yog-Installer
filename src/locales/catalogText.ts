import { resolvedLocale, useT } from "substrate-platform-ui";
import type { LocalizedTexts } from "../api";

type Entry = { name: string; description?: string; localized?: LocalizedTexts };
type Field = "name" | "description";

/** Localize display text, never register repository-supplied keys globally. */
export function catalogText(entry: Entry, field: Field, locale: string): string {
  const original = entry[field] ?? "";
  if (locale === "en") return original;
  return entry.localized?.[locale]?.[field]?.trim() || original;
}

export function useCatalogText() {
  useT();
  const locale = resolvedLocale();
  return (entry: Entry, field: Field) => catalogText(entry, field, locale);
}
