import { useCatalogText } from "../locales/catalogText";
import { useState } from "react";
import { CheckField, SearchField, useT } from "substrate-platform-ui";
import type { Component, Group, Why } from "../api";
import { formatBytes } from "../format";
import { clearable } from "./useModify";

/** Individual components: searchable, by group, a checkbox each. */
export function ComponentsTab({ components, groups, reasons, onSet, versions, requiredVersions, onSetVersion }: { components: Component[]; groups: Group[]; reasons: Record<string, Why>; onSet: (id: string, on: boolean, why: Why | undefined) => void; versions: Record<string, string[]>; requiredVersions?: Record<string, string[]>; onSetVersion: (id: string, version: string, on: boolean, defaultVersion: string | null) => void }) {
  const t = useT();
  const text = useCatalogText();
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const shown = components.filter((c) => !q || `${text(c, "name")} ${c.id} ${text(c, "description")}`.toLowerCase().includes(q));

  return (
    <div className="yi-components">
      <SearchField value={query} onValueChange={setQuery} clearable placeholder={t("Search components (Ctrl+Q)")} />
      {groups.map((g) => {
        const members = shown.filter((c) => c.group === g.id);
        if (members.length === 0) return null;
        return (
          <section key={g.id} className="yi-component-group">
            <h3>{text(g, "name")}</h3>
            {members.map((c) => {
              const why = reasons[c.id];
              const on = why !== undefined;
              const chosen = versions[c.id] ?? (c.latest ? [c.latest] : c.installed ? [c.installed] : []);
              return (
                <div key={c.id}>
                <label className="yi-component" title={text(c, "description")}>
                  <input type="checkbox" checked={on} disabled={on && !clearable(why)} onChange={(e) => onSet(c.id, e.target.checked, why)} />
                  <span className="yi-component-name">{text(c, "name")}</span>
                  <span className={`yi-component-meta${c.requiredVersion ? " is-incompatible" : ""}`}>
                    {c.installed ? t("installed {version}", { version: c.installed }) : (c.latest ?? "")}
                    {c.requiredVersion ? ` · ${t("requires {version} or newer", { version: c.requiredVersion })}` : ""}
                    {c.versions.length === 0 && c.size ? ` · ${formatBytes(c.size)}` : ""}
                  </span>
                </label>
                {on && c.versions.length > 0 && <div className="yi-component-versions" aria-label={t("Component versions")}>
                  {c.versions.map((v) => <CheckField key={v.version} checked={chosen.includes(v.version)}
                    disabled={chosen.includes(v.version) && (chosen.length === 1 || requiredVersions?.[c.id]?.includes(v.version))}
                    onChange={(checked) => onSetVersion(c.id, v.version, checked, chosen[0] ?? c.latest ?? c.installed)}
                    label={<span>{v.version}{v.minimumRust && <span className="yi-component-meta"> · {t("Rust {version} or newer", { version: v.minimumRust })}</span>}{v.installed && <span className="yi-component-meta"> · {t("Installed")}</span>}</span>} />)}
                </div>}
                </div>
              );
            })}
          </section>
        );
      })}
    </div>
  );
}
