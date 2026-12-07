// One RDS database's page: the summary (status, engine, container, and
// its numbers now), then tabs: Connectivity (endpoints, and code to
// connect with), Monitoring (AWS/RDS graphs and alarms), Logs (the
// server's log), Configuration, Snapshots and Tags.
// Pages: #/s/rds/databases/<id>/<tab>.

import { field as text, items, rds } from "./aws";
import { serviceTile } from "./catalog";
import { copy, duration, h } from "./dom";
import {
  type Db,
  ENGINES,
  actionsOf,
  database,
  dbPath,
  endpointText,
  engineText,
  measure,
  modify,
  remove,
  statusLabel,
  takeSnapshot,
} from "./databases";
import { actionsMenu, button, container, crumbs, empty, heading, iconButton, notice, openDrawer, table } from "./frame";
import { textInput } from "./form";
import { monitoring } from "./monitoring";
import { restore, snapshots } from "./rds";
import { state } from "./state";
import type { Update } from "./types";

const TABS: [string, string][] = [
  ["connectivity", "Connectivity"],
  ["monitoring", "Monitoring"],
  ["logs", "Logs"],
  ["configuration", "Configuration"],
  ["snapshots", "Snapshots"],
  ["tags", "Tags"],
];

/** A secret's name from its ARN, without the six characters after it. */
const secretName = (arn: string) => arn.split(":secret:")[1]?.replace(/-[A-Za-z0-9]{6}$/, "") ?? arn;

function cell(label: string, ...value: (Node | string | null)[]): HTMLElement {
  return h("div", { class: "cell" }, h("span", null, label), h("div", null, value));
}

function big(label: string, value: string): HTMLElement {
  return h("div", { class: "cell" }, h("span", null, label), h("strong", { class: "big" }, value));
}

function copyable(value: string): HTMLElement {
  return h("span", { class: "mono" }, value, " ", button("Copy", (e) => void copy(value, e.currentTarget as HTMLElement), "link small"));
}

function summary(d: Db): HTMLElement {
  const started = d.Stats?.started ? Date.parse(d.Stats.started) : NaN;
  const running = d.DBInstanceStatus === "available" && started > 0 ? `running for ${duration(Date.now() - started)}` : d.Note || "";
  return container(
    "Summary",
    {},
    h(
      "div",
      { class: "summary" },
      cell("Status", statusLabel(d.DBInstanceStatus, d.Note)),
      cell("Engine", engineText(d)),
      cell("Class", String(d.DBInstanceClass ?? "")),
      cell("Container", h("span", { class: "mono" }, d.Container), h("small", { class: "muted" }, running)),
      big("CPU", measure(d, "cpu")),
      big("Connections", measure(d, "connections")),
      big("Memory", measure(d, "memory")),
      big("Data size", measure(d, "size")),
    ),
  );
}

// --- Connectivity ----------------------------------------------------------

/** How to connect, ready to paste: per way, its code. */
function snippets(d: Db): [string, string][] {
  const kind = String(d.Engine);
  const pg = kind === "postgres";
  const host = d.Endpoint?.Address ?? "localhost";
  const port = d.Endpoint?.Port ?? "<port>";
  const user = d.MasterUsername;
  const db = d.DBName ?? (pg ? "postgres" : "");
  const secret = d.MasterUserSecret ? secretName(String(d.MasterUserSecret)) : "";
  const password = secret
    ? `"$(aws secretsmanager get-secret-value --secret-id '${secret}' \\\n    --query SecretString --output text | jq -r .password)"`
    : "'<your password>'";
  const env = pg ? "PGPASSWORD" : "MYSQL_PWD";
  const client = ENGINES[kind]?.client ?? "psql";
  const shellLine = pg ? `psql -h ${host} -p ${port} -U ${user} ${db}` : `${client} -h ${host} --protocol=TCP -P ${port} -u ${user} ${db}`.trim();
  const scheme = pg ? "postgresql" : kind;
  const jdbc = pg ? "postgresql" : kind;
  return [
    [client, `${env}=${password} \\\n  ${shellLine}`],
    ["URL", `${scheme}://${user}:<password>@${host}:${port}/${db}`],
    [
      "Node",
      pg
        ? `import pg from "pg";\n\nconst client = new pg.Client({\n  host: "${host}", port: ${port}, user: "${user}",\n  password: process.env.DB_PASSWORD, database: "${db}",\n});\nawait client.connect();`
        : `import mysql from "mysql2/promise";\n\nconst conn = await mysql.createConnection({\n  host: "${host}", port: ${port}, user: "${user}",\n  password: process.env.DB_PASSWORD${db ? `, database: "${db}"` : ""},\n});`,
    ],
    [
      "Python",
      pg
        ? `import os, psycopg\n\nconn = psycopg.connect(\n    host="${host}", port=${port}, user="${user}",\n    password=os.environ["DB_PASSWORD"], dbname="${db}",\n)`
        : `import os, pymysql\n\nconn = pymysql.connect(\n    host="127.0.0.1", port=${port}, user="${user}",\n    password=os.environ["DB_PASSWORD"]${db ? `, database="${db}"` : ""},\n)`,
    ],
    ["Java", `Connection conn = DriverManager.getConnection(\n    "jdbc:${jdbc}://${host}:${port}/${db}", "${user}", System.getenv("DB_PASSWORD"));`],
  ];
}

