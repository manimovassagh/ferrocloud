// RDS's databases: the list (with Actions), Create database as a full
// page, and the actions a database's own page shares with the list:
// stop, start, reboot, take a snapshot, modify, delete. Everything goes
// through RDS's own API; what changes over time (status, endpoint,
// numbers) comes from the inventory, which is fresh every two seconds.
// Pages: #/s/rds/databases, #/s/rds/databases/+create.

import { useEffect, useState } from "react";
import Alert from "@cloudscape-design/components/alert";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ButtonDropdown, { type ButtonDropdownProps } from "@cloudscape-design/components/button-dropdown";
import Checkbox from "@cloudscape-design/components/checkbox";
import ColumnLayout from "@cloudscape-design/components/column-layout";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import ExpandableSection from "@cloudscape-design/components/expandable-section";
import Form from "@cloudscape-design/components/form";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import Link from "@cloudscape-design/components/link";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator, { type StatusIndicatorProps } from "@cloudscape-design/components/status-indicator";
import Tiles from "@cloudscape-design/components/tiles";
import { type Answer, type Params, field as text, items, rds } from "./aws";
import { bytes, copy } from "./format";
import { Crumbs, notice, openModal } from "./frame";
import { service, state, useConsole } from "./state";
import { DataTable, Empty, FormModal, PageHeader } from "./ui";

/** A database as the inventory has it: free-form JSON. */
export type Db = Answer;

export const ENGINES: Record<string, { title: string; port: number; image: string; client: string }> = {
  postgres: { title: "PostgreSQL", port: 5432, image: "postgres", client: "psql" },
  mysql: { title: "MySQL", port: 3306, image: "mysql", client: "mysql" },
  mariadb: { title: "MariaDB", port: 3306, image: "mariadb", client: "mariadb" },
};

/** Every database, from the inventory. */
export function databases(known = state): Db[] {
  return service("rds", known)?.listings.find((l) => l.title === "Databases")?.items.map((i) => i.detail as Db) ?? [];
}

export function database(id: string, known = state): Db | undefined {
  return databases(known).find((d) => d.DBInstanceIdentifier === id);
}

export const dbPath = (id: string, tab = "connectivity") => `#/s/rds/databases/${encodeURIComponent(id)}/${tab}`;

export const engineText = (d: Db) => `${ENGINES[d.Engine]?.title ?? d.Engine} ${d.EngineVersion}`;

export const endpointText = (d: Db) => (d.Endpoint ? `${d.Endpoint.Address}:${d.Endpoint.Port}` : "-");

