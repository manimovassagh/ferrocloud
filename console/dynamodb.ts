// DynamoDB's browser: Create table as a full page, and a table's page
// with tabs: Overview, Indexes, Monitoring (graphs from CloudWatch),
// Explore items (items.ts) and Additional settings (TTL, tags). All of
// it goes through DynamoDB's and CloudWatch's own APIs.
// Pages: #/s/dynamodb/+create, #/s/dynamodb/<table>/<tab>, and
// #/s/dynamodb/<table>/+item, +edit/<key>, +copy/<key>.

import { type Answer, dynamodb } from "./aws";
import { serviceTile } from "./catalog";
import { confirmDanger, dialog } from "./dialog";
import { bytes, copy, h } from "./dom";
import { button, container, crumbs, empty, heading, iconButton, notice, openDrawer, table } from "./frame";
import { field, radioTiles, textInput } from "./form";
import { editor, explore, type Key, type TableInfo } from "./items";
import { monitoring } from "./monitoring";
import type { Browser, Update } from "./types";

const TABS: [string, string][] = [
  ["overview", "Overview"],
  ["indexes", "Indexes"],
  ["monitoring", "Monitoring"],
  ["items", "Explore items"],
  ["settings", "Additional settings"],
];

const KEY_TYPES: [string, string][] = [
  ["S", "String"],
  ["N", "Number"],
  ["B", "Binary"],
];

const NAME = /^[A-Za-z0-9_.-]{3,255}$/;
const NAME_RULE = "Between 3 and 255 characters: letters, numbers, underscores (_), hyphens (-) and dots (.).";

function select(options: [string, string][], chosen?: string): HTMLSelectElement {
  return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
}

function tablePath(name: string, tab = "overview"): string {
  return `#/s/dynamodb/${encodeURIComponent(name)}/${tab}`;
}

/** A key's name and type from a key schema and the attribute definitions. */
function keyFrom(schema: { AttributeName: string; KeyType: string }[], definitions: { AttributeName: string; AttributeType: string }[], role: string): Key | null {
  const name = schema.find((k) => k.KeyType === role)?.AttributeName;
  if (!name) return null;
  return { name, type: definitions.find((d) => d.AttributeName === name)?.AttributeType ?? "S" };
}

function info(table: Answer): TableInfo {
  const defs = table.AttributeDefinitions ?? [];
  const indexes = [
    ...(table.GlobalSecondaryIndexes ?? []).map((i: Answer) => ({ ...i, global: true })),
    ...(table.LocalSecondaryIndexes ?? []).map((i: Answer) => ({ ...i, global: false })),
  ];
  return {
    name: table.TableName,
    hash: keyFrom(table.KeySchema, defs, "HASH") as Key,
    range: keyFrom(table.KeySchema, defs, "RANGE"),
    indexes: indexes.map((i: Answer) => ({
      name: i.IndexName,
      global: i.global,
      hash: keyFrom(i.KeySchema, defs, "HASH") as Key,
      range: keyFrom(i.KeySchema, defs, "RANGE"),
    })),
  };
}

const keyText = (k: Key | null) => (k ? `${k.name} (${k.type})` : "-");

// --- A table's page -------------------------------------------------------------------

function tablePage(main: HTMLElement, path: string): Update {
  const [encoded, ...rest] = path.split("/");
  const name = decodeURIComponent(encoded);
  const tab = rest.join("/") || "overview";
  main.replaceChildren(crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]), heading(name, "Loading…"));
  let refresh: (() => void) | null = null;

  void (async () => {
    let described: Answer;
    try {
      described = (await dynamodb("DescribeTable", { TableName: name })).Table;
    } catch (e) {
      main.replaceChildren(
        crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]),
        heading(name, ""),
        container("Not here", {}, empty("This table isn't here", (e as Error).message)),
      );
      return;
    }
    const table_ = info(described);
    if (tab.startsWith("+")) {
      await editor(main, table_, tab);
      return;
    }
    const remove = () =>
      confirmDanger({
        title: `Delete table ${name}?`,
        warning: `The table and its ${Number(described.ItemCount).toLocaleString()} items are deleted. This can't be undone.`,
        typeName: name,
        action: "Delete table",
        run: async () => {
          await dynamodb("DeleteTable", { TableName: name });
          notice(`Deleted table ${name}`);
          location.hash = "#/s/dynamodb";
        },
      });
    const tabs = h(
      "nav",
      { class: "tabs" },
      TABS.map(([id, label]) => h("a", { href: tablePath(name, id), class: id === tab ? "on" : null }, label)),
    );
    let content: HTMLElement;
    if (tab === "indexes") content = indexesTab(described, table_);
    else if (tab === "monitoring") {
      const view = tableMonitoring(name);
      refresh = view.update;
      content = view.el;
    } else if (tab === "items") content = explore(table_);
    else if (tab === "settings") content = settingsTab(described);
    else content = overview(described, table_);
    main.replaceChildren(
      crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]),
      heading(
        h("span", { class: "with-tile" }, serviceTile("dynamodb", 40), name),
        "Table",
        iconButton("trash", "Delete", remove, "danger"),
        tab === "items" ? null : iconButton("search", "Explore table items", () => (location.hash = tablePath(name, "items")), "primary"),
      ),
      tabs,
      content,
    );
  })();
  return () => refresh?.();
}

