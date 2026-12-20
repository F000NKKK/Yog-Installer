import { availableLocales, localeFollowsSystem, resolvedLocale, setLocale, useT } from "substrate-platform-ui";

/** Each language is shown in its own script so users can always switch back. */
export function LanguagePicker() {
  const t = useT();
  return (
    <select
      className="yi-language-picker"
      aria-label={t("Language")}
      title={t("Language")}
      value={localeFollowsSystem() ? "" : resolvedLocale()}
      onChange={(event) => {
        setLocale(event.currentTarget.value || null);
      }}
    >
      <option value="">{t("Follow system language")}</option>
      {availableLocales().map(({ id, name }) => (
        <option key={id} value={id} lang={id === "zh" ? "zh-Hans" : id}>{name}</option>
      ))}
    </select>
  );
}
