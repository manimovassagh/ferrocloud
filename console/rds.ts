// RDS's own pages: its side navigation, the Dashboard, Snapshots (with
// Restore), and subnet and parameter groups. Databases are in
// databases.ts, one database's page in database.ts.
//
// Pages: #/s/rds (Dashboard), databases[/+create | /<id>/<tab>],
// snapshots, subnet-groups, parameter-groups.

import { field as text, items, rds } from "./aws";
import { serviceTile } from "./catalog";
import { confirmDanger, dialog } from "./dialog";
import { h } from "./dom";
import { databasePage } from "./database";
import { type Db, ENGINES, createPage, databases, databasesPage, dbPath, statusLabel } from "./databases";
import { button, container, crumbs, empty, filterBox, heading, iconButton, notice, openDrawer, table } from "./frame";
import { field, textInput } from "./form";
import { matches, service } from "./state";
import type { Browser, Update } from "./types";

/** Every snapshot, from the inventory. */
export function snapshots(): Db[] {
  return service("rds")?.listings.find((l) => l.title === "Snapshots")?.items.map((i) => i.detail) ?? [];
}

/** Restores a snapshot to a new database, asking for its name. */
export function restore(snapshot: string): void {
  const name = textInput({ mono: true, value: `${snapshot.replace(/-final$/, "")}-restored`.slice(0, 63) });
  const port = textInput({ placeholder: "A free one" });
  dialog({
    title: `Restore ${snapshot}`,
    body: [
      h("p", { class: "muted" }, "A new database starts with the snapshot's data, engine, version and master user."),
      field("New DB instance identifier", name).el,
      field("Port on this computer", port, { optional: true }).el,
    ],
    action: "Restore",
    confirm: async () => {
      await rds("RestoreDBInstanceFromDBSnapshot", { DBSnapshotIdentifier: snapshot, DBInstanceIdentifier: name.value.trim(), Port: port.value.trim() });
      notice(`Restoring ${snapshot} to ${name.value.trim()}`);
      location.hash = dbPath(name.value.trim().toLowerCase());
    },
  });
}

// --- Dashboard -------------------------------------------------------------

function dashboard(main: HTMLElement): Update {
  const figures = h("div", { class: "figures-row six" });
  const engines = h("div", { class: "body" });
  const draw = () => {
    const all = databases();
    const by = (s: string) => all.filter((d) => d.DBInstanceStatus === s).length;
    const link = (href: string, label: string, n: number) => h("a", { class: "figure", href }, h("span", null, label), h("strong", null, String(n)));
    figures.replaceChildren(
      link("#/s/rds/databases", "Databases", all.length),
      link("#/s/rds/databases", "Available", by("available")),
      link("#/s/rds/databases", "Stopped", by("stopped")),
      link("#/s/rds/snapshots", "Snapshots", snapshots().length),
      link("#/s/rds/databases", "Starting or changing", all.filter((d) => !["available", "stopped", "failed"].includes(d.DBInstanceStatus)).length),
      link("#/s/rds/databases", "Failed", by("failed")),
    );
    engines.replaceChildren(
      all.length
        ? h(
            "ul",
            { class: "plain" },
            Object.entries(ENGINES).map(([kind, e]) => {
              const n = all.filter((d) => d.Engine === kind).length;
              return n ? h("li", null, h("b", null, e.title), `: ${n}`) : null;
            }),
          )
        : empty("No databases yet", "Create one here, or with the CLI, an SDK or Terraform.", "aws rds create-db-instance --engine postgres …"),
    );
  };
  draw();
  main.replaceChildren(
    crumbs(["RDS", "#/s/rds"], ["Dashboard", null]),
    heading(
      h("span", { class: "with-tile" }, serviceTile("rds", 40), "Dashboard"),
      "Real PostgreSQL, MySQL and MariaDB servers, each in its own container on this computer, behind RDS's API.",
      iconButton("plus", "Create database", () => (location.hash = "#/s/rds/databases/+create"), "primary"),
    ),
    container("Resources", {}, h("div", { class: "body" }, figures)),
    container("By engine", {}, engines),
    container(
      "Good to know",
      {},
      h(
        "ul",
        { class: "body plain notes" },
        h("li", null, "ferrocloud starts the servers through the container engine (Docker, Podman…). In a container, mount its socket: ", h("code", null, "-v /var/run/docker.sock:/var/run/docker.sock"), "."),
        h("li", null, "Each database is published on a port of this computer, and named by its identifier on the ", h("code", null, "ferrocloud"), " network for other containers."),
        h("li", null, "Data lives in a volume per database: it outlives restarts, and goes with the database or a reset."),
      ),
    ),
  );
  return draw;
}