function figure(label: string, value: string): HTMLElement {
  return h("div", { class: "figure" }, h("span", null, label), h("strong", null, value));
}

function overview(t: Answer, i: TableInfo): HTMLElement {
  const onDemand = t.BillingModeSummary?.BillingMode === "PAY_PER_REQUEST";
  const arn = String(t.TableArn);
  return container(
    "General information",
    {},
    h(
      "div",
      { class: "body" },
      h(
        "div",
        { class: "figures-row" },
        figure("Items", Number(t.ItemCount).toLocaleString()),
        figure("Size", bytes(Number(t.TableSizeBytes))),
        figure("Indexes", String(i.indexes.length)),
      ),
      h(
        "dl",
        { class: "details" },
        h("dt", null, "Partition key"),
        h("dd", { class: "mono" }, keyText(i.hash)),
        h("dt", null, "Sort key"),
        h("dd", { class: "mono" }, keyText(i.range)),
        h("dt", null, "Status"),
        h("dd", null, h("span", { class: "status ok" }, "Active")),
        h("dt", null, "Capacity mode"),
        h("dd", null, onDemand ? "On-demand" : `Provisioned: ${t.ProvisionedThroughput?.ReadCapacityUnits} read, ${t.ProvisionedThroughput?.WriteCapacityUnits} write units`),
        h("dt", null, "ARN"),
        h("dd", { class: "mono" }, arn, button("Copy", (e) => void copy(arn, e.currentTarget as HTMLElement), "link")),
        h("dt", null, "Created"),
        h("dd", null, new Date(Number(t.CreationDateTime) * 1000).toLocaleString()),
        h("dt", null, "Deletion protection"),
        h("dd", null, t.DeletionProtectionEnabled ? "On" : "Off"),
      ),
    ),
  );
}

function indexesTab(t: Answer, i: TableInfo): HTMLElement {
  const all = [...(t.GlobalSecondaryIndexes ?? []).map((x: Answer) => ({ ...x, global: true })), ...(t.LocalSecondaryIndexes ?? []).map((x: Answer) => ({ ...x, global: false }))];
  const list = table(
    ["Name", "Type", "Partition key", "Sort key", "Projected attributes", "Items", "Size"],
    () =>
      all.map((x: Answer) => {
        const found = i.indexes.find((y) => y.name === x.IndexName);
        const projection = x.Projection?.ProjectionType === "INCLUDE" ? `Keys and ${x.Projection.NonKeyAttributes.join(", ")}` : x.Projection?.ProjectionType === "KEYS_ONLY" ? "Keys only" : "All";
        return {
          key: x.IndexName,
          cells: [x.IndexName, x.global ? "Global" : "Local", keyText(found?.hash ?? null), keyText(found?.range ?? null), projection, Number(x.ItemCount ?? 0).toLocaleString(), bytes(Number(x.IndexSizeBytes ?? 0))],
          mono: [2, 3],
          open: () =>
            openDrawer(
              x.IndexName,
              h("pre", null, JSON.stringify(x, null, 2)),
              x.global
                ? h("div", { class: "actions" }, iconButton("trash", "Delete index", () =>
                    confirmDanger({
                      title: `Delete index ${x.IndexName}?`,
                      warning: "The table's items stay; only the index goes.",
                      typeName: x.IndexName,
                      action: "Delete index",
                      run: async () => {
                        await dynamodb("UpdateTable", { TableName: t.TableName, GlobalSecondaryIndexUpdates: [{ Delete: { IndexName: x.IndexName } }] });
                        notice(`Deleted index ${x.IndexName}`);
                        location.reload();
                      },
                    }), "danger"))
                : h("p", { class: "muted" }, "A local index is made with its table and stays as long as it does."),
            ),
        };
      }),
    () => empty("No secondary indexes", "An index lets you query the table by other attributes."),
  );
  return container("Indexes", { count: all.length, actions: [iconButton("plus", "Create index", () => newIndex(t))] }, list.el);
}

