// CloudWatch's own pages: its side navigation, and the Overview (how much
// each service and resource worked, and how well, from ferrocloud's own
// request metrics). Metrics, alarms and dashboards have files of their
// own.
//
// Pages: #/s/cloudwatch (Overview), metrics, alarms[/<name>],
// dashboards[/<name>].

import { useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Link from "@cloudscape-design/components/link";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator from "@cloudscape-design/components/status-indicator";
import { AlarmsPage } from "./alarms";
import { type Answer, cloudwatch } from "./aws";
import { DashboardsPage } from "./dashboards";
import { Crumbs } from "./frame";
import { COLORS, type Line, GraphCard, RANGES, RangePicker, Sparkline, listMetrics, number, readLines } from "./graphs";
import { MetricsPage } from "./metrics";
import { service } from "./state";
import type { Browser } from "./types";
import { DataTable, Empty, PageHeader, useEvery } from "./ui";

/** Where a resource's own page is, for the services that have one. */
export function resourceHref(svc: string, resource: string): string | null {
  const r = encodeURIComponent(resource);
  if (svc === "dynamodb") return `#/s/dynamodb/${r}/monitoring`;
  if (svc === "s3") return `#/s/s3/${r}/`;
  if (svc === "sqs") return `#/s/sqs/${r}`;
  if (svc === "rds") return `#/s/rds/databases/${r}/monitoring`;
  return null;
}

const own = (metric: string, dimensions: Record<string, string>, stat: string): Line => ({ label: metric, namespace: "ferrocloud", metric, dimensions, stat });

/** Adds up lines period by period. */
function total(lines: (number | null)[][]): number[] {
  const out: number[] = [];
  for (const values of lines) values.forEach((v, i) => (out[i] = (out[i] ?? 0) + (v ?? 0)));
  return out;
}

const sum = (values: (number | null)[]) => values.reduce<number>((a, v) => a + (v ?? 0), 0);

interface ServiceRow {
  s: string;
  req: number;
  err: number;
  latency: number | null;
  requests: (number | null)[];
  errors: (number | null)[];
}

interface ResourceRow {
  s: string;
  r: string;
  req: number;
  err: number;
}

interface Read {
  times: number[];
  requests: number[];
  errors: number[];
  alarms: Answer[];
  services: ServiceRow[];
  busiest: ResourceRow[];
}

async function readOverview(span: number, period: number): Promise<Read> {
  const [metrics, alarms] = await Promise.all([listMetrics({ Namespace: "ferrocloud", MetricName: "Requests" }), cloudwatch("DescribeAlarms", { MaxRecords: 100 })]);
  const names = (n: number) =>
    metrics.map((m) => m.Dimensions ?? []).filter((d: Answer[]) => d.length === n && d.some((x) => x.Name === "Service") && (n === 1 || d.some((x) => x.Name === "Resource")));
  const svcs: string[] = [...new Set(names(1).map((d: Answer[]) => d[0].Value as string))].sort();
  const pairs: [string, string][] = names(2).map((d: Answer[]) => [d.find((x) => x.Name === "Service")?.Value, d.find((x) => x.Name === "Resource")?.Value]);

  // Per service: requests, errors and latency, period by period.
  const lines = svcs.flatMap((s) => [own("Requests", { Service: s }, "Sum"), own("Errors", { Service: s }, "Sum"), own("Latency", { Service: s }, "Average")]);
  const { times, values } = await readLines(lines, span, period);
  const of = (i: number, k: number) => values[i * 3 + k];

  // Per resource: one number each over the whole range.
  const whole = pairs.flatMap(([s, r]) => [own("Requests", { Service: s, Resource: r }, "Sum"), own("Errors", { Service: s, Resource: r }, "Sum")]);
  const counted = whole.length ? (await readLines(whole, span, span)).values : [];

  return {
    times,
    requests: total(svcs.map((_, i) => of(i, 0))),
    errors: total(svcs.map((_, i) => of(i, 1))),
    alarms: alarms.MetricAlarms ?? [],
    services: svcs.map((s, i) => {
      const req = sum(of(i, 0));
      // Latency over the range: each period's average, weighted by its requests.
      const weighted = of(i, 2).reduce<number>((a, v, t) => a + (v ?? 0) * (of(i, 0)[t] ?? 0), 0);
      return { s, req, err: sum(of(i, 1)), latency: req ? weighted / req : null, requests: of(i, 0), errors: of(i, 1) };
    }),
    busiest: pairs
      .map(([s, r], i) => ({ s, r, req: sum(counted[i * 2] ?? []), err: sum(counted[i * 2 + 1] ?? []) }))
      .filter((x) => x.req > 0)
      .sort((a, b) => b.req - a.req)
      .slice(0, 10),
  };
}

function AlarmsCard({ alarms }: { alarms: Answer[] }) {
  const by = (state: string) => alarms.filter((a) => a.StateValue === state);
  const firing = by("ALARM");
  return (
    <div className="graph">
      <h3>Alarms</h3>
      <div className="graph-about">Right now</div>
      <div className="alarm-figures">
        <div>
          <span>In alarm</span>
          <b className={firing.length ? "bad" : undefined}>{firing.length}</b>
        </div>
        <div>
          <span>OK</span>
          <b className="ok">{by("OK").length}</b>
        </div>
        <div>
          <span>Insufficient data</span>
          <b>{by("INSUFFICIENT_DATA").length}</b>
        </div>
      </div>
      {firing.length ? (
        <SpaceBetween size="xxs">
          {firing.slice(0, 3).map((a) => (
            <Link key={a.AlarmName} href={`#/s/cloudwatch/alarms/${encodeURIComponent(a.AlarmName)}`}>
              <StatusIndicator type="error">{a.AlarmName}</StatusIndicator>
            </Link>
          ))}
        </SpaceBetween>
      ) : (
        <Box color="text-body-secondary">{alarms.length ? "Nothing in alarm." : "No alarms yet."}</Box>
      )}
    </div>
  );
}

function Overview() {
  const [range, setRange] = useState(0);
  const [data, setData] = useState<Read | null>(null);
  const [problem, setProblem] = useState("");
  const [label, span, period] = RANGES[range];
  const load = useCallback(async () => {
    try {
      setData(await readOverview(span, period));
      setProblem("");
    } catch (e) {
      setProblem((e as Error).message);
    }
  }, [span, period]);
  useEffect(() => {
    void load();
  }, [load]);
  useEvery(15_000, () => void load());
  const long = span > 86400;
  return (
    <ContentLayout
      header={
        <PageHeader
          title="Overview"
          about="How much each service worked, and how well: every request to ferrocloud is counted as it happens."
          actions={
            <>
              <RangePicker value={range} onChange={setRange} />
              <Button iconName="refresh" onClick={() => void load()}>
                Refresh
              </Button>
            </>
          }
        />
      }
      breadcrumbs={<Crumbs parts={[["CloudWatch", "#/s/cloudwatch"], ["Overview", null]]} />}
    >
      <SpaceBetween size="l">
        {problem ? (
          <Empty title="Couldn't read the metrics" line={problem} />
        ) : (
          <div className="graphs">
            <AlarmsCard alarms={data?.alarms ?? []} />
            <GraphCard title="Requests" about="Per period, all services" times={data?.times ?? []} drawn={data ? [{ label: "Requests", color: COLORS[0], values: data.requests }] : []} long={long} />
            <GraphCard title="Errors" about="Per period: 4xx and 5xx" times={data?.times ?? []} drawn={data ? [{ label: "Errors", color: COLORS[2], values: data.errors }] : []} long={long} />
          </div>
        )}
        <DataTable<ServiceRow>
          id="cloudwatch.services"
          title="Services"
          description={`Requests, errors and latency over the last ${label}. Open one for its own pages.`}
          items={data?.services ?? []}
          loading={!data && !problem}
          trackBy={(r) => r.s}
          columns={[
            { id: "service", header: "Service", cell: (r) => <Link href={`#/s/${r.s}`}>{service(r.s)?.title ?? r.s}</Link>, sort: (r) => r.s },
            { id: "requests", header: "Requests", cell: (r) => r.req.toLocaleString(), sort: (r) => r.req },
            { id: "requests-line", header: "Requests over time", cell: (r) => <Sparkline values={r.requests} color={COLORS[0]} /> },
            {
              id: "errors",
              header: "Error rate",
              cell: (r) => <span className={r.req && r.err / r.req > 0.01 ? "bad" : undefined}>{r.req ? `${((r.err / r.req) * 100).toFixed(1)}%` : "-"}</span>,
              sort: (r) => (r.req ? r.err / r.req : 0),
            },
            { id: "errors-line", header: "Errors over time", cell: (r) => <Sparkline values={r.errors} color={COLORS[2]} /> },
            { id: "latency", header: "Latency (average)", cell: (r) => (r.latency == null ? "-" : `${number(r.latency)} ms`), sort: (r) => r.latency ?? 0 },
          ]}
          onOpen={(r) => (location.hash = `#/s/${r.s}`)}
          empty={<Empty title="No requests yet" line="Every request to ferrocloud is counted here as it happens." />}
        />
        <DataTable<ResourceRow>
          id="cloudwatch.busiest"
          title="Busiest resources"
          description="Buckets, queues and tables by requests. Open one for its Monitoring."
          items={data?.busiest ?? []}
          loading={!data && !problem}
          trackBy={(x) => `${x.s}/${x.r}`}
          columns={[
            { id: "service", header: "Service", cell: (x) => service(x.s)?.title ?? x.s, sort: (x) => x.s },
            {
              id: "resource",
              header: "Resource",
              cell: (x) => {
                const href = resourceHref(x.s, x.r);
                return href ? <Link href={href}>{x.r}</Link> : x.r;
              },
              sort: (x) => x.r,
            },
            { id: "requests", header: "Requests", cell: (x) => x.req.toLocaleString(), sort: (x) => x.req },
            { id: "errors", header: "Error rate", cell: (x) => `${((x.err / x.req) * 100).toFixed(1)}%`, sort: (x) => x.err / x.req },
          ]}
          onOpen={(x) => {
            const href = resourceHref(x.s, x.r);
            if (href) location.hash = href;
          }}
          empty={<Empty title="No resources used yet" line="Buckets, queues and tables show here once requests name them." />}
        />
      </SpaceBetween>
    </ContentLayout>
  );
}

export const cloudwatchBrowser: Browser = {
  nav: [
    { label: "Overview", path: "" },
    { label: "Metrics", path: "metrics", listing: "Metrics" },
    { label: "Alarms", path: "alarms", listing: "Alarms" },
    { label: "Dashboards", path: "dashboards", listing: "Dashboards" },
  ],
  page: (path) => {
    const [page, ...rest] = path.split("/");
    const name = decodeURIComponent(rest.join("/"));
    if (page === "metrics") return <MetricsPage key="metrics" opened={name} />;
    if (page === "alarms") return <AlarmsPage key="alarms" opened={name} />;
    if (page === "dashboards") return <DashboardsPage key={`dashboards/${name}`} opened={name} />;
    return <Overview key="overview" />;
  },
};
