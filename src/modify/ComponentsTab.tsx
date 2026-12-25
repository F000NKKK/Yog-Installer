import { useCatalogText } from "../locales/catalogText";
import { useState } from "react";
import { Button, CheckField, SearchField, useT } from "substrate-platform-ui";
import type { Component, ComponentVersion, Group, VersionChoices, Why } from "../api";
import { formatBytes } from "../format";
import { clearable } from "./useModify";

/** Retain installed and selected exact versions, even outside the compact offer. */
function versionRows(component: Component, chosen: string[], choices: VersionChoices | undefined, on: boolean): ComponentVersion[] {
  const visible = component.versions.filter(version => version.installed ||
    (on && (chosen.includes(version.version) || choices?.offered.includes(version.version))));
  if (on) {
    for (const version of chosen) {
      if (!visible.some(row => row.version === version)) {
        visible.push({ version, installed: component.installed === version, published: false });
      }
    }
  }
  return visible;
}

/** Individual components: searchable, by group, a checkbox each. */
export function ComponentsTab({ components, groups, reasons, onSet, versions, requiredVersions, automaticVersions, choices, supportedComponents, onSetVersion }: { components: Component[]; groups: Group[]; reasons: Record<string, Why>; onSet: (id: string, on: boolean, why: Why | undefined) => void; versions: Record<string, string[]>; requiredVersions?: Record<string, string[]>; automaticVersions?: Record<string, string[]>; choices?: Record<string, VersionChoices>; supportedComponents?: Record<string, string> | null; onSetVersion: (id: string, version: string, on: boolean, defaultVersion: string | null) => void }) {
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
              const options = choices?.[c.id];
              const supported = !supportedComponents || c.id in supportedComponents;
              const required = requiredVersions?.[c.id] ?? [];
              const defaultVersion = options?.offered[0] ?? c.installed;
              const chosen = [...new Set([...(versions[c.id] ?? (defaultVersion ? [defaultVersion] : [])), ...required])];
              const rows = c.versions.length || options ? versionRows(c, chosen, options, on) : [];
              const latest = options ? options.offered[0] : c.versions.length ? undefined : c.latest;
              return (
                <div key={c.id}>
                <label className="yi-component" title={text(c, "description")}>
                  <input type="checkbox" checked={on} disabled={on ? !clearable(why) : !supported} onChange={(e) => onSet(c.id, e.target.checked, why)} />
                  <span className="yi-component-name">{text(c, "name")}</span>
                  <span className={`yi-component-meta${c.requiredVersion ? " is-incompatible" : ""}`}>
                    {c.installed ? t("installed {version}", { version: c.installed }) : (supported ? latest ?? "" : "")}
                    {c.archiveIssue && c.versions.length === 0 && <span className="is-incompatible" title={c.archiveIssue}> · {t("Incomplete installation — repair or choose an available version")}</span>}
                    {!supported ? ` · ${t("Not supported for this product")}` : ""}
                    {c.requiredVersion ? ` · ${t("requires {version} or newer", { version: c.requiredVersion })}` : ""}
                    {c.versions.length === 0 && c.size ? ` · ${formatBytes(c.size)}` : ""}
                  </span>
                </label>
                {rows.length > 0 && <div className="yi-component-versions" aria-label={t("Component versions")}>
                  {rows.map(v => {
                    const checked = on && chosen.includes(v.version);
                    const compatible = supported && (options?.compatible.includes(v.version) ?? false);
                    const canAdd = compatible && v.published;
                    const automatic = checked && automaticVersions?.[c.id]?.includes(v.version) && !required.includes(v.version);
                    return <div key={v.version} className="yi-version-row"><CheckField checked={checked}
                      disabled={!on || (checked ? chosen.length === 1 || required.includes(v.version) : !canAdd)}
                      onChange={(value) => onSetVersion(c.id, v.version, value, chosen[0] ?? defaultVersion)}
                      label={<span>{v.version}{v.minimumRust && <span className="yi-component-meta"> · {t("Rust {version} or newer", { version: v.minimumRust })}</span>}
                        {v.installed && !v.archiveIssue && <span className="yi-component-meta"> · {t("Installed")}</span>}
                        {v.archiveIssue && <span className="yi-component-meta is-incompatible" title={v.archiveIssue}> · {t("Incomplete installation — repair or choose an available version")}</span>}
                        {(!supported || (options && !compatible)) && <span className="yi-component-meta is-incompatible"> · {t("Not supported for this product")}</span>}
                        {!v.published && <span className="yi-component-meta"> · {t("Not available for new installation")}</span>}
                        {automatic && <span className="yi-component-meta"> · {t("Follows updates")}</span>}</span>} />
                        {automatic && compatible && <Button variant="ghost" onClick={() => onSetVersion(c.id, v.version, true, v.version)}>{t("Pin version")}</Button>}
                      </div>;
                  })}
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