/** One index's fields; used on Create table and on the Indexes tab. */
interface IndexForm {
  el: HTMLElement;
  read(): { name: string; hash: [string, string]; range: [string, string] | null; projection: string } | string;
}

function indexForm(): IndexForm {
  const name = textInput({ mono: true, placeholder: "by-status" });
  const hash = textInput({ mono: true, placeholder: "status" });
  const hashType = select(KEY_TYPES);
  const range = textInput({ mono: true, placeholder: "optional" });
  const rangeType = select(KEY_TYPES);
  const projection = select([["ALL", "All attributes"], ["KEYS_ONLY", "Keys only"]]);
  return {
    el: h(
      "div",
      { class: "index-form" },
      field("Index name", name, { constraint: NAME_RULE }).el,
      field("Partition key", h("div", { class: "inline" }, hash, hashType)).el,
      field("Sort key", h("div", { class: "inline" }, range, rangeType), { optional: true }).el,
      field("Projected attributes", projection).el,
    ),
    read() {
      if (!NAME.test(name.value.trim())) return `Index name: ${NAME_RULE}`;
      if (!hash.value.trim()) return "An index needs a partition key.";
      return {
        name: name.value.trim(),
        hash: [hash.value.trim(), hashType.value],
        range: range.value.trim() ? [range.value.trim(), rangeType.value] : null,
        projection: projection.value,
      };
    },
  };
}

function indexSpec(x: { name: string; hash: [string, string]; range: [string, string] | null; projection: string }): Answer {
  const keys = [{ AttributeName: x.hash[0], KeyType: "HASH" }, ...(x.range ? [{ AttributeName: x.range[0], KeyType: "RANGE" }] : [])];
  return { IndexName: x.name, KeySchema: keys, Projection: { ProjectionType: x.projection } };
}

function newIndex(t: Answer): void {
  const form = indexForm();
  dialog({
    title: "Create global index",
    body: [form.el],
    action: "Create index",
    confirm: async () => {
      const x = form.read();
      if (typeof x === "string") throw new Error(x);
      const definitions = [{ AttributeName: x.hash[0], AttributeType: x.hash[1] }, ...(x.range ? [{ AttributeName: x.range[0], AttributeType: x.range[1] }] : [])];
      const spec = indexSpec(x);
      if (t.BillingModeSummary?.BillingMode !== "PAY_PER_REQUEST") spec.ProvisionedThroughput = { ReadCapacityUnits: 5, WriteCapacityUnits: 5 };
      await dynamodb("UpdateTable", { TableName: t.TableName, AttributeDefinitions: definitions, GlobalSecondaryIndexUpdates: [{ Create: spec }] });
      notice(`Created index ${x.name}`);
      location.reload();
    },
  });
}

function tableMonitoring(name: string) {
  const resource = { Service: "dynamodb", Resource: name };
  const ns = "ferrocloud";
  const line = (label: string, metric: string, stat: "Sum" | "Average", namespace = ns, dimensions: Record<string, string> = resource) => ({ label, namespace, metric, dimensions, stat });
  return monitoring(
    [
      { title: "Requests", about: "Per minute, all operations", lines: [line("Requests", "Requests", "Sum")] },
      { title: "Errors", about: "Per minute: 4xx and 5xx", lines: [line("Errors", "Errors", "Sum")] },
      { title: "Latency", about: "Average, milliseconds", lines: [line("Latency", "Latency", "Average")] },
      {
        title: "Reads and writes",
        about: "Capacity units per minute",
        lines: [
          line("Read", "ConsumedReadCapacityUnits", "Sum", "AWS/DynamoDB", { TableName: name }),
          line("Write", "ConsumedWriteCapacityUnits", "Sum", "AWS/DynamoDB", { TableName: name }),
        ],
      },
      { title: "Requests by operation", about: "Per minute", split: { namespace: ns, metric: "Requests", dimensions: resource, by: "Operation", stat: "Sum" } },
      { title: "Conditional checks failed", about: "Per minute", lines: [line("Failed", "ConditionalCheckFailedRequests", "Sum", "AWS/DynamoDB", { TableName: name })] },
    ],
    {
      prefix: name,
      metrics: [line("Errors", "Errors", "Sum"), line("Requests", "Requests", "Sum"), line("Latency", "Latency", "Average")],
      owns: (d) => (d.Service === "dynamodb" && d.Resource === name) || d.TableName === name,
    },
  );
}

