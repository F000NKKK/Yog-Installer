import { isBackendMessage, messageText, t } from "substrate-platform-ui";
import { ru } from "./ru";

const FORMATTED_ERRORS = [
  [/^APT upgrade failed \(([^)]+)\):\s*([\s\S]*)$/, "APT upgrade failed ({status}): {details}", ["status", "details"]],
  [/^The channel's catalog couldn't be refreshed:\s*([\s\S]*)$/, "Could not refresh the installer catalog: {details}", ["details"]],
  [/^Yog Installer couldn't install itself:\s*([\s\S]*)$/, "Could not install Yog Installer itself: {details}", ["details"]],
  [/^(\d[^\s]*) is no longer published$/, "Version {version} is no longer published.", ["version"]],
  [/^([a-z][a-z0-9._-]+):\s*([\s\S]*)$/, "Could not check {source}: {details}", ["source", "details"]],
] as const;

/** Localize the app's message; leave native tool output intact as diagnostics. */
export function installerError(error: unknown): string {
  if (isBackendMessage(error)) return messageText(error);
  const raw = error instanceof Error ? error.message : String(error);
  if (Object.prototype.hasOwnProperty.call(ru, raw)) return t(raw);
  for (const [pattern, key, names] of FORMATTED_ERRORS) {
    const match = pattern.exec(raw);
    if (match) return t(key, Object.fromEntries(names.map((name, i) => [name, match[i + 1]])));
  }
  return t("Technical details: {details}", { details: raw });
}