// --- Snapshots -------------------------------------------------------------

function snapshotsPage(main: HTMLElement): Update {
  let drawn = false;
  const list = table(
    ["Snapshot", "Database", "Status", "Engine", "Created"],
    () =>
      snapshots()
        .filter((s) => matches([s.DBSnapshotIdentifier, s.DBInstanceIdentifier]))
        .map((s) => ({
          key: String(s.DBSnapshotIdentifier),
          cells: [
            s.DBSnapshotIdentifier,
            h("a", { href: dbPath(s.DBInstanceIdentifier), onclick: (e: Event) => e.stopPropagation() }, s.DBInstanceIdentifier),
            statusLabel(s.Status),
            `${ENGINES[s.Engine]?.title ?? s.Engine} ${s.EngineVersion}`,
            new Date(s.SnapshotCreateTime).toLocaleString(),
          ],
          mono: [0],
          open: () =>
            openDrawer(
              String(s.DBSnapshotIdentifier),
              statusLabel(s.Status),
              h("pre", null, JSON.stringify(s, null, 2)),
              h("div", { class: "actions" }, iconButton("database", "Restore", () => restore(String(s.DBSnapshotIdentifier)), "primary")),
            ),
        })),
    () => empty("No snapshots", "Take one from a database's page, or with create-db-snapshot.", "aws rds create-db-snapshot --db-instance-identifier app-db --db-snapshot-identifier app-db-1"),
    { select: true, onSelect: () => drawn && draw() },
  );
  const holder = h("span", { class: "actions-row" });
  const draw = () => {
    const chosen = list.selected().map(String);
    const restoreButton = button("Restore", () => restore(chosen[0]));
    restoreButton.disabled = chosen.length !== 1;
    const del = iconButton("trash", "Delete", () =>
      confirmDanger({
        title: chosen.length === 1 ? `Delete snapshot ${chosen[0]}?` : `Delete ${chosen.length} snapshots?`,
        warning: "The copies of the data are deleted. Databases made from them stay.",
        typeName: chosen.length === 1 ? chosen[0] : "delete",
        action: "Delete",
        run: async () => {
          for (const id of chosen) await rds("DeleteDBSnapshot", { DBSnapshotIdentifier: id });
          notice(chosen.length === 1 ? `Deleted snapshot ${chosen[0]}` : `Deleted ${chosen.length} snapshots`);
        },
      }),
    );
    del.disabled = !chosen.length;
    holder.replaceChildren(restoreButton, del);
  };
  draw();
  drawn = true;
  main.replaceChildren(
    crumbs(["RDS", "#/s/rds"], ["Snapshots", null]),
    container("Manual snapshots", { count: snapshots().length, actions: [holder] }, h("div", { class: "toolbar" }, filterBox(() => list.update(), "Find snapshots")), list.el),
  );
  return () => {
    list.update();
    const count = main.querySelector(".container .count");
    if (count) count.textContent = ` (${snapshots().length})`;
  };
}

// --- Subnet groups ---------------------------------------------------------

