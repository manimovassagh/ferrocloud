// CloudWatch's Metrics page: every metric by namespace, found by name or
// dimension; the chosen ones drawn together on one graph, then watched
// with an alarm or added to a dashboard.
//
// #/s/cloudwatch/metrics[/<namespace>].

import { createAlarm } from "./alarms";
import { type Answer, cloudwatch } from "./aws";
import { dialog } from "./dialog";
import { h } from "./dom";
import { container, crumbs, empty, filterBox, heading, iconButton, notice, table } from "./frame";
import { field, textInput } from "./form";
import { COLORS, type Line, chart, dimensionText, dimensionsOf, listMetrics, rangePicker, readLines } from "./graphs";
import { state } from "./state";

const STATS = ["Sum", "Average", "Minimum", "Maximum", "SampleCount", "p50", "p90", "p99"];
/** The most rows the table shows: find by name for the rest. */
const ROWS = 50;
/** The most lines on the graph. */
const MOST = COLORS.length;

interface Metric {
  key: string;
  namespace: string;
  name: string;
  dimensions: Record<string, string>;
}

/** The statistic that suits a metric best, to start with. */
function natural(name: string): string {
  return /latency|time|duration|age|size|bytes|utilization|percent/i.test(name) ? "Average" : "Sum";
}