function settingsTab(t: Answer): HTMLElement {
  const name = String(t.TableName);
  const ttl = h("div", { class: "body" }, "Loading…");
  const tags = h("div", { class: "body" }, "Loading…");
  const loadTtl = async () => {
    const answer = await dynamodb("DescribeTimeToLive", { TableName: name });
    const d = answer.TimeToLiveDescription ?? {};
    const on = d.TimeToLiveStatus === "ENABLED";
    ttl.replaceChildren(
      h("dl", { class: "details" }, h("dt", null, "Status"), h("dd", null, h("span", { class: `status ${on ? "ok" : "info"}` }, on ? "On" : "Off")), on ? [h("dt", null, "Attribute"), h("dd", { class: "mono" }, d.AttributeName)] : null),
      h("p", { class: "muted" }, "Items whose TTL attribute holds a time in the past (seconds since 1970) are deleted."),
      on
        ? button("Turn off", () => void setTtl(false, d.AttributeName))
        : button("Turn on", () => {
            const attribute = textInput({ mono: true, value: "expires" });
            dialog({ title: "Turn on time to live", body: [field("TTL attribute", attribute, { hint: "A Number attribute holding when the item expires, in seconds since 1970." }).el], action: "Turn on", confirm: () => setTtl(true, attribute.value.trim()) });
          }, "primary"),
    );
  };
  const setTtl = async (on: boolean, attribute: string) => {
    await dynamodb("UpdateTimeToLive", { TableName: name, TimeToLiveSpecification: { Enabled: on, AttributeName: attribute } });
    notice(on ? "Time to live is on" : "Time to live is off");
    await loadTtl();
  };
  const loadTags = async () => {
    const list: { Key: string; Value: string }[] = (await dynamodb("ListTagsOfResource", { ResourceArn: t.TableArn })).Tags ?? [];
    const key = textInput({ mono: true, placeholder: "Key" });
    const value = textInput({ mono: true, placeholder: "Value" });
    tags.replaceChildren(
      list.length
        ? h("table", { class: "attributes" }, h("thead", null, h("tr", null, h("th", null, "Key"), h("th", null, "Value"), h("th"))), h("tbody", null, list.map((tag) => h("tr", null, h("td", { class: "mono" }, tag.Key), h("td", { class: "mono" }, tag.Value), h("td", null, button("Remove", () => void (async () => {
            await dynamodb("UntagResource", { ResourceArn: t.TableArn, TagKeys: [tag.Key] });
            await loadTags();
          })(), "link"))))))
        : h("p", { class: "muted" }, "No tags."),
      h("div", { class: "row-actions" }, key, value, button("Add tag", () => void (async () => {
        if (!key.value.trim()) return;
        await dynamodb("TagResource", { ResourceArn: t.TableArn, Tags: [{ Key: key.value.trim(), Value: value.value }] });
        await loadTags();
      })())),
    );
  };
  void loadTtl().catch((e) => ttl.replaceChildren(String(e.message)));
  void loadTags().catch((e) => tags.replaceChildren(String(e.message)));
  return h("div", null, container("Time to live (TTL)", {}, ttl), container("Tags", {}, tags));
}

// --- Create table --------------------------------------------------------------------

