import { useEffect, useState } from "react";
import { api, type PlanView, type Selection, type VersionChoices, type Why } from "../api";

/** How long the plan waits for more clicks before it's asked again. */
const REPLAN_DELAY_MS = 150;

const without = (list: string[], id: string) => list.filter((x) => x !== id);
const withId = (list: string[], id: string) => (list.includes(id) ? list : [...list, id]);

/** The Modify window's checkboxes for `product`, and what they'd do. */
export function useModify(product: string) {
  const [request, setRequest] = useState(0);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [planned, setPlanned] = useState<{ product: string; selection: Selection; request: number; value: PlanView } | null>(null);
  const plan = planned?.product === product && planned.selection === selection && planned.request === request ? planned.value : null;
  const [error, setError] = useState<unknown>(null);
  const [lastReasons, setLastReasons] = useState<Record<string, Why>>({});
  const [lastSupport, setLastSupport] = useState<Record<string, string> | null>(null);
  const [lastChoices, setLastChoices] = useState<Record<string, VersionChoices>>({});

  useEffect(() => {
    let current = true;
    setSelection(null);
    setPlanned(null);
    setLastReasons({});
    setLastSupport(null);
    setLastChoices({});
    api.selectionOf(product).then(
      (s) => { if (current) setSelection(s); },
      (e) => { if (current) setError(e); },
    );
    return () => { current = false; };
  }, [product]);

  useEffect(() => {
    if (!selection) return;
    let current = true;
    setPlanned(null);
    const timer = setTimeout(() => {
      api.plan(product, selection).then(
        (p) => {
          if (!current) return;
          setPlanned({ product, selection, request, value: p });
          setLastReasons(p.reasons);
          setLastSupport(p.supportedComponents ?? null);
          setLastChoices(p.versionChoices ?? {});
          setError(null);
        },
        (e) => { if (current) setError(e); },
      );
    }, REPLAN_DELAY_MS);
    return () => { current = false; clearTimeout(timer); };
  }, [product, selection, request]);

  const toggleWorkload = (id: string) =>
    setSelection((s) => s && { ...s, workloads: s.workloads.includes(id) ? without(s.workloads, id) : [...s.workloads, id] });

  /** Checks or clears component `id`; `why` is why it's in now (a required one can't be cleared). */
  const setComponent = (id: string, on: boolean, why: Why | undefined) =>
    setSelection((s) => {
      if (!s) return s;
      if (on) return { ...s, checked: withId(s.checked, id), unchecked: without(s.unchecked, id),
        ...(s.derivedComponents ? { derivedComponents: without(s.derivedComponents, id) } : {}) };
      if (why?.kind === "recommended") return { ...s, unchecked: withId(s.unchecked, id) };
      return { ...s, checked: without(s.checked, id) };
    });

  const setVersion = (id: string, version: string, on: boolean, defaultVersion: string | null) =>
    setSelection((s) => {
      if (!s) return s;
      const previous = plan?.resolvedInstances?.[id] ?? s.versions?.[id] ?? (defaultVersion ? [defaultVersion] : []);
      const versions = on ? withId(previous, version) : without(previous, version);
      if (versions.length === 0) return s;
      const derived = { ...(s.derivedVersions ?? {}), ...(plan?.derivedVersions ?? {}) };
      if (derived[id]) {
        derived[id] = without(derived[id], version);
        if (!derived[id].length) delete derived[id];
      }
      // Editing exact version checkboxes is an explicit pin decision for
      // this component. Stop following the previous automatic default.
      const automatic = { ...(s.automaticVersions ?? {}), ...(plan?.automaticVersions ?? {}) };
      delete automatic[id];
      return { ...s, versions: { ...s.versions, [id]: versions },
        ...(s.derivedVersions || Object.keys(derived).length ? { derivedVersions: derived } : {}),
        ...(s.automaticVersions || plan?.automaticVersions ? { automaticVersions: automatic } : {}) };
    });

  return { selection, plan, reasons: lastReasons, supportedComponents: lastSupport, versionChoices: lastChoices, error, toggleWorkload, setComponent, setVersion, replan: () => setRequest(n => n + 1) };
}

/** Whether a component in for `why` can be cleared by hand. */
export function clearable(why: Why | undefined): boolean {
  return why === undefined || why.kind === "chosen" || why.kind === "recommended";
}
