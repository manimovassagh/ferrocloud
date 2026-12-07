// One RDS database's page: the summary (status, engine, container, and
// its numbers now), then tabs: Connectivity (endpoints, and code to
// connect with), Monitoring (AWS/RDS graphs and alarms), Logs (the
// server's log), Configuration, Snapshots and Tags.
// Pages: #/s/rds/databases/<id>/<tab>.

import { useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ColumnLayout from "@cloudscape-design/components/column-layout";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Header from "@cloudscape-design/components/header";
import Link from "@cloudscape-design/components/link";
import SegmentedControl from "@cloudscape-design/components/segmented-control";
import SpaceBetween from "@cloudscape-design/components/space-between";
import Tabs from "@cloudscape-design/components/tabs";
import TextFilter from "@cloudscape-design/components/text-filter";
import { field as text, items, rds } from "./aws";
import { type Db, Actions, ENGINES, StatusLabel, database, dbPath, endpointText, engineText, measure, modify, remove, takeSnapshot } from "./databases";
import { Tags } from "./dynamodb";
import { copy, duration } from "./format";
import { Crumbs, notice, openDrawer } from "./frame";
import { Monitoring } from "./monitoring";
import { restore, snapshots } from "./rds";
import { useConsole } from "./state";
import { Copyable, DataTable, Empty, Facts, PageHeader, useEvery } from "./ui";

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

function Figure({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <Box variant="awsui-key-label">{label}</Box>
      <div className="big-figure">{value}</div>
    </div>
  );
}

function Summary({ d }: { d: Db }) {
  const started = d.Stats?.started ? Date.parse(d.Stats.started) : NaN;
  const running = d.DBInstanceStatus === "available" && started > 0 ? `running for ${duration(Date.now() - started)}` : d.Note || "";
  return (
    <Container header={<Header>Summary</Header>}>
      <SpaceBetween size="l">
        <Facts
          columns={4}
          items={[
            ["Status", <StatusLabel status={d.DBInstanceStatus} note={d.Note} />],
            ["Engine", engineText(d)],
            ["Class", String(d.DBInstanceClass ?? "")],
            [
              "Container",
              <>
                <span className="mono">{d.Container}</span>
                <Box variant="small" color="text-body-secondary">
                  {running}
                </Box>
              </>,
            ],
          ]}
        />
        <ColumnLayout columns={4} variant="text-grid">
          <Figure label="CPU" value={measure(d, "cpu")} />
          <Figure label="Connections" value={measure(d, "connections")} />
          <Figure label="Memory" value={measure(d, "memory")} />
          <Figure label="Data size" value={measure(d, "size")} />
        </ColumnLayout>
      </SpaceBetween>
    </Container>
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
    ["Java", `Connection conn = DriverManager.getConnection(\n    "jdbc:${scheme}://${host}:${port}/${db}", "${user}", System.getenv("DB_PASSWORD"));`],
  ];
}

/** The way last chosen, kept while the console is open. */
let lastWay = 0;

function Connectivity({ d }: { d: Db }) {
  const [way, setWay] = useState(lastWay);
  const port = ENGINES[String(d.Engine)]?.port ?? 5432;
  const secret = d.MasterUserSecret ? String(d.MasterUserSecret) : "";
  const ways = snippets(d);
  const shown = Math.min(way, ways.length - 1);
  return (
    <SpaceBetween size="l">
      <Container header={<Header>Endpoint and port</Header>}>
        <Facts
          columns={4}
          items={[
            ["From this computer", d.Endpoint ? <Copyable text={endpointText(d)} /> : <Box color="text-body-secondary">Once the server is up</Box>],
            [
              "From containers",
              <>
                <Copyable text={`${d.DBInstanceIdentifier}:${port}`} />
                <Box variant="small" color="text-body-secondary">
                  on the ferrocloud network
                </Box>
              </>,
            ],
            ["Master username", <span className="mono">{d.MasterUsername}</span>],
            [
              "Password",
              secret ? (
                <>
                  In Secrets Manager: <Link href="#/s/secretsmanager">{secretName(secret)}</Link>
                </>
              ) : (
                <Box color="text-body-secondary">The one you set; it isn't shown</Box>
              ),
            ],
          ]}
        />
      </Container>
      <Container
        header={
          <Header
            description={secret ? "Ready to paste. The password is read from Secrets Manager, so it never shows here." : "Ready to paste, with your password where it says."}
            actions={
              <SegmentedControl
                selectedId={String(shown)}
                label="Connect with"
                options={ways.map(([label], i) => ({ id: String(i), text: label }))}
                onChange={({ detail }) => {
                  lastWay = Number(detail.selectedId);
                  setWay(lastWay);
                }}
              />
            }
          >
            Connect
          </Header>
        }
      >
        <SpaceBetween size="s">
          <pre className="code snippet">{ways[shown][1]}</pre>
          <Button iconName="copy" onClick={() => void copy(ways[shown][1]).then(() => notice("Copied"))}>
            Copy
          </Button>
        </SpaceBetween>
      </Container>
    </SpaceBetween>
  );
}

// --- Monitoring ------------------------------------------------------------

function DatabaseMonitoring({ id }: { id: string }) {
  const dims = { DBInstanceIdentifier: id };
  const line = (label: string, metric: string) => ({ label, namespace: "AWS/RDS", metric, dimensions: dims, stat: "Average" });
  return (
    <Monitoring
      graphs={[
        { title: "CPU", about: "Percent of one core, average", lines: [line("CPUUtilization", "CPUUtilization")] },
        { title: "Connections", about: "Open sessions", lines: [line("DatabaseConnections", "DatabaseConnections")] },
        { title: "Freeable memory", about: "Bytes the container can still use", lines: [line("FreeableMemory", "FreeableMemory")] },
        { title: "Network", about: "Bytes per second", lines: [line("Received", "NetworkReceiveThroughput"), line("Sent", "NetworkTransmitThroughput")] },
        { title: "Disk", about: "Bytes per second", lines: [line("Read", "ReadThroughput"), line("Write", "WriteThroughput")] },
        { title: "Data size", about: "On disk, bytes", lines: [line("Data", "DatabaseSize")] },
      ]}
      alarms={{
        prefix: id,
        metrics: [line("CPUUtilization", "CPUUtilization"), line("DatabaseConnections", "DatabaseConnections"), line("FreeableMemory", "FreeableMemory"), line("FreeStorageSpace", "FreeStorageSpace")],
        owns: (d) => d.DBInstanceIdentifier === id,
      }}
      note="Measured from the running container, and kept in CloudWatch as AWS/RDS metrics every minute. Point at a graph to read its values."
    />
  );
}

// --- Logs ------------------------------------------------------------------

interface LogLine {
  n: number;
  time: string;
  level: string;
  message: string;
}

const LEVEL = /\b(LOG|ERROR|FATAL|PANIC|WARNING|NOTICE|INFO|DEBUG\d?|STATEMENT|DETAIL|HINT|CONTEXT):\s+|\[(Note|Warning|ERROR|System|Warn|Error)\]\s*(?:\[[^\]]*\]\s*)*/;