function createPage(main: HTMLElement): Update {
  const name = textInput({ mono: true, placeholder: "orders" });
  const hash = textInput({ mono: true, placeholder: "customer" });
  const hashType = select(KEY_TYPES);
  const range = textInput({ mono: true, placeholder: "orderedAt" });
  const rangeType = select(KEY_TYPES, "N");
  const nameField = field("Table name", name, { constraint: NAME_RULE });
  const hashField = field("Partition key", h("div", { class: "inline" }, hash, hashType), { hint: "Part of the primary key: items are found by it.", constraint: "1 to 255 characters, case-sensitive." });
  const rangeField = field("Sort key", h("div", { class: "inline" }, range, rangeType), { optional: true, hint: "The second part of the key: it orders items with the same partition key, and queries can ask for a range of it." });

  const settings = radioTiles(
    "settings",
    [
      { value: "default", title: "Default settings", about: "On-demand capacity, no secondary indexes. You can change them later." },
      { value: "custom", title: "Customize settings", about: "Capacity mode, secondary indexes, time to live and tags." },
    ],
    "default",
  );
  const capacity = radioTiles(
    "capacity",
    [
      { value: "PAY_PER_REQUEST", title: "On-demand", about: "Pay per request: no capacity to plan." },
      { value: "PROVISIONED", title: "Provisioned", about: "Read and write units set in advance. Kept, not enforced here." },
    ],
    "PAY_PER_REQUEST",
  );
  const read = textInput({ value: "5" });
  const write = textInput({ value: "5" });
  const units = h("div", { class: "inline", hidden: true }, field("Read units", read).el, field("Write units", write).el);
  capacity.onChange((v) => (units.hidden = v !== "PROVISIONED"));
  const indexes: IndexForm[] = [];
  const indexList = h("div", { class: "index-list" });
  const addIndex = () => {
    const form = indexForm();
    const holder = h("div", { class: "index-item" }, form.el, button("Remove", () => {
      indexes.splice(indexes.indexOf(form), 1);
      holder.remove();
    }, "link"));
    indexes.push(form);
    indexList.append(holder);
  };
  const ttl = textInput({ mono: true, placeholder: "expires" });
  const tagKey = textInput({ mono: true, placeholder: "Key" });
  const tagValue = textInput({ mono: true, placeholder: "Value" });
  const custom = h(
    "div",
    { hidden: true },
    container("Capacity mode", {}, h("div", { class: "body" }, capacity.el, units)),
    container("Secondary indexes", { info: "Optional" }, h("div", { class: "body" }, h("p", { class: "muted" }, "Query the table by other attributes. A global index has its own partition key."), indexList, iconButton("plus", "Add global index", addIndex))),
    container("Time to live (TTL)", { info: "Optional" }, h("div", { class: "body" }, field("TTL attribute", ttl, { optional: true, hint: "A Number attribute holding when an item expires, in seconds since 1970. Expired items are deleted." }).el)),
    container("Tags", { info: "Optional" }, h("div", { class: "body" }, h("div", { class: "inline" }, tagKey, tagValue))),
  );
  settings.onChange((v) => (custom.hidden = v !== "custom"));

  const command = h("code", { class: "command" });
  const input = (): Answer => {
    const keys = [{ AttributeName: hash.value.trim(), KeyType: "HASH" }];
    const defs = new Map([[hash.value.trim(), hashType.value]]);
    if (range.value.trim()) {
      keys.push({ AttributeName: range.value.trim(), KeyType: "RANGE" });
      defs.set(range.value.trim(), rangeType.value);
    }
    const out: Answer = { TableName: name.value.trim(), KeySchema: keys, BillingMode: "PAY_PER_REQUEST" };
    if (settings.value() === "custom") {
      out.BillingMode = capacity.value();
      if (capacity.value() === "PROVISIONED") out.ProvisionedThroughput = { ReadCapacityUnits: Number(read.value), WriteCapacityUnits: Number(write.value) };
      const specs = indexes.map((f) => f.read()).filter((x): x is Exclude<ReturnType<IndexForm["read"]>, string> => typeof x !== "string");
      if (specs.length) {
        out.GlobalSecondaryIndexes = specs.map((x) => {
          defs.set(x.hash[0], x.hash[1]);
          if (x.range) defs.set(x.range[0], x.range[1]);
          const spec = indexSpec(x);
          if (out.ProvisionedThroughput) spec.ProvisionedThroughput = out.ProvisionedThroughput;
          return spec;
        });
      }
      if (tagKey.value.trim()) out.Tags = [{ Key: tagKey.value.trim(), Value: tagValue.value }];
    }
    out.AttributeDefinitions = [...defs].map(([AttributeName, AttributeType]) => ({ AttributeName, AttributeType }));
    return out;
  };
  const problems = (): string[] => {
    const out: string[] = [];
    const n = name.value.trim();
    nameField.error(n && !NAME.test(n) ? NAME_RULE : null);
    if (!NAME.test(n)) out.push("name");
    const keyOk = (k: string) => k.length >= 1 && k.length <= 255;
    hashField.error(hash.value && !keyOk(hash.value.trim()) ? "1 to 255 characters." : null);
    if (!keyOk(hash.value.trim())) out.push("partition key");
    rangeField.error(range.value.trim() && range.value.trim() === hash.value.trim() ? "The sort key needs a name of its own." : null);
    if (range.value.trim() && range.value.trim() === hash.value.trim()) out.push("sort key");
    if (settings.value() === "custom") {
      for (const f of indexes) if (typeof f.read() === "string") out.push("index");
      if (capacity.value() === "PROVISIONED" && !(Number(read.value) >= 1 && Number(write.value) >= 1)) out.push("units");
    }
    return out;
  };
  const shell = (s: string) => (/^[A-Za-z0-9_./=:-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);
  const create = button("Create table", () => void submit(), "primary");
  const check = () => {
    const bad = problems();
    create.disabled = bad.length > 0;
    const i = input();
    const parts = [
      "aws dynamodb create-table",
      `--table-name ${shell(i.TableName || "<name>")}`,
      `--attribute-definitions ${i.AttributeDefinitions.map((d: Answer) => `AttributeName=${d.AttributeName || "<key>"},AttributeType=${d.AttributeType}`).join(" ")}`,
      `--key-schema ${i.KeySchema.map((k: Answer) => `AttributeName=${k.AttributeName || "<key>"},KeyType=${k.KeyType}`).join(" ")}`,
      i.BillingMode === "PAY_PER_REQUEST" ? "--billing-mode PAY_PER_REQUEST" : `--provisioned-throughput ReadCapacityUnits=${read.value},WriteCapacityUnits=${write.value}`,
      i.GlobalSecondaryIndexes ? `--global-secondary-indexes ${shell(JSON.stringify(i.GlobalSecondaryIndexes))}` : "",
    ].filter(Boolean);
    command.textContent = parts.join(" ");
  };
  const submit = async () => {
    if (problems().length) return;
    create.disabled = true;
    const i = input();
    try {
      await dynamodb("CreateTable", i);
      if (settings.value() === "custom" && ttl.value.trim()) {
        await dynamodb("UpdateTimeToLive", { TableName: i.TableName, TimeToLiveSpecification: { Enabled: true, AttributeName: ttl.value.trim() } });
      }
    } catch (e) {
      notice((e as Error).message, "bad");
      create.disabled = false;
      return;
    }
    notice(`Created table ${i.TableName}. It's ready to use.`);
    location.hash = tablePath(i.TableName);
  };
  // Listeners on the page's own element, so they go with it.
  const page = h("div");
  page.addEventListener("input", check);
  page.addEventListener("change", check);
  page.addEventListener("click", () => setTimeout(check));

  page.replaceChildren(
    crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], ["Create table", null]),
    heading(h("span", { class: "with-tile" }, serviceTile("dynamodb", 40), "Create table"), "The table lives in the emulator, on this computer, and is ready as soon as it's created."),
    h(
      "div",
      { class: "narrow" },
      container("Table details", {}, h("div", { class: "body" }, h("p", { class: "muted" }, "A table needs a name and a primary key: a partition key, and a sort key if items share one."), nameField.el, hashField.el, rangeField.el)),
      container("Table settings", {}, h("div", { class: "body" }, settings.el)),
      custom,
      h(
        "div",
        { class: "alert info" },
        h("span", null, "The same table from a terminal: ", command, " ", button("Copy command", (e) => void copy(command.textContent ?? "", e.currentTarget as HTMLElement), "link")),
      ),
      h("div", { class: "form-actions" }, button("Cancel", () => (location.hash = "#/s/dynamodb"), "link"), create),
    ),
  );
  main.replaceChildren(page);
  check();
  name.focus();
  return null;
}

export const dynamodbBrowser: Browser = {
  noun: "table",
  open: (item) => (location.hash = tablePath(item.cells[0])),
  page: (main, path) => (path === "+create" ? createPage(main) : tablePage(main, path)),
  create: () => (location.hash = "#/s/dynamodb/+create"),
};
