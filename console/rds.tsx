// RDS's own pages: its side navigation, the Dashboard, Snapshots (with
// Restore), and subnet and parameter groups. Databases are in
// databases.tsx, one database's page in database.tsx.
//
// Pages: #/s/rds (Dashboard), databases[/+create | /<id>/<tab>],
// snapshots, subnet-groups, parameter-groups.

import { useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import Link from "@cloudscape-design/components/link";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import { field as text, items, rds } from "./aws";
import { DatabasePage } from "./database";
import { type Db, CreatePage, DatabasesPage, ENGINES, StatusLabel, databases, dbPath } from "./databases";
import { Crumbs, closeDrawer, notice, openDrawer, openModal } from "./frame";
import { service, state, useConsole } from "./state";
import type { Browser } from "./types";
import { Code, DataTable, Empty, Facts, FormModal, PageHeader, confirmDanger } from "./ui";

/** Every snapshot, from the inventory. */
export function snapshots(known = state): Db[] {
  return service("rds", known)?.listings.find((l) => l.title === "Snapshots")?.items.map((i) => i.detail as Db) ?? [];
}

function RestoreModal({ snapshot, close }: { snapshot: string; close(): void }) {
  const [name, setName] = useState(`${snapshot.replace(/-final$/, "")}-restored`.slice(0, 63));
  const [port, setPort] = useState("");
  return (
    <FormModal
      title={`Restore ${snapshot}`}
      action="Restore"
      close={close}
      confirm={async () => {
        await rds("RestoreDBInstanceFromDBSnapshot", { DBSnapshotIdentifier: snapshot, DBInstanceIdentifier: name.trim(), Port: port.trim() });
        notice(`Restoring ${snapshot} to ${name.trim()}`);
        closeDrawer();
        location.hash = dbPath(name.trim().toLowerCase());
      }}
    >
      <Box color="text-body-secondary">A new database starts with the snapshot's data, engine, version and master user.</Box>
      <FormField label="New DB instance identifier">
        <Input value={name} autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="Port on this computer" description="Optional">
        <Input value={port} placeholder="A free one" inputMode="numeric" onChange={({ detail }) => setPort(detail.value)} />
      </FormField>
    </FormModal>
  );
}

/** Restores a snapshot to a new database, asking for its name. */
export const restore = (snapshot: string) => openModal((close) => <RestoreModal snapshot={snapshot} close={close} />);

// --- Dashboard -------------------------------------------------------------

function Dashboard() {
  const known = useConsole();
  const all = databases(known);
  const by = (s: string) => all.filter((d) => d.DBInstanceStatus === s).length;
  const figures: [string, string, number][] = [
    ["#/s/rds/databases", "Databases", all.length],
    ["#/s/rds/databases", "Available", by("available")],
    ["#/s/rds/databases", "Stopped", by("stopped")],
    ["#/s/rds/snapshots", "Snapshots", snapshots(known).length],
    ["#/s/rds/databases", "Starting or changing", all.filter((d) => !["available", "stopped", "failed"].includes(d.DBInstanceStatus)).length],
    ["#/s/rds/databases", "Failed", by("failed")],
  ];
  return (
    <ContentLayout
      header={
        <PageHeader
          title="Dashboard"
          service="rds"
          about="Real PostgreSQL, MySQL and MariaDB servers, each in its own container on this computer, behind RDS's API."
          actions={
            <Button variant="primary" iconName="add-plus" onClick={() => (location.hash = "#/s/rds/databases/+create")}>
              Create database
            </Button>
          }
        />
      }
      breadcrumbs={<Crumbs parts={[["RDS", "#/s/rds"], ["Dashboard", null]]} />}
    >
      <SpaceBetween size="l">
        <Container header={<Header>Resources</Header>}>
          <div className="figures-row six">
            {figures.map(([href, label, n]) => (
              <a key={label} className="figure" href={href}>
                <span>{label}</span>
                <strong>{n}</strong>
              </a>
            ))}
          </div>
        </Container>
        <Container header={<Header>By engine</Header>}>
          {all.length ? (
            <Facts
              columns={3}
              items={Object.entries(ENGINES)
                .map(([kind, e]): [string, string] => [e.title, String(all.filter((d) => d.Engine === kind).length)])
                .filter(([, n]) => n !== "0")}
            />
          ) : (
            <Empty title="No databases yet" line="Create one here, or with the CLI, an SDK or Terraform." command="aws rds create-db-instance --engine postgres …" />
          )}
        </Container>
        <Container header={<Header>Good to know</Header>}>
          <ul className="notes">
            <li>
              ferrocloud starts the servers through the container engine (Docker, Podman…). In a container, mount its socket: <code>-v /var/run/docker.sock:/var/run/docker.sock</code>.
            </li>
            <li>
              Each database is published on a port of this computer, and named by its identifier on the <code>ferrocloud</code> network for other containers.
            </li>
            <li>Data lives in a volume per database: it outlives restarts, and goes with the database or a reset.</li>
          </ul>
        </Container>
      </SpaceBetween>
    </ContentLayout>
  );
}

// --- Snapshots -------------------------------------------------------------

function SnapshotsPage() {
  const known = useConsole();
  const all = snapshots(known);
  const [chosen, setChosen] = useState<string[]>([]);
  const selected = all.filter((s) => chosen.includes(s.DBSnapshotIdentifier));
  const ids = selected.map((s) => String(s.DBSnapshotIdentifier));
  const removeChosen = () =>
    confirmDanger({
      title: ids.length === 1 ? `Delete snapshot ${ids[0]}?` : `Delete ${ids.length} snapshots?`,
      warning: "The copies of the data are deleted. Databases made from them stay.",
      typeName: ids.length === 1 ? ids[0] : "delete",
      action: "Delete",
      run: async () => {
        for (const id of ids) await rds("DeleteDBSnapshot", { DBSnapshotIdentifier: id });
        notice(ids.length === 1 ? `Deleted snapshot ${ids[0]}` : `Deleted ${ids.length} snapshots`);
        setChosen([]);
      },
    });
  return (
    <ContentLayout header={<PageHeader title="Snapshots" service="rds" about="Copies of databases' data, which new databases can start from." />} breadcrumbs={<Crumbs parts={[["RDS", "#/s/rds"], ["Snapshots", null]]} />}>
      <DataTable<Db>
        id="rds.snapshots"
        title="Manual snapshots"
        items={all}
        loading={!known.inventory}
        trackBy={(s) => String(s.DBSnapshotIdentifier)}
        select="multi"
        selected={selected}
        onSelect={(x) => setChosen(x.map((s) => String(s.DBSnapshotIdentifier)))}
        filterText={(s) => `${s.DBSnapshotIdentifier} ${s.DBInstanceIdentifier}`}
        filterPlaceholder="Find snapshots"
        columns={[
          { id: "id", header: "Snapshot", cell: (s) => <span className="mono">{s.DBSnapshotIdentifier}</span>, sort: (s) => String(s.DBSnapshotIdentifier) },
          { id: "db", header: "Database", cell: (s) => <Link href={dbPath(s.DBInstanceIdentifier)}>{s.DBInstanceIdentifier}</Link>, sort: (s) => String(s.DBInstanceIdentifier) },
          { id: "status", header: "Status", cell: (s) => <StatusLabel status={s.Status} />, sort: (s) => String(s.Status) },
          { id: "engine", header: "Engine", cell: (s) => `${ENGINES[s.Engine]?.title ?? s.Engine} ${s.EngineVersion}` },
          { id: "created", header: "Created", cell: (s) => new Date(s.SnapshotCreateTime).toLocaleString(), sort: (s) => Date.parse(s.SnapshotCreateTime) },
        ]}
        onOpen={(s) =>
          openDrawer(
            String(s.DBSnapshotIdentifier),
            <SpaceBetween size="m">
              <StatusLabel status={s.Status} />
              <Button variant="primary" onClick={() => restore(String(s.DBSnapshotIdentifier))}>
                Restore
              </Button>
              <Code>{JSON.stringify(s, null, 2)}</Code>
            </SpaceBetween>,
          )
        }
        actions={
          <>
            <Button disabled={ids.length !== 1} onClick={() => restore(ids[0])}>
              Restore
            </Button>
            <Button disabled={!ids.length} onClick={removeChosen}>
              Delete
            </Button>
          </>
        }
        empty={
          <Empty
            title="No snapshots"
            line="Take one from a database's page, or with create-db-snapshot."
            command="aws rds create-db-snapshot --db-instance-identifier app-db --db-snapshot-identifier app-db-1"
          />
        }
      />
    </ContentLayout>
  );
}

// --- Subnet groups ---------------------------------------------------------

interface SubnetGroup {
  name: string;
  about: string;
  vpc: string;
  arn: string;
  subnets: string[];
}

function NewSubnetGroup({ close, done }: { close(): void; done(): void }) {
  const [name, setName] = useState("");
  const [about, setAbout] = useState("Private subnets");
  const [subnets, setSubnets] = useState("");
  return (
    <FormModal
      title="Create subnet group"
      action="Create"
      close={close}
      confirm={async () => {
        const params: Record<string, string> = { DBSubnetGroupName: name.trim(), DBSubnetGroupDescription: about };
        subnets
          .split(/[\s,]+/)
          .filter(Boolean)
          .forEach((s, i) => (params[`SubnetIds.SubnetIdentifier.${i + 1}`] = s));
        await rds("CreateDBSubnetGroup", params);
        notice(`Created subnet group ${name.trim()}`);
        done();
      }}
    >
      <FormField label="Name">
        <Input value={name} placeholder="private" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="Description">
        <Input value={about} onChange={({ detail }) => setAbout(detail.value)} />
      </FormField>
      <FormField label="Subnet IDs" description="Kept as given, separated by commas.">
        <Input value={subnets} placeholder="subnet-0a1b, subnet-2c3d" onChange={({ detail }) => setSubnets(detail.value)} />
      </FormField>
    </FormModal>
  );
}

function SubnetGroupsPage() {
  const [groups, setGroups] = useState<SubnetGroup[] | null>(null);
  const load = useCallback(async () => {
    try {
      setGroups(
        items(await rds("DescribeDBSubnetGroups"), "DBSubnetGroups").map((g) => ({
          name: text(g, "DBSubnetGroupName"),
          about: text(g, "DBSubnetGroupDescription"),
          vpc: text(g, "VpcId"),
          arn: text(g, "DBSubnetGroupArn"),
          subnets: items(g, "Subnets").map((s) => text(s, "SubnetIdentifier")),
        })),
      );
    } catch (e) {
      setGroups([]);
      notice((e as Error).message, "bad");
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  const open = (g: SubnetGroup) =>
    openDrawer(
      g.name,
      <SpaceBetween size="m">
        <Facts
          items={[
            ["ARN", <span className="mono">{g.arn}</span>],
            ["Subnets", <span className="mono">{g.subnets.join(", ")}</span>],
          ]}
        />
        <Button
          iconName="remove"
          onClick={() =>
            confirmDanger({
              title: `Delete subnet group ${g.name}?`,
              warning: "Databases that name it keep running.",
              typeName: g.name,
              action: "Delete",
              run: async () => {
                await rds("DeleteDBSubnetGroup", { DBSubnetGroupName: g.name });
                notice(`Deleted subnet group ${g.name}`);
                closeDrawer();
                void load();
              },
            })
          }
        >
          Delete
        </Button>
      </SpaceBetween>,
    );
  return (
    <ContentLayout header={<PageHeader title="Subnet groups" service="rds" />} breadcrumbs={<Crumbs parts={[["RDS", "#/s/rds"], ["Subnet groups", null]]} />}>
      <DataTable<SubnetGroup>
        id="rds.subnet-groups"
        title="Subnet groups"
        info={<Box variant="small" color="text-status-info">Kept</Box>}
        items={groups ?? []}
        loading={groups === null}
        trackBy={(g) => g.name}
        columns={[
          { id: "name", header: "Name", cell: (g) => <span className="mono">{g.name}</span>, sort: (g) => g.name },
          { id: "about", header: "Description", cell: (g) => g.about },
          { id: "vpc", header: "VPC", cell: (g) => <span className="mono">{g.vpc}</span> },
          { id: "subnets", header: "Subnets", cell: (g) => <span className="mono">{g.subnets.join(", ")}</span> },
        ]}
        onOpen={open}
        actions={
          <Button variant="primary" iconName="add-plus" onClick={() => openModal((close) => <NewSubnetGroup close={close} done={() => void load()} />)}>
            Create subnet group
          </Button>
        }
        empty={<Empty title="No subnet groups" line="Kept as given, for what Terraform and CloudFormation set up: databases here are reached on this computer." />}
      />
    </ContentLayout>
  );
}

// --- Parameter groups ------------------------------------------------------

interface ParameterGroup {
  name: string;
  family: string;
  about: string;
}

function NewParameterGroup({ families, close, done }: { families: string[]; close(): void; done(): void }) {
  const [name, setName] = useState("");
  const [family, setFamily] = useState(families[0] ?? "");
  const [about, setAbout] = useState("My settings");
  const options = families.map((f) => ({ value: f, label: f }));
  return (
    <FormModal
      title="Create parameter group"
      action="Create"
      close={close}
      confirm={async () => {
        await rds("CreateDBParameterGroup", { DBParameterGroupName: name.trim(), DBParameterGroupFamily: family, Description: about });
        notice(`Created parameter group ${name.trim()}`);
        done();
      }}
    >
      <FormField label="Name">
        <Input value={name} placeholder="tuned" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="Family">
        <Select selectedOption={options.find((o) => o.value === family) ?? null} options={options} onChange={({ detail }) => setFamily(String(detail.selectedOption.value))} />
      </FormField>
      <FormField label="Description">
        <Input value={about} onChange={({ detail }) => setAbout(detail.value)} />
      </FormField>
    </FormModal>
  );
}

/** A parameter group in the drawer: its parameters, and setting one. */
function GroupPanel({ name, reload }: { name: string; reload(): void }) {
  const own = name.startsWith("default.");
  const [params, setParams] = useState<[string, string][] | null>(null);
  const [key, setKey] = useState("");
  const [value, setValue] = useState("");
  const load = useCallback(async () => {
    try {
      setParams(items(await rds("DescribeDBParameters", { DBParameterGroupName: name, Source: "user" }), "Parameters").map((p) => [text(p, "ParameterName"), text(p, "ParameterValue")]));
    } catch (e) {
      setParams([]);
      notice((e as Error).message, "bad");
    }
  }, [name]);
  useEffect(() => {
    void load();
  }, [load]);
  const set = async () => {
    try {
      await rds("ModifyDBParameterGroup", {
        DBParameterGroupName: name,
        "Parameters.Parameter.1.ParameterName": key.trim(),
        "Parameters.Parameter.1.ParameterValue": value,
        "Parameters.Parameter.1.ApplyMethod": "immediate",
      });
      setKey("");
      setValue("");
      void load();
    } catch (e) {
      notice((e as Error).message, "bad");
    }
  };
  return (
    <SpaceBetween size="m">
      <Box color="text-body-secondary">Kept with the group and given back; the servers here run with their engine's own settings.</Box>
      {params === null ? (
        <Box color="text-body-secondary">Loading…</Box>
      ) : params.length ? (
        <Facts items={params.map(([k, v]) => [k, <span className="mono">{v}</span>])} />
      ) : (
        <Box color="text-body-secondary">No parameters set.</Box>
      )}
      {own ? (
        <Box color="text-body-secondary">A default group can't be changed.</Box>
      ) : (
        <>
          <div className="inline">
            <Input value={key} placeholder="work_mem" ariaLabel="Parameter" onChange={({ detail }) => setKey(detail.value)} />
            <Input value={value} placeholder="8192" ariaLabel="Value" onChange={({ detail }) => setValue(detail.value)} />
            <Button disabled={!key.trim()} onClick={() => void set()}>
              Set
            </Button>
          </div>
          <Button
            iconName="remove"
            onClick={() =>
              confirmDanger({
                title: `Delete parameter group ${name}?`,
                warning: "Its parameters are deleted.",
                typeName: name,
                action: "Delete",
                run: async () => {
                  await rds("DeleteDBParameterGroup", { DBParameterGroupName: name });
                  notice(`Deleted parameter group ${name}`);
                  closeDrawer();
                  reload();
                },
              })
            }
          >
            Delete group
          </Button>
        </>
      )}
    </SpaceBetween>
  );
}

function ParameterGroupsPage() {
  const [groups, setGroups] = useState<ParameterGroup[] | null>(null);
  const load = useCallback(async () => {
    try {
      setGroups(
        items(await rds("DescribeDBParameterGroups"), "DBParameterGroups").map((g) => ({
          name: text(g, "DBParameterGroupName"),
          family: text(g, "DBParameterGroupFamily"),
          about: text(g, "Description"),
        })),
      );
    } catch (e) {
      setGroups([]);
      notice((e as Error).message, "bad");
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  const create = async () => {
    try {
      const answer = await rds("DescribeDBEngineVersions");
      const families = [...new Set(items(answer, "DBEngineVersions").map((v) => text(v, "DBParameterGroupFamily")))];
      openModal((close) => <NewParameterGroup families={families} close={close} done={() => void load()} />);
    } catch (e) {
      notice((e as Error).message, "bad");
    }
  };
  return (
    <ContentLayout header={<PageHeader title="Parameter groups" service="rds" />} breadcrumbs={<Crumbs parts={[["RDS", "#/s/rds"], ["Parameter groups", null]]} />}>
      <DataTable<ParameterGroup>
        id="rds.parameter-groups"
        title="Parameter groups"
        info={<Box variant="small" color="text-status-info">Kept</Box>}
        items={groups ?? []}
        loading={groups === null}
        trackBy={(g) => g.name}
        columns={[
          { id: "name", header: "Name", cell: (g) => <span className="mono">{g.name}</span>, sort: (g) => g.name },
          { id: "family", header: "Family", cell: (g) => <span className="mono">{g.family}</span>, sort: (g) => g.family },
          { id: "about", header: "Description", cell: (g) => g.about },
        ]}
        onOpen={(g) => openDrawer(g.name, <GroupPanel key={g.name} name={g.name} reload={() => void load()} />)}
        actions={
          <Button variant="primary" iconName="add-plus" onClick={() => void create()}>
            Create parameter group
          </Button>
        }
        empty={<Empty title="No parameter groups" />}
      />
    </ContentLayout>
  );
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
  page: (path) => {
    const [page, ...rest] = path.split("/");
    if (page === "databases") {
      const [id, tab] = rest.map(decodeURIComponent);
      if (id === "+create") return <CreatePage key="create" />;
      return id ? <DatabasePage key={`db/${id}`} id={id} tab={tab ?? ""} /> : <DatabasesPage key="databases" />;
    }
    if (page === "snapshots") return <SnapshotsPage key="snapshots" />;
    if (page === "subnet-groups") return <SubnetGroupsPage key="subnet-groups" />;
    if (page === "parameter-groups") return <ParameterGroupsPage key="parameter-groups" />;
    if (page) {
      // From the search: a database or a snapshot by name.
      const name = decodeURIComponent(page);
      if (snapshots().some((s) => s.DBSnapshotIdentifier === name)) return <SnapshotsPage key="snapshots" />;
      return <DatabasePage key={`db/${name}`} id={name} tab={rest[0] ?? ""} />;
    }
    return <Dashboard key="dashboard" />;
  },
};