function subnetGroupsPage(main: HTMLElement): Update {
  let groups: Element[] = [];
  const list = table(
    ["Name", "Description", "VPC", "Subnets"],
    () =>
      groups.map((g) => {
        const name = text(g, "DBSubnetGroupName");
        const subnets = items(g, "Subnets").map((s) => text(s, "SubnetIdentifier"));
        return {
          key: name,
          cells: [name, text(g, "DBSubnetGroupDescription"), text(g, "VpcId"), subnets.join(", ")],
          mono: [0, 2, 3],
          open: () =>
            openDrawer(
              name,
              h("dl", null, h("dt", null, "ARN"), h("dd", { class: "mono" }, text(g, "DBSubnetGroupArn")), h("dt", null, "Subnets"), h("dd", { class: "mono" }, subnets.join(", "))),
              h(
                "div",
                { class: "actions" },
                iconButton("trash", "Delete", () =>
                  confirmDanger({
                    title: `Delete subnet group ${name}?`,
                    warning: "Databases that name it keep running.",
                    typeName: name,
                    action: "Delete",
                    run: async () => {
                      await rds("DeleteDBSubnetGroup", { DBSubnetGroupName: name });
                      notice(`Deleted subnet group ${name}`);
                      void load();
                    },
                  }), "danger"),
              ),
            ),
        };
      }),
    () => empty("No subnet groups", "Kept as given, for what Terraform and CloudFormation set up: databases here are reached on this computer."),
  );
  const load = async () => {
    groups = items(await rds("DescribeDBSubnetGroups"), "DBSubnetGroups");
    list.update();
    const count = main.querySelector(".container .count");
    if (count) count.textContent = ` (${groups.length})`;
  };
  const create = () => {
    const name = textInput({ mono: true, placeholder: "private" });
    const about = textInput({ value: "Private subnets" });
    const subnets = textInput({ mono: true, placeholder: "subnet-0a1b, subnet-2c3d" });
    dialog({
      title: "Create subnet group",
      body: [field("Name", name).el, field("Description", about).el, field("Subnet IDs", subnets, { hint: "Kept as given, separated by commas." }).el],
      action: "Create",
      confirm: async () => {
        const params: Record<string, string> = { DBSubnetGroupName: name.value.trim(), DBSubnetGroupDescription: about.value };
        subnets.value.split(/[\s,]+/).filter(Boolean).forEach((s, i) => (params[`SubnetIds.SubnetIdentifier.${i + 1}`] = s));
        await rds("CreateDBSubnetGroup", params);
        notice(`Created subnet group ${name.value.trim()}`);
        void load();
      },
    });
  };
  main.replaceChildren(crumbs(["RDS", "#/s/rds"], ["Subnet groups", null]), container("Subnet groups", { count: 0, info: "Kept", actions: [iconButton("plus", "Create subnet group", create, "primary")] }, list.el));
  void load().catch((e) => notice((e as Error).message, "bad"));
  return () => {};
}

// --- Parameter groups ------------------------------------------------------

