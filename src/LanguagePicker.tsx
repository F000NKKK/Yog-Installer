import { useEffect, useId, useRef, type KeyboardEvent } from "react";
import { availableLocales, ContextMenu, IconButton, localeFollowsSystem, resolvedLocale, setLocale, useContextMenu, useT } from "substrate-platform-ui";

function LanguageGlyph() {
  return (
    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.15" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
      <path d="M4.6 1.5l.8 1.3M1.5 4h7.8M3.3 4c.6 2.7 2.2 4.7 5 6.1M7.6 4c-.5 2.6-2.6 5-6 6.4" />
      <path d="M8.3 14.5l2.9-7.3 3.2 7.3M9.3 12.1h4" />
    </svg>
  );
}

/** Each language is shown in its own script so users can always switch back. */
export function LanguagePicker() {
  const t = useT();
  const id = useId();
  const control = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const { target, openAtAnchor, close } = useContextMenu();
  const selected = localeFollowsSystem() ? "" : resolvedLocale();
  const options = [{ id: "", name: t("Follow system language") }, ...availableLocales()];

  useEffect(() => {
    if (target) panel.current?.querySelector<HTMLElement>('[aria-current="true"]')?.closest("button")?.focus();
  }, [target]);

  function closeAndRestoreFocus() {
    close();
    control.current?.querySelector("button")?.focus();
  }

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      closeAndRestoreFocus();
      return;
    }
    const keys = ["ArrowDown", "ArrowUp", "Home", "End"];
    if (!keys.includes(event.key)) return;
    const buttons = Array.from(event.currentTarget.querySelectorAll("button"));
    if (!buttons.length) return;
    const current = buttons.findIndex((button) => button === document.activeElement);
    const step = event.key === "ArrowUp" ? -1 : 1;
    const next = event.key === "Home" ? 0
      : event.key === "End" ? buttons.length - 1
        : (current + step + buttons.length) % buttons.length;
    event.preventDefault();
    buttons[next]?.focus();
  }

  return (
    <div className="yi-language-control" ref={control} onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget)) close();
    }}>
      <IconButton
        title={t("Language")}
        aria-label={t("Language")}
        aria-expanded={target !== null}
        aria-controls={target ? id : undefined}
        onPointerDown={(event) => event.stopPropagation()}
        onClick={() => target ? close() : openAtAnchor()}
      >
        <LanguageGlyph />
      </IconButton>
      {target && (
        <div id={id} role="group" aria-label={t("Language")} ref={panel} onKeyDown={navigate}>
          <ContextMenu
            target={target}
            onClose={closeAndRestoreFocus}
            items={options.map((option) => ({
              label: (
                <span lang={option.id === "zh" ? "zh-Hans" : option.id || undefined} aria-current={option.id === selected ? "true" : undefined}>
                  {option.name}
                </span>
              ),
              checked: option.id === selected,
              onSelect: () => setLocale(option.id || null),
            }))}
          />
        </div>
      )}
    </div>
  );
}