let way = 0;

function connectivity(d: Db): HTMLElement {
  const kind = String(d.Engine);
  const port = ENGINES[kind]?.port ?? 5432;
  const secret = d.MasterUserSecret ? String(d.MasterUserSecret) : "";
  const endpoints = container(
    "Endpoint and port",
    {},
    h(
      "div",
      { class: "summary" },
      cell("From this computer", d.Endpoint ? copyable(endpointText(d)) : h("span", { class: "muted" }, "Once the server is up")),
      cell("From containers", copyable(`${d.DBInstanceIdentifier}:${port}`), h("small", { class: "muted" }, "on the ferrocloud network")),
      cell("Master username", h("span", { class: "mono" }, d.MasterUsername)),
      cell(
        "Password",
        secret
          ? h("span", null, "In Secrets Manager: ", h("a", { class: "mono", href: "#/s/secretsmanager" }, secretName(secret)))
          : h("span", { class: "muted" }, "The one you set; it isn't shown"),
      ),
    ),
  );
  const ways = snippets(d);
  const code = h("pre", { class: "snippet" });
  const buttons = ways.map(([label], i) =>
    h("button", { type: "button", class: i === way ? "on" : null, onclick: () => show(i) }, label),
  );
  const show = (i: number) => {
    way = i;
    buttons.forEach((b, j) => b.classList.toggle("on", j === i));
    code.textContent = ways[i][1];
  };
  show(Math.min(way, ways.length - 1));
  const connect = container(
    "Connect",
    { actions: [h("div", { class: "segmented" }, buttons)] },
    h(
      "div",
      { class: "body" },
      h("p", { class: "muted" }, secret ? "Ready to paste. The password is read from Secrets Manager, so it never shows here." : "Ready to paste, with your password where it says."),
      code,
      h("div", { class: "row-actions" }, iconButton("copy", "Copy", (e) => void copy(code.textContent ?? "", e.currentTarget as HTMLElement))),
    ),
  );
  return h("div", null, endpoints, connect);
}

// --- Monitoring ------------------------------------------------------------

function databaseMonitoring(id: string) {
  const dims = { DBInstanceIdentifier: id };
  const line = (label: string, metric: string) => ({ label, namespace: "AWS/RDS", metric, dimensions: dims, stat: "Average" });
  return monitoring(
    [
      { title: "CPU", about: "Percent of one core, average", lines: [line("CPUUtilization", "CPUUtilization")] },
      { title: "Connections", about: "Open sessions", lines: [line("DatabaseConnections", "DatabaseConnections")] },
      { title: "Freeable memory", about: "Bytes the container can still use", lines: [line("FreeableMemory", "FreeableMemory")] },
      { title: "Network", about: "Bytes per second", lines: [line("Received", "NetworkReceiveThroughput"), line("Sent", "NetworkTransmitThroughput")] },
      { title: "Disk", about: "Bytes per second", lines: [line("Read", "ReadThroughput"), line("Write", "WriteThroughput")] },
      { title: "Data size", about: "On disk, bytes", lines: [line("Data", "DatabaseSize")] },
    ],
    {
      prefix: id,
      metrics: [line("CPUUtilization", "CPUUtilization"), line("DatabaseConnections", "DatabaseConnections"), line("FreeableMemory", "FreeableMemory"), line("FreeStorageSpace", "FreeStorageSpace")],
      owns: (d) => d.DBInstanceIdentifier === id,
    },
    "Measured from the running container, and kept in CloudWatch as AWS/RDS metrics every minute. Point at a graph to read its values.",
  );
}

