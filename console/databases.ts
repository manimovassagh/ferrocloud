// RDS's databases: the list (with Actions), Create database as a full
// page, and the actions a database's own page shares with the list:
// stop, start, reboot, take a snapshot, modify, delete. Everything goes
// through RDS's own API; what changes over time (status, endpoint,
// numbers) comes from the inventory, which is fresh every two seconds.
// Pages: #/s/rds/databases, #/s/rds/databases/+create.

import { type Params, field as text, items, rds } from "./aws";
import { serviceTile } from "./catalog";
import { dialog } from "./dialog";
import { bytes, copy, h } from "./dom";
import { actionsMenu, button, container, crumbs, empty, filterBox, heading, iconButton, type MenuItem, notice, table } from "./frame";
import { field, radioTiles, textInput } from "./form";
import { matches, service } from "./state";
import type { Update } from "./types";

/** A database as the inventory has it. */
export type Db = Record<string, any>;

export const ENGINES: Record<string, { title: string; port: number; image: string; client: string }> = {
  postgres: { title: "PostgreSQL", port: 5432, image: "postgres", client: "psql" },
  mysql: { title: "MySQL", port: 3306, image: "mysql", client: "mysql" },
  mariadb: { title: "MariaDB", port: 3306, image: "mariadb", client: "mariadb" },
};

/** Every database, from the inventory. */
export function databases(): Db[] {
  return service("rds")?.listings.find((l) => l.title === "Databases")?.items.map((i) => i.detail) ?? [];
}

export function database(id: string): Db | undefined {
  return databases().find((d) => d.DBInstanceIdentifier === id);
}

export const dbPath = (id: string, tab = "connectivity") => `#/s/rds/databases/${encodeURIComponent(id)}/${tab}`;

export const engineText = (d: Db) => `${ENGINES[d.Engine]?.title ?? d.Engine} ${d.EngineVersion}`;

export const endpointText = (d: Db) => (d.Endpoint ? `${d.Endpoint.Address}:${d.Endpoint.Port}` : "-");

/** A status as the console shows it: Available, Backing up… */
export function statusLabel(status: string, note = ""): HTMLElement {
  const kind = status === "available" ? "ok" : status === "failed" || status === "incompatible-parameters" ? "bad" : status === "stopped" ? "" : "info";
  const words = status.replace(/-/g, " ");
  return h("span", { class: `status ${kind}${kind === "info" ? " busy" : ""}`, title: note || null }, words[0].toUpperCase() + words.slice(1));
}

/** The figure of one measure, or "-" when it's not running. */
export function measure(d: Db, key: string): string {
  const v = d.Stats?.[key];
  if (d.DBInstanceStatus !== "available" || v == null) return "-";
  if (key === "cpu") return `${Math.round(Number(v))}%`;
  if (key === "memory" || key === "size") return bytes(Number(v));
  return String(v);
}

// --- Actions ---------------------------------------------------------------

async function act(run: () => Promise<unknown>, done: string): Promise<void> {
  try {
    await run();
    notice(done);
  } catch (e) {
    notice((e as Error).message, "bad");
  }
}

export const stop = (id: string) => act(() => rds("StopDBInstance", { DBInstanceIdentifier: id }), `Stopping ${id}. Its data stays; start it again any time.`);
export const start = (id: string) => act(() => rds("StartDBInstance", { DBInstanceIdentifier: id }), `Starting ${id}`);
export const reboot = (id: string) => act(() => rds("RebootDBInstance", { DBInstanceIdentifier: id }), `Rebooting ${id}: a new container from its data, on the same port`);