/** A line of the container's output: the engine's time, then what the server wrote. */
function parse(raw: string, n: number): LogLine {
  const [stamp, ...rest] = raw.split(" ");
  let message = rest.join(" ");
  const when = Date.parse(stamp);
  const found = LEVEL.exec(message);
  let level = "";
  if (found) {
    level = (found[1] ?? found[2]).toUpperCase().replace("WARN", "WARNING").replace("WARNINGING", "WARNING");
    message = message.slice(found.index + found[0].length);
  }
  return { n, time: Number.isNaN(when) ? "" : new Date(when).toLocaleTimeString([], { hour12: false }), level, message };
}

const bad = (level: string) => ["ERROR", "FATAL", "PANIC"].includes(level);

function Logs({ d }: { d: Db }) {
  const id = String(d.DBInstanceIdentifier);
  const file = d.Engine === "postgres" ? "error/postgresql.log" : "error/mysql-error.log";
  const [raw, setRaw] = useState<string | null>(null);
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [find, setFind] = useState("");
  const load = useCallback(async () => {
    try {
      const answer = await rds("DownloadDBLogFilePortion", { DBInstanceIdentifier: id, LogFileName: file, NumberOfLines: 500 });
      setRaw(text(answer, "LogFileData"));
    } catch (e) {
      setRaw("");
      notice((e as Error).message, "bad");
    }
  }, [id, file]);
  useEffect(() => {
    void load();
  }, [load]);
  useEvery(5_000, () => void load());

  const lines = (raw ?? "")
    .split("\n")
    .map(parse)
    .filter((l) => l.message.trim())
    .reverse();
  const word = find.trim().toLowerCase();
  const shown = lines.filter((l) => (!errorsOnly || bad(l.level)) && (!word || l.message.toLowerCase().includes(word)));
  const download = () => {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([raw ?? ""], { type: "text/plain" }));
    link.download = `${id}-${file.split("/").pop()}`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  };
  return (
    <DataTable<LogLine>
      id="rds.log"
      title="Server log"
      counter={`(${shown.length})`}
      description="What the database server writes, from its container, newest first."
      info={<Box variant="small" color="text-status-info">{file}</Box>}
      items={shown}
      loading={raw === null}
      unsorted
      wrapLines
      pageSize={100}
      trackBy={(l) => String(l.n)}
      columns={[
        { id: "time", header: "Time", cell: (l) => <span className="mono">{l.time}</span>, width: 110 },
        { id: "level", header: "Level", cell: (l) => <span className={bad(l.level) ? "level bad" : "level"}>{l.level}</span>, width: 110 },
        { id: "message", header: "Message", cell: (l) => <span className="mono">{l.message}</span> },
      ]}
      actions={
        <>
          <TextFilter filteringText={find} filteringPlaceholder="Find in the log" filteringAriaLabel="Find in the log" onChange={({ detail }) => setFind(detail.filteringText)} />
          <SegmentedControl
            selectedId={errorsOnly ? "errors" : "all"}
            label="Lines"
            options={[
              { id: "all", text: "All" },
              { id: "errors", text: "Errors" },
            ]}
            onChange={({ detail }) => setErrorsOnly(detail.selectedId === "errors")}
          />
          <Button iconName="refresh" ariaLabel="Refresh" onClick={() => void load()} />
          <Button iconName="download" onClick={download}>
            Download
          </Button>
        </>
      }
      empty={<Empty title={lines.length ? "No lines like that" : "Nothing in the log yet"} line={lines.length ? "Try another word, or All." : "The server writes here as it starts and works."} />}
    />
  );
}

