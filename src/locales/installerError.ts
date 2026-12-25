import { isBackendMessage, messageText, t } from "substrate-platform-ui";
import { ru } from "./ru";

const FORMATTED_ERRORS = [
  [/^([\s\S]+): HTTP (\d+ [^;]+); rate limited, retry after (\d+) seconds$/, "HTTP {status}: request limit reached. Retry after {seconds} seconds. Source: {source}", ["source", "status", "seconds"]],
  [/^([\s\S]+): HTTP (\d+ [^;]+); rate limited, retry later$/, "HTTP {status}: request limit reached. Retry later. Source: {source}", ["source", "status"]],
  [/^(\S+) (\S+): ([\s\S]+)\. Repair or choose an available version\.$/, "{component} {version}: incomplete archive ({details}). Repair or choose an available version.", ["component", "version", "details"]],
  [/^(\S+) (\S+): exact release metadata is unavailable\.$/, "{component} {version}: exact release metadata is unavailable.", ["component", "version"]],
  [/^(\S+) (\S+): release metadata is missing\.$/, "{component} {version}: release metadata is missing.", ["component", "version"]],
  [/^(\S+) (\S+): exact dependencies do not match its catalog\.$/, "{component} {version}: exact dependencies do not match its catalog.", ["component", "version"]],
  [/^Select at least one version of (\S+)\.$/, "Select at least one version of {component}.", ["component"]],
  [/^Could not read release compatibility metadata: ([\s\S]+)$/, "Could not read release compatibility metadata: {details}", ["details"]],
  [/^Release (\S+) (\S+) needs (\S+) ([\s\S]+) — selected (\S+)\.$/, "{component} {version} needs {needs} {requirement} — selected {found}.", ["component", "version", "needs", "requirement", "found"]],
  [/^Cargo component (\S+) (\S+) requires Rust (\S+) or newer; selected Rust (\S+)\.$/, "{component} {version} requires Rust {minimum} or newer; selected Rust {selected}.", ["component", "version", "minimum", "selected"]],
  [/^Cargo component (\S+) (\S+) has invalid Rust version metadata: (.+)\.$/, "{component} {version} has invalid Rust version metadata: {minimum}.", ["component", "version", "minimum"]],
  [/^Cargo did not install ([\s\S]+)$/, "Cargo did not install {path}", ["path"]],
  [/^([\s\S]+) did not report the expected ([^\r\n]+)$/, "{path} did not report the expected {version}", ["path", "version"]],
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
    if (match) {
      const params = Object.fromEntries(names.map((name, i) => {
        const value = match[i + 1];
        // A catalog validation error is an app message, even when wrapped
        // in refresh context; unknown diagnostics and tool output stay literal.
        return [name, name === "details" && key === "Could not refresh the installer catalog: {details}" &&
          Object.prototype.hasOwnProperty.call(ru, value) ? t(value) : value];
      }));
      return t(key, params);
    }
  }
  return t("Technical details: {details}", { details: raw });
}
