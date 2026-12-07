// A DynamoDB table's items: exploring them with Scan or Query and
// filters, and an editor to create, edit or duplicate one, as a form with
// a type per attribute or as DynamoDB JSON. Everything goes through
// DynamoDB's own API (Scan, Query, PutItem, GetItem, BatchWriteItem).

import { useCallback, useEffect, useState } from "react";
import Alert from "@cloudscape-design/components/alert";
import Badge from "@cloudscape-design/components/badge";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ColumnLayout from "@cloudscape-design/components/column-layout";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Form from "@cloudscape-design/components/form";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import SegmentedControl from "@cloudscape-design/components/segmented-control";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import Textarea from "@cloudscape-design/components/textarea";
import { type Answer, dynamodb } from "./aws";
import { Crumbs, closeDrawer, notice, openDrawer } from "./frame";
import { copy } from "./format";
import { Code, DataTable, Empty, PageHeader, confirmDanger } from "./ui";

/** An attribute value in DynamoDB JSON: `{"S": "ada"}`. */
export type Value = Record<string, unknown>;
export type Item = Record<string, Value>;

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

/** Items read per request, as cloud consoles do. */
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
      return Object.fromEntries(Object.entries(x as Item).map(([k, inner]) => [k, plain(inner)]));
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
  if (type === "S" || type === "N" || type === "B" || type === "BOOL") return String(x);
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
        if (type === "L" && !Array.isArray(x)) return 'A JSON list, like [1, "two"].';
        if (type === "M" && (typeof x !== "object" || x === null || Array.isArray(x))) return 'A JSON object, like {"a": 1}.';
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
function keyText(info: TableInfo, item: Item): string {
  return JSON.stringify([item[info.hash.name], info.range ? item[info.range.name] : null]);
}

function keyOf(info: TableInfo, item: Item): Item {
  const key: Item = { [info.hash.name]: item[info.hash.name] };
  if (info.range) key[info.range.name] = item[info.range.name];
  return key;
}

function itemsPath(info: TableInfo, rest = "items"): string {
  return `#/s/dynamodb/${encodeURIComponent(info.name)}/${rest}`;
}

type Option = { value: string; label: string };
const options = (pairs: [string, string][]): Option[] => pairs.map(([value, label]) => ({ value, label }));

/** A Select over value/label pairs, by value. */
function Choose({ value, choices, onChange, label, disabled }: { value: string; choices: Option[]; onChange(v: string): void; label: string; disabled?: boolean }) {
  return (
    <Select
      selectedOption={choices.find((o) => o.value === value) ?? choices[0]}
      options={choices}
      onChange={({ detail }) => onChange(String(detail.selectedOption.value))}
      ariaLabel={label}
      disabled={disabled}
    />
  );
}

// --- Exploring ------------------------------------------------------------------

const KEY_CONDITIONS = options([
  ["=", "Equal to"],
  ["<", "Less than"],
  ["<=", "Less than or equal to"],
  [">", "Greater than"],
  [">=", "Greater than or equal to"],
  ["between", "Between"],
  ["begins_with", "Begins with"],
]);

const FILTER_CONDITIONS = options([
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
]);

const FILTER_TYPES = options([
  ["S", "String"],
  ["N", "Number"],
  ["BOOL", "Boolean"],
]);

interface Filter {
  id: number;
  name: string;
  op: string;
  type: string;
  value: string;
}

let filterIds = 0;
const newFilter = (): Filter => ({ id: ++filterIds, name: "", op: "=", type: "S", value: "" });

interface Found {
  items: Item[];
  read: number;
  next: Item | null;
}