// --- Configuration ---------------------------------------------------------

function Configuration({ d }: { d: Db }) {
  const id = String(d.DBInstanceIdentifier);
  const [rows, setRows] = useState<[string, string, boolean?][] | null>(null);
  const [problem, setProblem] = useState("");
  useEffect(() => {
    void (async () => {
      try {
        const x = items(await rds("DescribeDBInstances", { DBInstanceIdentifier: id }), "DBInstances")[0];
        const group = text(items(x, "DBParameterGroups").find((g) => g.localName === "DBParameterGroup"), "DBParameterGroupName");
        const subnet = x ? [...x.children].find((c) => c.localName === "DBSubnetGroup") : undefined;
        setRows([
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
          ["Parameter group", group, true],
          ["Subnet group", subnet ? text(subnet, "DBSubnetGroupName") : "-", true],
          ["Availability zone", text(x, "AvailabilityZone") || "-"],
          ["Multi-AZ", text(x, "MultiAZ") === "true" ? "Yes (kept, one server here)" : "No"],
          ["Backup retention", `${text(x, "BackupRetentionPeriod")} days`],
          ["Deletion protection", text(x, "DeletionProtection") === "true" ? "On" : "Off"],
          ["Copy tags to snapshots", text(x, "CopyTagsToSnapshot") === "true" ? "Yes" : "No"],
          ["Created", new Date(text(x, "InstanceCreateTime")).toLocaleString()],
        ]);
      } catch (e) {
        setProblem((e as Error).message);
      }
    })();
    // Read again when the database changes (after Modify, say).
  }, [id, d.DBInstanceStatus, d.Endpoint?.Port, d.Image, d.Container]);
  return (
    <Container header={<Header actions={<Button onClick={() => modify(d)}>Modify</Button>}>Configuration</Header>}>
      {problem ? (
        <Empty title="Couldn't read the database" line={problem} />
      ) : rows ? (
        <Facts columns={3} items={rows.map(([label, value, mono]) => [label, mono ? <span className="mono">{value}</span> : value])} />
      ) : (
        <Box color="text-body-secondary">Loading…</Box>
      )}
    </Container>
  );
}

// --- Snapshots -------------------------------------------------------------

