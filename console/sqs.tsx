// SQS's pages: a queue's details and counts, sending a message, and the
// messages in it looked at without receiving them (so nothing is hidden
// or counted as received). Sending, purging and deleting go through
// SQS's own API, so they show in the request log.
// Pages: #/s/sqs/<queue>.

import { useCallback, useEffect, useState } from "react";
import Button from "@cloudscape-design/components/button";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Grid from "@cloudscape-design/components/grid";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator from "@cloudscape-design/components/status-indicator";
import Textarea from "@cloudscape-design/components/textarea";
import Tiles from "@cloudscape-design/components/tiles";
import { time } from "./format";
import { Crumbs, notice, openDrawer, openModal } from "./frame";
import { get, refreshNow, service, state, useConsole } from "./state";
import type { Browser, Item } from "./types";
import { Code, Copyable, DataTable, Empty, Facts, FormModal, PageHeader, confirmDanger } from "./ui";

/** A message as the emulator shows it to the console. */
interface Peeked {
  id: string;
  body: string;
  attributes: Record<string, { DataType: string; StringValue?: string; BinaryValue?: string }> | null;
  group: string | null;
  sent: string;
  receives: number;
  state: "available" | "in flight" | "delayed";
}

/** Calls an SQS operation in its JSON protocol; throws what it says on failure. */
async function sqs(operation: string, input: Record<string, unknown>): Promise<Record<string, unknown>> {
  const response = await fetch("/", {
    method: "POST",
    headers: { "x-amz-target": `AmazonSQS.${operation}`, "content-type": "application/x-amz-json-1.0" },
    body: JSON.stringify(input),
  });
  const answer = (await response.json().catch(() => ({}))) as Record<string, unknown>;
  if (!response.ok) throw new Error(String(answer.message ?? `${operation}: ${response.status}`));
  return answer;
}

function queueUrl(name: string): string {
  return `${location.origin}/${state.health?.account ?? "000000000000"}/${name}`;
}

function queueItem(name: string): Item | undefined {
  return service("sqs")?.listings[0]?.items.find((i) => i.cells[0] === name);
}

function StateLabel({ s }: { s: Peeked["state"] }) {
  return <StatusIndicator type={s === "available" ? "success" : s === "in flight" ? "in-progress" : "pending"}>{s}</StatusIndicator>;
}

function openMessage(m: Peeked): void {
  let body = m.body;
  try {
    body = JSON.stringify(JSON.parse(m.body), null, 2);
  } catch {
    // Not JSON: as it was.
  }
  const attributes = Object.entries(m.attributes ?? {});
  openDrawer(
    "Message",
    <SpaceBetween size="m">
      <StateLabel s={m.state} />
      <Facts
        items={[
          ["ID", <span className="mono">{m.id}</span>],
          ["Sent", m.sent],
          ["Received", `${m.receives} times`],
          ["Group", m.group ?? ""],
        ]}
      />
      <h3>Body</h3>
      <Code>{body}</Code>
      {attributes.length ? (
        <>
          <h3>Attributes</h3>
          <Facts items={attributes.map(([k, v]) => [k, `${v.StringValue ?? v.BinaryValue ?? ""} (${v.DataType})`])} />
        </>
      ) : null}
    </SpaceBetween>,
  );
}