// --- Logs ------------------------------------------------------------------

interface LogLine {
  time: string;
  level: string;
  message: string;
}

const LEVEL = /\b(LOG|ERROR|FATAL|PANIC|WARNING|NOTICE|INFO|DEBUG\d?|STATEMENT|DETAIL|HINT|CONTEXT):\s+|\[(Note|Warning|ERROR|System|Warn|Error)\]\s*(?:\[[^\]]*\]\s*)*/;

/** A line of the container's output: the engine's time, then what the server wrote. */
function parse(raw: string): LogLine {
  const [stamp, ...rest] = raw.split(" ");
  let message = rest.join(" ");
  const when = Date.parse(stamp);
  const found = LEVEL.exec(message);
  let level = "";
  if (found) {
    level = (found[1] ?? found[2]).toUpperCase().replace("WARN", "WARNING").replace("WARNINGING", "WARNING");
    message = message.slice(found.index + found[0].length);
  }
  return { time: Number.isNaN(when) ? "" : new Date(when).toLocaleTimeString([], { hour12: false }), level, message };
}

const bad = (level: string) => ["ERROR", "FATAL", "PANIC"].includes(level);

function logs(d: Db): { el: HTMLElement; update(): void } {
  const id = String(d.DBInstanceIdentifier);
  const file = d.Engine === "postgres" ? "error/postgresql.log" : "error/mysql-error.log";
  let lines: LogLine[] = [];
  let raw = "";
  let errorsOnly = false;
  let loaded = 0;
  let find = "";
  const list = table(
    ["Time", "Level", "Message"],
    () =>
      lines
        .filter((l) => (!errorsOnly || bad(l.level)) && (!find || l.message.toLowerCase().includes(find)))
        .map((l, i) => ({
          key: i,
          cells: [l.time, h("span", { class: bad(l.level) ? "level bad" : "level" }, l.level), l.message],
          mono: [0, 2],
          open: () => {},
        })),
    () => empty(lines.length ? "No lines like that" : "Nothing in the log yet", lines.length ? "Try another word, or All." : "The server writes here as it starts and works."),
  );
  list.el.classList.add("log");
  const load = async () => {
    loaded = Date.now();
    try {
      const answer = await rds("DownloadDBLogFilePortion", { DBInstanceIdentifier: id, LogFileName: file, NumberOfLines: 500 });
      raw = text(answer, "LogFileData");
      lines = raw.split("\n").map(parse).filter((l) => l.message.trim()).reverse();
    } catch (e) {
      lines = [];
      notice((e as Error).message, "bad");
    }
    list.update();
  };
  const all = h("button", { type: "button", class: "on", onclick: () => pick(false) }, "All");
  const errors = h("button", { type: "button", onclick: () => pick(true) }, "Errors");
  const pick = (only: boolean) => {
    errorsOnly = only;
    all.classList.toggle("on", !only);
    errors.classList.toggle("on", only);
    list.update();
  };
  const search = h("input", {
    class: "filter",
    type: "search",
    placeholder: "Find in the log",
    oninput: (e: Event) => {
      find = (e.target as HTMLInputElement).value.trim().toLowerCase();
      list.update();
    },
  });
  const download = iconButton("download", "Download", () => {
    const link = h("a", { href: URL.createObjectURL(new Blob([raw], { type: "text/plain" })), download: `${id}-${file.split("/").pop()}` });
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  });
  const el = container(
    "Server log",
    { info: file, actions: [search, h("div", { class: "segmented" }, all, errors), iconButton("refresh", "", () => void load()), download] },
    h("p", { class: "muted container-note" }, "What the database server writes, from its container, newest first."),
    list.el,
  );
  void load();
  return {
    el,
    update() {
      if (Date.now() - loaded > 5000 && el.isConnected) void load();
    },
  };
}

