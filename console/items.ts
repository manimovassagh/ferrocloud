// A DynamoDB table's items: exploring them with Scan or Query and
// filters, and an editor to create, edit or duplicate one, as a form with
// a type per attribute or as DynamoDB JSON. Everything goes through
// DynamoDB's own API (Scan, Query, PutItem, GetItem, BatchWriteItem).

import { type Answer, dynamodb } from "./aws";
import { confirmDanger } from "./dialog";
import { copy, h } from "./dom";
import { button, container, crumbs, empty, heading, iconButton, notice, openDrawer, closeDrawer, table } from "./frame";
import { field, textInput } from "./form";
import { serviceTile } from "./catalog";

/** An attribute value in DynamoDB JSON: `{"S": "ada"}`. */
export type Value = Record<string, unknown>;
export type Record_ = Record<string, Value>;

export interface Key {
  name: string;
  /** S, N or B. */
  type: string;
}

/** What the item pages need of a table, from DescribeTable. */
export interface TableInfo {
  name: string;
  hash: Key;
  range: Key | null;
  indexes: { name: string; global: boolean; hash: Key; range: Key | null }[];
}

/** Items shown per page, as cloud consoles do. */
const PAGE = 50;
/** The most other attributes shown as columns. */
const COLUMNS = 10;

// --- Values ---------------------------------------------------------------------

/** A value as plain JSON: numbers as numbers, maps as objects. */
function plain(v: Value): unknown {
  const [type, x] = Object.entries(v)[0] ?? ["NULL", true];
  switch (type) {
    case "N":
      return Number(x);
    case "NS":
      return (x as string[]).map(Number);
    case "NULL":
      return null;
    case "L":
      return (x as Value[]).map(plain);
    case "M":
      return Object.fromEntries(Object.entries(x as Record_).map(([k, inner]) => [k, plain(inner)]));
    default:
      return x;
  }
}

/** Plain JSON as a value: text is S, numbers N, arrays L, objects M. */
function typed(x: unknown): Value {
  if (x === null) return { NULL: true };
  if (typeof x === "string") return { S: x };
  if (typeof x === "number") return { N: String(x) };
  if (typeof x === "boolean") return { BOOL: x };
  if (Array.isArray(x)) return { L: x.map(typed) };
  return { M: Object.fromEntries(Object.entries(x as object).map(([k, inner]) => [k, typed(inner)])) };
}

/** A value as one line of text, for a table's cell. */
export function shown(v: Value | undefined): string {
  if (!v) return "";
  const [type, x] = Object.entries(v)[0] ?? ["", ""];
  if (type === "S" || type === "N" || type === "B") return String(x);
  if (type === "BOOL") return String(x);
  if (type === "NULL") return "null";
  if (type === "SS" || type === "NS" || type === "BS") return `{ ${(x as string[]).join(", ")} }`;
  return JSON.stringify(plain(v));
}

const TYPES: [string, string][] = [
  ["S", "String"],
  ["N", "Number"],
  ["BOOL", "Boolean"],
  ["NULL", "Null"],
  ["SS", "String set"],
  ["NS", "Number set"],
  ["B", "Binary (base64)"],
  ["L", "List (JSON)"],
  ["M", "Map (JSON)"],
];

const NUMBER = /^-?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/;

/** The value a form row gives, or why it can't. */
function fromRow(type: string, text: string): Value | string {
  const t = text.trim();
  switch (type) {
    case "S":
      return text ? { S: text } : "A string can't be empty.";
    case "N":
      return NUMBER.test(t) ? { N: t } : "A number, like 42 or -3.5.";
    case "B":
      return /^[A-Za-z0-9+/]+={0,2}$/.test(t) ? { B: t } : "Base64, like aGVsbG8=.";
    case "BOOL":
      return t === "true" || t === "false" ? { BOOL: t === "true" } : "true or false.";
    case "NULL":
      return { NULL: true };
    case "SS":
    case "NS": {
      const parts = [...new Set(t.split(",").map((p) => p.trim()).filter(Boolean))];
      if (!parts.length) return "One or more values, with commas between them.";
      if (type === "NS" && !parts.every((p) => NUMBER.test(p))) return "Numbers, with commas between them.";
      return { [type]: parts };
    }
    default: {
      try {
        const x = JSON.parse(t);
        if (type === "L" && !Array.isArray(x)) return "A JSON list, like [1, \"two\"].";
        if (type === "M" && (typeof x !== "object" || x === null || Array.isArray(x))) return "A JSON object, like {\"a\": 1}.";
        return typed(x);
      } catch {
        return "JSON that can be read.";
      }
    }
  }
}