function SnapshotsTab({ id }: { id: string }) {
  useConsole();
  const mine = snapshots().filter((s) => s.DBInstanceIdentifier === id);
  return (
    <DataTable<Db>
      id="rds.database.snapshots"
      title="Snapshots"
      items={mine}
      trackBy={(s) => String(s.DBSnapshotIdentifier)}
      columns={[
        { id: "id", header: "Snapshot", cell: (s) => <span className="mono">{s.DBSnapshotIdentifier}</span>, sort: (s) => String(s.DBSnapshotIdentifier) },
        { id: "status", header: "Status", cell: (s) => <StatusLabel status={s.Status} /> },
        { id: "engine", header: "Engine", cell: (s) => `${ENGINES[s.Engine]?.title ?? s.Engine} ${s.EngineVersion}` },
        { id: "created", header: "Created", cell: (s) => new Date(s.SnapshotCreateTime).toLocaleString(), sort: (s) => Date.parse(s.SnapshotCreateTime) },
      ]}
      onOpen={(s) =>
        openDrawer(
          String(s.DBSnapshotIdentifier),
          <SpaceBetween size="m">
            <StatusLabel status={s.Status} />
            <Button variant="primary" onClick={() => restore(String(s.DBSnapshotIdentifier))}>
              Restore to a new database
            </Button>
          </SpaceBetween>,
        )
      }
      actions={<Button onClick={() => takeSnapshot(id)}>Take snapshot</Button>}
      empty={<Empty title="No snapshots" line="A snapshot is a copy of the data, which new databases start from." />}
    />
  );
}

// --- The page --------------------------------------------------------------

export function DatabasePage({ id, tab }: { id: string; tab: string }) {
  const known = useConsole();
  const d = database(id, known);
  const crumbs = (
    <Crumbs
      parts={[
        ["RDS", "#/s/rds"],
        ["Databases", "#/s/rds/databases"],
        [id, null],
      ]}
    />
  );
  if (!d)
    return (
      <ContentLayout header={<PageHeader title={id} service="rds" />} breadcrumbs={crumbs}>
        <Container>
          <Empty title={known.inventory ? "There's no database by that name" : "Loading…"} line={known.inventory ? "It may have been deleted." : undefined} />
        </Container>
      </ContentLayout>
    );
  const active = TABS.some(([t]) => t === tab) ? tab : "connectivity";
  const s = d.DBInstanceStatus;
  const content = (t: string) => {
    if (t !== active) return null;
    if (t === "monitoring") return <DatabaseMonitoring id={id} />;
    if (t === "logs") return <Logs d={d} />;
    if (t === "configuration") return <Configuration d={d} />;
    if (t === "snapshots") return <SnapshotsTab id={id} />;
    if (t === "tags")
      return (
        <Tags
          list={async () => items(await rds("ListTagsForResource", { ResourceName: d.DBInstanceArn }), "TagList").map((x) => ({ Key: text(x, "Key"), Value: text(x, "Value") }))}
          add={async (key, value) => void (await rds("AddTagsToResource", { ResourceName: d.DBInstanceArn, "Tags.Tag.1.Key": key, "Tags.Tag.1.Value": value }))}
          remove={async (key) => void (await rds("RemoveTagsFromResource", { ResourceName: d.DBInstanceArn, "TagKeys.member.1": key }))}
        />
      );
    return <Connectivity d={d} />;
  };
  return (
    <ContentLayout
      header={
        <PageHeader
          title={id}
          service="rds"
          actions={
            <>
              <Actions d={d} page />
              <Button disabled={s !== "available" && s !== "stopped"} onClick={() => takeSnapshot(id)}>
                Take snapshot
              </Button>
              <Button onClick={() => remove([id], () => (location.hash = "#/s/rds/databases"))}>Delete</Button>
              <Button variant="primary" disabled={s !== "available"} onClick={() => modify(d)}>
                Modify
              </Button>
            </>
          }
        />
      }
      breadcrumbs={crumbs}
    >
      <SpaceBetween size="l">
        <Summary d={d} />
        <Tabs
          activeTabId={active}
          onChange={({ detail }) => (location.hash = dbPath(id, detail.activeTabId))}
          tabs={TABS.map(([t, label]) => ({ id: t, label, href: dbPath(id, t), content: content(t) }))}
        />
      </SpaceBetween>
    </ContentLayout>
  );
}

