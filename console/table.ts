// Tables as cloud consoles have them: rows chosen by a radio button (one)
// or checkboxes (many), columns sorted by clicking their heading, pages
// of 50, and a settings button for which columns show (remembered in this
// browser). Clicking a row's cells opens it, as before.

import { icon } from "./catalog";
import { $, type Child, fill, h } from "./dom";

export interface Column {
  title: string;
  /** Shown in monospace. */
  mono?: boolean;
  /** Not sortable (a column of buttons, say). */
  unsorted?: boolean;
}

/** A row: its key (kept chosen and marked as rows come and go), cells, and what opening it does. */
export interface Row {
  key: string | number;
  cells: Child[];
  open(): void;
  /** What to sort by, per column, where the cell's text won't do (sizes, times). */
  values?: (string | number | undefined)[];
  /** Can't be chosen (a folder among objects, say). */
  fixed?: boolean;
}

export interface TableOptions {
  /** Names the table for remembering its columns: "s3-buckets". */
  id: string;
  columns: Column[];
  rows(): Row[];
  empty(): HTMLElement;
  /** Rows can be chosen: one at a time, or many. */
  select?: "one" | "many";
  /** Told when the choice changes. */
  onSelect?(keys: (string | number)[]): void;
  /** The column sorted at first, and whether downwards. */
  sort?: { column: number; down?: boolean };
  pageSize?: number;
}

export interface Table {
  el: HTMLElement;
  /** The pager and the column settings, for the container's toolbar. */
  tools: HTMLElement;
  update(): void;
  chosen(): (string | number)[];
  clearChoice(): void;
}

/** `1,284`, `486.2 MB`, `12 ms` as numbers, so they sort as such. */
function sortValue(value: string | number | undefined, cell: Child): string | number {
  if (typeof value === "number" || typeof value === "string") return value;
  const text = cell instanceof Node ? (cell.textContent ?? "") : String(cell ?? "");
  const size = /^([\d.,]+)\s*(B|KB|MB|GB|TB)$/.exec(text.trim());
  if (size) {
    const units = ["B", "KB", "MB", "GB", "TB"];
    return parseFloat(size[1].replace(/,/g, "")) * 1024 ** units.indexOf(size[2]);
  }
  const number = /^-?[\d,]+(\.\d+)?(\s*ms)?$/.test(text.trim()) ? parseFloat(text.replace(/,/g, "")) : NaN;
  return Number.isNaN(number) ? text.toLowerCase() : number;
}

function compare(a: string | number, b: string | number): number {
  if (typeof a === "number" && typeof b === "number") return a - b;
  return String(a).localeCompare(String(b), undefined, { numeric: true });
}

function remembered(id: string): number[] {
  try {
    return JSON.parse(localStorage.getItem(`ferrocloud.hidden.${id}`) ?? "[]") as number[];
  } catch {
    return [];
  }
}

function remember(id: string, hidden: number[]): void {
  try {
    localStorage.setItem(`ferrocloud.hidden.${id}`, JSON.stringify(hidden));
  } catch {
    // Not kept, then: it still applies until the page is left.
  }
}

