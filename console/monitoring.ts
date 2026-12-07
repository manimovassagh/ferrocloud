// A resource's Monitoring tab: graphs of its CloudWatch metrics over a
// chosen time, read with GetMetricData, and the alarms on them, which can
// be made and deleted here. Any service's page can use it: a DynamoDB
// table today, a bucket or a queue next.

import { cloudwatch } from "./aws";
import { confirmDanger, dialog } from "./dialog";
import { h } from "./dom";
import { container, empty, iconButton, notice, openDrawer, table } from "./frame";
import { field, textInput } from "./form";

export type Dimensions = Record<string, string>;

/** One line of a graph: a metric and the statistic drawn. */
export interface Line {
  label: string;
  namespace: string;
  metric: string;
  dimensions: Dimensions;
  stat: "Sum" | "Average" | "Maximum" | "SampleCount";
}

/** A graph: its lines, or lines found by `split`, one per value of a dimension. */
export interface Graph {
  title: string;
  about: string;
  lines?: Line[];
  split?: { namespace: string; metric: string; dimensions: Dimensions; by: string; stat: Line["stat"] };
}

/** What an alarm made here watches, and how it's described. */
export interface AlarmTarget {
  /** The alarm names it suggests start with this: the resource's name. */
  prefix: string;
  /** The metrics an alarm can watch. */
  metrics: Line[];
  /** Whether an alarm's dimensions are this resource's. */
  owns(dimensions: Dimensions): boolean;
}

const RANGES: [string, number, number][] = [
  ["1h", 3600, 60],
  ["3h", 3 * 3600, 60],
  ["12h", 12 * 3600, 300],
  ["1d", 86400, 300],
  ["1w", 7 * 86400, 3600],
];
/** Graphs are read again at most this often, in milliseconds. */
const FRESH_MS = 15_000;
const COLORS = ["#688ae8", "#2ea597", "#c33d69", "#e07941", "#8456ce", "#3184c2"];

interface Drawn {
  label: string;
  color: string;
  /** One value per period; null where there's no data. */
  values: (number | null)[];
}

function dimensionList(d: Dimensions): { Name: string; Value: string }[] {
  return Object.entries(d).map(([Name, Value]) => ({ Name, Value }));
}

function clock(seconds: number, long: boolean): string {
  const at = new Date(seconds * 1000);
  const time = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return long ? `${at.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}` : time;
}

/** A round top for the y axis, so its four marks are whole numbers. */
function top(max: number): number {
  if (max <= 0) return 3;
  const step = 10 ** Math.floor(Math.log10(max / 3));
  for (const m of [1, 2, 2.5, 5, 10]) if (step * m * 3 >= max) return step * m * 3;
  return max;
}

function number(v: number): string {
  return Math.abs(v) >= 100 || Number.isInteger(v) ? Math.round(v).toLocaleString() : v.toFixed(2);
}

const SVG = "http://www.w3.org/2000/svg";
function s<K extends keyof SVGElementTagNameMap>(tag: K, attributes: Record<string, string | number>): SVGElementTagNameMap[K] {
  const el = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attributes)) el.setAttribute(k, String(v));
  return el;
}