function Figure({ label, value, tone }: { label: string; value: string; tone: string }) {
  return (
    <div className={`figure ${tone}`}>
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
}

function QueuePage({ name }: { name: string }) {
  useConsole();
  const url = queueUrl(name);
  const item = queueItem(name);
  const [messages, setMessages] = useState<Peeked[]>([]);
  const [problem, setProblem] = useState("");
  const [loading, setLoading] = useState(true);
  const [body, setBody] = useState("");
  const [group, setGroup] = useState("default");
  const [sending, setSending] = useState(false);
  const fifo = name.endsWith(".fifo");

  const load = useCallback(async () => {
    try {
      setMessages((await get<{ messages: Peeked[] }>(`browse/sqs/${encodeURIComponent(name)}/messages`)).messages);
      setProblem("");
    } catch (e) {
      setMessages([]);
      setProblem((e as Error).message);
    }
    setLoading(false);
  }, [name]);

  // Look again when the queue's counts change, not on every refresh:
  // this page's own requests are logged too.
  const counts = JSON.stringify(item?.detail.counts ?? null);
  useEffect(() => {
    void load();
  }, [load, counts]);

  const send = async () => {
    if (!body.trim()) return;
    setSending(true);
    try {
      const input: Record<string, unknown> = { QueueUrl: url, MessageBody: body };
      if (fifo) {
        input.MessageGroupId = group || "default";
        input.MessageDeduplicationId = `${Date.now()}`;
      }
      await sqs("SendMessage", input);
      setBody("");
      notice("Message sent");
      refreshNow();
      void load();
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    setSending(false);
  };
  const purge = () =>
    confirmDanger({
      title: `Purge ${name}?`,
      warning: "Every message in the queue is deleted, those in flight and delayed too. This can't be undone.",
      typeName: "purge",
      action: "Purge",
      run: async () => {
        await sqs("PurgeQueue", { QueueUrl: url });
        notice(`Purged ${name}`);
        refreshNow();
        void load();
      },
    });
  const remove = () =>
    confirmDanger({
      title: `Delete queue ${name}?`,
      warning: "The queue and every message in it are deleted. This can't be undone.",
      typeName: name,
      action: "Delete queue",
      run: async () => {
        await sqs("DeleteQueue", { QueueUrl: url });
        notice(`Deleted ${name}`);
        refreshNow();
        location.hash = "#/s/sqs";
      },
    });

  const d = item?.detail;
  const settings = d?.settings ?? {};
  const redrive = settings.redrive ? `${settings.redrive.target}, after ${settings.redrive.max_receives} receives` : "None";
  return (
    <ContentLayout
      header={
        <PageHeader
          title={name}
          service="sqs"
          about={fifo ? "FIFO queue" : "Standard queue"}
          actions={
            <>
              <Button onClick={purge}>Purge</Button>
              <Button onClick={remove}>Delete</Button>
            </>
          }
        />
      }
      breadcrumbs={<Crumbs parts={[["SQS", "#/s/sqs"], ["Queues", "#/s/sqs"], [name, null]]} />}
    >
      <SpaceBetween size="l">
        <Grid gridDefinition={[{ colspan: { default: 12, m: 7 } }, { colspan: { default: 12, m: 5 } }]}>
          <Container header={<Header info={<StatusIndicator type="info">Live</StatusIndicator>}>Details</Header>} fitHeight>
            {d ? (
              <SpaceBetween size="l">
                <div className="figures-row">
                  <Figure label="Available" value={String(d.counts?.visible ?? 0)} tone="ok" />
                  <Figure label="In flight" value={String(d.counts?.in_flight ?? 0)} tone="warn" />
                  <Figure label="Delayed" value={String(d.counts?.delayed ?? 0)} tone="info" />
                </div>
                <Facts
                  columns={2}
                  items={[
                    ["Type", d.fifo ? "FIFO" : "Standard"],
                    ["URL", <Copyable text={url} />],
                    ["Visibility timeout", `${settings.visibility_timeout ?? 30} s`],
                    ["Delivery delay", `${settings.delay ?? 0} s`],
                    ["Retention", `${Math.round((settings.retention ?? 345600) / 86400)} days`],
                    ["Dead-letter queue", redrive],
                    ["Created", d.created ?? ""],
                  ]}
                />
              </SpaceBetween>
            ) : (
              <Empty title="This queue isn't here" line="It may have been deleted." />
            )}
          </Container>
          <Container header={<Header>Send a message</Header>} fitHeight>
            <SpaceBetween size="m">
              <FormField label="Body">
                <Textarea value={body} onChange={({ detail }) => setBody(detail.value)} rows={4} placeholder='{"order": 7}' ariaLabel="Body" />
              </FormField>
              {fifo ? (
                <FormField label="Group">
                  <Input value={group} onChange={({ detail }) => setGroup(detail.value)} placeholder="Message group ID" />
                </FormField>
              ) : null}
              <Button variant="primary" iconName="send" loading={sending} disabled={!body.trim()} onClick={() => void send()}>
                Send message
              </Button>
            </SpaceBetween>
          </Container>
        </Grid>
        <DataTable<Peeked>
          id="sqs.messages"
          title="Messages"
          description="Looked at, not received: nothing is hidden or counted."
          items={messages}
          loading={loading}
          trackBy={(m) => m.id}
          columns={[
            { id: "sent", header: "Sent", cell: (m) => <span className="mono">{time(Date.parse(m.sent))}</span>, sort: (m) => m.sent },
            { id: "body", header: "Body", cell: (m) => <span className="mono">{m.body.length > 80 ? `${m.body.slice(0, 80)}…` : m.body}</span>, sort: (m) => m.body },
            { id: "group", header: "Group", cell: (m) => m.group ?? "", sort: (m) => m.group ?? "" },
            { id: "receives", header: "Received", cell: (m) => String(m.receives), sort: (m) => m.receives },
            { id: "state", header: "State", cell: (m) => <StateLabel s={m.state} />, sort: (m) => m.state },
          ]}
          filterText={(m) => `${m.body} ${m.group ?? ""}`}
          filterPlaceholder="Find messages"
          onOpen={openMessage}
          actions={<Button iconName="refresh" onClick={() => void load()}>Refresh</Button>}
          empty={
            problem ? (
              <Empty title={problem} />
            ) : (
              <Empty title="No messages" line="Send one above, or from your code:" command={`aws sqs send-message --queue-url ${url} --message-body hello`} />
            )
          }
        />
      </SpaceBetween>
    </ContentLayout>
  );
}

/** What's wrong with a queue name, or null; FIFO queues' end in `.fifo`. */
export function queueNameProblem(name: string, fifo: boolean): string | null {
  const base = fifo ? name.replace(/\.fifo$/, "") : name;
  if (!base || name.length > 80) return "A queue name has 1 to 80 characters.";
  if (!/^[A-Za-z0-9_-]+$/.test(base)) return "A queue name can use only letters, numbers, hyphens (-) and underscores (_).";
  return null;
}

function NewQueue({ close }: { close(): void }) {
  const [type, setType] = useState("standard");
  const [name, setName] = useState("");
  const fifo = type === "fifo";
  const given = name.trim();
  const full = fifo && !given.endsWith(".fifo") ? `${given}.fifo` : given;
  const problem = given ? queueNameProblem(full, fifo) : null;
  return (
    <FormModal
      title="Create queue"
      action="Create queue"
      disabled={!given || Boolean(problem)}
      close={close}
      confirm={async () => {
        const attributes: Record<string, string> = fifo ? { FifoQueue: "true", ContentBasedDeduplication: "true" } : {};
        await sqs("CreateQueue", { QueueName: full, Attributes: attributes });
        notice(`Created queue ${full}`);
        refreshNow();
        location.hash = `#/s/sqs/${encodeURIComponent(full)}`;
      }}
    >
      <FormField label="Type" description="You can't change it once the queue is made.">
        <Tiles
          value={type}
          onChange={({ detail }) => setType(detail.value)}
          items={[
            { value: "standard", label: "Standard", description: "At-least-once delivery; order isn't kept." },
            { value: "fifo", label: "FIFO", description: "First in, first out, each message once." },
          ]}
        />
      </FormField>
      <FormField
        label="Name"
        errorText={problem}
        constraintText="Up to 80 characters: letters, numbers, hyphens (-) and underscores (_). Case matters."
        secondaryControl={fifo && !given.endsWith(".fifo") ? <span className="mono">.fifo</span> : undefined}
      >
        <Input value={name} onChange={({ detail }) => setName(detail.value)} placeholder="my-queue" autoFocus ariaLabel="Name" />
      </FormField>
    </FormModal>
  );
}

export const sqsBrowser: Browser = {
  noun: "queue",
  open: (item) => (location.hash = `#/s/sqs/${encodeURIComponent(item.cells[0])}`),
  page: (path) => {
    const name = decodeURIComponent(path.split("/")[0]);
    return <QueuePage key={name} name={name} />;
  },
  create: () => openModal((close) => <NewQueue close={close} />),
};