export function table(options: TableOptions): Table {
  const size = options.pageSize ?? 50;
  let sortBy = options.sort?.column ?? -1;
  let down = options.sort?.down ?? false;
  let page = 0;
  let hidden = remembered(options.id);
  const chosen = new Set<string | number>();
  const body = h("tbody");
  const head = h("thead");
  const wrap = h("div", { class: "table" });
  const pager = h("span", { class: "pager" });
  let opened: string | number | null = null;
  let all: Row[] = [];

  const told = () => options.onSelect?.([...chosen]);

  const choose = (row: Row, on: boolean) => {
    if (options.select === "one") chosen.clear();
    if (on) chosen.add(row.key);
    else chosen.delete(row.key);
    draw();
    told();
  };

  const shownColumns = () => options.columns.map((_, i) => i).filter((i) => i === 0 || !hidden.includes(i));

  const drawHead = (rows: Row[]) => {
    const pickable = rows.filter((r) => !r.fixed);
    const allChosen = pickable.length > 0 && pickable.every((r) => chosen.has(r.key));
    const selectCell =
      options.select === "many"
        ? h(
            "th",
            { class: "pick" },
            h("input", {
              type: "checkbox",
              "aria-label": "Choose all on this page",
              checked: allChosen,
              onchange: (e: Event) => {
                const on = (e.target as HTMLInputElement).checked;
                pickable.forEach((r) => (on ? chosen.add(r.key) : chosen.delete(r.key)));
                draw();
                told();
              },
            }),
          )
        : options.select === "one"
          ? h("th", { class: "pick" })
          : null;
    fill(
      head,
      h(
        "tr",
        null,
        selectCell,
        shownColumns().map((i) => {
          const column = options.columns[i];
          if (column.unsorted) return h("th", null, column.title);
          const mark = sortBy === i ? (down ? " ▼" : " ▲") : "";
          return h(
            "th",
            {
              class: `sortable${sortBy === i ? " sorted" : ""}`,
              "aria-sort": sortBy === i ? (down ? "descending" : "ascending") : "none",
              onclick: () => {
                down = sortBy === i ? !down : false;
                sortBy = i;
                page = 0;
                draw();
              },
            },
            column.title,
            h("span", { class: "sort" }, mark || " ↕"),
          );
        }),
      ),
    );
  };

  const drawPager = (pages: number) => {
    const go = (to: number) =>
      h(
        "button",
        { class: `page${to === page ? " on" : ""}`, onclick: () => ((page = to), draw()) },
        String(to + 1),
      );
    const numbers: Child[] = [];
    for (let i = 0; i < pages; i++) {
      // The first, the last, and those near the current one.
      if (i === 0 || i === pages - 1 || Math.abs(i - page) <= 1) numbers.push(go(i));
      else if (numbers[numbers.length - 1] !== "…") numbers.push("…");
    }
    fill(
      pager,
      h("button", { class: "page", disabled: page === 0, "aria-label": "Previous page", onclick: () => ((page -= 1), draw()) }, "‹"),
      numbers,
      h("button", { class: "page", disabled: page >= pages - 1, "aria-label": "Next page", onclick: () => ((page += 1), draw()) }, "›"),
    );
  };

  function draw(): void {
    // Rows that went away aren't chosen any more.
    const keys = new Set(all.map((r) => r.key));
    let dropped = false;
    for (const key of chosen) {
      if (!keys.has(key)) {
        chosen.delete(key);
        dropped = true;
      }
    }
    if (dropped) told();
    if (!all.length) {
      fill(wrap, options.empty());
      fill(pager);
      return;
    }
    const sorted =
      sortBy < 0
        ? all
        : [...all].sort((a, b) => {
            const by = compare(sortValue(a.values?.[sortBy], a.cells[sortBy]), sortValue(b.values?.[sortBy], b.cells[sortBy]));
            return down ? -by : by;
          });
    const pages = Math.max(1, Math.ceil(sorted.length / size));
    page = Math.min(page, pages - 1);
    const rows = sorted.slice(page * size, page * size + size);
    drawHead(rows);
    drawPager(pages);
    fill(
      body,
      rows.map((row) => {
        const isChosen = chosen.has(row.key);
        const pick =
          options.select && !row.fixed
            ? h(
                "td",
                { class: "pick", onclick: (e: Event) => e.stopPropagation() },
                h("input", {
                  type: options.select === "one" ? "radio" : "checkbox",
                  name: options.id,
                  checked: isChosen,
                  "aria-label": "Choose this row",
                  onchange: (e: Event) => choose(row, (e.target as HTMLInputElement).checked),
                }),
              )
            : options.select
              ? h("td", { class: "pick" })
              : null;
        const tr = h(
          "tr",
          {
            class: [isChosen ? "chosen" : "", !$("drawer").hidden && row.key === opened ? "on" : ""].join(" ").trim() || null,
            onclick: () => {
              body.querySelectorAll("tr.on").forEach((r) => r.classList.remove("on"));
              tr.classList.add("on");
              opened = row.key;
              row.open();
            },
          },
          pick,
          shownColumns().map((i) =>
            h(
              "td",
              { class: options.columns[i].mono ? "mono" : null, title: typeof row.cells[i] === "string" ? (row.cells[i] as string) : null },
              row.cells[i],
            ),
          ),
        );
        return tr;
      }),
    );
    if (!wrap.contains(body)) fill(wrap, h("table", null, head, body));
  }

  // The column settings: which columns show.
  const settings = h("div", { class: "dropdown columns", hidden: true, onclick: (e: Event) => e.stopPropagation() });
  const gear = h("button", {
    class: "icon-button",
    title: "Columns",
    "aria-label": "Choose the columns shown",
    onclick: (e: Event) => {
      e.stopPropagation();
      settings.hidden = !settings.hidden;
      if (settings.hidden) return;
      fill(
        settings,
        h("strong", null, "Columns shown"),
        options.columns.map((column, i) =>
          h(
            "label",
            null,
            h("input", {
              type: "checkbox",
              checked: i === 0 || !hidden.includes(i),
              disabled: i === 0,
              onchange: (event: Event) => {
                const on = (event.target as HTMLInputElement).checked;
                hidden = on ? hidden.filter((x) => x !== i) : [...hidden, i];
                remember(options.id, hidden);
                draw();
              },
            }),
            column.title,
          ),
        ),
      );
    },
  });
  gear.append(icon("gear", 18));
  addEventListener("click", () => (settings.hidden = true));

  const update = () => {
    all = options.rows();
    draw();
  };
  update();
  return {
    el: wrap,
    tools: h("div", { class: "table-tools" }, pager, h("span", { class: "dropdown-holder" }, gear, settings)),
    update,
    chosen: () => [...chosen],
    clearChoice: () => {
      chosen.clear();
      draw();
      told();
    },
  };
}