/** Scan or query with filters, the items found, and what can be done with them. */
export function Explore({ table: info }: { table: TableInfo }) {
  const [mode, setMode] = useState<"scan" | "query">("scan");
  const [source, setSource] = useState("");
  const [hashValue, setHashValue] = useState("");
  const [rangeOp, setRangeOp] = useState("=");
  const [rangeValue, setRangeValue] = useState("");
  const [rangeTo, setRangeTo] = useState("");
  const [filters, setFilters] = useState<Filter[]>(() => [newFilter()]);
  const [problem, setProblem] = useState("");
  const [found, setFound] = useState<Found | null>(null);
  const [busy, setBusy] = useState(false);
  const [chosen, setChosen] = useState<Item[]>([]);

  const index = info.indexes.find((i) => i.name === source);
  const keys = index ? { hash: index.hash, range: index.range } : { hash: info.hash, range: info.range };
  const setFilter = (id: number, change: Partial<Filter>) => setFilters((all) => all.map((f) => (f.id === id ? { ...f, ...change } : f)));

  /** Scan or Query, with the expressions built from the form. */
  const run = useCallback(
    async (more: boolean, form: { mode: string; source: string; hashValue: string; rangeOp: string; rangeValue: string; rangeTo: string; filters: Filter[] }, before: Found | null) => {
      setProblem("");
      const names: Record<string, string> = {};
      const values: Record<string, Value> = {};
      const name = (n: string) => {
        const id = `#n${Object.keys(names).length}`;
        names[id] = n;
        return id;
      };
      const value = (type: string, text: string): string => {
        if (type === "N" && !NUMBER.test(text.trim())) throw new Error(`"${text}" isn't a number.`);
        const v = type === "BOOL" ? { BOOL: text.trim() === "true" } : { [type]: type === "N" ? text.trim() : text };
        const id = `:v${Object.keys(values).length}`;
        values[id] = v;
        return id;
      };
      const input: Record<string, unknown> = { TableName: info.name, Limit: PAGE };
      try {
        const idx = info.indexes.find((i) => i.name === form.source);
        const k = idx ? { hash: idx.hash, range: idx.range } : { hash: info.hash, range: info.range };
        if (idx) input.IndexName = idx.name;
        if (form.mode === "query") {
          if (!form.hashValue) throw new Error(`A query needs a value for ${k.hash.name}.`);
          let condition = `${name(k.hash.name)} = ${value(k.hash.type, form.hashValue)}`;
          if (k.range && form.rangeValue) {
            const r = name(k.range.name);
            const op = form.rangeOp;
            condition +=
              op === "between"
                ? ` AND ${r} BETWEEN ${value(k.range.type, form.rangeValue)} AND ${value(k.range.type, form.rangeTo)}`
                : op === "begins_with"
                  ? ` AND begins_with(${r}, ${value(k.range.type, form.rangeValue)})`
                  : ` AND ${r} ${op} ${value(k.range.type, form.rangeValue)}`;
          }
          input.KeyConditionExpression = condition;
        }
        const parts = form.filters
          .filter((f) => f.name.trim())
          .map((f) => {
            const n = name(f.name.trim());
            if (f.op === "exists") return `attribute_exists(${n})`;
            if (f.op === "not_exists") return `attribute_not_exists(${n})`;
            const v = value(f.type, f.value);
            return f.op === "contains" || f.op === "begins_with" ? `${f.op}(${n}, ${v})` : `${n} ${f.op} ${v}`;
          });
        if (parts.length) input.FilterExpression = parts.join(" AND ");
      } catch (e) {
        setProblem((e as Error).message);
        return;
      }
      if (Object.keys(names).length) input.ExpressionAttributeNames = names;
      if (Object.keys(values).length) input.ExpressionAttributeValues = values;
      if (more && before?.next) input.ExclusiveStartKey = before.next;
      setBusy(true);
      try {
        const answer: Answer = await dynamodb(form.mode === "query" ? "Query" : "Scan", input);
        setFound({
          items: more && before ? before.items.concat(answer.Items ?? []) : (answer.Items ?? []),
          read: (more && before ? before.read : 0) + Number(answer.ScannedCount ?? 0),
          next: answer.LastEvaluatedKey ?? null,
        });
        if (!more) setChosen([]);
      } catch (e) {
        setProblem((e as Error).message);
      }
      setBusy(false);
    },
    [info],
  );

  const form = { mode, source, hashValue, rangeOp, rangeValue, rangeTo, filters };
  const go = (more = false) => void run(more, form, found);
  useEffect(() => {
    void run(false, { mode: "scan", source: "", hashValue: "", rangeOp: "=", rangeValue: "", rangeTo: "", filters: [] }, null);
  }, [run]);

  const items = found?.items ?? [];
  const first = [info.hash.name, ...(info.range ? [info.range.name] : [])];
  const others = new Set<string>();
  for (const item of items) for (const n of Object.keys(item)) if (!first.includes(n)) others.add(n);
  const names = [...first, ...[...others].sort().slice(0, COLUMNS)];

  const removeItems = (gone: Item[]) =>
    confirmDanger({
      title: gone.length === 1 ? "Delete this item?" : `Delete ${gone.length} items?`,
      warning: "Deleted items can't be brought back.",
      typeName: gone.length > 1 ? "delete" : undefined,
      action: "Delete",
      run: async () => {
        // BatchWriteItem takes 25 at a time.
        for (let i = 0; i < gone.length; i += 25) {
          const requests = gone.slice(i, i + 25).map((item) => ({ DeleteRequest: { Key: keyOf(info, item) } }));
          await dynamodb("BatchWriteItem", { RequestItems: { [info.name]: requests } });
        }
        closeDrawer();
        notice(gone.length === 1 ? "Deleted the item" : `Deleted ${gone.length} items`);
        go();
      },
    });

  const openItem = (item: Item) => {
    const key = encodeURIComponent(JSON.stringify(keyOf(info, item)));
    const text = JSON.stringify(item, null, 2);
    openDrawer(
      shown(item[info.hash.name]) + (info.range ? ` · ${shown(item[info.range.name])}` : ""),
      <SpaceBetween size="m">
        <SpaceBetween direction="horizontal" size="xs">
          <Button variant="primary" iconName="edit" onClick={() => (location.hash = itemsPath(info, `+edit/${key}`))}>
            Edit
          </Button>
          <Button iconName="copy" onClick={() => (location.hash = itemsPath(info, `+copy/${key}`))}>
            Duplicate
          </Button>
          <Button iconName="remove" onClick={() => removeItems([item])}>
            Delete
          </Button>
        </SpaceBetween>
        <Header
          variant="h3"
          actions={
            <Button variant="inline-link" iconName="copy" onClick={() => void copy(text).then(() => notice("Copied the item's JSON"))}>
              Copy JSON
            </Button>
          }
        >
          Item
        </Header>
        <Code>{text}</Code>
      </SpaceBetween>,
    );
  };

  return (
    <SpaceBetween size="l">
      <Container
        header={
          <Header
            actions={
              <SegmentedControl
                selectedId={mode}
                options={[
                  { id: "scan", text: "Scan" },
                  { id: "query", text: "Query" },
                ]}
                onChange={({ detail }) => setMode(detail.selectedId as "scan" | "query")}
                label="Scan or query"
              />
            }
          >
            Scan or query items
          </Header>
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            go();
          }}
        >
          <SpaceBetween size="m">
            {problem ? <Alert type="error">{problem}</Alert> : null}
            <ColumnLayout columns={2}>
              <FormField label="Table or index">
                <Choose
                  value={source}
                  label="Table or index"
                  choices={[{ value: "", label: `Table: ${info.name}` }, ...info.indexes.map((i) => ({ value: i.name, label: `Index: ${i.name}` }))]}
                  onChange={setSource}
                />
              </FormField>
            </ColumnLayout>
            {mode === "query" ? (
              <ColumnLayout columns={2}>
                <FormField label={`${keys.hash.name} (Partition key)`}>
                  <Input value={hashValue} onChange={({ detail }) => setHashValue(detail.value)} className="mono" />
                </FormField>
                <FormField label={keys.range ? `${keys.range.name} (Sort key)` : "No sort key"} description={keys.range ? "Optional" : undefined}>
                  <div className="inline">
                    <Choose value={rangeOp} label="Sort key condition" choices={KEY_CONDITIONS} onChange={setRangeOp} disabled={!keys.range} />
                    <Input value={rangeValue} onChange={({ detail }) => setRangeValue(detail.value)} disabled={!keys.range} ariaLabel="Sort key value" />
                    {rangeOp === "between" ? <Input value={rangeTo} onChange={({ detail }) => setRangeTo(detail.value)} placeholder="and" ariaLabel="Up to" /> : null}
                  </div>
                </FormField>
              </ColumnLayout>
            ) : null}
            <FormField label="Filters" description="Optional: only items that match all of them.">
              <SpaceBetween size="xs">
                {filters.map((f) => {
                  const needs = !f.op.endsWith("exists");
                  return (
                    <div key={f.id} className="filter-row">
                      <Input value={f.name} placeholder="Attribute name" ariaLabel="Attribute name" onChange={({ detail }) => setFilter(f.id, { name: detail.value })} />
                      <Choose value={f.op} label="Condition" choices={FILTER_CONDITIONS} onChange={(op) => setFilter(f.id, { op })} />
                      {needs ? <Choose value={f.type} label="Type" choices={FILTER_TYPES} onChange={(type) => setFilter(f.id, { type })} /> : null}
                      {needs ? <Input value={f.value} placeholder="Value" ariaLabel="Value" onChange={({ detail }) => setFilter(f.id, { value: detail.value })} /> : null}
                      <Button onClick={() => setFilters(filters.filter((x) => x.id !== f.id))}>Remove</Button>
                    </div>
                  );
                })}
              </SpaceBetween>
            </FormField>
            <div className="row-actions">
              <Button formAction="none" onClick={() => setFilters([...filters, newFilter()])}>
                Add filter
              </Button>
              <span className="grow" />
              <Button
                formAction="none"
                onClick={() => {
                  setHashValue("");
                  setRangeValue("");
                  setRangeTo("");
                  const fresh = [newFilter()];
                  setFilters(fresh);
                  void run(false, { ...form, hashValue: "", rangeValue: "", rangeTo: "", filters: fresh }, null);
                }}
              >
                Reset
              </Button>
              <Button variant="primary" formAction="none" loading={busy} onClick={() => go()}>
                Run
              </Button>
            </div>
          </SpaceBetween>
          <button type="submit" hidden />
        </form>
      </Container>
      {found ? (
        <Alert type="info">
          Completed. Items returned: {found.items.length} · Items read: {found.read}
          {found.next ? " · More to load" : ""}
        </Alert>
      ) : null}
      <DataTable<Item>
        id={`dynamodb.items.${info.name}`}
        title="Items returned"
        counter={`(${items.length}${found?.next ? "+" : ""})`}
        items={items}
        loading={!found && !problem}
        unsorted
        trackBy={(item) => keyText(info, item)}
        select="multi"
        selected={chosen}
        onSelect={setChosen}
        onOpen={openItem}
        columns={names.map((n) => ({ id: `a:${n}`, header: n, cell: (item: Item) => <span className="mono">{shown(item[n])}</span> }))}
        actions={
          <>
            <Button iconName="refresh" ariaLabel="Refresh" onClick={() => go()} />
            <Button iconName="remove" disabled={!chosen.length} onClick={() => removeItems(chosen)}>
              {chosen.length ? `Delete (${chosen.length})` : "Delete"}
            </Button>
            <Button variant="primary" iconName="add-plus" onClick={() => (location.hash = itemsPath(info, "+item"))}>
              Create item
            </Button>
          </>
        }
        footer={
          found?.next ? (
            <Box textAlign="center">
              <Button onClick={() => go(true)} loading={busy}>
                Load more
              </Button>
            </Box>
          ) : undefined
        }
        empty={
          found?.read ? (
            <Empty title="No items match" line="Try other values or filters." />
          ) : (
            <Empty
              title="No items yet"
              line="Create one, or put one from your code:"
              command={`aws dynamodb put-item --table-name ${info.name} --item '{"${info.hash.name}": {"${info.hash.type}": "1"}}'`}
            />
          )
        }
      />
    </SpaceBetween>
  );
}

