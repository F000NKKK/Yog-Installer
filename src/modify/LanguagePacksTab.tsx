import { availableLocales, useT } from "substrate-platform-ui";

/** Installer languages are included, not separate downloads. */
export function LanguagePacksTab() {
  const t = useT();
  return (
    <div className="yi-languages">
      <p className="yi-muted">{t("These languages are included in the Installer. Choose one in the title bar.")}</p>
      {availableLocales().map(({ id, name }) => (
        <label key={id} className="yi-component">
          <input type="checkbox" checked disabled />
          <span className="yi-component-name" lang={id === "zh" ? "zh-Hans" : id}>{name}</span>
        </label>
      ))}
    </div>
  );
}
