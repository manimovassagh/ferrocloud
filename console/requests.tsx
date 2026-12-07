// The request log: every request the emulator answered, newest first,
// and one opened with its headers and bodies.

import ContentLayout from "@cloudscape-design/components/content-layout";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator from "@cloudscape-design/components/status-indicator";
import { ServiceTile } from "./catalog";
import { readable, sender, time } from "./format";
import { Crumbs, openDrawer } from "./frame";
import { get, services, useConsole } from "./state";
import type { Detail, RequestEvent } from "./types";
import { Code, DataTable, Empty, Facts, PageHeader } from "./ui";
import Box from "@cloudscape-design/components/box";

/** A request's status, green under 400 and red from there. */
export function StatusPill({ r }: { r: RequestEvent }) {
  return <StatusIndicator type={r.status < 400 ? "success" : "error"}>{r.error ? `${r.status} ${r.error}` : String(r.status)}</StatusIndicator>;
}

/** What a request did: its operation, or its method and path. */
export function operation(r: RequestEvent): string {
  return r.operation || `${r.method} ${r.path}`;
}

/** A service by its name in the log, with its tile. */
export function ServiceName({ name }: { name: string }) {
  const known = useConsole();
  if (!name) return <>—</>;
  return (
    <span className="svc">
      <ServiceTile name={name} size={20} />
      {services(known).find((s) => s.name === name)?.title ?? name}
    </span>
  );
}

function Headers({ list }: { list: [string, string][] }) {
  return <Facts items={list.map(([k, v]) => [k, <span className="mono">{v}</span>])} />;
}

async function openRequest(r: RequestEvent): Promise<void> {
  const title = operation(r);
  openDrawer(title, <Box color="text-body-secondary">Loading…</Box>);
  let detail: Detail;
  try {
    detail = (await get<{ detail: Detail }>(`requests/${r.id}`)).detail;
  } catch {
    openDrawer(title, <Box color="text-body-secondary">That request is no longer remembered.</Box>);
    return;
  }
  openDrawer(
    title,
    <SpaceBetween size="m">
      <StatusPill r={r} />
      <Facts
        items={[
          ["Message", r.message],
          ["Service", r.service],
          ["Resource", r.resource],
          ["Region", r.region],
          ["Sent by", r.user_agent],
          ["Request ID", r.request_id],
          ["Took", `${r.duration_ms} ms`],
        ]}
      />
      <h3>Request</h3>
      <Code>{readable(detail.request_body) || "(no body)"}</Code>
      <h3>Response</h3>
      <Code>{readable(detail.response_body) || "(no body)"}</Code>
      <h3>Request headers</h3>
      <Headers list={detail.request_headers} />
      <h3>Response headers</h3>
      <Headers list={detail.response_headers} />
    </SpaceBetween>,
  );
}

/** The log's columns, shared with Console Home's Recent activity. */
export const REQUEST_COLUMNS = [
  { id: "time", header: "Time", cell: (r: RequestEvent) => <span className="mono">{time(r.time)}</span>, sort: (r: RequestEvent) => r.time },
  { id: "service", header: "Service", cell: (r: RequestEvent) => <ServiceName name={r.service} />, sort: (r: RequestEvent) => r.service },
  { id: "operation", header: "Operation", cell: operation, sort: operation },
  { id: "resource", header: "Resource", cell: (r: RequestEvent) => r.resource, sort: (r: RequestEvent) => r.resource },
  { id: "status", header: "Status", cell: (r: RequestEvent) => <StatusPill r={r} />, sort: (r: RequestEvent) => r.status },
  { id: "sender", header: "Sent by", cell: (r: RequestEvent) => sender(r.user_agent), sort: (r: RequestEvent) => sender(r.user_agent) },
  { id: "took", header: "Took", cell: (r: RequestEvent) => <span className="mono">{r.duration_ms} ms</span>, sort: (r: RequestEvent) => r.duration_ms },
];

export function Requests({ filter }: { filter: string }) {
  const known = useConsole();
  const newest = [...known.requests].reverse();
  return (
    <ContentLayout
      header={<PageHeader title="Requests" about="Every request the emulator answered, newest first. Secrets in them are masked." />}
      breadcrumbs={<Crumbs parts={[["Requests", null]]} />}
    >
      <DataTable<RequestEvent>
        id="requests"
        title="Requests"
        info={<Box variant="small" color="text-status-info">Live</Box>}
        items={newest}
        trackBy={(r) => String(r.id)}
        columns={REQUEST_COLUMNS}
        filterText={(r) => [r.service, r.operation, r.resource, r.status, r.error].join(" ")}
        filterPlaceholder="Filter by service, operation, resource, status"
        initialFilter={filter}
        onOpen={(r) => void openRequest(r)}
        empty={
          <Empty
            title="No requests yet"
            line="Point a tool at this emulator and its requests appear here as they're answered:"
            command={`AWS_ENDPOINT_URL=${location.origin} aws s3 ls`}
          />
        }
      />
    </ContentLayout>
  );
}