export function takeSnapshot(id: string): void {
  const stamp = new Date().toISOString().slice(0, 16).replace(/[-:T]/g, "");
  const name = textInput({ mono: true, value: `${id}-${stamp}` });
  dialog({
    title: `Take a snapshot of ${id}`,
    body: [
      h("p", { class: "muted" }, "A copy of the database's data, which new databases can start from. The server pauses while it's copied."),
      field("Snapshot name", name, { constraint: "1 to 63 letters, numbers or hyphens; starts with a letter." }).el,
    ],
    action: "Take snapshot",
    confirm: async () => {
      await rds("CreateDBSnapshot", { DBInstanceIdentifier: id, DBSnapshotIdentifier: name.value.trim() });
      notice(`Taking snapshot ${name.value.trim()}`);
    },
  });
}

export function checkbox(label: string, checked = false): { el: HTMLElement; input: HTMLInputElement } {
  const input = h("input", { type: "checkbox", checked });
  return { el: h("label", { class: "check" }, input, h("span", null, label)), input };
}

export function modify(d: Db): void {
  const id = String(d.DBInstanceIdentifier);
  const managed = Boolean(d.MasterUserSecret);
  const password = h("input", { class: "input mono", type: "password", autocomplete: "new-password", placeholder: "Unchanged" });
  const port = textInput({ value: String(d.Endpoint?.Port ?? ""), placeholder: "A free one" });
  const cls = textInput({ mono: true, value: String(d.DBInstanceClass ?? "") });
  const storage = textInput({ value: String(d.AllocatedStorage ?? 20) });
  const protect = checkbox("Deletion protection: it can't be deleted until this is off");
  void rds("DescribeDBInstances", { DBInstanceIdentifier: id }).then((r) => (protect.input.checked = text(items(r, "DBInstances")[0], "DeletionProtection") === "true"));
  dialog({
    title: `Modify ${id}`,
    body: [
      managed
        ? h("p", { class: "muted" }, "The master password is managed in Secrets Manager.")
        : field("New master password", password, { optional: true, constraint: "At least 8 characters. Not / ' \" @ or spaces." }).el,
      field("Port on this computer", port, { hint: "A new port recreates the container from its data." }).el,
      h("div", { class: "inline" }, field("DB instance class", cls).el, field("Allocated storage, GiB", storage).el),
      protect.el,
    ],
    action: "Modify",
    confirm: async () => {
      const params: Params = {
        DBInstanceIdentifier: id,
        ApplyImmediately: true,
        DeletionProtection: protect.input.checked,
      };
      if (password.value) params.MasterUserPassword = password.value;
      if (port.value.trim() && port.value.trim() !== String(d.Endpoint?.Port ?? "")) params.DBPortNumber = port.value.trim();
      if (cls.value.trim() !== d.DBInstanceClass) params.DBInstanceClass = cls.value.trim();
      if (storage.value.trim() !== String(d.AllocatedStorage)) params.AllocatedStorage = storage.value.trim();
      await rds("ModifyDBInstance", params);
      notice(`Modifying ${id}`);
    },
  });
}

/** Deletes one database or more, asking first; one may keep a final snapshot. */
export function remove(ids: string[], after?: () => void): void {
  const one = ids.length === 1;
  const snapshot = checkbox("Create a final snapshot", one);
  const snapName = textInput({ mono: true, value: one ? `${ids[0]}-final` : "" });
  const snapField = field("Final snapshot name", snapName);
  snapField.el.hidden = !one;
  snapshot.input.addEventListener("change", () => (snapField.el.hidden = !snapshot.input.checked));
  const typed = textInput({ mono: true, placeholder: "delete me" });
  const open = dialog({
    title: one ? `Delete ${ids[0]}?` : `Delete ${ids.length} databases?`,
    body: [
      h("div", { class: "alert warn" }, h("span", null, one ? "The server and its data are deleted. A final snapshot keeps a copy." : `${ids.join(", ")}: their servers and data are deleted.`)),
      one ? [snapshot.el, snapField.el] : null,
      field('To confirm, type "delete me" in the field.', typed).el,
    ],
    action: "Delete",
    danger: true,
    confirm: async () => {
      for (const id of ids) {
        const keep = one && snapshot.input.checked;
        await rds("DeleteDBInstance", {
          DBInstanceIdentifier: id,
          SkipFinalSnapshot: !keep,
          FinalDBSnapshotIdentifier: keep ? snapName.value.trim() : undefined,
        });
      }
      notice(one ? `Deleting ${ids[0]}` : `Deleting ${ids.length} databases`);
      after?.();
    },
  });
  open.enable(false);
  typed.addEventListener("input", () => open.enable(typed.value === "delete me"));
}

