import { useCatalogText } from "../locales/catalogText";
import { installerError } from "../locales/installerError";
import { useEffect, useState } from "react";
import { Button, IconButton, Icon, SelectField, Tab, useT } from "substrate-platform-ui";
import type { Mode, Product, Selection, Snapshot } from "../api";
import { formatBytes } from "../format";
import { ComponentsTab } from "./ComponentsTab";
import { DetailsPanel } from "./DetailsPanel";
import { LanguagePacksTab } from "./LanguagePacksTab";
import { LocationsTab } from "./LocationsTab";
import { WorkloadsTab } from "./WorkloadsTab";
import { useModify } from "./useModify";
import "./Modify.css";

type Page = "workloads" | "components" | "languages" | "locations";

export interface ModifySettings {
  mode: Mode;
  keepDownloads: boolean;
}

/**
 * Installing or modifying a product, Visual Studio Installer's way:
 * Workloads, Individual components, Language packs, Installation locations;
 * Installation details on the right; the location, the space it takes, the
 * download mode and the button at the bottom.
 */
export function ModifyWindow({ product, snapshot, settings, onSettings, onApply, onClose }: {
  product: Product;
  snapshot: Snapshot;
  settings: ModifySettings;
  onSettings: (s: ModifySettings) => void;
  onApply: (selection: Selection, fingerprint: string) => void | Promise<void>;
  onClose: () => void;
}) {
  const t = useT();
  const text = useCatalogText();
  const displayName = (id: string) => {
    const item = snapshot.components.find(item => item.id === id);
    return item ? text(item, "name") : id;
  };
  const [page, setPage] = useState<Page>("workloads");
  const { selection, plan, reasons, supportedComponents, versionChoices, error, toggleWorkload, setComponent, setVersion, replan } = useModify(product.id);
  const resolvedVersions = Object.fromEntries(
    Object.entries(plan?.resolvedVersions ?? {}).map(([id, version]) => [id, [version]]),
  );
  const displayedVersions = { ...resolvedVersions, ...(selection?.versions ?? {}), ...(plan?.resolvedInstances ?? {}) };
  const visibleComponents = snapshot.components.filter(component =>
    !supportedComponents || component.id in supportedComponents || component.id in reasons ||
    component.installed !== null || component.versions.some(version => version.installed));
  const installing = product.installed === null;
  const ids = snapshot.productWorkloads.find(([id]) => id === product.id)?.[1] ?? [];
  const workloads = snapshot.workloads.filter((w) => ids.includes(w.id));
  const chosen = workloads.filter((w) => selection?.workloads.includes(w.id));
  const nothingToDo = plan !== null && plan.changes.length === 0 && !plan.selectionChanged;
  const [applying, setApplying] = useState(false);
  const [applyError, setApplyError] = useState<unknown>(null);
  const blocked = applying || !selection || !plan || plan.conflicts.length > 0 || !!plan.compatibilityError;

  async function apply() {
    if (blocked || !selection || !plan) return;
    setApplying(true);
    setApplyError(null);
    try {
      await onApply(selection, plan.fingerprint);
    } catch (error) {
      setApplyError(error);
      replan();
    } finally {
      setApplying(false);
    }
  }

  // Escape leaves, as the close button does.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const tabs: [Page, string][] = [
    ["workloads", t("Workloads")],
    ["components", t("Individual components")],
    ["languages", t("Language packs")],
    ["locations", t("Installation locations")],
  ];

  return (
    <div className="yi-modify" role="dialog" aria-busy={applying} aria-label={text(product, "name")}>
      <header className="yi-modify-header" data-tauri-drag-region>
        <span data-tauri-drag-region>
          {installing ? t("Installing") : t("Modifying")} — {text(product, "name")} — {product.installed ?? product.latest}
        </span>
        <IconButton title={t("Close")} onClick={onClose}>
          <Icon name="close" />
        </IconButton>
      </header>
      <nav className="yi-modify-tabs">
        {tabs.map(([id, label]) => (
          <Tab key={id} active={page === id} onClick={() => setPage(id)}>
            {label}
          </Tab>
        ))}
      </nav>
      <div className="yi-modify-body" inert={applying}>
        <main className="yi-modify-page">
          {applyError != null && <p className="yi-op-error">{installerError(applyError)}</p>}
          {error != null && <p className="yi-op-error">{installerError(error)}</p>}
          {plan?.compatibilityError && <p className="yi-op-error">{installerError(plan.compatibilityError)}</p>}
          {selection && page === "workloads" && <WorkloadsTab workloads={workloads} chosen={selection.workloads} onToggle={toggleWorkload} />}
          {selection && page === "components" && <ComponentsTab components={visibleComponents} groups={snapshot.groups} reasons={reasons} onSet={setComponent} versions={displayedVersions} requiredVersions={plan?.derivedVersions ?? selection?.derivedVersions} automaticVersions={plan?.automaticVersions ?? selection?.automaticVersions} choices={versionChoices} supportedComponents={supportedComponents} onSetVersion={setVersion} />}
          {page === "languages" && <LanguagePacksTab />}
          {page === "locations" && (
            <LocationsTab home={snapshot.home} cache={snapshot.cache} keepDownloads={settings.keepDownloads} onKeepDownloads={(keepDownloads) => onSettings({ ...settings, keepDownloads })} />
          )}
        </main>
        <DetailsPanel workloads={chosen} components={snapshot.components} reasons={reasons} versions={displayedVersions} onSet={setComponent} />
      </div>
      {plan && plan.conflicts.length > 0 && (
        <div className="yi-conflicts">
          {plan.conflicts.map((c) => (
            <div key={`${c.component}-${c.version}-${c.needs}`}>
              {c.requirement === "not supported" ? t("{component} {version} does not support {needs} {found}.", {
                component: displayName(c.component), version: c.version, needs: displayName(c.needs), found: c.found ?? "",
              }) : t("{component} {version} needs {needs} {requirement} — {found}.", {
                component: displayName(c.component),
                version: c.version,
                needs: displayName(c.needs),
                requirement: c.requirement,
                found: c.found ? t("there will be {version}", { version: c.found }) : t("it won't be installed"),
              })}
            </div>
          ))}
        </div>
      )}
      <footer className="yi-modify-footer">
        <div className="yi-modify-location">
          <span className="yi-muted">{t("Location")}</span>
          <code className="yi-path">{snapshot.home}</code>
        </div>
        <div className="yi-modify-total">
          <span className="yi-muted">{t("Total download")}</span>
          <strong>{plan ? formatBytes(plan.downloadBytes) : "…"}</strong>
        </div>
        <div className="yi-modify-actions">
          <SelectField className="yi-mode" value={settings.mode} onChange={(value) => onSettings({ ...settings, mode: value as Mode })} options={[
            { value: "installWhileDownloading", label: t("Install while downloading") },
            { value: "downloadAllThenInstall", label: t("Download all, then install") },
          ]} />
          {nothingToDo ? (
            // Nothing chosen differs from what's there: the button only leaves.
            <Button variant="primary" className="yi-modify-go" onClick={onClose}>
              {t("Close")}
            </Button>
          ) : (
            <Button variant="primary" className="yi-modify-go" disabled={blocked} onClick={() => void apply()}>
              {installing ? t("Install") : t("Modify")}
            </Button>
          )}
        </div>
      </footer>
    </div>
  );
}