/** Draws lines over `times`, with axes, and a read-out that follows the mouse. */
function chart(times: number[], lines: Drawn[], long: boolean): HTMLElement {
  const [w, ht, left, bottom, upper] = [360, 150, 34, 18, 8];
  const max = top(Math.max(0, ...lines.flatMap((l) => l.values.filter((v): v is number => v != null))));
  const x = (i: number) => left + (times.length > 1 ? (i * (w - left - 4)) / (times.length - 1) : 0);
  const y = (v: number) => upper + (1 - v / max) * (ht - bottom - upper);
  const svg = s("svg", { viewBox: `0 0 ${w} ${ht}`, class: "graph-svg", role: "img" });
  for (let i = 0; i < 4; i++) {
    const v = max - (i * max) / 3;
    svg.append(s("line", { x1: left, x2: w, y1: y(v), y2: y(v), class: "rule" }));
    const label = s("text", { x: left - 6, y: y(v) + 3, "text-anchor": "end", class: "tick" });
    label.textContent = number(v);
    svg.append(label);
  }
  for (let i = 0; i < 5 && times.length > 1; i++) {
    const at = Math.round((i * (times.length - 1)) / 4);
    const label = s("text", { x: x(at), y: ht - 4, "text-anchor": ["start", "middle", "middle", "middle", "end"][i], class: "tick" });
    label.textContent = clock(times[at], long);
    svg.append(label);
  }
  for (const line of lines) {
    // A gap where there's no data, so a line isn't drawn through it.
    let d = "";
    line.values.forEach((v, i) => {
      if (v == null) return;
      d += `${d && line.values[i - 1] != null ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
    });
    if (d) svg.append(s("path", { d, stroke: line.color, class: "series" }));
  }
  const cursor = s("line", { y1: upper, y2: ht - bottom, class: "cursor", visibility: "hidden" });
  svg.append(cursor);
  const tip = h("div", { class: "graph-tip", hidden: true });
  const holder = h("div", { class: "graph-plot" }, svg as unknown as HTMLElement, tip);
  svg.addEventListener("mousemove", (e) => {
    if (!times.length) return;
    const box = svg.getBoundingClientRect();
    const at = ((e.clientX - box.left) / box.width) * w;
    const i = Math.max(0, Math.min(times.length - 1, Math.round(((at - left) / (w - left - 4)) * (times.length - 1))));
    cursor.setAttribute("x1", String(x(i)));
    cursor.setAttribute("x2", String(x(i)));
    cursor.setAttribute("visibility", "visible");
    tip.hidden = false;
    tip.replaceChildren(
      h("b", null, clock(times[i], true)),
      ...lines.map((l) => h("span", null, h("i", { style: `background:${l.color}` }), `${l.label}: `, l.values[i] == null ? "no data" : number(l.values[i] as number))),
    );
    const right = (x(i) / w) * box.width > box.width / 2;
    tip.style.left = right ? "" : `${(x(i) / w) * 100 + 2}%`;
    tip.style.right = right ? `${100 - (x(i) / w) * 100 + 2}%` : "";
  });
  svg.addEventListener("mouseleave", () => {
    cursor.setAttribute("visibility", "hidden");
    tip.hidden = true;
  });
  return holder;
}

/** The lines a split graph has now: one per value of its dimension. */
async function splitLines(graph: Graph): Promise<Line[]> {
  const split = graph.split;
  if (!split) return graph.lines ?? [];
  const found = await cloudwatch("ListMetrics", {
    Namespace: split.namespace,
    MetricName: split.metric,
    Dimensions: dimensionList(split.dimensions),
  });
  const values = new Set<string>();
  for (const m of found.Metrics ?? []) {
    const dims: { Name: string; Value: string }[] = m.Dimensions ?? [];
    // Only those with exactly the given dimensions and the split one.
    if (dims.length !== Object.keys(split.dimensions).length + 1) continue;
    const value = dims.find((d) => d.Name === split.by)?.Value;
    if (value) values.add(value);
  }
  return [...values].sort().slice(0, COLORS.length).map((value) => ({
    label: value,
    namespace: split.namespace,
    metric: split.metric,
    dimensions: { ...split.dimensions, [split.by]: value },
    stat: split.stat,
  }));
}

/** Reads the graphs' data over the last `span` seconds, `period` at a time. */
async function read(graphs: Graph[], span: number, period: number): Promise<{ times: number[]; drawn: Drawn[][] }> {
  const end = Math.ceil(Date.now() / 1000 / period) * period;
  const start = end - span;
  const times: number[] = [];
  for (let t = start; t < end; t += period) times.push(t);
  const all = await Promise.all(graphs.map(splitLines));
  const queries = all.flatMap((lines, g) =>
    lines.map((line, l) => ({
      Id: `g${g}l${l}`,
      MetricStat: {
        Metric: { Namespace: line.namespace, MetricName: line.metric, Dimensions: dimensionList(line.dimensions) },
        Period: period,
        Stat: line.stat,
      },
    })),
  );
  const results: Record<string, Map<number, number>> = {};
  // GetMetricData takes up to 500 queries; a page has far fewer.
  if (queries.length) {
    const answer = await cloudwatch("GetMetricData", { MetricDataQueries: queries, StartTime: start, EndTime: end, ScanBy: "TimestampAscending" });
    for (const r of answer.MetricDataResults ?? []) {
      const points = new Map<number, number>();
      (r.Timestamps ?? []).forEach((t: number, i: number) => points.set(Math.round(t), r.Values[i]));
      results[r.Id] = points;
    }
  }
  const drawn = all.map((lines, g) =>
    lines.map((line, l) => {
      const points = results[`g${g}l${l}`] ?? new Map<number, number>();
      // A count with no data in a period counted nothing; an average had nothing to average.
      const none = line.stat === "Sum" || line.stat === "SampleCount" ? 0 : null;
      return { label: line.label, color: COLORS[l % COLORS.length], values: times.map((t) => points.get(t) ?? none) };
    }),
  );
  return { times, drawn };
}

/** The Monitoring tab: graphs, a time range, and the alarms. Gives back its element and how to refresh it. */
export function monitoring(graphs: Graph[], alarms: AlarmTarget): { el: HTMLElement; update(): void } {
  let range = 1;
  let loaded = 0;
  const grid = h("div", { class: "graphs" });
  const choices = RANGES.map(([label], i) =>
    h("button", { class: i === range ? "on" : null, type: "button", onclick: () => choose(i) }, label),
  );
  const choose = (i: number) => {
    range = i;
    choices.forEach((c, j) => c.classList.toggle("on", j === i));
    void load();
  };
  async function load(): Promise<void> {
    loaded = Date.now();
    const [, span, period] = RANGES[range];
    try {
      const { times, drawn } = await read(graphs, span, period);
      grid.replaceChildren(
        ...graphs.map((graph, g) =>
          h(
            "div",
            { class: "graph" },
            h("h3", null, graph.title),
            h("div", { class: "graph-about" }, graph.about, period >= 300 ? `, per ${period / 60} minutes` : ""),
            drawn[g].length ? chart(times, drawn[g], span > 86400) : h("div", { class: "graph-empty" }, "No data yet"),
            h("div", { class: "graph-legend" }, drawn[g].map((l) => h("span", null, h("i", { style: `background:${l.color}` }), l.label))),
          ),
        ),
      );
    } catch (e) {
      grid.replaceChildren(empty("Couldn't read the metrics", (e as Error).message));
    }
    void loadAlarms();
  }

  let alarmRows: Record<string, unknown>[] = [];
  const alarmTable = table(
    ["Name", "State", "Metric", "Condition", "Last change"],
    () =>
      alarmRows.map((a) => ({
        key: String(a.AlarmName),
        cells: [
          String(a.AlarmName),
          stateLabel(String(a.StateValue)),
          String(a.MetricName ?? "metric math"),
          `${a.Statistic ?? ""} ${OPERATORS[String(a.ComparisonOperator)] ?? a.ComparisonOperator} ${a.Threshold} for ${a.EvaluationPeriods} × ${Number(a.Period) / 60} min`,
          new Date(Number(a.StateUpdatedTimestamp) * 1000).toLocaleString(),
        ],
        open: () => openAlarm(a),
      })),
    () => empty("No alarms", "An alarm watches a metric and changes state when it crosses a threshold."),
  );
  async function loadAlarms(): Promise<void> {
    try {
      const answer = await cloudwatch("DescribeAlarms", { MaxRecords: 100 });
      alarmRows = (answer.MetricAlarms ?? []).filter((a: Record<string, unknown>) =>
        alarms.owns(Object.fromEntries(((a.Dimensions as { Name: string; Value: string }[]) ?? []).map((d) => [d.Name, d.Value]))),
      );
    } catch {
      alarmRows = [];
    }
    alarmTable.update();
    const count = el.querySelector(".alarms .count");
    if (count) count.textContent = ` (${alarmRows.length})`;
  }
  function openAlarm(a: Record<string, unknown>): void {
    const name = String(a.AlarmName);
    openDrawer(
      name,
      stateLabel(String(a.StateValue)),
      h("h3", null, "Why"),
      h("p", null, String(a.StateReason ?? "")),
      h("dl", null, h("dt", null, "Metric"), h("dd", null, `${a.Namespace} ${a.MetricName}`), h("dt", null, "Updated"), h("dd", null, new Date(Number(a.StateUpdatedTimestamp) * 1000).toLocaleString())),
      h(
        "div",
        { class: "actions" },
        iconButton("trash", "Delete alarm", () =>
          confirmDanger({
            title: `Delete alarm ${name}?`,
            warning: "The alarm and its history are deleted.",
            action: "Delete",
            run: async () => {
              await cloudwatch("DeleteAlarms", { AlarmNames: [name] });
              notice(`Deleted alarm ${name}`);
              void loadAlarms();
            },
          }), "danger"),
      ),
    );
  }
  const el = h(
    "div",
    null,
    container(
      "Monitoring",
      {
        info: "From CloudWatch",
        actions: [h("div", { class: "segmented", role: "group", "aria-label": "Time range" }, choices), iconButton("refresh", "Refresh", () => void load())],
      },
      h("div", { class: "body" }, h("p", { class: "muted graph-note" }, "Every request is counted as it happens. Point at a graph to read its values."), grid),
    ),
    h(
      "div",
      { class: "alarms" },
      container("Alarms", { count: 0, actions: [iconButton("bell", "Create alarm", () => createAlarm(alarms, () => void loadAlarms()))] }, alarmTable.el),
    ),
  );
  void load();
  return {
    el,
    update() {
      if (Date.now() - loaded > FRESH_MS && el.isConnected) void load();
    },
  };
}

const OPERATORS: Record<string, string> = {
  GreaterThanThreshold: ">",
  GreaterThanOrEqualToThreshold: "≥",
  LessThanThreshold: "<",
  LessThanOrEqualToThreshold: "≤",
};

function stateLabel(state: string): HTMLElement {
  const [kind, text] = state === "ALARM" ? ["bad", "In alarm"] : state === "OK" ? ["ok", "OK"] : ["info", "Insufficient data"];
  return h("span", { class: `status ${kind}` }, text);
}

function select(options: [string, string][], chosen = options[0][0]): HTMLSelectElement {
  return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
}

/** Asks what to watch and when to alarm, and makes the alarm with PutMetricAlarm. */
function createAlarm(target: AlarmTarget, done: () => void): void {
  const metric = select(target.metrics.map((m, i) => [String(i), `${m.label} (${m.stat === "Average" ? "average" : "sum"} per minute)`]));
  const operator = select(Object.entries(OPERATORS).map(([k, v]) => [k, v]));
  const threshold = textInput({ value: "1" });
  const minutes = textInput({ value: "1" });
  const name = textInput({ value: `${target.prefix}-${target.metrics[0]?.label.toLowerCase() ?? "alarm"}`, mono: true });
  metric.addEventListener("change", () => {
    name.value = `${target.prefix}-${target.metrics[Number(metric.value)].label.toLowerCase().replace(/\s+/g, "-")}`;
  });
  const thresholdField = field("Threshold", h("div", { class: "inline" }, operator, threshold));
  const minutesField = field("For", h("div", { class: "inline" }, minutes, h("span", { class: "muted" }, "minutes in a row")));
  const open = dialog({
    title: "Create alarm",
    body: [
      field("Metric", metric).el,
      thresholdField.el,
      minutesField.el,
      field("Alarm name", name, { constraint: "Unique in the account. Its actions are kept; with no SNS here yet, nothing is sent." }).el,
    ],
    action: "Create alarm",
    confirm: async () => {
      const line = target.metrics[Number(metric.value)];
      await cloudwatch("PutMetricAlarm", {
        AlarmName: name.value.trim(),
        Namespace: line.namespace,
        MetricName: line.metric,
        Dimensions: dimensionList(line.dimensions),
        Statistic: line.stat,
        Period: 60,
        EvaluationPeriods: Number(minutes.value),
        Threshold: Number(threshold.value),
        ComparisonOperator: operator.value,
        TreatMissingData: "notBreaching",
      });
      notice(`Created alarm ${name.value.trim()}`);
      done();
    },
  });
  const check = () => {
    const t = threshold.value.trim() !== "" && Number.isFinite(Number(threshold.value));
    const m = /^\d+$/.test(minutes.value.trim()) && Number(minutes.value) >= 1;
    thresholdField.error(t ? null : "A number.");
    minutesField.error(m ? null : "A whole number of minutes, 1 or more.");
    open.enable(t && m && name.value.trim() !== "");
  };
  [threshold, minutes, name].forEach((input) => input.addEventListener("input", check));
}

