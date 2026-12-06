// A service's page: what it holds of the kind chosen in the side
// navigation, in a table with a filter, sorting and pages. A service with
// its own browser (S3, SQS) adds a Create button and an Actions menu for
// the row chosen; a row opens the record, or the service's own page for it.

import { look, serviceTile } from "./catalog";
import { expanded, h } from "./dom";
import { BROWSERS, container, crumbs, empty, filterBox, filtered, heading, iconButton, openDrawer } from "./frame";
import { dropdown } from "./menu";
import { service, state } from "./state";
import { table } from "./table";
import type { Item, Page } from "./types";

export const servicePage: Page = (main, name) => {
  const s = service(name);
  if (!s) {
    main.replaceChildren(heading(name, state.inventory ? "No such service here." : "Loading…"));
    // Drawn again once the inventory names it.
    return null;
  }
  const browser = BROWSERS[name];
  const title = h("span", { class: "with-tile" }, serviceTile(name, 40), s.title);
  if (s.error) {
    main.replaceChildren(heading(title, h("span", { class: "bad" }, s.error)));
    return null;
  }
  if (!s.listings.length) {
    main.replaceChildren(
      crumbs([s.title, null]),
      heading(title, look(name).about),
      container(
        "Nothing to list",
        {},
        empty(
          `${s.title} keeps nothing`,
          "Each request is answered on its own. Tools call it behind the scenes; try it yourself:",
          name === "sts" ? "aws sts get-caller-identity" : `aws ${name} help`,
        ),
      ),
    );
    return null;
  }
  const tab = Math.min(state.tab[name] ?? 0, s.listings.length - 1);
  const listing = () => {
    const current = service(name) ?? s;
    return current.listings[Math.min(tab, current.listings.length - 1)];
  };
  const columns = listing().columns;
  const chosenItems = (): Item[] => {
    const keys = new Set(shown.chosen());
    return listing().items.filter((item) => keys.has(item.cells[0]));
  };
  const shown = table({
    id: `${name}-${tab}`,
    columns: columns.map((title) => ({ title, mono: title === "ARN" })),
    sort: { column: 0 },
    select: browser?.actions ? "one" : undefined,
    rows: () =>
      filtered(listing().items).map((item) => ({
        key: item.cells[0],
        cells: item.cells,
        open: () =>
          browser?.open
            ? browser.open(item)
            : openDrawer(item.cells[0], h("h3", null, "Record"), h("pre", null, JSON.stringify(expanded(item.detail), null, 2))),
      })),
    empty: () =>
      state.filter
        ? empty("Nothing matches the filter")
        : empty(`No ${listing().title.toLowerCase()} yet`, "Create one with the AWS CLI, an SDK or Terraform, and it shows up here."),
  });
  const actions = browser?.actions
    ? dropdown("Actions", () => {
        const chosen = chosenItems();
        const items = browser.actions?.(chosen, () => shown.clearChoice()) ?? [];
        // With nothing chosen, everything waits for a row.
        return chosen.length ? items : items.map((item) => ({ ...item, disabled: true }));
      })
    : null;
  const create = browser?.create ? iconButton("plus", `Create ${browser.noun ?? "one"}`, () => browser.create?.(), "primary") : null;
  const box = container(
    listing().title,
    {
      count: listing().items.length,
      about: look(name).about,
      actions: [actions, create],
      toolbar: [filterBox(() => shown.update(), `Find ${listing().title.toLowerCase()} by name`), shown.tools],
    },
    shown.el,
  );
  main.replaceChildren(crumbs([s.title, `#/s/${name}`], [listing().title, null]), heading(title, null), box);
  return () => {
    if (!service(name)) return;
    const count = box.querySelector("h2 .count");
    if (count) count.textContent = ` (${listing().items.length})`;
    shown.update();
  };
};