function parameterGroupsPage(main: HTMLElement): Update {
  let groups: Element[] = [];
  const list = table(
    ["Name", "Family", "Description"],
    () =>
      groups.map((g) => {
        const name = text(g, "DBParameterGroupName");
        return { key: name, cells: [name, text(g, "DBParameterGroupFamily"), text(g, "Description")], mono: [0, 1], open: () => void openGroup(name) };
      }),
    () => empty("No parameter groups"),
  );
  const load = async () => {
    groups = items(await rds("DescribeDBParameterGroups"), "DBParameterGroups");
    list.update();
    const count = main.querySelector(".container .count");
    if (count) count.textContent = ` (${groups.length})`;
  };
  const openGroup = async (name: string) => {
    const own = name.startsWith("default.");
    const params = items(await rds("DescribeDBParameters", { DBParameterGroupName: name, Source: "user" }), "Parameters");
    const key = textInput({ mono: true, placeholder: "work_mem" });
    const value = textInput({ mono: true, placeholder: "8192" });
    openDrawer(
      name,
      h("p", { class: "muted" }, "Kept with the group and given back; the servers here run with their engine's own settings."),
      params.length
        ? h("dl", null, params.map((p) => [h("dt", { class: "mono" }, text(p, "ParameterName")), h("dd", { class: "mono" }, text(p, "ParameterValue"))]))
        : h("p", { class: "muted" }, "No parameters set."),
      own
        ? h("p", { class: "muted" }, "A default group can't be changed.")
        : h(
            "div",
            null,
            h("div", { class: "row-actions" }, key, value, button("Set", () => void (async () => {
              await rds("ModifyDBParameterGroup", {
                DBParameterGroupName: name,
                "Parameters.Parameter.1.ParameterName": key.value.trim(),
                "Parameters.Parameter.1.ParameterValue": value.value,
                "Parameters.Parameter.1.ApplyMethod": "immediate",
              });
              void openGroup(name);
            })().catch((e) => notice((e as Error).message, "bad")))),
            h(
              "div",
              { class: "actions" },
              iconButton("trash", "Delete group", () =>
                confirmDanger({
                  title: `Delete parameter group ${name}?`,
                  warning: "Its parameters are deleted.",
                  typeName: name,
                  action: "Delete",
                  run: async () => {
                    await rds("DeleteDBParameterGroup", { DBParameterGroupName: name });
                    notice(`Deleted parameter group ${name}`);
                    void load();
                  },
                }), "danger"),
            ),
          ),
    );
  };
  const create = async () => {
    const answer = await rds("DescribeDBEngineVersions");
    const families = [...new Set(items(answer, "DBEngineVersions").map((v) => text(v, "DBParameterGroupFamily")))];
    const name = textInput({ mono: true, placeholder: "tuned" });
    const family = h("select", { class: "input" }, families.map((f) => h("option", { value: f }, f)));
    const about = textInput({ value: "My settings" });
    dialog({
      title: "Create parameter group",
      body: [field("Name", name).el, field("Family", family).el, field("Description", about).el],
      action: "Create",
      confirm: async () => {
        await rds("CreateDBParameterGroup", { DBParameterGroupName: name.value.trim(), DBParameterGroupFamily: family.value, Description: about.value });
        notice(`Created parameter group ${name.value.trim()}`);
        void load();
      },
    });
  };
  main.replaceChildren(
    crumbs(["RDS", "#/s/rds"], ["Parameter groups", null]),
    container("Parameter groups", { count: 0, info: "Kept", actions: [iconButton("plus", "Create parameter group", () => void create(), "primary")] }, list.el),
  );
  void load().catch((e) => notice((e as Error).message, "bad"));
  return () => {};
}

export const rdsBrowser: Browser = {
  noun: "database",
  nav: [
    { label: "Dashboard", path: "" },
    { label: "Databases", path: "databases", listing: "Databases" },
    { label: "Snapshots", path: "snapshots", listing: "Snapshots" },
    { label: "Subnet groups", path: "subnet-groups" },
    { label: "Parameter groups", path: "parameter-groups" },
  ],
  create: () => (location.hash = "#/s/rds/databases/+create"),
  page: (main, path) => {
    const [page, ...rest] = path.split("/");
    if (page === "databases") {
      const [id, tab] = rest.map(decodeURIComponent);
      if (id === "+create") return createPage(main);
      return id ? databasePage(main, id, tab ?? "") : databasesPage(main);
    }
    if (page === "snapshots") return snapshotsPage(main);
    if (page === "subnet-groups") return subnetGroupsPage(main);
    if (page === "parameter-groups") return parameterGroupsPage(main);
    if (page) {
      // From the search: a database or a snapshot by name.
      const name = decodeURIComponent(page);
      if (snapshots().some((s) => s.DBSnapshotIdentifier === name)) return snapshotsPage(main);
      return databasePage(main, name, rest[0] ?? "");
    }
    return dashboard(main);
  },
};
