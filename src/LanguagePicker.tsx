import { availableLocales, localeFollowsSystem, resolvedLocale, SelectField, setLocale, useT } from "substrate-platform-ui";

/** Each language is shown in its own script so users can always switch back. */
export function LanguagePicker() {
  const t = useT();
  const options = [
    { value: "", label: t("Follow system language") },
    ...availableLocales().map(({ id, name }) => ({ value: id, label: name })),
  ];
  return (
    <div className="yi-language-control">
      <SelectField
        aria-label={t("Language")}
        value={localeFollowsSystem() ? "" : resolvedLocale()}
        options={options}
        onChange={(value) => setLocale(value || null)}
      />
    </div>
  );
}