/** A value as a form row's type and text. */
function toRow(v: Value): [string, string] {
  const [type, x] = Object.entries(v)[0] ?? ["S", ""];
  if (type === "SS" || type === "NS") return [type, (x as string[]).join(", ")];
  if (type === "L" || type === "M") return [type, JSON.stringify(plain(v))];
  if (type === "NULL") return ["NULL", ""];
  if (type === "BS") return ["L", JSON.stringify(x)];
  return [type, String(x)];
}

/** An item's key, as the text that tells it from the others. */
function keyText(info: TableInfo, item: Record_): string {
  return JSON.stringify([item[info.hash.name], info.range ? item[info.range.name] : null]);
}

function keyOf(info: TableInfo, item: Record_): Record_ {
  const key: Record_ = { [info.hash.name]: item[info.hash.name] };
  if (info.range) key[info.range.name] = item[info.range.name];
  return key;
}

function select(options: [string, string][], chosen?: string): HTMLSelectElement {
  return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
}

function segmented(labels: string[], chosen: number, onChange: (i: number) => void): { el: HTMLElement; value(): number } {
  let current = chosen;
  const buttons = labels.map((label, i) =>
    h("button", {
      type: "button",
      class: i === chosen ? "on" : null,
      onclick: () => {
        current = i;
        buttons.forEach((b, j) => b.classList.toggle("on", j === i));
        onChange(i);
      },
    }, label),
  );
  return { el: h("div", { class: "segmented", role: "group" }, buttons), value: () => current };
}

function itemsPath(info: TableInfo, rest = "items"): string {
  return `#/s/dynamodb/${encodeURIComponent(info.name)}/${rest}`;
}

// --- Exploring ------------------------------------------------------------------

const KEY_CONDITIONS: [string, string][] = [
  ["=", "Equal to"],
  ["<", "Less than"],
  ["<=", "Less than or equal to"],
  [">", "Greater than"],
  [">=", "Greater than or equal to"],
  ["between", "Between"],
  ["begins_with", "Begins with"],
];

const FILTER_CONDITIONS: [string, string][] = [
  ["=", "Equal to"],
  ["<>", "Not equal to"],
  ["<", "Less than"],
  ["<=", "Less than or equal to"],
  [">", "Greater than"],
  [">=", "Greater than or equal to"],
  ["contains", "Contains"],
  ["begins_with", "Begins with"],
  ["exists", "Exists"],
  ["not_exists", "Not exists"],
];