/** The Actions a database has, as it is now. */
export function actionsOf(d: Db | undefined, page = false): MenuItem[] {
  if (!d) return [{ label: "Choose a database", run: () => {}, disabled: true }];
  const id = String(d.DBInstanceIdentifier);
  const s = d.DBInstanceStatus;
  const all: (MenuItem | null)[] = [
    page ? null : { label: "Connect", run: () => void (location.hash = dbPath(id)) },
    s === "stopped" ? { label: "Start", run: () => void start(id) } : { label: "Stop temporarily", run: () => void stop(id), disabled: s !== "available" },
    { label: "Reboot", run: () => void reboot(id), disabled: s !== "available" },
    page ? null : { label: "Take snapshot", run: () => takeSnapshot(id), disabled: s !== "available" && s !== "stopped" },
    page ? null : { label: "Modify", run: () => modify(d), disabled: s !== "available" },
    { label: "Copy endpoint", run: () => void copy(endpointText(d), h("span")).then(() => notice(`Copied ${endpointText(d)}`)), disabled: !d.Endpoint },
    page ? null : { label: "Delete", run: () => remove([id]), danger: true, line: true },
  ];
  return all.filter((x): x is MenuItem => x !== null);
}

// --- The list --------------------------------------------------------------

/** A database just made here: when it's up, a notice says where. */
let made: string | null = null;

export function databasesPage(main: HTMLElement): Update {
  const rows = () => databases().filter((d) => matches([d.DBInstanceIdentifier, d.Engine, d.DBInstanceStatus]));
  let drawn = false;
  const list = table(
    ["DB identifier", "Status", "Engine", "Class", "Endpoint", "Connections", "CPU"],
    () =>
      rows().map((d) => ({
        key: String(d.DBInstanceIdentifier),
        cells: [
          h("a", { href: dbPath(d.DBInstanceIdentifier), onclick: (e: Event) => e.stopPropagation() }, d.DBInstanceIdentifier),
          statusLabel(d.DBInstanceStatus, d.Note),
          engineText(d),
          String(d.DBInstanceClass ?? ""),
          endpointText(d),
          measure(d, "connections"),
          measure(d, "cpu"),
        ],
        mono: [3, 4],
        open: () => (location.hash = dbPath(d.DBInstanceIdentifier)),
      })),
    () => empty("No databases", "Each one is a real PostgreSQL, MySQL or MariaDB server, in a container on this computer.", "aws rds create-db-instance --engine postgres …"),
    // The table tells its choices as it's made, before the buttons are.
    { select: true, onSelect: () => drawn && renderButtons() },
  );
  const holder = h("span", { class: "actions-row" });
  const renderButtons = () => {
    const chosen = list.selected().map(String);
    const one = chosen.length === 1 ? database(chosen[0]) : undefined;
    const del = iconButton("trash", "Delete", () => remove(chosen), "");
    del.disabled = !chosen.length;
    holder.replaceChildren(
      iconButton("refresh", "", () => list.update()),
      actionsMenu("Actions", () => actionsOf(one)),
      del,
      iconButton("plus", "Create database", () => (location.hash = "#/s/rds/databases/+create"), "primary"),
    );
  };
  renderButtons();
  drawn = true;
  main.replaceChildren(
    crumbs(["RDS", "#/s/rds"], ["Databases", null]),
    container(
      "Databases",
      { count: databases().length, info: "Real servers", actions: [holder] },
      h("p", { class: "muted container-note" }, "Each one is a real database server running in a container, on this computer."),
      h("div", { class: "toolbar" }, filterBox(() => list.update(), "Find databases")),
      list.el,
    ),
  );
  return () => {
    list.update();
    const count = main.querySelector(".container .count");
    if (count) count.textContent = ` (${databases().length})`;
    const ready = made ? database(made) : undefined;
    if (ready?.DBInstanceStatus === "available" && ready.Endpoint) {
      notice(`Created database "${made}". ${engineText(ready)} is running and takes connections on ${endpointText(ready)}.`);
      made = null;
    }
  };
}

