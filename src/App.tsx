import { updateManagedProduct } from "./operations/updateManaged";
import { useCatalogText } from "./locales/catalogText";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, DialogHost, NotificationHost, Tab, confirmDialog, notify, resolvedLocale, useLocale, useT } from "substrate-platform-ui";
import { api, type Product, type Selection, type Snapshot } from "./api";
import { ModifyWindow, type ModifySettings } from "./modify/ModifyWindow";
import { NewsPanel } from "./home/NewsPanel";
import { ProductCard } from "./home/ProductCard";
import { SelfUpdateDialog } from "./operations/SelfUpdateDialog";
import { TitleBar } from "./TitleBar";
import { usePersisted } from "./usePersisted";
import { useOperation } from "./operations/useOperation";
import { installerError } from "./locales/installerError";
import "./App.css";

type Page = "installed" | "available";

const DEFAULT_SETTINGS: ModifySettings = { mode: "installWhileDownloading", keepDownloads: false };

/** Yog Installer's window: the Installed and Available products, as Visual Studio Installer's. */
export default function App() {
  const t = useT();
  const text = useCatalogText();
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [page, setPage] = useState<Page>("installed");
  const [modifying, setModifying] = useState<Product | null>(null);
  const [settings, setSettings] = usePersisted<ModifySettings>("modify.settings", DEFAULT_SETTINGS);
  const [selfUpdateLater, setSelfUpdateLater] = useState(false);
  const [checking, setChecking] = useState(false);
  const [checkingGithub, setCheckingGithub] = useState(false);
  const [updatingApt, setUpdatingApt] = useState(false);

  const load = useCallback((refresh: boolean) => {
    api.snapshot(refresh).then(
      (s) => {
        setSnapshot(s);
        setError(null);
      },
      (e) => setError(e),
    );
  }, []);
  const operation = useOperation(() => load(false));
  const locale = useLocale();

  useEffect(() => load(false), [load]);
  useEffect(() => {
    document.documentElement.lang = resolvedLocale();
    document.title = t("Yog Installer");
  }, [locale]);

  // An install or modify that didn't end goes on by itself, once a start.
  const resumed = useRef(false);
  useEffect(() => {
    if (!snapshot?.pending || resumed.current) return;
    resumed.current = true;
    setPage("installed");
    notify({ message: t("Going on with the installation that didn't finish.") });
    api.resume().catch((e) => notify({ level: "error", message: installerError(e) }));
  }, [snapshot, t]);

  const installed = snapshot?.products.filter((p) => p.installed !== null) ?? [];
  const available = snapshot?.products.filter((p) => p.installed === null) ?? [];
  const shown = page === "installed" ? installed : available;
  const busy = operation.running || updatingApt;

  const guard = (promise: Promise<void>) => promise.catch((e) => notify({ level: "error", message: installerError(e) }));

  async function update(p: Product) {
    if (p.aptManaged) {
      if (!p.latest) return;
      const approved = p.aptFromGithub ? p.latest : null;
      if (p.aptFromGithub) {
        if (!approved || !await confirmDialog({
          title: t("Update from GitHub"),
          message: t("Download {product} {version} from the official GitHub release and upgrade the installed package with APT?", { product: text(p, "name"), version: approved }),
          confirmLabel: t("Update from GitHub"),
        })) return;
      }
      setUpdatingApt(true);
      try {
        await guard(api.updateApt(p.id, p.latest, approved));
        load(false);
      } finally {
        setUpdatingApt(false);
      }
      return;
    }
    await guard(updateManagedProduct(p, settings.mode, settings.keepDownloads, () => { load(false); }));
  }

  async function uninstall(p: Product) {
    const sure = await confirmDialog({ title: t("Uninstall"), message: t("Uninstall {product}? Its components stay: other products may use them.", { product: text(p, "name") }), confirmLabel: t("Uninstall") });
    if (sure) await guard(api.uninstall(p.id));
  }

  async function apply(p: Product, selection: Selection, fingerprint: string) {
    try {
      await api.apply(p.id, selection, settings.mode, settings.keepDownloads, fingerprint);
    } catch (error) {
      // Preserve the user's selection while showing fresh product and component metadata.
      const current = await api.snapshot(false).catch(() => null);
      if (current) {
        setSnapshot(current);
        setModifying((open) => open?.id === p.id ? current.products.find((item) => item.id === p.id) ?? open : open);
      }
      throw error;
    }
    setModifying(null);
    setPage("installed");
  }

  /** Asks every source again and says what came of it. */
  async function checkForUpdates() {
    setChecking(true);
    try {
      const s = await api.snapshot(true);
      setSnapshot(s);
      if (s.installerUpdate) setSelfUpdateLater(false);
      const count = s.products.filter((p) => p.updateAvailable).length + (s.installerUpdate ? 1 : 0);
      notify({ message: count > 0 ? t("Updates available: {count}.", { count }) : t("Everything is up to date.") });
    } catch (e) {
      notify({ level: "error", message: installerError(e) });
    } finally {
      setChecking(false);
    }
  }

  async function checkGithub() {
    setCheckingGithub(true);
    try {
      const status = await api.githubAuthStatus();
      if (status === "connected" || status === "environment") {
        notify({ message: status === "connected" ? t("GitHub secure account connected.") : t("GitHub environment token configured.") });
        const refreshed = await api.snapshot(true);
        setSnapshot(refreshed);
        setError(null);
      } else {
        const messages = {
          cliMissing: "GitHub CLI was not found in the desktop environment. Install the official CLI or make it available on PATH.",
          unsupportedCli: "This GitHub CLI version cannot be checked safely. Update the official GitHub CLI and reconnect.",
          insecure: "GitHub credentials are not in the system credential store. Public access remains active.",
          anonymous: "No GitHub account is connected. Public access remains active.",
          reauthenticate: "The GitHub CLI account needs reauthentication. Run gh auth status --hostname github.com in your terminal, then reconnect.",
          checkFailed: "GitHub CLI could not check the account. Check your connection and run gh auth status --hostname github.com in your terminal.",
          storeUnavailable: "The GitHub account is verified, but its secure credential store could not be opened. Unlock the system credential store and reconnect.",
          unverified: "GitHub authentication could not be verified. Public access remains active.",
        } as const;
        notify({ message: t(messages[status]) });
        if (status === "anonymous" || status === "insecure") {
          notify({ message: t("Set up the system credential store and sign in using the official GitHub CLI, then select Connect GitHub account again. The CLI may fall back to plaintext if secure storage is unavailable.") });
        }
      }
    } catch (e) {
      notify({ level: "error", message: installerError(e) });
    } finally {
      setCheckingGithub(false);
    }
  }

  return (
    <div className="yi-app">
      <TitleBar notifications={snapshot?.problems ?? []} />
      {snapshot?.installerUpdate && selfUpdateLater && (
        <div className="yi-self-update">
          <span>{t("A newer Yog Installer is out ({version}). It updates itself before anything else.", { version: snapshot.installerUpdate })}</span>
          <Button variant="primary" disabled={busy} onClick={() => setSelfUpdateLater(false)}>
            {t("Update")}
          </Button>
        </div>
      )}
      <nav className="yi-tabs">
        <Tab active={page === "installed"} onClick={() => setPage("installed")}>
          {t("Installed")}
        </Tab>
        <Tab active={page === "available"} onClick={() => setPage("available")}>
          {t("Available")}
        </Tab>
        <span className="yi-tabs-spacer" />
        <Button variant="ghost" disabled={busy || checkingGithub || checking} onClick={() => void checkGithub()}>
          {checkingGithub ? t("Checking GitHub…") : t("Connect GitHub account")}
        </Button>
        <Button variant="ghost" disabled={busy || checking || checkingGithub} onClick={() => void checkForUpdates()}>
          {checking ? t("Checking for updates…") : t("Check for updates")}
        </Button>
      </nav>
      <div className="yi-body">
      <main className="yi-products">
        {error != null && <p className="yi-op-error">{installerError(error)}</p>}
        {!snapshot && !error && <p className="yi-muted">{t("Looking for what's installed and what's new…")}</p>}
        {snapshot && shown.length === 0 && (
          <p className="yi-muted">{page === "installed" ? t("Nothing is installed yet — see Available.") : t("Everything is installed.")}</p>
        )}
        {shown.map((p) => (
          <ProductCard
            key={p.id}
            product={p}
            busy={busy}
            updatingApt={p.aptManaged && updatingApt}
            op={operation.op?.product === p.id ? operation.op : null}
            actions={{
              onModify: () => setModifying(p),
              onLaunch: () => void guard(api.launch(p.id)),
              onUpdate: () => void update(p),
              onUninstall: () => void uninstall(p),
              onRepair: () => void guard(api.repair(p.id)),
              onPause: operation.pause,
              onCancel: operation.cancel,
              onDismiss: operation.dismiss,
            }}
          />
        ))}
      </main>
      <NewsPanel news={snapshot?.news ?? []} locale={locale} />
      </div>
      <footer className="yi-statusbar">{snapshot && t("Installer version {version}", { version: snapshot.version })}</footer>
      {modifying && snapshot && (
        <ModifyWindow product={modifying} snapshot={snapshot} settings={settings} onSettings={setSettings} onApply={(s, fingerprint) => apply(modifying, s, fingerprint)} onClose={() => setModifying(null)} />
      )}
      {snapshot?.installerUpdate && !selfUpdateLater && !busy && (
        <SelfUpdateDialog current={snapshot.version} next={snapshot.installerUpdate} onLater={() => setSelfUpdateLater(true)} />
      )}
      <DialogHost />
      <NotificationHost />
    </div>
  );
}
