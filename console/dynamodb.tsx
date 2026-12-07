// DynamoDB's pages: Create table as a full page, and a table's page with
// tabs: Overview, Indexes, Monitoring (graphs from CloudWatch), Explore
// items (items.tsx) and Additional settings (TTL, tags). All of it goes
// through DynamoDB's and CloudWatch's own APIs.
// Pages: #/s/dynamodb/+create, #/s/dynamodb/<table>/<tab>, and
// #/s/dynamodb/<table>/+item, +edit/<key>, +copy/<key>.

import { useCallback, useEffect, useState } from "react";
import Alert from "@cloudscape-design/components/alert";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Form from "@cloudscape-design/components/form";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator from "@cloudscape-design/components/status-indicator";
import Table from "@cloudscape-design/components/table";
import Tabs from "@cloudscape-design/components/tabs";
import Tiles from "@cloudscape-design/components/tiles";
import { type Answer, dynamodb } from "./aws";
import { bytes } from "./format";
import { Crumbs, closeDrawer, notice, openDrawer, openModal } from "./frame";
import { Explore, ItemEditor, type Key, type TableInfo } from "./items";
import { Monitoring } from "./monitoring";
import { refreshNow } from "./state";
import type { Browser } from "./types";
import { Code, Copyable, DataTable, Empty, Facts, FormModal, PageHeader, confirmDanger } from "./ui";

const TABS: [string, string][] = [
  ["overview", "Overview"],
  ["indexes", "Indexes"],
  ["monitoring", "Monitoring"],
  ["items", "Explore items"],
  ["settings", "Additional settings"],
];

const KEY_TYPES = [
  { value: "S", label: "String" },
  { value: "N", label: "Number" },
  { value: "B", label: "Binary" },
];

const NAME = /^[A-Za-z0-9_.-]{3,255}$/;
const NAME_RULE = "Between 3 and 255 characters: letters, numbers, underscores (_), hyphens (-) and dots (.).";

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

/** A key's name and type, side by side. */
function KeyInput({ name, type, onName, onType, placeholder }: { name: string; type: string; onName(v: string): void; onType(v: string): void; placeholder: string }) {
  return (
    <div className="inline">
      <Input value={name} onChange={({ detail }) => onName(detail.value)} placeholder={placeholder} ariaLabel="Attribute name" />
      <Select selectedOption={KEY_TYPES.find((k) => k.value === type) ?? null} options={KEY_TYPES} onChange={({ detail }) => onType(String(detail.selectedOption.value))} ariaLabel="Type" />
    </div>
  );
}

// --- A table's page ----------------------------------------------------------