// --- Create database -------------------------------------------------------

const CLASSES = ["db.t4g.micro", "db.t4g.small", "db.t4g.medium", "db.t4g.large", "db.m7g.large", "db.m7g.xlarge", "db.r7g.large"];
const IDENTIFIER = /^[A-Za-z](?!.*--)[A-Za-z0-9-]{0,62}$/;
const USER = /^[A-Za-z][A-Za-z0-9_]{0,62}$/;
const PASSWORD = /^[!-~]{8,128}$/;

function select(options: [string, string][], chosen?: string): HTMLSelectElement {
  return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
}

/** A word for the shell: quoted when it needs to be. */
const shell = (s: string) => (/^[A-Za-z0-9_./=:,@-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

export function createPage(main: HTMLElement): Update {
  const engine = radioTiles(
    "engine",
    Object.entries(ENGINES).map(([value, e]) => ({ value, title: e.title, about: h("span", null, "The official ", h("code", null, e.image), " image") })),
    "postgres",
  );
  engine.el.classList.add("three");
  const version = select([]);
  const imageNote = h("div", { class: "field-constraint" });
  const familyOf = new Map<string, string>();
  /** `17.6` → `17`, `8.4.6` → `8.4`: the major version, as images are tagged. */
  const majorOf = (v: string) => (engine.value() === "postgres" ? v.split(".")[0] : v.split(".").slice(0, 2).join("."));
  const tagOf = (major: string) => (engine.value() === "postgres" ? `${major}-alpine` : major);
  const loadVersions = async () => {
    const kind = engine.value();
    const [all, def] = await Promise.all([rds("DescribeDBEngineVersions", { Engine: kind }), rds("DescribeDBEngineVersions", { Engine: kind, DefaultOnly: true })]);
    const fallback = majorOf(text(items(def, "DBEngineVersions")[0], "EngineVersion"));
    const versions = items(all, "DBEngineVersions").reverse();
    // By major version: the server is the image's current release of it,
    // and the database reports the version the server says it is.
    version.replaceChildren(
      ...versions.map((v) => {
        const major = majorOf(text(v, "EngineVersion"));
        familyOf.set(major, text(v, "DBParameterGroupFamily"));
        return h("option", { value: major, selected: major === fallback }, `${ENGINES[kind].title} ${major}`);
      }),
    );
    await loadGroups();
    check();
  };

  const identifier = textInput({ mono: true, placeholder: "app-db" });
  const idField = field("DB instance identifier", identifier, { constraint: "1 to 63 letters, numbers or hyphens; starts with a letter. Unique in this region." });
  const user = textInput({ mono: true, value: "app" });
  const userField = field("Master username", user, { constraint: "Letters, numbers and underscores; starts with a letter." });
  const credentials = radioTiles(
    "credentials",
    [
      { value: "managed", title: "Managed in Secrets Manager", about: h("span", null, "A random password, kept as a secret you can read with ", h("code", null, "get-secret-value"), ".") },
      { value: "self", title: "Self managed", about: "Type a password." },
    ],
    "self",
  );
  const password = h("input", { class: "input mono", type: "password", autocomplete: "new-password" });
  const passwordField = field("Master password", password, { constraint: "At least 8 characters. Not / ' \" @ or spaces." });
  credentials.onChange((v) => (passwordField.el.hidden = v === "managed"));
  const dbName = textInput({ mono: true, placeholder: "app" });
  const cls = select(CLASSES.map((c) => [c, c]), "db.t4g.micro");
  const storage = textInput({ value: "20" });
  const port = textInput({ placeholder: "A free one" });
  const portNote = h("div", { class: "field-constraint" });
  const retention = textInput({ value: "1" });
  const group = select([["", "The default"]]);
  const loadGroups = async () => {
    const family = familyOf.get(version.value) ?? "";
    const answer = await rds("DescribeDBParameterGroups");
    const names = items(answer, "DBParameterGroups").filter((g) => text(g, "DBParameterGroupFamily") === family).map((g) => text(g, "DBParameterGroupName"));
    group.replaceChildren(...names.map((n) => h("option", { value: n.startsWith("default.") ? "" : n }, n)));
  };
  const protect = checkbox("Deletion protection: it can't be deleted until this is turned off");
  const copyTags = checkbox("Copy tags to snapshots", true);
  const tagKey = textInput({ mono: true, placeholder: "Key" });
  const tagValue = textInput({ mono: true, placeholder: "Value" });
  const more = h(
    "details",
    { class: "container more" },
    h("summary", null, h("b", null, "Additional configuration"), h("span", { class: "muted" }, " - backups, parameter group, deletion protection, tags")),
    h(
      "div",
      { class: "body" },
      field("DB parameter group", group, { hint: "Kept with the database; its settings aren't applied to the server." }).el,
      field("Backup retention period, days", retention, { hint: "Kept as given: snapshots you take are the backups here." }).el,
      protect.el,
      copyTags.el,
      field("Tag", h("div", { class: "inline" }, tagKey, tagValue), { optional: true }).el,
    ),
  );

  const input = (): Params => {
    const managed = credentials.value() === "managed";
    return {
      DBInstanceIdentifier: identifier.value.trim(),
      Engine: engine.value(),
      EngineVersion: version.value,
      DBInstanceClass: cls.value,
      AllocatedStorage: storage.value.trim(),
      MasterUsername: user.value.trim(),
      ManageMasterUserPassword: managed ? true : undefined,
      MasterUserPassword: managed ? undefined : password.value,
      DBName: dbName.value.trim(),
      Port: port.value.trim(),
      DBParameterGroupName: group.value,
      BackupRetentionPeriod: retention.value.trim(),
      DeletionProtection: protect.input.checked ? true : undefined,
      CopyTagsToSnapshot: copyTags.input.checked ? true : undefined,
      "Tags.Tag.1.Key": tagKey.value.trim() || undefined,
      "Tags.Tag.1.Value": tagKey.value.trim() ? tagValue.value : undefined,
    };
  };
  const problems = (): string[] => {
    const out: string[] = [];
    const id = identifier.value.trim();
    const idOk = IDENTIFIER.test(id) && !id.endsWith("-");
    idField.error(id && !idOk ? "1 to 63 letters, numbers or hyphens; starts with a letter; no two hyphens together and none at the end." : null);
    if (!idOk) out.push("identifier");
    const userOk = USER.test(user.value.trim()) && (engine.value() === "postgres" || (user.value.trim().length <= 16 && user.value.trim() !== "root"));
    userField.error(user.value && !userOk ? "Letters, numbers and underscores, starting with a letter (MySQL and MariaDB: up to 16, not root)." : null);
    if (!userOk) out.push("user");
    if (credentials.value() === "self") {
      const ok = PASSWORD.test(password.value) && !/[/'"@]/.test(password.value);
      passwordField.error(password.value && !ok ? "At least 8 printable characters, without / ' \" @ or spaces." : null);
      if (!ok) out.push("password");
    }
    return out;
  };
  const command = h("code", { class: "command" });
  const create = button("Create database", () => void submit(), "primary");
  const check = () => {
    create.disabled = problems().length > 0;
    const kind = engine.value();
    imageNote.replaceChildren("Runs the image ", h("code", null, `${ENGINES[kind].image}:${tagOf(version.value)}`), ": its current ", version.value, " release.");
    portNote.replaceChildren(
      "Leave it empty for a free one. Containers on the ",
      h("code", null, "ferrocloud"),
      " network reach it as ",
      h("code", null, `${identifier.value.trim() || "<identifier>"}:${ENGINES[kind].port}`),
      ".",
    );
    const i = input();
    const flags: [string, unknown][] = [
      ["--db-instance-identifier", i.DBInstanceIdentifier || "<identifier>"],
      ["--engine", i.Engine],
      ["--engine-version", i.EngineVersion],
      ["--db-instance-class", i.DBInstanceClass],
      ["--allocated-storage", i.AllocatedStorage],
      ["--master-username", i.MasterUsername],
      ["--master-user-password", i.MasterUserPassword ? "<password>" : undefined],
      ["--db-name", i.DBName],
      ["--port", i.Port],
      ["--db-parameter-group-name", i.DBParameterGroupName],
    ];
    command.textContent = [
      "aws rds create-db-instance",
      ...flags.filter(([, v]) => v !== undefined && v !== "").map(([k, v]) => `${k} ${shell(String(v))}`),
      i.ManageMasterUserPassword ? "--manage-master-user-password" : "",
      i.DeletionProtection ? "--deletion-protection" : "",
    ]
      .filter(Boolean)
      .join(" ");
  };
  const submit = async () => {
    if (problems().length) return;
    create.disabled = true;
    const i = input();
    try {
      await rds("CreateDBInstance", i);
    } catch (e) {
      notice((e as Error).message, "bad");
      create.disabled = false;
      return;
    }
    made = String(i.DBInstanceIdentifier).toLowerCase();
    notice(`Creating ${made}. The first time, the engine's image is downloaded.`);
    location.hash = "#/s/rds/databases";
  };
  engine.onChange(() => void loadVersions());
  version.addEventListener("change", () => void loadGroups());

  const page = h("div");
  page.addEventListener("input", check);
  page.addEventListener("change", check);
  page.addEventListener("click", () => setTimeout(check));
  page.replaceChildren(
    crumbs(["RDS", "#/s/rds"], ["Databases", "#/s/rds/databases"], ["Create database", null]),
    heading(h("span", { class: "with-tile" }, serviceTile("rds", 40), "Create database"), "A real database server starts in a container. The first time, its image is downloaded."),
    h(
      "div",
      { class: "narrow" },
      container("Engine options", {}, h("div", { class: "body" }, engine.el, field("Engine version", version).el, imageNote)),
      container("Settings", {}, h("div", { class: "body" }, idField.el, userField.el, h("div", { class: "field" }, h("label", null, "Credentials management"), credentials.el), passwordField.el, field("Initial database name", dbName, { optional: true }).el)),
      container(
        "Instance and storage",
        {},
        h("div", { class: "body" }, h("p", { class: "muted" }, "Kept as given and shown as on AWS; they don't limit the container."), h("div", { class: "inline" }, field("DB instance class", cls).el, field("Allocated storage, GiB", storage).el)),
      ),
      container("Connectivity", {}, h("div", { class: "body" }, field("Port on this computer", port).el, portNote)),
      more,
      h("div", { class: "alert info" }, h("span", null, "The same database from a terminal: ", command, " ", button("Copy command", (e) => void copy(command.textContent ?? "", e.currentTarget as HTMLElement), "link"))),
      h("div", { class: "form-actions" }, button("Cancel", () => (location.hash = "#/s/rds/databases"), "link"), create),
    ),
  );
  main.replaceChildren(page);
  void loadVersions().catch((e) => notice((e as Error).message, "bad"));
  check();
  identifier.focus();
  // Nothing here changes with the inventory.
  return () => {};
}

