import { WindowControls, useT } from "substrate-platform-ui";
import { Notifications } from "./home/Notifications";
import { LanguagePicker } from "./LanguagePicker";

/** The window's own title bar: its name, the notifications, the window buttons. */
export function TitleBar({ notifications }: { notifications: string[] }) {
  const t = useT();
  return (
    <header className="yi-titlebar" data-tauri-drag-region>
      <img className="yi-titlebar-icon" src={new URL("../src-tauri/icons/icon.svg", import.meta.url).href} alt="" draggable={false} aria-hidden="true" />
      <span className="yi-titlebar-name" data-tauri-drag-region>
        {t("Yog Installer")}
      </span>
      <div className="yi-titlebar-actions">
        <LanguagePicker />
        <Notifications messages={notifications} />
        <WindowControls />
      </div>
    </header>
  );
}