function Figure({ label, value }: { label: string; value: string }) {
  return (
    <div className="figure">
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
}

function Overview({ t, i }: { t: Answer; i: TableInfo }) {
  const onDemand = t.BillingModeSummary?.BillingMode === "PAY_PER_REQUEST";
  return (
    <Container header={<Header>General information</Header>}>
      <SpaceBetween size="l">
        <div className="figures-row">
          <Figure label="Items" value={Number(t.ItemCount).toLocaleString()} />
          <Figure label="Size" value={bytes(Number(t.TableSizeBytes))} />
          <Figure label="Indexes" value={String(i.indexes.length)} />
        </div>
        <Facts
          columns={3}
          items={[
            ["Partition key", <span className="mono">{keyText(i.hash)}</span>],
            ["Sort key", <span className="mono">{keyText(i.range)}</span>],
            ["Status", <StatusIndicator type="success">Active</StatusIndicator>],
            ["Capacity mode", onDemand ? "On-demand" : `Provisioned: ${t.ProvisionedThroughput?.ReadCapacityUnits} read, ${t.ProvisionedThroughput?.WriteCapacityUnits} write units`],
            ["ARN", <Copyable text={String(t.TableArn)} />],
            ["Created", new Date(Number(t.CreationDateTime) * 1000).toLocaleString()],
            ["Deletion protection", t.DeletionProtectionEnabled ? "On" : "Off"],
          ]}
        />
      </SpaceBetween>
    </Container>
  );
}

/** One index's fields; used on Create table and on the Indexes tab. */
interface IndexDraft {
  name: string;
  hash: string;
  hashType: string;
  range: string;
  rangeType: string;
  projection: string;
}

const NEW_INDEX: IndexDraft = { name: "", hash: "", hashType: "S", range: "", rangeType: "S", projection: "ALL" };

function indexProblem(x: IndexDraft): string | null {
  if (!NAME.test(x.name.trim())) return `Index name: ${NAME_RULE}`;
  if (!x.hash.trim()) return "An index needs a partition key.";
  return null;
}

const PROJECTIONS = [
  { value: "ALL", label: "All attributes" },
  { value: "KEYS_ONLY", label: "Keys only" },
];

function IndexFields({ x, change }: { x: IndexDraft; change(x: IndexDraft): void }) {
  return (
    <div className="index-form">
      <FormField label="Index name" constraintText={NAME_RULE}>
        <Input value={x.name} onChange={({ detail }) => change({ ...x, name: detail.value })} placeholder="by-status" />
      </FormField>
      <FormField label="Partition key">
        <KeyInput name={x.hash} type={x.hashType} onName={(v) => change({ ...x, hash: v })} onType={(v) => change({ ...x, hashType: v })} placeholder="status" />
      </FormField>
      <FormField label={<>Sort key <i>- optional</i></>}>
        <KeyInput name={x.range} type={x.rangeType} onName={(v) => change({ ...x, range: v })} onType={(v) => change({ ...x, rangeType: v })} placeholder="optional" />
      </FormField>
      <FormField label="Projected attributes">
        <Select selectedOption={PROJECTIONS.find((p) => p.value === x.projection) ?? null} options={PROJECTIONS} onChange={({ detail }) => change({ ...x, projection: String(detail.selectedOption.value) })} />
      </FormField>
    </div>
  );
}

function indexSpec(x: IndexDraft): Answer {
  const keys = [{ AttributeName: x.hash.trim(), KeyType: "HASH" }, ...(x.range.trim() ? [{ AttributeName: x.range.trim(), KeyType: "RANGE" }] : [])];
  return { IndexName: x.name.trim(), KeySchema: keys, Projection: { ProjectionType: x.projection } };
}

function NewIndex({ t, done, close }: { t: Answer; done(): void; close(): void }) {
  const [x, setX] = useState(NEW_INDEX);
  return (
    <FormModal
      title="Create global index"
      action="Create index"
      size="large"
      close={close}
      confirm={async () => {
        const problem = indexProblem(x);
        if (problem) throw new Error(problem);
        const definitions = [{ AttributeName: x.hash.trim(), AttributeType: x.hashType }, ...(x.range.trim() ? [{ AttributeName: x.range.trim(), AttributeType: x.rangeType }] : [])];
        const spec = indexSpec(x);
        if (t.BillingModeSummary?.BillingMode !== "PAY_PER_REQUEST") spec.ProvisionedThroughput = { ReadCapacityUnits: 5, WriteCapacityUnits: 5 };
        await dynamodb("UpdateTable", { TableName: t.TableName, AttributeDefinitions: definitions, GlobalSecondaryIndexUpdates: [{ Create: spec }] });
        notice(`Created index ${x.name.trim()}`);
        done();
      }}
    >
      <IndexFields x={x} change={setX} />
    </FormModal>
  );
}

function Indexes({ t, i, reload }: { t: Answer; i: TableInfo; reload(): void }) {
  const all: Answer[] = [...(t.GlobalSecondaryIndexes ?? []).map((x: Answer) => ({ ...x, global: true })), ...(t.LocalSecondaryIndexes ?? []).map((x: Answer) => ({ ...x, global: false }))];
  const projection = (x: Answer) =>
    x.Projection?.ProjectionType === "INCLUDE" ? `Keys and ${x.Projection.NonKeyAttributes.join(", ")}` : x.Projection?.ProjectionType === "KEYS_ONLY" ? "Keys only" : "All";
  const found = (x: Answer) => i.indexes.find((y) => y.name === x.IndexName);
  const open = (x: Answer) =>
    openDrawer(
      x.IndexName,
      <SpaceBetween size="m">
        <Code>{JSON.stringify(x, null, 2)}</Code>
        {x.global ? (
          <Button
            iconName="remove"
            onClick={() =>
              confirmDanger({
                title: `Delete index ${x.IndexName}?`,
                warning: "The table's items stay; only the index goes.",
                typeName: x.IndexName,
                action: "Delete index",
                run: async () => {
                  await dynamodb("UpdateTable", { TableName: t.TableName, GlobalSecondaryIndexUpdates: [{ Delete: { IndexName: x.IndexName } }] });
                  notice(`Deleted index ${x.IndexName}`);
                  closeDrawer();
                  reload();
                },
              })
            }
          >
            Delete index
          </Button>
        ) : (
          <Box color="text-body-secondary">A local index is made with its table and stays as long as it does.</Box>
        )}
      </SpaceBetween>,
    );
  return (
    <DataTable<Answer>
      id="dynamodb.indexes"
      title="Indexes"
      items={all}
      trackBy={(x) => x.IndexName}
      columns={[
        { id: "name", header: "Name", cell: (x) => <span className="link-like">{x.IndexName}</span>, sort: (x) => x.IndexName },
        { id: "type", header: "Type", cell: (x) => (x.global ? "Global" : "Local") },
        { id: "hash", header: "Partition key", cell: (x) => <span className="mono">{keyText(found(x)?.hash ?? null)}</span> },
        { id: "range", header: "Sort key", cell: (x) => <span className="mono">{keyText(found(x)?.range ?? null)}</span> },
        { id: "projection", header: "Projected attributes", cell: projection },
        { id: "items", header: "Items", cell: (x) => Number(x.ItemCount ?? 0).toLocaleString(), sort: (x) => Number(x.ItemCount ?? 0) },
        { id: "size", header: "Size", cell: (x) => bytes(Number(x.IndexSizeBytes ?? 0)), sort: (x) => Number(x.IndexSizeBytes ?? 0) },
      ]}
      onOpen={open}
      actions={
        <Button iconName="add-plus" onClick={() => openModal((close) => <NewIndex t={t} done={reload} close={close} />)}>
          Create index
        </Button>
      }
      empty={<Empty title="No secondary indexes" line="An index lets you query the table by other attributes." />}
    />
  );
}

function TableMonitoring({ name }: { name: string }) {
  const resource = { Service: "dynamodb", Resource: name };
  const ns = "ferrocloud";
  const line = (label: string, metric: string, stat: "Sum" | "Average", namespace = ns, dimensions: Record<string, string> = resource) => ({ label, namespace, metric, dimensions, stat });
  return (
    <Monitoring
      graphs={[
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
      ]}
      alarms={{
        prefix: name,
        metrics: [line("Errors", "Errors", "Sum"), line("Requests", "Requests", "Sum"), line("Latency", "Latency", "Average")],
        owns: (d) => (d.Service === "dynamodb" && d.Resource === name) || d.TableName === name,
      }}
    />
  );
}

function TurnOnTtl({ name, done, close }: { name: string; done(): void; close(): void }) {
  const [attribute, setAttribute] = useState("expires");
  return (
    <FormModal
      title="Turn on time to live"
      action="Turn on"
      disabled={!attribute.trim()}
      close={close}
      confirm={async () => {
        await dynamodb("UpdateTimeToLive", { TableName: name, TimeToLiveSpecification: { Enabled: true, AttributeName: attribute.trim() } });
        notice("Time to live is on");
        done();
      }}
    >
      <FormField label="TTL attribute" description="A Number attribute holding when the item expires, in seconds since 1970.">
        <Input value={attribute} onChange={({ detail }) => setAttribute(detail.value)} autoFocus />
      </FormField>
    </FormModal>
  );
}

/** A resource's tags, with Add and Remove; `list`, `add` and `remove` call the service. */
export function Tags({
  list,
  add,
  remove,
}: {
  list(): Promise<{ Key: string; Value: string }[]>;
  add(key: string, value: string): Promise<void>;
  remove(key: string): Promise<void>;
}) {
  const [tags, setTags] = useState<{ Key: string; Value: string }[] | null>(null);
  const [problem, setProblem] = useState("");
  const [key, setKey] = useState("");
  const [value, setValue] = useState("");
  const load = useCallback(async () => {
    try {
      setTags(await list());
      setProblem("");
    } catch (e) {
      setProblem((e as Error).message);
    }
    // The calls are the same for one resource.
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  const run = async (what: () => Promise<void>) => {
    try {
      await what();
      await load();
    } catch (e) {
      notice((e as Error).message, "bad");
    }
  };
  return (
    <Table
      header={<Header counter={tags ? `(${tags.length})` : undefined}>Tags</Header>}
      items={tags ?? []}
      loading={tags === null && !problem}
      loadingText="Loading"
      columnDefinitions={[
        { id: "key", header: "Key", cell: (t) => <span className="mono">{t.Key}</span> },
        { id: "value", header: "Value", cell: (t) => <span className="mono">{t.Value}</span> },
        {
          id: "remove",
          header: "",
          cell: (t) => (
            <Button variant="inline-link" onClick={() => void run(() => remove(t.Key))}>
              Remove
            </Button>
          ),
        },
      ]}
      empty={<Box color="text-body-secondary">{problem || "No tags."}</Box>}
      footer={
        <div className="inline">
          <Input value={key} onChange={({ detail }) => setKey(detail.value)} placeholder="Key" ariaLabel="Key" />
          <Input value={value} onChange={({ detail }) => setValue(detail.value)} placeholder="Value" ariaLabel="Value" />
          <Button
            disabled={!key.trim()}
            onClick={() =>
              void run(async () => {
                await add(key.trim(), value);
                setKey("");
                setValue("");
              })
            }
          >
            Add tag
          </Button>
        </div>
      }
    />
  );
}

function Settings({ t }: { t: Answer }) {
  const name = String(t.TableName);
  const [ttl, setTtl] = useState<Answer | null>(null);
  const [problem, setProblem] = useState("");
  const loadTtl = useCallback(async () => {
    try {
      setTtl((await dynamodb("DescribeTimeToLive", { TableName: name })).TimeToLiveDescription ?? {});
    } catch (e) {
      setProblem((e as Error).message);
    }
  }, [name]);
  useEffect(() => {
    void loadTtl();
  }, [loadTtl]);
  const on = ttl?.TimeToLiveStatus === "ENABLED";
  const turnOff = async () => {
    await dynamodb("UpdateTimeToLive", { TableName: name, TimeToLiveSpecification: { Enabled: false, AttributeName: ttl?.AttributeName } });
    notice("Time to live is off");
    await loadTtl();
  };
  return (
    <SpaceBetween size="l">
      <Container
        header={
          <Header
            description="Items whose TTL attribute holds a time in the past (seconds since 1970) are deleted."
            actions={
              ttl ? (
                on ? (
                  <Button onClick={() => void turnOff()}>Turn off</Button>
                ) : (
                  <Button variant="primary" onClick={() => openModal((close) => <TurnOnTtl name={name} done={() => void loadTtl()} close={close} />)}>
                    Turn on
                  </Button>
                )
              ) : undefined
            }
          >
            Time to live (TTL)
          </Header>
        }
      >
        {problem ? (
          <Box color="text-status-error">{problem}</Box>
        ) : ttl ? (
          <Facts
            columns={2}
            items={[
              ["Status", <StatusIndicator type={on ? "success" : "stopped"}>{on ? "On" : "Off"}</StatusIndicator>],
              ["Attribute", on ? <span className="mono">{ttl.AttributeName}</span> : null],
            ]}
          />
        ) : (
          <StatusIndicator type="loading">Loading</StatusIndicator>
        )}
      </Container>
      <Tags
        list={async () => (await dynamodb("ListTagsOfResource", { ResourceArn: t.TableArn })).Tags ?? []}
        add={async (key, value) => {
          await dynamodb("TagResource", { ResourceArn: t.TableArn, Tags: [{ Key: key, Value: value }] });
        }}
        remove={async (key) => {
          await dynamodb("UntagResource", { ResourceArn: t.TableArn, TagKeys: [key] });
        }}
      />
    </SpaceBetween>
  );
}

function TablePage({ name, tab }: { name: string; tab: string }) {
  const [described, setDescribed] = useState<Answer | null>(null);
  const [problem, setProblem] = useState("");
  const load = useCallback(async () => {
    try {
      setDescribed((await dynamodb("DescribeTable", { TableName: name })).Table);
      setProblem("");
    } catch (e) {
      setProblem((e as Error).message);
    }
  }, [name]);
  useEffect(() => {
    void load();
  }, [load]);
  const crumbs = <Crumbs parts={[["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]]} />;
  if (problem)
    return (
      <ContentLayout header={<PageHeader title={name} service="dynamodb" />} breadcrumbs={crumbs}>
        <Container>
          <Empty title="This table isn't here" line={problem} />
        </Container>
      </ContentLayout>
    );
  if (!described)
    return (
      <ContentLayout header={<PageHeader title={name} service="dynamodb" about="Loading…" />} breadcrumbs={crumbs}>
        <StatusIndicator type="loading">Loading</StatusIndicator>
      </ContentLayout>
    );
  const t = info(described);
  if (tab.startsWith("+")) return <ItemEditor key={tab} table={t} tab={tab} />;
  const remove = () =>
    confirmDanger({
      title: `Delete table ${name}?`,
      warning: `The table and its ${Number(described.ItemCount).toLocaleString()} items are deleted. This can't be undone.`,
      typeName: name,
      action: "Delete table",
      run: async () => {
        await dynamodb("DeleteTable", { TableName: name });
        notice(`Deleted table ${name}`);
        refreshNow();
        location.hash = "#/s/dynamodb";
      },
    });
  const active = TABS.some(([id]) => id === tab) ? tab : "overview";
  const content = (id: string) => {
    if (id !== active) return null;
    if (id === "indexes") return <Indexes t={described} i={t} reload={() => void load()} />;
    if (id === "monitoring") return <TableMonitoring name={name} />;
    if (id === "items") return <Explore table={t} />;
    if (id === "settings") return <Settings t={described} />;
    return <Overview t={described} i={t} />;
  };
  return (
    <ContentLayout
      header={
        <PageHeader
          title={name}
          service="dynamodb"
          about="Table"
          actions={
            <>
              <Button onClick={remove}>Delete</Button>
              {tab === "items" ? null : (
                <Button variant="primary" iconName="search" href={tablePath(name, "items")}>
                  Explore table items
                </Button>
              )}
            </>
          }
        />
      }
      breadcrumbs={crumbs}
    >
      <Tabs
        activeTabId={active}
        onChange={({ detail }) => (location.hash = tablePath(name, detail.activeTabId))}
        tabs={TABS.map(([id, label]) => ({ id, label, href: tablePath(name, id), content: content(id) }))}
      />
    </ContentLayout>
  );
}

// --- Create table ------------------------------------------------------------

function CreatePage() {
  const [name, setName] = useState("");
  const [hash, setHash] = useState("");
  const [hashType, setHashType] = useState("S");
  const [range, setRange] = useState("");
  const [rangeType, setRangeType] = useState("N");
  const [settings, setSettings] = useState("default");
  const [capacity, setCapacity] = useState("PAY_PER_REQUEST");
  const [read, setRead] = useState("5");
  const [write, setWrite] = useState("5");
  const [indexes, setIndexes] = useState<IndexDraft[]>([]);
  const [ttl, setTtl] = useState("");
  const [tagKey, setTagKey] = useState("");
  const [tagValue, setTagValue] = useState("");
  const [busy, setBusy] = useState(false);
  const custom = settings === "custom";

  const input = (): Answer => {
    const keys = [{ AttributeName: hash.trim(), KeyType: "HASH" }];
    const defs = new Map([[hash.trim(), hashType]]);
    if (range.trim()) {
      keys.push({ AttributeName: range.trim(), KeyType: "RANGE" });
      defs.set(range.trim(), rangeType);
    }
    const out: Answer = { TableName: name.trim(), KeySchema: keys, BillingMode: "PAY_PER_REQUEST" };
    if (custom) {
      out.BillingMode = capacity;
      if (capacity === "PROVISIONED") out.ProvisionedThroughput = { ReadCapacityUnits: Number(read), WriteCapacityUnits: Number(write) };
      const specs = indexes.filter((x) => !indexProblem(x));
      if (specs.length) {
        out.GlobalSecondaryIndexes = specs.map((x) => {
          defs.set(x.hash.trim(), x.hashType);
          if (x.range.trim()) defs.set(x.range.trim(), x.rangeType);
          const spec = indexSpec(x);
          if (out.ProvisionedThroughput) spec.ProvisionedThroughput = out.ProvisionedThroughput;
          return spec;
        });
      }
      if (tagKey.trim()) out.Tags = [{ Key: tagKey.trim(), Value: tagValue }];
    }
    out.AttributeDefinitions = [...defs].map(([AttributeName, AttributeType]) => ({ AttributeName, AttributeType }));
    return out;
  };
  const keyOk = (k: string) => k.length >= 1 && k.length <= 255;
  const sameKeys = Boolean(range.trim()) && range.trim() === hash.trim();
  const bad =
    !NAME.test(name.trim()) ||
    !keyOk(hash.trim()) ||
    sameKeys ||
    (custom && (indexes.some((x) => indexProblem(x)) || (capacity === "PROVISIONED" && !(Number(read) >= 1 && Number(write) >= 1))));
  const shell = (s: string) => (/^[A-Za-z0-9_./=:-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);
  const i = input();
  const command = [
    "aws dynamodb create-table",
    `--table-name ${shell(i.TableName || "<name>")}`,
    `--attribute-definitions ${i.AttributeDefinitions.map((d: Answer) => `AttributeName=${d.AttributeName || "<key>"},AttributeType=${d.AttributeType}`).join(" ")}`,
    `--key-schema ${i.KeySchema.map((k: Answer) => `AttributeName=${k.AttributeName || "<key>"},KeyType=${k.KeyType}`).join(" ")}`,
    i.BillingMode === "PAY_PER_REQUEST" ? "--billing-mode PAY_PER_REQUEST" : `--provisioned-throughput ReadCapacityUnits=${read},WriteCapacityUnits=${write}`,
    i.GlobalSecondaryIndexes ? `--global-secondary-indexes ${shell(JSON.stringify(i.GlobalSecondaryIndexes))}` : "",
  ]
    .filter(Boolean)
    .join(" ");

  const submit = async () => {
    if (bad) return;
    setBusy(true);
    try {
      await dynamodb("CreateTable", i);
      if (custom && ttl.trim()) await dynamodb("UpdateTimeToLive", { TableName: i.TableName, TimeToLiveSpecification: { Enabled: true, AttributeName: ttl.trim() } });
    } catch (e) {
      notice((e as Error).message, "bad");
      setBusy(false);
      return;
    }
    notice(`Created table ${i.TableName}. It's ready to use.`);
    refreshNow();
    location.hash = tablePath(i.TableName);
  };

  return (
    <ContentLayout
      header={<PageHeader title="Create table" service="dynamodb" about="The table lives in the emulator, on this computer, and is ready as soon as it's created." />}
      breadcrumbs={<Crumbs parts={[["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], ["Create table", null]]} />}
    >
      <form
        className="narrow"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <Form
          actions={
            <SpaceBetween direction="horizontal" size="xs">
              <Button variant="link" href="#/s/dynamodb">
                Cancel
              </Button>
              <Button variant="primary" disabled={bad} loading={busy} onClick={() => void submit()}>
                Create table
              </Button>
            </SpaceBetween>
          }
        >
          <SpaceBetween size="l">
            <Container header={<Header description="A table needs a name and a primary key: a partition key, and a sort key if items share one.">Table details</Header>}>
              <SpaceBetween size="l">
                <FormField label="Table name" constraintText={NAME_RULE} errorText={name.trim() && !NAME.test(name.trim()) ? NAME_RULE : null}>
                  <Input value={name} onChange={({ detail }) => setName(detail.value)} placeholder="orders" autoFocus />
                </FormField>
                <FormField
                  label="Partition key"
                  description="Part of the primary key: items are found by it."
                  constraintText="1 to 255 characters, case-sensitive."
                  errorText={hash && !keyOk(hash.trim()) ? "1 to 255 characters." : null}
                >
                  <KeyInput name={hash} type={hashType} onName={setHash} onType={setHashType} placeholder="customer" />
                </FormField>
                <FormField
                  label={<>Sort key <i>- optional</i></>}
                  description="The second part of the key: it orders items with the same partition key, and queries can ask for a range of it."
                  errorText={sameKeys ? "The sort key needs a name of its own." : null}
                >
                  <KeyInput name={range} type={rangeType} onName={setRange} onType={setRangeType} placeholder="orderedAt" />
                </FormField>
              </SpaceBetween>
            </Container>
            <Container header={<Header>Table settings</Header>}>
              <Tiles
                value={settings}
                onChange={({ detail }) => setSettings(detail.value)}
                items={[
                  { value: "default", label: "Default settings", description: "On-demand capacity, no secondary indexes. You can change them later." },
                  { value: "custom", label: "Customize settings", description: "Capacity mode, secondary indexes, time to live and tags." },
                ]}
              />
            </Container>
            {custom ? (
              <>
                <Container header={<Header>Capacity mode</Header>}>
                  <SpaceBetween size="m">
                    <Tiles
                      value={capacity}
                      onChange={({ detail }) => setCapacity(detail.value)}
                      items={[
                        { value: "PAY_PER_REQUEST", label: "On-demand", description: "Pay per request: no capacity to plan." },
                        { value: "PROVISIONED", label: "Provisioned", description: "Read and write units set in advance. Kept, not enforced here." },
                      ]}
                    />
                    {capacity === "PROVISIONED" ? (
                      <div className="inline">
                        <FormField label="Read units">
                          <Input value={read} onChange={({ detail }) => setRead(detail.value)} inputMode="numeric" />
                        </FormField>
                        <FormField label="Write units">
                          <Input value={write} onChange={({ detail }) => setWrite(detail.value)} inputMode="numeric" />
                        </FormField>
                      </div>
                    ) : null}
                  </SpaceBetween>
                </Container>
                <Container header={<Header info={<i>Optional</i>} description="Query the table by other attributes. A global index has its own partition key.">Secondary indexes</Header>}>
                  <SpaceBetween size="m">
                    {indexes.map((x, n) => (
                      <div key={n} className="index-item">
                        <IndexFields x={x} change={(next) => setIndexes(indexes.map((y, m) => (m === n ? next : y)))} />
                        <Button variant="link" onClick={() => setIndexes(indexes.filter((_, m) => m !== n))}>
                          Remove
                        </Button>
                      </div>
                    ))}
                    <Button iconName="add-plus" onClick={() => setIndexes([...indexes, NEW_INDEX])}>
                      Add global index
                    </Button>
                  </SpaceBetween>
                </Container>
                <Container header={<Header info={<i>Optional</i>}>Time to live (TTL)</Header>}>
                  <FormField label="TTL attribute" description="A Number attribute holding when an item expires, in seconds since 1970. Expired items are deleted.">
                    <Input value={ttl} onChange={({ detail }) => setTtl(detail.value)} placeholder="expires" />
                  </FormField>
                </Container>
                <Container header={<Header info={<i>Optional</i>}>Tags</Header>}>
                  <div className="inline">
                    <Input value={tagKey} onChange={({ detail }) => setTagKey(detail.value)} placeholder="Key" ariaLabel="Tag key" />
                    <Input value={tagValue} onChange={({ detail }) => setTagValue(detail.value)} placeholder="Value" ariaLabel="Tag value" />
                  </div>
                </Container>
              </>
            ) : null}
            <Alert type="info" header="The same table from a terminal" action={<Copyable text={command} label="Copy command" mono={false} />}>
              <code className="command">{command}</code>
            </Alert>
          </SpaceBetween>
        </Form>
      </form>
    </ContentLayout>
  );
}

export const dynamodbBrowser: Browser = {
  noun: "table",
  open: (item) => (location.hash = tablePath(item.cells[0])),
  page: (path) => {
    if (path === "+create") return <CreatePage key="create" />;
    const [encoded, ...rest] = path.split("/");
    const name = decodeURIComponent(encoded);
    return <TablePage key={name} name={name} tab={rest.join("/") || "overview"} />;
  },
  create: () => (location.hash = "#/s/dynamodb/+create"),
};