export function metricsPage(main: HTMLElement, opened: string): () => void {
  let all: Metric[] = [];
  let namespace = opened;
  const chosen: string[] = [];
  const stat = h("select", { class: "input", "aria-label": "Statistic" }, h("option", { value: "" }, "Statistic: each its own"), STATS.map((s) => h("option", { value: s }, s)));
  const picker = rangePicker(() => void draw());
  const find = filterBox(() => list.update(), "Find by name or dimension");
  const plot = h("div", { class: "metric-plot" });
  const legend = h("div", { class: "graph-legend" });
  const spaces = h("div", { class: "namespaces" });
  const listTitle = h("h2");
  const alarmButton = iconButton("bell", "Create alarm", () => alarm());
  const dashButton = iconButton("grid", "Add to dashboard", () => addToDashboard());

  const lines = (): Line[] =>
    chosen
      .map((key) => all.find((m) => m.key === key))
      .filter((m): m is Metric => Boolean(m))
      .map((m) => ({
        label: `${m.name}${Object.keys(m.dimensions).length ? ` · ${Object.values(m.dimensions).join(", ")}` : ""}`,
        namespace: m.namespace,
        metric: m.name,
        dimensions: m.dimensions,
        stat: stat.value || natural(m.name),
      }));

  async function draw(): Promise<void> {
    const shown = lines();
    alarmButton.disabled = dashButton.disabled = !shown.length;
    if (!shown.length) {
      plot.replaceChildren(empty("Choose metrics to graph", "Tick one or more in the list below: they're drawn here together."));
      legend.replaceChildren();
      return;
    }
    const [, span, period] = picker.chosen();
    try {
      const { times, values } = await readLines(shown, span, period);
      const drawn = shown.map((l, i) => ({ label: `${l.label} (${l.stat})`, color: COLORS[i % COLORS.length], values: values[i] }));
      plot.replaceChildren(chart(times, drawn, span > 86400, { width: 1000, height: 260 }));
      legend.replaceChildren(...drawn.map((d) => h("span", null, h("i", { style: `background:${d.color}` }), d.label)));
    } catch (e) {
      plot.replaceChildren(empty("Couldn't read the metrics", (e as Error).message));
    }
  }

  const inSpace = () => all.filter((m) => m.namespace === namespace);
  const list = table(
    ["Metric", "Dimensions"],
    () => {
      const text = find.value.trim().toLowerCase();
      return inSpace()
        .filter((m) => !text || `${m.name} ${dimensionText(m.dimensions)}`.toLowerCase().includes(text))
        // The chosen ones first, so they stay in sight.
        .sort((a, b) => Number(chosen.includes(b.key)) - Number(chosen.includes(a.key)))
        .slice(0, ROWS)
        .map((m) => ({
          key: m.key,
          cells: [m.name, dimensionText(m.dimensions) || "-"],
          mono: [1],
          open: () => toggle(m.key),
        }));
    },
    () => (all.length ? empty("No metrics match") : empty("No metrics yet", "Every request to ferrocloud makes some; your code can put its own:", "aws cloudwatch put-metric-data --namespace MyApp --metric-name Signups --value 1")),
    {
      select: true,
      // Finding other metrics keeps the chosen ones on the graph.
      keep: true,
      onSelect: (keys) => {
        // The graph follows the ticks, in the order they were ticked.
        const now = keys.map(String);
        for (const k of [...chosen]) if (!now.includes(k)) chosen.splice(chosen.indexOf(k), 1);
        for (const k of now) if (!chosen.includes(k)) chosen.push(k);
        if (chosen.length > MOST) notice(`The graph shows the first ${MOST} chosen`);
        chosen.splice(MOST);
        void draw();
      },
    },
  );

  /** Ticks or unticks a row, as clicking its box does. */
  function toggle(key: string): void {
    list.el.querySelector<HTMLInputElement>(`tr[data-key="${CSS.escape(key)}"] td.pick input`)?.click();
  }

  function spacesView(): void {
    const counts = new Map<string, number>();
    for (const m of all) counts.set(m.namespace, (counts.get(m.namespace) ?? 0) + 1);
    const names = [...counts.keys()].sort((a, b) => (a === "ferrocloud" ? -1 : b === "ferrocloud" ? 1 : a.localeCompare(b)));
    if (!names.includes(namespace)) namespace = names[0] ?? "";
    spaces.replaceChildren(
      ...names.map((n) =>
        h(
          "button",
          {
            type: "button",
            class: `namespace${n === namespace ? " on" : ""}`,
            onclick: () => {
              namespace = n;
              history.replaceState(null, "", `#/s/cloudwatch/metrics/${encodeURIComponent(n)}`);
              spacesView();
              list.update();
            },
          },
          h("b", null, n),
          h("small", null, `${counts.get(n)} metrics`),
        ),
      ),
    );
    listTitle.replaceChildren(namespace || "Metrics", h("span", { class: "count" }, ` (${inSpace().length})`));
  }

  async function load(): Promise<void> {
    try {
      const found = await listMetrics({});
      all = found
        .map((m) => {
          const dimensions = dimensionsOf(m.Dimensions);
          return { key: `${m.Namespace}|${m.MetricName}|${dimensionText(dimensions)}`, namespace: String(m.Namespace), name: String(m.MetricName), dimensions };
        })
        .sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    spacesView();
    list.update();
  }

  function alarm(): void {
    const shown = lines();
    const first = all.find((m) => m.key === chosen[0]);
    const prefix = first ? (Object.values(first.dimensions).pop() ?? first.namespace).toLowerCase().replace(/[^a-z0-9]+/g, "-") : "alarm";
    createAlarm({ prefix, metrics: shown }, () => (location.hash = "#/s/cloudwatch/alarms"));
  }

  async function addToDashboard(): Promise<void> {
    const shown = lines();
    let names: string[] = [];
    try {
      names = ((await cloudwatch("ListDashboards", {})).DashboardEntries ?? []).map((d: Answer) => String(d.DashboardName));
    } catch {
      names = [];
    }
    const which = h("select", { class: "input" }, names.map((n) => h("option", { value: n }, n)), h("option", { value: "" }, "A new dashboard…"));
    const fresh = textInput({ value: names.length ? "" : "my-dashboard", mono: true });
    const freshField = field("New dashboard's name", fresh);
    freshField.el.hidden = names.length > 0;
    which.addEventListener("change", () => (freshField.el.hidden = which.value !== ""));
    const title = textInput({ value: shown.length === 1 ? shown[0].label : `${shown[0].metric} and ${shown.length - 1} more` });
    dialog({
      title: "Add to dashboard",
      body: [field("Dashboard", which).el, freshField.el, field("Graph's title", title).el],
      action: "Add",
      confirm: async () => {
        const name = which.value || fresh.value.trim();
        if (!name) throw new Error("Give the new dashboard a name.");
        let body: Answer = { widgets: [] };
        if (which.value) body = JSON.parse((await cloudwatch("GetDashboard", { DashboardName: name })).DashboardBody ?? "{}");
        body.widgets = body.widgets ?? [];
        const y = body.widgets.reduce((m: number, w: Answer) => Math.max(m, Number(w.y ?? 0) + Number(w.height ?? 6)), 0);
        const [, , period] = picker.chosen();
        body.widgets.push({
          type: "metric",
          x: (body.widgets.length % 3) * 8,
          y,
          width: 8,
          height: 6,
          properties: {
            title: title.value || shown[0].label,
            region: state.health?.region ?? "us-east-1",
            period,
            stat: shown[0].stat,
            metrics: shown.map((l) => [l.namespace, l.metric, ...Object.entries(l.dimensions).flat(), ...(l.stat !== shown[0].stat ? [{ stat: l.stat }] : [])]),
          },
        });
        await cloudwatch("PutDashboard", { DashboardName: name, DashboardBody: JSON.stringify(body) });
        notice(`Added to dashboard ${name}`);
        location.hash = `#/s/cloudwatch/dashboards/${encodeURIComponent(name)}`;
      },
    });
  }

  stat.addEventListener("change", () => void draw());
  const graphPanel = container(
    "Graph",
    { actions: [stat, picker.el, iconButton("refresh", "Refresh", () => void draw())] },
    h("div", { class: "body" }, plot, legend),
  );
  const listPanel = h(
    "section",
    { class: "container" },
    h("header", null, listTitle, h("div", { class: "actions" }, find)),
    list.el,
    h("p", { class: "muted graph-note" }, `Up to ${ROWS} shown; find by name or dimension for the rest.`),
  );
  main.replaceChildren(
    crumbs(["CloudWatch", "#/s/cloudwatch"], ["Metrics", null]),
    heading("Metrics", ["Every metric ferrocloud keeps: its own, the services', and what your code puts with ", h("code", null, "put-metric-data"), "."], dashButton, alarmButton),
    graphPanel,
    h("div", { class: "metrics-layout" }, container("Namespaces", {}, h("div", { class: "body" }, spaces)), listPanel),
  );
  void load().then(() => draw());
  return () => {};
}