// --- Configuration ---------------------------------------------------------

function configuration(id: string, d: Db): HTMLElement {
  const body = h("div", { class: "body" }, "Loading…");
  void (async () => {
    try {
      const x = items(await rds("DescribeDBInstances", { DBInstanceIdentifier: id }), "DBInstances")[0];
      const group = (list: string, item: string, name: string) => text(items(x, list).find((g) => g.localName === item), name);
      const subnet = [...x.children].find((c) => c.localName === "DBSubnetGroup");
      const rows: [string, string, boolean?][] = [
        ["ARN", text(x, "DBInstanceArn"), true],
        ["Resource ID", text(x, "DbiResourceId"), true],
        ["Engine", `${ENGINES[text(x, "Engine")]?.title ?? text(x, "Engine")} ${text(x, "EngineVersion")}`],
        ["Image", String(d.Image ?? ""), true],
        ["Container", String(d.Container ?? ""), true],
        ["DB instance class", text(x, "DBInstanceClass"), true],
        ["Storage", `${text(x, "AllocatedStorage")} GiB, ${text(x, "StorageType")}${text(x, "StorageEncrypted") === "true" ? ", encrypted" : ""}`],
        ["Master username", text(x, "MasterUsername"), true],
        ["Initial database", text(x, "DBName") || "-", true],
        ["Port in the container", text(x, "DbInstancePort"), true],
        ["Parameter group", group("DBParameterGroups", "DBParameterGroup", "DBParameterGroupName"), true],
        ["Subnet group", subnet ? text(subnet, "DBSubnetGroupName") : "-", true],
        ["Availability zone", text(x, "AvailabilityZone") || "-"],
        ["Multi-AZ", text(x, "MultiAZ") === "true" ? "Yes (kept, one server here)" : "No"],
        ["Backup retention", `${text(x, "BackupRetentionPeriod")} days`],
        ["Deletion protection", text(x, "DeletionProtection") === "true" ? "On" : "Off"],
        ["Copy tags to snapshots", text(x, "CopyTagsToSnapshot") === "true" ? "Yes" : "No"],
        ["Created", new Date(text(x, "InstanceCreateTime")).toLocaleString()],
      ];
      body.replaceChildren(h("dl", { class: "details" }, rows.map(([label, value, mono]) => [h("dt", null, label), h("dd", { class: mono ? "mono" : null }, value)])));
    } catch (e) {
      body.replaceChildren((e as Error).message);
    }
  })();
  return container("Configuration", { actions: [button("Modify", () => modify(d))] }, body);
}

// --- Snapshots and tags ----------------------------------------------------

function snapshotsTab(id: string): { el: HTMLElement; update(): void } {
  const mine = () => snapshots().filter((s) => s.DBInstanceIdentifier === id);
  const list = table(
    ["Snapshot", "Status", "Engine", "Created"],
    () =>
      mine().map((s) => ({
        key: String(s.DBSnapshotIdentifier),
        cells: [s.DBSnapshotIdentifier, statusLabel(s.Status), `${ENGINES[s.Engine]?.title ?? s.Engine} ${s.EngineVersion}`, new Date(s.SnapshotCreateTime).toLocaleString()],
        mono: [0],
        open: () =>
          openDrawer(
            String(s.DBSnapshotIdentifier),
            statusLabel(s.Status),
            h("div", { class: "actions" }, iconButton("database", "Restore to a new database", () => restore(String(s.DBSnapshotIdentifier)), "primary")),
          ),
      })),
    () => empty("No snapshots", "A snapshot is a copy of the data, which new databases start from."),
  );
  return { el: container("Snapshots", { actions: [iconButton("camera", "Take snapshot", () => takeSnapshot(id))] }, list.el), update: list.update };
}