// --- The editor -------------------------------------------------------------------

interface Row {
  id: number;
  name: string;
  type: string;
  text: string;
  key: Key | null;
}

let rowIds = 0;

function rowsOf(info: TableInfo, item: Item): Row[] {
  const keys = [info.hash, ...(info.range ? [info.range] : [])];
  const row = (name: string, value: Value | null, key: Key | null): Row => {
    const [type, text] = value ? toRow(value) : [key?.type ?? "S", ""];
    return { id: ++rowIds, name, type, text, key };
  };
  return [...keys.map((k) => row(k.name, item[k.name] ?? null, k)), ...Object.entries(item).filter(([n]) => !keys.some((k) => k.name === n)).map(([n, v]) => row(n, v, null))];
}

/** The item the rows hold, or each row's problem. */
function fromRows(rows: Row[]): { item: Item | null; problems: Record<number, string> } {
  const item: Item = {};
  const problems: Record<number, string> = {};
  for (const row of rows) {
    const name = row.name.trim();
    const value = fromRow(row.type, row.text);
    const problem = !name ? "A name is needed." : name in item ? "This name is used twice." : typeof value === "string" ? value : null;
    if (problem) problems[row.id] = problem;
    else item[name] = value as Value;
  }
  return { item: Object.keys(problems).length ? null : item, problems };
}