/** A status as the console shows it: Available, Backing up… */
export function StatusLabel({ status, note }: { status: string; note?: string }) {
  const type: StatusIndicatorProps.Type =
    status === "available" ? "success" : status === "failed" || status === "incompatible-parameters" ? "error" : status === "stopped" ? "stopped" : "in-progress";
  const words = String(status ?? "").replace(/-/g, " ");
  return (
    <span title={note || undefined}>
      <StatusIndicator type={type}>{words ? words[0].toUpperCase() + words.slice(1) : ""}</StatusIndicator>
    </span>
  );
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

function SnapshotModal({ id, close }: { id: string; close(): void }) {
  const stamp = new Date().toISOString().slice(0, 16).replace(/[-:T]/g, "");
  const [name, setName] = useState(`${id}-${stamp}`);
  return (
    <FormModal
      title={`Take a snapshot of ${id}`}
      action="Take snapshot"
      close={close}
      confirm={async () => {
        await rds("CreateDBSnapshot", { DBInstanceIdentifier: id, DBSnapshotIdentifier: name.trim() });
        notice(`Taking snapshot ${name.trim()}`);
      }}
    >
      <Box color="text-body-secondary">A copy of the database's data, which new databases can start from. The server pauses while it's copied.</Box>
      <FormField label="Snapshot name" constraintText="1 to 63 letters, numbers or hyphens; starts with a letter.">
        <Input value={name} onChange={({ detail }) => setName(detail.value)} autoFocus />
      </FormField>
    </FormModal>
  );
}

export const takeSnapshot = (id: string) => openModal((close) => <SnapshotModal id={id} close={close} />);

function ModifyModal({ d, close }: { d: Db; close(): void }) {
  const id = String(d.DBInstanceIdentifier);
  const managed = Boolean(d.MasterUserSecret);
  const [password, setPassword] = useState("");
  const [port, setPort] = useState(String(d.Endpoint?.Port ?? ""));
  const [cls, setCls] = useState(String(d.DBInstanceClass ?? ""));
  const [storage, setStorage] = useState(String(d.AllocatedStorage ?? 20));
  const [protect, setProtect] = useState(false);
  useEffect(() => {
    void rds("DescribeDBInstances", { DBInstanceIdentifier: id })
      .then((r) => setProtect(text(items(r, "DBInstances")[0], "DeletionProtection") === "true"))
      .catch(() => undefined);
  }, [id]);
  return (
    <FormModal
      title={`Modify ${id}`}
      action="Modify"
      close={close}
      confirm={async () => {
        const params: Params = { DBInstanceIdentifier: id, ApplyImmediately: true, DeletionProtection: protect };
        if (password) params.MasterUserPassword = password;
        if (port.trim() && port.trim() !== String(d.Endpoint?.Port ?? "")) params.DBPortNumber = port.trim();
        if (cls.trim() !== d.DBInstanceClass) params.DBInstanceClass = cls.trim();
        if (storage.trim() !== String(d.AllocatedStorage)) params.AllocatedStorage = storage.trim();
        await rds("ModifyDBInstance", params);
        notice(`Modifying ${id}`);
      }}
    >
      {managed ? (
        <Box color="text-body-secondary">The master password is managed in Secrets Manager.</Box>
      ) : (
        <FormField label="New master password" description="Optional" constraintText={"At least 8 characters. Not / ' \" @ or spaces."}>
          <Input type="password" value={password} placeholder="Unchanged" onChange={({ detail }) => setPassword(detail.value)} />
        </FormField>
      )}
      <FormField label="Port on this computer" description="A new port recreates the container from its data.">
        <Input value={port} placeholder="A free one" onChange={({ detail }) => setPort(detail.value)} />
      </FormField>
      <ColumnLayout columns={2}>
        <FormField label="DB instance class">
          <Input value={cls} onChange={({ detail }) => setCls(detail.value)} />
        </FormField>
        <FormField label="Allocated storage, GiB">
          <Input value={storage} inputMode="numeric" onChange={({ detail }) => setStorage(detail.value)} />
        </FormField>
      </ColumnLayout>
      <Checkbox checked={protect} onChange={({ detail }) => setProtect(detail.checked)}>
        Deletion protection: it can't be deleted until this is off
      </Checkbox>
    </FormModal>
  );
}

export const modify = (d: Db) => openModal((close) => <ModifyModal d={d} close={close} />);

const DELETE_WORDS = "delete me";

function RemoveModal({ ids, after, close }: { ids: string[]; after?: () => void; close(): void }) {
  const one = ids.length === 1;
  const [keep, setKeep] = useState(one);
  const [snapName, setSnapName] = useState(one ? `${ids[0]}-final` : "");
  const [typed, setTyped] = useState("");
  return (
    <FormModal
      title={one ? `Delete ${ids[0]}?` : `Delete ${ids.length} databases?`}
      action="Delete"
      danger
      disabled={typed !== DELETE_WORDS}
      close={close}
      confirm={async () => {
        for (const id of ids) {
          const k = one && keep;
          await rds("DeleteDBInstance", { DBInstanceIdentifier: id, SkipFinalSnapshot: !k, FinalDBSnapshotIdentifier: k ? snapName.trim() : undefined });
        }
        notice(one ? `Deleting ${ids[0]}` : `Deleting ${ids.length} databases`);
        after?.();
      }}
    >
      <Alert type="warning">{one ? "The server and its data are deleted. A final snapshot keeps a copy." : `${ids.join(", ")}: their servers and data are deleted.`}</Alert>
      {one ? (
        <Checkbox checked={keep} onChange={({ detail }) => setKeep(detail.checked)}>
          Create a final snapshot
        </Checkbox>
      ) : null}
      {one && keep ? (
        <FormField label="Final snapshot name">
          <Input value={snapName} onChange={({ detail }) => setSnapName(detail.value)} />
        </FormField>
      ) : null}
      <FormField label={`To confirm, type "${DELETE_WORDS}" in the field.`}>
        <Input value={typed} placeholder={DELETE_WORDS} ariaLabel="Confirm" onChange={({ detail }) => setTyped(detail.value)} />
      </FormField>
    </FormModal>
  );
}

/** Deletes one database or more, asking first; one may keep a final snapshot. */
export const remove = (ids: string[], after?: () => void) => openModal((close) => <RemoveModal ids={ids} after={after} close={close} />);

/** The Actions menu a database has, as it is now. */
export function Actions({ d, page = false }: { d: Db | undefined; page?: boolean }) {
  const s = d?.DBInstanceStatus;
  const all: (ButtonDropdownProps.Item & { run?(): void })[] = d
    ? [
        ...(page ? [] : [{ id: "connect", text: "Connect", run: () => (location.hash = dbPath(d.DBInstanceIdentifier)) }]),
        s === "stopped"
          ? { id: "start", text: "Start", run: () => void start(d.DBInstanceIdentifier) }
          : { id: "stop", text: "Stop temporarily", disabled: s !== "available", run: () => void stop(d.DBInstanceIdentifier) },
        { id: "reboot", text: "Reboot", disabled: s !== "available", run: () => void reboot(d.DBInstanceIdentifier) },
        ...(page
          ? []
          : [
              { id: "snapshot", text: "Take snapshot", disabled: s !== "available" && s !== "stopped", run: () => takeSnapshot(d.DBInstanceIdentifier) },
              { id: "modify", text: "Modify", disabled: s !== "available", run: () => modify(d) },
            ]),
        {
          id: "endpoint",
          text: "Copy endpoint",
          disabled: !d.Endpoint,
          run: () => void copy(endpointText(d)).then(() => notice(`Copied ${endpointText(d)}`)),
        },
        ...(page ? [] : [{ id: "delete", text: "Delete", run: () => remove([d.DBInstanceIdentifier]) }]),
      ]
    : [];
  return (
    <ButtonDropdown
      items={all.map(({ id, text: label, disabled }) => ({ id, text: label, disabled }))}
      disabled={!d}
      onItemClick={({ detail }) => all.find((x) => x.id === detail.id)?.run?.()}
    >
      Actions
    </ButtonDropdown>
  );
}

// --- The list --------------------------------------------------------------

/** A database just made here: when it's up, a notice says where. */
let made: string | null = null;

export function DatabasesPage() {
  const known = useConsole();
  const all = databases(known);
  const [chosen, setChosen] = useState<Db[]>([]);
  const chosenIds = chosen.map((d) => String(d.DBInstanceIdentifier));
  const one = chosenIds.length === 1 ? all.find((d) => d.DBInstanceIdentifier === chosenIds[0]) : undefined;

  useEffect(() => {
    const ready = made ? all.find((d) => d.DBInstanceIdentifier === made) : undefined;
    if (ready?.DBInstanceStatus === "available" && ready.Endpoint) {
      notice(`Created database "${made}". ${engineText(ready)} is running and takes connections on ${endpointText(ready)}.`);
      made = null;
    }
  });

  return (
    <ContentLayout header={<PageHeader title="Databases" service="rds" about="Each one is a real database server running in a container, on this computer." />} breadcrumbs={<Crumbs parts={[["RDS", "#/s/rds"], ["Databases", null]]} />}>
      <DataTable<Db>
        id="rds.databases"
        title="Databases"
        info={<Box variant="small" color="text-status-info">Real servers</Box>}
        items={all}
        loading={!known.inventory}
        trackBy={(d) => String(d.DBInstanceIdentifier)}
        select="multi"
        selected={all.filter((d) => chosenIds.includes(d.DBInstanceIdentifier))}
        onSelect={setChosen}
        onOpen={(d) => (location.hash = dbPath(d.DBInstanceIdentifier))}
        filterText={(d) => `${d.DBInstanceIdentifier} ${d.Engine} ${d.DBInstanceStatus}`}
        filterPlaceholder="Find databases"
        columns={[
          { id: "id", header: "DB identifier", cell: (d) => <Link href={dbPath(d.DBInstanceIdentifier)}>{d.DBInstanceIdentifier}</Link>, sort: (d) => String(d.DBInstanceIdentifier) },
          { id: "status", header: "Status", cell: (d) => <StatusLabel status={d.DBInstanceStatus} note={d.Note} />, sort: (d) => String(d.DBInstanceStatus) },
          { id: "engine", header: "Engine", cell: engineText, sort: engineText },
          { id: "class", header: "Class", cell: (d) => <span className="mono">{String(d.DBInstanceClass ?? "")}</span>, sort: (d) => String(d.DBInstanceClass ?? "") },
          { id: "endpoint", header: "Endpoint", cell: (d) => <span className="mono">{endpointText(d)}</span> },
          { id: "connections", header: "Connections", cell: (d) => measure(d, "connections") },
          { id: "cpu", header: "CPU", cell: (d) => measure(d, "cpu") },
        ]}
        actions={
          <>
            <Actions d={one} />
            <Button disabled={!chosenIds.length} onClick={() => remove(chosenIds, () => setChosen([]))}>
              Delete
            </Button>
            <Button variant="primary" iconName="add-plus" onClick={() => (location.hash = "#/s/rds/databases/+create")}>
              Create database
            </Button>
          </>
        }
        empty={<Empty title="No databases" line="Each one is a real PostgreSQL, MySQL or MariaDB server, in a container on this computer." command="aws rds create-db-instance --engine postgres …" />}
      />
    </ContentLayout>
  );
}

// --- Create database -------------------------------------------------------

const CLASSES = ["db.t4g.micro", "db.t4g.small", "db.t4g.medium", "db.t4g.large", "db.m7g.large", "db.m7g.xlarge", "db.r7g.large"];
const IDENTIFIER = /^[A-Za-z](?!.*--)[A-Za-z0-9-]{0,62}$/;
const USER = /^[A-Za-z][A-Za-z0-9_]{0,62}$/;
const PASSWORD = /^[!-~]{8,128}$/;

/** A word for the shell: quoted when it needs to be. */
const shell = (s: string) => (/^[A-Za-z0-9_./=:,@-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

/** `17.6` → `17`, `8.4.6` → `8.4`: the major version, as images are tagged. */
const majorOf = (engine: string, v: string) => (engine === "postgres" ? v.split(".")[0] : v.split(".").slice(0, 2).join("."));
const tagOf = (engine: string, major: string) => (engine === "postgres" ? `${major}-alpine` : major);

export function CreatePage() {
  const [engine, setEngine] = useState("postgres");
  const [versions, setVersions] = useState<{ major: string; family: string }[]>([]);
  const [version, setVersion] = useState("");
  const [groups, setGroups] = useState<string[]>([]);
  const [identifier, setIdentifier] = useState("");
  const [user, setUser] = useState("app");
  const [credentials, setCredentials] = useState("self");
  const [password, setPassword] = useState("");
  const [dbName, setDbName] = useState("");
  const [cls, setCls] = useState("db.t4g.micro");
  const [storage, setStorage] = useState("20");
  const [port, setPort] = useState("");
  const [retention, setRetention] = useState("1");
  const [group, setGroup] = useState("");
  const [protect, setProtect] = useState(false);
  const [copyTags, setCopyTags] = useState(true);
  const [tagKey, setTagKey] = useState("");
  const [tagValue, setTagValue] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void (async () => {
      try {
        const [all, def] = await Promise.all([rds("DescribeDBEngineVersions", { Engine: engine }), rds("DescribeDBEngineVersions", { Engine: engine, DefaultOnly: true })]);
        const fallback = majorOf(engine, text(items(def, "DBEngineVersions")[0], "EngineVersion"));
        // By major version: the server is the image's current release of it,
        // and the database reports the version the server says it is.
        const seen = new Map<string, string>();
        for (const v of items(all, "DBEngineVersions").reverse()) seen.set(majorOf(engine, text(v, "EngineVersion")), text(v, "DBParameterGroupFamily"));
        setVersions([...seen].map(([major, family]) => ({ major, family })));
        setVersion(fallback);
      } catch (e) {
        notice((e as Error).message, "bad");
      }
    })();
  }, [engine]);

  const family = versions.find((v) => v.major === version)?.family ?? "";
  useEffect(() => {
    if (!family) return;
    void (async () => {
      try {
        const answer = await rds("DescribeDBParameterGroups");
        setGroups(items(answer, "DBParameterGroups").filter((g) => text(g, "DBParameterGroupFamily") === family).map((g) => text(g, "DBParameterGroupName")));
        setGroup("");
      } catch {
        setGroups([]);
      }
    })();
  }, [family]);

  const managed = credentials === "managed";
  const id = identifier.trim();
  const idOk = IDENTIFIER.test(id) && !id.endsWith("-");
  const userOk = USER.test(user.trim()) && (engine === "postgres" || (user.trim().length <= 16 && user.trim() !== "root"));
  const passwordOk = managed || (PASSWORD.test(password) && !/[/'"@]/.test(password));
  const ok = idOk && userOk && passwordOk && Boolean(version);

  const input: Params = {
    DBInstanceIdentifier: id,
    Engine: engine,
    EngineVersion: version,
    DBInstanceClass: cls,
    AllocatedStorage: storage.trim(),
    MasterUsername: user.trim(),
    ManageMasterUserPassword: managed ? true : undefined,
    MasterUserPassword: managed ? undefined : password,
    DBName: dbName.trim(),
    Port: port.trim(),
    DBParameterGroupName: group,
    BackupRetentionPeriod: retention.trim(),
    DeletionProtection: protect ? true : undefined,
    CopyTagsToSnapshot: copyTags ? true : undefined,
    "Tags.Tag.1.Key": tagKey.trim() || undefined,
    "Tags.Tag.1.Value": tagKey.trim() ? tagValue : undefined,
  };
  const flags: [string, unknown][] = [
    ["--db-instance-identifier", id || "<identifier>"],
    ["--engine", engine],
    ["--engine-version", version],
    ["--db-instance-class", cls],
    ["--allocated-storage", input.AllocatedStorage],
    ["--master-username", input.MasterUsername],
    ["--master-user-password", input.MasterUserPassword ? "<password>" : undefined],
    ["--db-name", input.DBName],
    ["--port", input.Port],
    ["--db-parameter-group-name", input.DBParameterGroupName],
  ];
  const command = [
    "aws rds create-db-instance",
    ...flags.filter(([, v]) => v !== undefined && v !== "").map(([k, v]) => `${k} ${shell(String(v))}`),
    managed ? "--manage-master-user-password" : "",
    protect ? "--deletion-protection" : "",
  ]
    .filter(Boolean)
    .join(" ");

  const submit = async () => {
    if (!ok || busy) return;
    setBusy(true);
    try {
      await rds("CreateDBInstance", input);
    } catch (e) {
      notice((e as Error).message, "bad");
      setBusy(false);
      return;
    }
    made = id.toLowerCase();
    notice(`Creating ${made}. The first time, the engine's image is downloaded.`);
    location.hash = "#/s/rds/databases";
  };

  const versionOptions = versions.map((v) => ({ value: v.major, label: `${ENGINES[engine].title} ${v.major}` }));
  const groupOptions = groups.length ? groups.map((n) => ({ value: n.startsWith("default.") ? "" : n, label: n })) : [{ value: "", label: "The default" }];
  const classOptions = CLASSES.map((c) => ({ value: c, label: c }));

  return (
    <ContentLayout
      header={<PageHeader title="Create database" service="rds" about="A real database server starts in a container. The first time, its image is downloaded." />}
      breadcrumbs={
        <Crumbs
          parts={[
            ["RDS", "#/s/rds"],
            ["Databases", "#/s/rds/databases"],
            ["Create database", null],
          ]}
        />
      }
    >
      <div className="narrow">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <Form
            actions={
              <SpaceBetween direction="horizontal" size="xs">
                <Button variant="link" formAction="none" onClick={() => (location.hash = "#/s/rds/databases")}>
                  Cancel
                </Button>
                <Button variant="primary" disabled={!ok} loading={busy}>
                  Create database
                </Button>
              </SpaceBetween>
            }
          >
            <SpaceBetween size="l">
              <Container header={<Header>Engine options</Header>}>
                <SpaceBetween size="m">
                  <Tiles
                    value={engine}
                    onChange={({ detail }) => setEngine(detail.value)}
                    columns={3}
                    items={Object.entries(ENGINES).map(([value, e]) => ({
                      value,
                      label: e.title,
                      description: (
                        <>
                          The official <code>{e.image}</code> image
                        </>
                      ),
                    }))}
                  />
                  <FormField
                    label="Engine version"
                    constraintText={
                      version ? (
                        <>
                          Runs the image <code>{`${ENGINES[engine].image}:${tagOf(engine, version)}`}</code>: its current {version} release.
                        </>
                      ) : undefined
                    }
                  >
                    <Select
                      selectedOption={versionOptions.find((o) => o.value === version) ?? null}
                      options={versionOptions}
                      placeholder="Loading…"
                      onChange={({ detail }) => setVersion(String(detail.selectedOption.value))}
                    />
                  </FormField>
                </SpaceBetween>
              </Container>
              <Container header={<Header>Settings</Header>}>
                <SpaceBetween size="m">
                  <FormField
                    label="DB instance identifier"
                    constraintText="1 to 63 letters, numbers or hyphens; starts with a letter. Unique in this region."
                    errorText={id && !idOk ? "1 to 63 letters, numbers or hyphens; starts with a letter; no two hyphens together and none at the end." : undefined}
                  >
                    <Input value={identifier} placeholder="app-db" autoFocus onChange={({ detail }) => setIdentifier(detail.value)} />
                  </FormField>
                  <FormField
                    label="Master username"
                    constraintText="Letters, numbers and underscores; starts with a letter."
                    errorText={user && !userOk ? "Letters, numbers and underscores, starting with a letter (MySQL and MariaDB: up to 16, not root)." : undefined}
                  >
                    <Input value={user} onChange={({ detail }) => setUser(detail.value)} />
                  </FormField>
                  <FormField label="Credentials management">
                    <Tiles
                      value={credentials}
                      onChange={({ detail }) => setCredentials(detail.value)}
                      items={[
                        {
                          value: "managed",
                          label: "Managed in Secrets Manager",
                          description: (
                            <>
                              A random password, kept as a secret you can read with <code>get-secret-value</code>.
                            </>
                          ),
                        },
                        { value: "self", label: "Self managed", description: "Type a password." },
                      ]}
                    />
                  </FormField>
                  {managed ? null : (
                    <FormField
                      label="Master password"
                      constraintText={"At least 8 characters. Not / ' \" @ or spaces."}
                      errorText={password && !passwordOk ? "At least 8 printable characters, without / ' \" @ or spaces." : undefined}
                    >
                      <Input type="password" value={password} onChange={({ detail }) => setPassword(detail.value)} />
                    </FormField>
                  )}
                  <FormField label="Initial database name" description="Optional">
                    <Input value={dbName} placeholder="app" onChange={({ detail }) => setDbName(detail.value)} />
                  </FormField>
                </SpaceBetween>
              </Container>
              <Container header={<Header description="Kept as given and shown as on AWS; they don't limit the container.">Instance and storage</Header>}>
                <ColumnLayout columns={2}>
                  <FormField label="DB instance class">
                    <Select selectedOption={classOptions.find((o) => o.value === cls) ?? null} options={classOptions} onChange={({ detail }) => setCls(String(detail.selectedOption.value))} />
                  </FormField>
                  <FormField label="Allocated storage, GiB">
                    <Input value={storage} inputMode="numeric" onChange={({ detail }) => setStorage(detail.value)} />
                  </FormField>
                </ColumnLayout>
              </Container>
              <Container header={<Header>Connectivity</Header>}>
                <FormField
                  label="Port on this computer"
                  constraintText={
                    <>
                      Leave it empty for a free one. Containers on the <code>ferrocloud</code> network reach it as <code>{`${id || "<identifier>"}:${ENGINES[engine].port}`}</code>.
                    </>
                  }
                >
                  <Input value={port} placeholder="A free one" inputMode="numeric" onChange={({ detail }) => setPort(detail.value)} />
                </FormField>
              </Container>
              <ExpandableSection variant="container" headerText="Additional configuration" headerDescription="Backups, parameter group, deletion protection, tags">
                <SpaceBetween size="m">
                  <FormField label="DB parameter group" description="Kept with the database; its settings aren't applied to the server.">
                    <Select selectedOption={groupOptions.find((o) => o.value === group) ?? groupOptions[0]} options={groupOptions} onChange={({ detail }) => setGroup(String(detail.selectedOption.value))} />
                  </FormField>
                  <FormField label="Backup retention period, days" description="Kept as given: snapshots you take are the backups here.">
                    <Input value={retention} inputMode="numeric" onChange={({ detail }) => setRetention(detail.value)} />
                  </FormField>
                  <Checkbox checked={protect} onChange={({ detail }) => setProtect(detail.checked)}>
                    Deletion protection: it can't be deleted until this is turned off
                  </Checkbox>
                  <Checkbox checked={copyTags} onChange={({ detail }) => setCopyTags(detail.checked)}>
                    Copy tags to snapshots
                  </Checkbox>
                  <FormField label="Tag" description="Optional">
                    <div className="inline">
                      <Input value={tagKey} placeholder="Key" ariaLabel="Tag key" onChange={({ detail }) => setTagKey(detail.value)} />
                      <Input value={tagValue} placeholder="Value" ariaLabel="Tag value" onChange={({ detail }) => setTagValue(detail.value)} />
                    </div>
                  </FormField>
                </SpaceBetween>
              </ExpandableSection>
              <Alert
                type="info"
                header="The same database from a terminal"
                action={
                  <Button formAction="none" iconName="copy" onClick={() => void copy(command).then(() => notice("Copied the command"))}>
                    Copy command
                  </Button>
                }
              >
                <code className="command">{command}</code>
              </Alert>
            </SpaceBetween>
          </Form>
        </form>
      </div>
    </ContentLayout>
  );
}