function tagsTab(arn: string): HTMLElement {
  const body = h("div", { class: "body" }, "Loading…");
  const load = async () => {
    const list = items(await rds("ListTagsForResource", { ResourceName: arn }), "TagList").map((t) => [text(t, "Key"), text(t, "Value")]);
    const key = textInput({ mono: true, placeholder: "Key" });
    const value = textInput({ mono: true, placeholder: "Value" });
    body.replaceChildren(
      list.length
        ? h(
            "table",
            { class: "attributes" },
            h("thead", null, h("tr", null, h("th", null, "Key"), h("th", null, "Value"), h("th"))),
            h(
              "tbody",
              null,
              list.map(([k, v]) =>
                h(
                  "tr",
                  null,
                  h("td", { class: "mono" }, k),
                  h("td", { class: "mono" }, v),
                  h("td", null, button("Remove", () => void rds("RemoveTagsFromResource", { ResourceName: arn, "TagKeys.member.1": k }).then(load), "link")),
                ),
              ),
            ),
          )
        : h("p", { class: "muted" }, "No tags."),
      h(
        "div",
        { class: "row-actions" },
        key,
        value,
        button("Add tag", () => {
          if (key.value.trim()) void rds("AddTagsToResource", { ResourceName: arn, "Tags.Tag.1.Key": key.value.trim(), "Tags.Tag.1.Value": value.value }).then(load);
        }),
      ),
    );
  };
  void load().catch((e) => body.replaceChildren(String((e as Error).message)));
  return container("Tags", {}, body);
}

// --- The page --------------------------------------------------------------

export function databasePage(main: HTMLElement, id: string, tab: string): Update {
  const here = crumbs(["RDS", "#/s/rds"], ["Databases", "#/s/rds/databases"], [id, null]);
  const d = database(id);
  if (!d) {
    main.replaceChildren(here, heading(id, ""), container("Not here", {}, empty("There's no database by that name", state.inventory ? "It may have been deleted." : "Loading…")));
    // Once the inventory names it (just restored, say), its page is drawn.
    return () => {
      if (database(id)) databasePage(main, id, tab);
    };
  }
  tab = TABS.some(([t]) => t === tab) ? tab : "connectivity";
  const top = h("div", null, summary(d));
  const tabs = h("nav", { class: "tabs" }, TABS.map(([t, label]) => h("a", { href: dbPath(id, t), class: t === tab ? "on" : null }, label)));
  let content: HTMLElement;
  let refresh: (() => void) | null = null;
  let known = JSON.stringify([d.DBInstanceStatus, d.Endpoint, d.MasterUserSecret]);
  if (tab === "monitoring") {
    const view = databaseMonitoring(id);
    content = view.el;
    refresh = view.update;
  } else if (tab === "logs") {
    const view = logs(d);
    content = view.el;
    refresh = view.update;
  } else if (tab === "configuration") content = configuration(id, d);
  else if (tab === "snapshots") {
    const view = snapshotsTab(id);
    content = view.el;
    refresh = view.update;
  } else if (tab === "tags") content = tagsTab(String(d.DBInstanceArn));
  else content = connectivity(d);
  const buttons = h("div", { class: "actions" });
  const drawButtons = (now: Db) => {
    const s = now.DBInstanceStatus;
    const snap = iconButton("camera", "Take snapshot", () => takeSnapshot(id));
    snap.disabled = s !== "available" && s !== "stopped";
    const change = button("Modify", () => modify(now), "primary");
    change.disabled = s !== "available";
    buttons.replaceChildren(actionsMenu("Actions", () => actionsOf(database(id), true)), snap, button("Delete", () => remove([id], () => (location.hash = "#/s/rds/databases"))), change);
  };
  drawButtons(d);
  main.replaceChildren(here, heading(h("span", { class: "with-tile" }, serviceTile("rds", 40), id), "", buttons), top, tabs, content);
  return () => {
    const now = database(id);
    if (!now) return;
    top.replaceChildren(summary(now));
    drawButtons(now);
    // The endpoint arriving, or the status changing, redraws Connectivity.
    const next = JSON.stringify([now.DBInstanceStatus, now.Endpoint, now.MasterUserSecret]);
    if (tab === "connectivity" && next !== known) content.replaceWith((content = connectivity(now)));
    known = next;
    refresh?.();
  };
}