/** Scan or query with filters, the items found, and what can be done with them. */
export function explore(info: TableInfo): HTMLElement {
  const mode = segmented(["Scan", "Query"], 0, () => shape());
  const source = select([["", `Table: ${info.name}`], ...info.indexes.map((i): [string, string] => [i.name, `Index: ${i.name}`])]);
  const keys = () => {
    const index = info.indexes.find((i) => i.name === source.value);
    return index ? { hash: index.hash, range: index.range } : { hash: info.hash, range: info.range };
  };
  const hashValue = textInput({ mono: true });
  const rangeOp = select(KEY_CONDITIONS);
  const rangeValue = textInput({ mono: true });
  const rangeTo = textInput({ mono: true, placeholder: "and" });
  const hashLabel = h("label");
  const rangeLabel = h("label");
  const queryFields = h(
    "div",
    { class: "two" },
    h("div", { class: "field" }, hashLabel, hashValue),
    h("div", { class: "field" }, rangeLabel, h("div", { class: "inline" }, rangeOp, rangeValue, rangeTo)),
  );
  const problem = h("div", { class: "alert bad", hidden: true });

  interface Filter {
    el: HTMLElement;
    name: HTMLInputElement;
    op: HTMLSelectElement;
    type: HTMLSelectElement;
    value: HTMLInputElement;
  }
  const filters: Filter[] = [];
  const filterRows = h("div", { class: "filters" });
  const addFilter = () => {
    const f: Filter = {
      el: h("div", { class: "filter-row" }),
      name: textInput({ placeholder: "Attribute name", mono: true }),
      op: select(FILTER_CONDITIONS),
      type: select([["S", "String"], ["N", "Number"], ["BOOL", "Boolean"]]),
      value: textInput({ placeholder: "Value", mono: true }),
    };
    f.op.addEventListener("change", () => {
      const needs = !f.op.value.endsWith("exists");
      f.value.hidden = f.type.hidden = !needs;
    });
    f.el.append(f.name, f.op, f.type, f.value, button("Remove", () => {
      filters.splice(filters.indexOf(f), 1);
      f.el.remove();
    }));
    filters.push(f);
    filterRows.append(f.el);
  };

  const shape = () => {
    const query = mode.value() === 1;
    queryFields.hidden = !query;
    const k = keys();
    hashLabel.textContent = `${k.hash.name} (Partition key)`;
    rangeLabel.replaceChildren(k.range ? `${k.range.name} (Sort key)` : "No sort key", k.range ? h("span", { class: "optional" }, " - optional") : "");
    rangeOp.disabled = rangeValue.disabled = !k.range;
    rangeTo.hidden = rangeOp.value !== "between";
  };
  source.addEventListener("change", shape);
  rangeOp.addEventListener("change", shape);

  let found: Record_[] = [];
  let next: Record_ | null = null;
  let read = 0;
  const summary = h("div", { class: "alert info", hidden: true });

  const columns = (): string[] => {
    const first = [info.hash.name, ...(info.range ? [info.range.name] : [])];
    const others = new Set<string>();
    for (const item of found) for (const name of Object.keys(item)) if (!first.includes(name)) others.add(name);
    return [...first, ...[...others].sort().slice(0, COLUMNS)];
  };
  const byKey = () => new Map(found.map((item) => [keyText(info, item), item]));
  const deleteButton = iconButton("trash", "Delete", () => removeChosen(), "danger");
  deleteButton.disabled = true;
  const list = table(
    columns,
    () => {
      const names = columns();
      return found.map((item) => ({
        key: keyText(info, item),
        cells: names.map((n) => shown(item[n])),
        mono: names.map((_, i) => i),
        open: () => openItem(item),
      }));
    },
    () => empty(read ? "No items match" : "No items yet", read ? "Try other values or filters." : "Create one, or put one from your code:", read ? undefined : `aws dynamodb put-item --table-name ${info.name} --item '{"${info.hash.name}": {"${info.hash.type}": "1"}}'`),
    {
      select: true,
      onSelect: (chosen) => {
        deleteButton.disabled = !chosen.length;
        deleteButton.lastChild!.textContent = chosen.length ? `Delete (${chosen.length})` : "Delete";
      },
    },
  );
  const more = button("Load more", () => void run(true));
  more.hidden = true;

  /** Scan or Query, with the expressions built from the form. */
  async function run(more_ = false): Promise<void> {
    problem.hidden = true;
    const names: Record<string, string> = {};
    const values: Record<string, Value> = {};
    const name = (n: string) => {
      const id = `#n${Object.keys(names).length}`;
      names[id] = n;
      return id;
    };
    const value = (type: string, text: string): string => {
      const v = type === "BOOL" ? { BOOL: text.trim() === "true" } : { [type]: type === "N" ? text.trim() : text };
      if (type === "N" && !NUMBER.test(text.trim())) throw new Error(`"${text}" isn't a number.`);
      const id = `:v${Object.keys(values).length}`;
      values[id] = v;
      return id;
    };
    const input: Record<string, unknown> = { TableName: info.name, Limit: PAGE };
    try {
      if (source.value) input.IndexName = source.value;
      if (mode.value() === 1) {
        const k = keys();
        if (!hashValue.value) throw new Error(`A query needs a value for ${k.hash.name}.`);
        let condition = `${name(k.hash.name)} = ${value(k.hash.type, hashValue.value)}`;
        if (k.range && rangeValue.value) {
          const r = name(k.range.name);
          const op = rangeOp.value;
          condition +=
            op === "between"
              ? ` AND ${r} BETWEEN ${value(k.range.type, rangeValue.value)} AND ${value(k.range.type, rangeTo.value)}`
              : op === "begins_with"
                ? ` AND begins_with(${r}, ${value(k.range.type, rangeValue.value)})`
                : ` AND ${r} ${op} ${value(k.range.type, rangeValue.value)}`;
        }
        input.KeyConditionExpression = condition;
      }
      const parts = filters
        .filter((f) => f.name.value.trim())
        .map((f) => {
          const n = name(f.name.value.trim());
          const op = f.op.value;
          if (op === "exists") return `attribute_exists(${n})`;
          if (op === "not_exists") return `attribute_not_exists(${n})`;
          const v = value(f.type.value, f.value.value);
          return op === "contains" || op === "begins_with" ? `${op}(${n}, ${v})` : `${n} ${op} ${v}`;
        });
      if (parts.length) input.FilterExpression = parts.join(" AND ");
    } catch (e) {
      problem.textContent = (e as Error).message;
      problem.hidden = false;
      return;
    }
    if (Object.keys(names).length) input.ExpressionAttributeNames = names;
    if (Object.keys(values).length) input.ExpressionAttributeValues = values;
    if (more_ && next) input.ExclusiveStartKey = next;
    try {
      const answer: Answer = await dynamodb(mode.value() === 1 ? "Query" : "Scan", input);
      found = more_ ? found.concat(answer.Items ?? []) : (answer.Items ?? []);
      read = (more_ ? read : 0) + (answer.ScannedCount ?? 0);
      next = answer.LastEvaluatedKey ?? null;
    } catch (e) {
      problem.textContent = (e as Error).message;
      problem.hidden = false;
      return;
    }
    more.hidden = !next;
    summary.hidden = false;
    summary.textContent = `Completed. Items returned: ${found.length} · Items read: ${read}${next ? " · More to load" : ""}`;
    list.update();
    const count = results.querySelector("h2 .count");
    if (count) count.textContent = ` (${found.length}${next ? "+" : ""})`;
  }

  function openItem(item: Record_): void {
    const key = encodeURIComponent(JSON.stringify(keyOf(info, item)));
    const text = JSON.stringify(item, null, 2);
    openDrawer(
      shown(item[info.hash.name]) + (info.range ? ` · ${shown(item[info.range.name])}` : ""),
      h(
        "div",
        { class: "actions" },
        iconButton("sliders", "Edit", () => (location.hash = itemsPath(info, `+edit/${key}`)), "primary"),
        iconButton("copy", "Duplicate", () => (location.hash = itemsPath(info, `+copy/${key}`))),
        iconButton("trash", "Delete", () => removeItems([item]), "danger"),
      ),
      h("h3", null, "Item", button([" Copy JSON"], (e) => void copy(text, e.currentTarget as HTMLElement), "link")),
      h("pre", null, text),
    );
  }

  function removeItems(items: Record_[]): void {
    confirmDanger({
      title: items.length === 1 ? "Delete this item?" : `Delete ${items.length} items?`,
      warning: "Deleted items can't be brought back.",
      typeName: items.length > 1 ? "delete" : undefined,
      action: "Delete",
      run: async () => {
        // BatchWriteItem takes 25 at a time.
        for (let i = 0; i < items.length; i += 25) {
          const requests = items.slice(i, i + 25).map((item) => ({ DeleteRequest: { Key: keyOf(info, item) } }));
          await dynamodb("BatchWriteItem", { RequestItems: { [info.name]: requests } });
        }
        closeDrawer();
        notice(items.length === 1 ? "Deleted the item" : `Deleted ${items.length} items`);
        void run();
      },
    });
  }

  function removeChosen(): void {
    const all = byKey();
    removeItems(list.selected().map((k) => all.get(String(k))).filter((x): x is Record_ => Boolean(x)));
  }

  const results = container(
    "Items returned",
    {
      count: 0,
      actions: [
        iconButton("refresh", "Refresh", () => void run()),
        deleteButton,
        iconButton("plus", "Create item", () => (location.hash = itemsPath(info, "+item")), "primary"),
      ],
    },
    list.el,
    h("div", { class: "more" }, more),
  );
  addFilter();
  shape();
  void run();
  return h(
    "div",
    null,
    container(
      "Scan or query items",
      { actions: [mode.el] },
      h(
        "div",
        { class: "body" },
        problem,
        h("div", { class: "two" }, field("Table or index", source).el, h("div")),
        queryFields,
        h("h3", { class: "sub" }, "Filters ", h("span", { class: "optional" }, "- optional")),
        filterRows,
        h(
          "div",
          { class: "row-actions" },
          button("Add filter", addFilter),
          h("span", { class: "grow" }),
          button("Reset", () => {
            hashValue.value = rangeValue.value = rangeTo.value = "";
            filters.splice(0).forEach((f) => f.el.remove());
            addFilter();
            void run();
          }),
          button("Run", () => void run(), "primary"),
        ),
      ),
    ),
    summary,
    results,
  );
}

