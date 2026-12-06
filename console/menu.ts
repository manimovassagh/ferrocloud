// Drop-down menus: a button that opens a list of actions under it, as a
// cloud console's Actions and Create buttons do. One menu is open at a
// time; a click elsewhere or Escape closes it.

import { type Child, fill, h } from "./dom";

/** One entry of a menu. */
export interface MenuItem {
  label: Child;
  run(): void;
  /** Greyed and not clickable. */
  disabled?: boolean;
  /** Shown in red: something that deletes. */
  danger?: boolean;
  /** A line above this entry. */
  divider?: boolean;
}

let openMenu: HTMLElement | null = null;

function closeOpen(): void {
  openMenu?.setAttribute("hidden", "");
  openMenu?.previousElementSibling?.setAttribute("aria-expanded", "false");
  openMenu = null;
}

addEventListener("click", closeOpen);
addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeOpen();
});

/**
 * A button labelled `label` with a caret, opening `items()`: asked each
 * time it opens, so the entries follow the current selection.
 */
export function dropdown(label: Child, items: () => MenuItem[], kind = ""): HTMLElement {
  const list = h("div", { class: "dropdown", role: "menu", hidden: true });
  const toggle = h(
    "button",
    { class: `button ${kind}`, "aria-haspopup": "menu", "aria-expanded": "false" },
    label,
    h("span", { class: "caret" }, "▾"),
  );
  toggle.addEventListener("click", (e) => {
    e.stopPropagation();
    const wasOpen = openMenu === list;
    closeOpen();
    if (wasOpen) return;
    fill(
      list,
      items().map((item) => [
        item.divider ? h("hr") : null,
        h(
          "button",
          {
            role: "menuitem",
            class: item.danger ? "danger" : null,
            disabled: item.disabled ?? false,
            onclick: (event: Event) => {
              event.stopPropagation();
              closeOpen();
              item.run();
            },
          },
          item.label,
        ),
      ]),
    );
    list.hidden = false;
    toggle.setAttribute("aria-expanded", "true");
    openMenu = list;
  });
  return h("span", { class: "dropdown-holder" }, toggle, list);
}
