// CloudWatch's own pages: its side navigation, and the Overview (how much
// each service and resource worked, and how well, from ferrocloud's own
// request metrics). Metrics, alarms and dashboards have files of their
// own.
//
// Pages: #/s/cloudwatch (Overview), metrics, alarms[/<name>],
// dashboards[/<name>].

import { alarmsPage } from "./alarms";
import { type Answer, cloudwatch } from "./aws";
import { dashboardsPage } from "./dashboards";
import { h } from "./dom";
import { container, crumbs, empty, heading, iconButton, table } from "./frame";
import { COLORS, type Drawn, type Line, graphCard, listMetrics, number, rangePicker, readLines, sparkline } from "./graphs";
import { metricsPage } from "./metrics";
import { service } from "./state";
import type { Browser } from "./types";

/** Where a resource's own page is, for the services that have one. */
function resourceHref(svc: string, resource: string): string | null {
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

function overview(main: HTMLElement): () => void {
  const picker = rangePicker(() => void load());
  const cards = h("div", { class: "graphs overview-cards" });
  const services = h("div");
  const resources = h("div");
  let loaded = 0;

  async function load(): Promise<void> {
    loaded = Date.now();
    const [, span, period] = picker.chosen();
    try {
      const [metrics, alarms] = await Promise.all([listMetrics({ Namespace: "ferrocloud", MetricName: "Requests" }), cloudwatch("DescribeAlarms", { MaxRecords: 100 })]);
      const names = (n: number) =>
        metrics
          .map((m) => m.Dimensions ?? [])
          .filter((d: Answer[]) => d.length === n && d.some((x) => x.Name === "Service") && (n === 1 || d.some((x) => x.Name === "Resource")));
      const svcs: string[] = [...new Set(names(1).map((d: Answer[]) => d[0].Value as string))].sort();
      const pairs: [string, string][] = names(2).map((d: Answer[]) => [d.find((x) => x.Name === "Service")?.Value, d.find((x) => x.Name === "Resource")?.Value]);

      // Per service: requests, errors and latency, period by period.
      const lines = svcs.flatMap((s) => [own("Requests", { Service: s }, "Sum"), own("Errors", { Service: s }, "Sum"), own("Latency", { Service: s }, "Average")]);
      const { times, values } = await readLines(lines, span, period);
      const of = (i: number, k: number) => values[i * 3 + k];
      const requests = total(svcs.map((_, i) => of(i, 0)));
      const errors = total(svcs.map((_, i) => of(i, 1)));

      // Per resource: one number each over the whole range.
      const whole = pairs.flatMap(([s, r]) => [own("Requests", { Service: s, Resource: r }, "Sum"), own("Errors", { Service: s, Resource: r }, "Sum")]);
      const counted = whole.length ? (await readLines(whole, span, span)).values : [];

      const all: Answer[] = alarms.MetricAlarms ?? [];
      const by = (state: string) => all.filter((a) => a.StateValue === state);
      const firing = by("ALARM");
      cards.replaceChildren(
        h(
          "div",
          { class: "graph" },
          h("h3", null, "Alarms"),
          h("div", { class: "graph-about" }, "Right now"),
          h(
            "div",
            { class: "figures" },
            h("div", null, h("span", { class: "muted" }, "In alarm"), h("b", { class: firing.length ? "bad" : null }, firing.length)),
            h("div", null, h("span", { class: "muted" }, "OK"), h("b", { class: "ok" }, by("OK").length)),
            h("div", null, h("span", { class: "muted" }, "Insufficient data"), h("b", null, by("INSUFFICIENT_DATA").length)),
          ),
          firing.length
            ? h("div", { class: "firing" }, firing.slice(0, 3).map((a) => h("a", { href: `#/s/cloudwatch/alarms/${encodeURIComponent(a.AlarmName)}`, class: "status bad" }, a.AlarmName)))
            : h("p", { class: "muted" }, all.length ? "Nothing in alarm." : "No alarms yet."),
        ),
        graphCard("Requests", "Per period, all services", times, [{ label: "Requests", color: COLORS[0], values: requests } as Drawn], span > 86400),
        graphCard("Errors", "Per period: 4xx and 5xx", times, [{ label: "Errors", color: COLORS[2], values: errors } as Drawn], span > 86400),
      );

      const rows = svcs.map((s, i) => {
        const req = sum(of(i, 0));
        const err = sum(of(i, 1));
        // Latency over the range: each period's average, weighted by its requests.
        const weighted = of(i, 2).reduce<number>((a, v, t) => a + (v ?? 0) * (of(i, 0)[t] ?? 0), 0);
        return { s, req, err, latency: req ? weighted / req : null, i };
      });
      const serviceTable = table(
        ["Service", "Requests", "", "Error rate", "", "Latency (average)"],
        () =>
          rows.map((r) => ({
            key: r.s,
            cells: [
              h("a", { href: `#/s/${r.s}` }, service(r.s)?.title ?? r.s),
              r.req.toLocaleString(),
              sparkline(of(r.i, 0), COLORS[0]),
              h("span", { class: r.req && r.err / r.req > 0.01 ? "bad" : null }, r.req ? `${((r.err / r.req) * 100).toFixed(1)}%` : "-"),
              sparkline(of(r.i, 1), COLORS[2]),
              r.latency == null ? "-" : `${number(r.latency)} ms`,
            ],
            open: () => (location.hash = `#/s/${r.s}`),
          })),
        () => empty("No requests yet", "Every request to ferrocloud is counted here as it happens."),
      );
      services.replaceChildren(
        container("Services", {}, h("p", { class: "muted graph-note" }, `Requests, errors and latency over the last ${picker.chosen()[0]}. Open one for its own pages.`), serviceTable.el),
      );

      const busiest = pairs
        .map(([s, r], i) => ({ s, r, req: sum(counted[i * 2] ?? []), err: sum(counted[i * 2 + 1] ?? []) }))
        .filter((x) => x.req > 0)
        .sort((a, b) => b.req - a.req)
        .slice(0, 10);
      const resourceTable = table(
        ["Service", "Resource", "Requests", "Error rate"],
        () =>
          busiest.map((x) => {
            const href = resourceHref(x.s, x.r);
            return {
              key: `${x.s}/${x.r}`,
              cells: [service(x.s)?.title ?? x.s, href ? h("a", { href }, x.r) : x.r, x.req.toLocaleString(), `${((x.err / x.req) * 100).toFixed(1)}%`],
              open: () => {
                if (href) location.hash = href;
              },
            };
          }),
        () => empty("No resources used yet", "Buckets, queues and tables show here once requests name them."),
      );
      resources.replaceChildren(
        container("Busiest resources", {}, h("p", { class: "muted graph-note" }, "Buckets, queues and tables by requests. Open one for its Monitoring."), resourceTable.el),
      );
    } catch (e) {
      cards.replaceChildren(empty("Couldn't read the metrics", (e as Error).message));
    }
  }

  main.replaceChildren(
    crumbs(["CloudWatch", "#/s/cloudwatch"], ["Overview", null]),
    heading("Overview", "How much each service worked, and how well: every request to ferrocloud is counted as it happens.", picker.el, iconButton("refresh", "Refresh", () => void load())),
    cards,
    services,
    resources,
  );
  void load();
  return () => {
    if (Date.now() - loaded > 15_000 && main.contains(cards)) void load();
  };
}

export const cloudwatchBrowser: Browser = {
  nav: [
    { label: "Overview", path: "" },
    { label: "Metrics", path: "metrics", listing: "Metrics" },
    { label: "Alarms", path: "alarms", listing: "Alarms" },
    { label: "Dashboards", path: "dashboards", listing: "Dashboards" },
  ],
  page: (main, path) => {
    const [page, ...rest] = path.split("/");
    const name = decodeURIComponent(rest.join("/"));
    if (page === "metrics") return metricsPage(main, name);
    if (page === "alarms") return alarmsPage(main, name);
    if (page === "dashboards") return dashboardsPage(main, name);
    return overview(main);
  },
};