// --- The editor -------------------------------------------------------------------

/** `+item`: a new item; `+edit/<key>`: change one; `+copy/<key>`: a new one from it. */
export async function editor(main: HTMLElement, info: TableInfo, what: string): Promise<void> {
  const [kind, keyJson] = [what.split("/")[0], decodeURIComponent(what.split("/").slice(1).join("/"))];
  const editing = kind === "+edit";
  let start: Record_ = {};
  if (keyJson) {
    try {
      start = (await dynamodb("GetItem", { TableName: info.name, Key: JSON.parse(keyJson) })).Item ?? {};
    } catch (e) {
      notice((e as Error).message, "bad");
    }
  }
  const keyNames = [info.hash, ...(info.range ? [info.range] : [])];

  interface Row {
    el: HTMLElement;
    name: HTMLInputElement;
    value: HTMLInputElement;
    type: HTMLSelectElement;
    error: HTMLElement;
    key: boolean;
  }
  const rows: Row[] = [];
  const body = h("tbody");
  const addRow = (name: string, value: Value | null, key: Key | null) => {
    const [type, text] = value ? toRow(value) : [key?.type ?? "S", ""];
    const row: Row = {
      el: h("tr"),
      name: textInput({ value: name, mono: true, placeholder: "Attribute name" }),
      value: textInput({ value: text, mono: true }),
      type: select(key ? TYPES.filter(([t]) => t === key.type) : TYPES, type),
      error: h("div", { class: "field-error", hidden: true }),
      key: Boolean(key),
    };
    row.name.readOnly = row.key;
    row.value.readOnly = row.key && editing;
    const hideValue = () => (row.value.hidden = row.type.value === "NULL");
    row.type.addEventListener("change", hideValue);
    hideValue();
    row.el.append(
      h("td", null, row.name),
      h("td", null, row.value, row.error),
      h("td", null, row.type),
      h(
        "td",
        null,
        key
          ? h("span", { class: "tag" }, key === info.hash ? "Partition key" : "Sort key")
          : button("Remove", () => {
              rows.splice(rows.indexOf(row), 1);
              row.el.remove();
            }, "link"),
      ),
    );
    rows.push(row);
    body.append(row.el);
  };
  for (const k of keyNames) addRow(k.name, start[k.name] ?? null, k);
  for (const [name, value] of Object.entries(start)) if (!keyNames.some((k) => k.name === name)) addRow(name, value, null);

  /** The item the form holds, or marks what's wrong and gives null. */
  const fromForm = (): Record_ | null => {
    const item: Record_ = {};
    let ok = true;
    for (const row of rows) {
      const name = row.name.value.trim();
      const value = fromRow(row.type.value, row.value.value);
      const problem = !name ? "A name is needed." : name in item ? "This name is used twice." : typeof value === "string" ? value : null;
      row.error.hidden = !problem;
      row.error.textContent = problem ? `⚠ ${problem}` : "";
      if (problem) ok = false;
      else item[name] = value as Value;
    }
    return ok ? item : null;
  };

  const json = h("textarea", { class: "input mono code", rows: 16, spellcheck: "false" });
  const jsonError = h("div", { class: "field-error", hidden: true });
  const fromJson = (): Record_ | null => {
    try {
      const item = JSON.parse(json.value) as Record_;
      if (typeof item !== "object" || item === null || Array.isArray(item)) throw new Error("An object of attributes is needed.");
      for (const k of keyNames) if (!item[k.name]?.[k.type]) throw new Error(`${k.name} needs a ${k.type} value: {"${k.type}": "…"}.`);
      jsonError.hidden = true;
      return item;
    } catch (e) {
      jsonError.hidden = false;
      jsonError.textContent = `⚠ ${(e as Error).message}`;
      return null;
    }
  };
  const formView = h("div", null, h("table", { class: "attributes" }, h("thead", null, h("tr", null, h("th", null, "Attribute name"), h("th", null, "Value"), h("th", null, "Type"), h("th"))), body), h("div", { class: "row-actions" }, iconButton("plus", "Add attribute", () => addRow("", null, null))));
  const jsonView = h("div", { hidden: true }, h("p", { class: "muted" }, "The item in DynamoDB JSON: each value with its type, like {\"S\": \"text\"} or {\"N\": \"42\"}."), json, jsonError);
  const view = segmented(["Form", "JSON view"], 0, (i) => {
    if (i === 1) {
      const item = fromForm();
      if (!item) {
        notice("Fix the form first", "bad");
        view.el.querySelectorAll("button").forEach((b, j) => b.classList.toggle("on", j === 0));
        return;
      }
      json.value = JSON.stringify(item, null, 2);
    } else {
      const item = fromJson();
      if (!item) {
        view.el.querySelectorAll("button").forEach((b, j) => b.classList.toggle("on", j === 1));
        return;
      }
      rows.splice(0).forEach((r) => r.el.remove());
      for (const k of keyNames) addRow(k.name, item[k.name] ?? null, k);
      for (const [name, value] of Object.entries(item)) if (!keyNames.some((k) => k.name === name)) addRow(name, value, null);
    }
    formView.hidden = i === 1;
    jsonView.hidden = i === 0;
  });
  const jsonShown = () => !jsonView.hidden;

  const save = async () => {
    const item = jsonShown() ? fromJson() : fromForm();
    if (!item) return;
    const input: Record<string, unknown> = { TableName: info.name, Item: item };
    if (!editing) {
      // A new item doesn't overwrite one with the same key.
      input.ConditionExpression = "attribute_not_exists(#k)";
      input.ExpressionAttributeNames = { "#k": info.hash.name };
    }
    try {
      await dynamodb("PutItem", input);
    } catch (e) {
      const message = (e as Error).message;
      notice(/conditional/i.test(message) ? "An item with this key is already there: edit it instead." : message, "bad");
      return;
    }
    notice(editing ? "Saved the item" : "Created the item");
    location.hash = itemsPath(info);
  };

  const title = editing ? "Edit item" : "Create item";
  main.replaceChildren(
    crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [info.name, itemsPath(info)], [title, null]),
    heading(
      h("span", { class: "with-tile" }, serviceTile("dynamodb", 40), title),
      editing ? "Its key can't change; everything else can. Saved with PutItem." : "The key attributes come first; add any others. Saved with PutItem.",
      view.el,
    ),
    container("Attributes", {}, h("div", { class: "body" }, formView, jsonView)),
    h("div", { class: "form-actions" }, button("Cancel", () => (location.hash = itemsPath(info)), "link"), button(editing ? "Save changes" : "Create item", () => void save(), "primary")),
  );
}