/** `+item`: a new item; `+edit/<key>`: change one; `+copy/<key>`: a new one from it. */
export function ItemEditor({ table: info, tab }: { table: TableInfo; tab: string }) {
  const [kind, ...rest] = tab.split("/");
  const keyJson = decodeURIComponent(rest.join("/"));
  const editing = kind === "+edit";
  const keys = [info.hash, ...(info.range ? [info.range] : [])];
  const [rows, setRows] = useState<Row[] | null>(keyJson ? null : rowsOf(info, {}));
  const [view, setView] = useState<"form" | "json">("form");
  const [json, setJson] = useState("");
  const [problems, setProblems] = useState<Record<number, string>>({});
  const [jsonProblem, setJsonProblem] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!keyJson) return;
    void (async () => {
      let start: Item = {};
      try {
        start = (await dynamodb("GetItem", { TableName: info.name, Key: JSON.parse(keyJson) })).Item ?? {};
      } catch (e) {
        notice((e as Error).message, "bad");
      }
      setRows(rowsOf(info, start));
    })();
  }, [info, keyJson]);

  const setRow = (id: number, change: Partial<Row>) => setRows((all) => (all ?? []).map((r) => (r.id === id ? { ...r, ...change } : r)));

  const fromJson = (): Item | null => {
    try {
      const item = JSON.parse(json) as Item;
      if (typeof item !== "object" || item === null || Array.isArray(item)) throw new Error("An object of attributes is needed.");
      for (const k of keys) if (!item[k.name]?.[k.type]) throw new Error(`${k.name} needs a ${k.type} value: {"${k.type}": "…"}.`);
      setJsonProblem("");
      return item;
    } catch (e) {
      setJsonProblem((e as Error).message);
      return null;
    }
  };
  const fromForm = (): Item | null => {
    const { item, problems: p } = fromRows(rows ?? []);
    setProblems(p);
    return item;
  };

  const switchView = (to: "form" | "json") => {
    if (to === view) return;
    if (to === "json") {
      const item = fromForm();
      if (!item) return notice("Fix the form first", "bad");
      setJson(JSON.stringify(item, null, 2));
    } else {
      const item = fromJson();
      if (!item) return;
      setRows(rowsOf(info, item));
    }
    setView(to);
  };

  const save = async () => {
    const item = view === "json" ? fromJson() : fromForm();
    if (!item) return;
    const input: Record<string, unknown> = { TableName: info.name, Item: item };
    if (!editing) {
      // A new item doesn't overwrite one with the same key.
      input.ConditionExpression = "attribute_not_exists(#k)";
      input.ExpressionAttributeNames = { "#k": info.hash.name };
    }
    setBusy(true);
    try {
      await dynamodb("PutItem", input);
    } catch (e) {
      const message = (e as Error).message;
      notice(/conditional/i.test(message) ? "An item with this key is already there: edit it instead." : message, "bad");
      setBusy(false);
      return;
    }
    notice(editing ? "Saved the item" : "Created the item");
    location.hash = itemsPath(info);
  };

  const title = editing ? "Edit item" : "Create item";
  return (
    <ContentLayout
      header={
        <PageHeader
          title={title}
          service="dynamodb"
          about={editing ? "Its key can't change; everything else can. Saved with PutItem." : "The key attributes come first; add any others. Saved with PutItem."}
        />
      }
      breadcrumbs={
        <Crumbs
          parts={[
            ["DynamoDB", "#/s/dynamodb"],
            ["Tables", "#/s/dynamodb"],
            [info.name, itemsPath(info)],
            [title, null],
          ]}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Form
          actions={
            <SpaceBetween direction="horizontal" size="xs">
              <Button variant="link" formAction="none" onClick={() => (location.hash = itemsPath(info))}>
                Cancel
              </Button>
              <Button variant="primary" loading={busy} disabled={!rows}>
                {editing ? "Save changes" : "Create item"}
              </Button>
            </SpaceBetween>
          }
        >
          <Container
            header={
              <Header
                actions={
                  <SegmentedControl
                    selectedId={view}
                    options={[
                      { id: "form", text: "Form" },
                      { id: "json", text: "JSON view" },
                    ]}
                    onChange={({ detail }) => switchView(detail.selectedId as "form" | "json")}
                    label="View"
                  />
                }
              >
                Attributes
              </Header>
            }
          >
            {!rows ? (
              <Box color="text-body-secondary">Loading…</Box>
            ) : view === "json" ? (
              <FormField label="The item in DynamoDB JSON" description='Each value with its type, like {"S": "text"} or {"N": "42"}.' errorText={jsonProblem || undefined} stretch>
                <Textarea value={json} onChange={({ detail }) => setJson(detail.value)} rows={16} spellcheck={false} className="mono" />
              </FormField>
            ) : (
              <SpaceBetween size="s">
                <table className="attributes">
                  <thead>
                    <tr>
                      <th>Attribute name</th>
                      <th>Value</th>
                      <th>Type</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((row) => (
                      <tr key={row.id}>
                        <td>
                          <Input value={row.name} readOnly={Boolean(row.key)} placeholder="Attribute name" ariaLabel="Attribute name" onChange={({ detail }) => setRow(row.id, { name: detail.value })} />
                        </td>
                        <td>
                          <FormField errorText={problems[row.id]} stretch>
                            {row.type === "NULL" ? (
                              <Box color="text-body-secondary">null</Box>
                            ) : (
                              <Input value={row.text} readOnly={Boolean(row.key) && editing} ariaLabel={`Value of ${row.name || "the attribute"}`} onChange={({ detail }) => setRow(row.id, { text: detail.value })} />
                            )}
                          </FormField>
                        </td>
                        <td>
                          <Choose
                            value={row.type}
                            label="Type"
                            choices={options(row.key ? TYPES.filter(([t]) => t === row.key!.type) : TYPES)}
                            onChange={(type) => setRow(row.id, { type })}
                            disabled={Boolean(row.key)}
                          />
                        </td>
                        <td>
                          {row.key ? (
                            <Badge>{row.key === info.hash ? "Partition key" : "Sort key"}</Badge>
                          ) : (
                            <Button variant="inline-link" formAction="none" onClick={() => setRows(rows.filter((r) => r.id !== row.id))}>
                              Remove
                            </Button>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <Button iconName="add-plus" formAction="none" onClick={() => setRows([...rows, { id: ++rowIds, name: "", type: "S", text: "", key: null }])}>
                  Add attribute
                </Button>
              </SpaceBetween>
            )}
          </Container>
        </Form>
      </form>
    </ContentLayout>
  );
}
