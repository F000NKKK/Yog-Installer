import { useCatalogText } from "../locales/catalogText";
import { Icon, useT } from "substrate-platform-ui";
import type { Component, Why, Workload } from "../api";
import { clearable } from "./useModify";

/** Installation details: each chosen workload's included and optional parts, then the individual components. */
export function DetailsPanel({ workloads, components, reasons, versions, onSet }: { workloads: Workload[]; components: Component[]; reasons: Record<string, Why>; versions: Record<string, string[]>; onSet: (id: string, on: boolean, why: Why | undefined) => void }) {
  const t = useT();
  const text = useCatalogText();
  const name = (id: string) => {
    const component = components.find((c) => c.id === id);
    return component ? text(component, "name") : id;
  };
  const componentLabel = (id: string) => {
    const component = components.find((c) => c.id === id);
    const selected = reasons[id] && component?.versions.length
      ? versions[id] ?? (component.latest ? [component.latest] : component.installed ? [component.installed] : [])
      : [];
    return <span className="yi-detail-label">{name(id)}
      {selected.length > 0 && <span className="yi-detail-versions">{selected.join(", ")}</span>}
    </span>;
  };
  const inWorkloads = new Set(workloads.flatMap((w) => [...w.required, ...w.recommended, ...w.optional]));
  const individual = Object.entries(reasons).filter(([id]) => !inWorkloads.has(id));

  const row = (id: string) => {
    const why = reasons[id];
    const on = why !== undefined;
    return (
      <label key={id} className="yi-detail-row">
        <span className="yi-detail-mark">
          <input type="checkbox" checked={on} disabled={on && !clearable(why)} onChange={(e) => onSet(id, e.target.checked, why)} />
        </span>
        {componentLabel(id)}
      </label>
    );
  };

  return (
    <aside className="yi-details">
      <h3>{t("Installation details")}</h3>
      {workloads.map((w) => {
        const optional = [...w.recommended, ...w.optional];
        const required = [...w.required, ...optional.filter((id) => !clearable(reasons[id]))];
        const selectable = optional.filter((id) => clearable(reasons[id]));
        return (
          <details key={w.id} open className="yi-detail">
            <summary>
              <Icon name="chevronRight" size={11} className="yi-detail-chevron" /> {text(w, "name")}
            </summary>
            <div className="yi-detail-heading">{t("Included")}</div>
            {required.map((id) => (
              <div key={id} className="yi-detail-row yi-detail-row--included">
                <span className="yi-detail-mark">
                  <Icon name="check" size={12} />
                </span>
                {componentLabel(id)}
              </div>
            ))}
            {selectable.length > 0 && <div className="yi-detail-heading">{t("Optional")}</div>}
            {selectable.map(row)}
          </details>
        );
      })}
      {individual.length > 0 && (
        <details open className="yi-detail">
          <summary>
            <Icon name="chevronRight" size={11} className="yi-detail-chevron" /> {t("Individual components")}
          </summary>
          {individual.map(([id]) => row(id))}
        </details>
      )}
      {workloads.length === 0 && individual.length === 0 && <p className="yi-muted">{t("Nothing selected.")}</p>}
    </aside>
  );
}
