// Graphs of CloudWatch metrics, shared by every page that draws them: the
// lines' data read with GetMetricData, drawn in SVG with axes and a
// read-out that follows the mouse, and the time range to show.

import { type Answer, cloudwatch } from "./aws";
import { type Child, h } from "./dom";

export type Dimensions = Record<string, string>;

/** One line of a graph: a metric and the statistic drawn. */
export interface Line {
  label: string;
  namespace: string;
  metric: string;
  dimensions: Dimensions;
  /** Sum, Average, Minimum, Maximum, SampleCount, or a percentile (p99). */
  stat: string;
}

/** A graph: its lines, or lines found by `split`, one per value of a dimension. */
export interface Graph {
  title: string;
  about: string;
  lines?: Line[];
  split?: { namespace: string; metric: string; dimensions: Dimensions; by: string; stat: string };
}

/** A line as drawn: one value per period, null where there's no data. */
export interface Drawn {
  label: string;
  color: string;
  values: (number | null)[];
}

/** The time ranges offered: label, seconds, and the period they're read in. */
export const RANGES: [string, number, number][] = [
  ["1h", 3600, 60],
  ["3h", 3 * 3600, 60],
  ["12h", 12 * 3600, 300],
  ["1d", 86400, 300],
  ["1w", 7 * 86400, 3600],
];

export const COLORS = ["#688ae8", "#2ea597", "#c33d69", "#e07941", "#8456ce", "#3184c2", "#b2911c", "#962249"];

export function dimensionList(d: Dimensions): { Name: string; Value: string }[] {
  return Object.entries(d).map(([Name, Value]) => ({ Name, Value }));
}

export function dimensionsOf(list: { Name: string; Value: string }[] | undefined): Dimensions {
  return Object.fromEntries((list ?? []).map((d) => [d.Name, d.Value]));
}

/** `Name=value, Name=value`, in the order given. */
export function dimensionText(d: Dimensions): string {
  return Object.entries(d)
    .map(([k, v]) => `${k}=${v}`)
    .join(", ");
}

export function clock(seconds: number, long: boolean): string {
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

export function number(v: number): string {
  return Math.abs(v) >= 100 || Number.isInteger(v) ? Math.round(v).toLocaleString() : v.toFixed(2);
}

/** A tick's number, short enough for the axis: 12k, 34M, 16G. */
function short(v: number): string {
  for (const [size, unit] of [[1e12, "T"], [1e9, "G"], [1e6, "M"], [1e3, "k"]] as const) {
    if (Math.abs(v) >= size) return `${+(v / size).toFixed(1)}${unit}`;
  }
  return number(v);
}

const SVG = "http://www.w3.org/2000/svg";
function s<K extends keyof SVGElementTagNameMap>(tag: K, attributes: Record<string, string | number>): SVGElementTagNameMap[K] {
  const el = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attributes)) el.setAttribute(k, String(v));
  return el;
}

/** Draws lines over `times`, with axes, and a read-out that follows the mouse. */
export function chart(
  times: number[],
  lines: Drawn[],
  long: boolean,
  options: { threshold?: number; width?: number; height?: number } = {},
): HTMLElement {
  const [w, ht, left, bottom, upper] = [options.width ?? 360, options.height ?? 150, 34, 18, 8];
  const values = lines.flatMap((l) => l.values.filter((v): v is number => v != null));
  if (options.threshold != null) values.push(options.threshold);
  const max = top(Math.max(0, ...values));
  const x = (i: number) => left + (times.length > 1 ? (i * (w - left - 4)) / (times.length - 1) : 0);
  const y = (v: number) => upper + (1 - v / max) * (ht - bottom - upper);
  const svg = s("svg", { viewBox: `0 0 ${w} ${ht}`, class: "graph-svg", role: "img" });
  if (options.height) svg.style.height = `${options.height}px`;
  for (let i = 0; i < 4; i++) {
    const v = max - (i * max) / 3;
    svg.append(s("line", { x1: left, x2: w, y1: y(v), y2: y(v), class: "rule" }));
    const label = s("text", { x: left - 6, y: y(v) + 3, "text-anchor": "end", class: "tick" });
    label.textContent = short(v);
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
  if (options.threshold != null) {
    svg.append(s("line", { x1: left, x2: w, y1: y(options.threshold), y2: y(options.threshold), class: "threshold" }));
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

/** A small line with no axes, for a table's row. */
export function sparkline(values: (number | null)[], color: string): HTMLElement {
  const [w, ht] = [120, 28];
  const max = Math.max(1e-9, ...values.filter((v): v is number => v != null));
  let d = "";
  values.forEach((v, i) => {
    if (v == null) return;
    const px = values.length > 1 ? (i * w) / (values.length - 1) : 0;
    d += `${d && values[i - 1] != null ? "L" : "M"}${px.toFixed(1)},${(ht - 2 - (v / max) * (ht - 4)).toFixed(1)}`;
  });
  const svg = s("svg", { viewBox: `0 0 ${w} ${ht}`, class: "spark" });
  if (d) svg.append(s("path", { d, stroke: color, class: "series" }));
  return svg as unknown as HTMLElement;
}

/** A graph's card: title, a line about it, the chart and its legend. */
export function graphCard(
  title: Child,
  about: Child,
  times: number[],
  drawn: Drawn[],
  long: boolean,
  options: { threshold?: number; width?: number } = {},
): HTMLElement {
  return h(
    "div",
    { class: "graph" },
    h("h3", null, title),
    h("div", { class: "graph-about" }, about),
    drawn.length ? chart(times, drawn, long, options) : h("div", { class: "graph-empty" }, "No data yet"),
    h("div", { class: "graph-legend" }, drawn.map((l) => h("span", null, h("i", { style: `background:${l.color}` }), l.label))),
  );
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

/** The periods from `span` seconds ago until now. */
export function periods(span: number, period: number): { start: number; end: number; times: number[] } {
  const end = Math.ceil(Date.now() / 1000 / period) * period;
  const start = end - span;
  const times: number[] = [];
  for (let t = start; t < end; t += period) times.push(t);
  return { start, end, times };
}

/** Reads lines' data over the last `span` seconds, `period` at a time; one list of values per line. */
export async function readLines(lines: Line[], span: number, period: number): Promise<{ times: number[]; values: (number | null)[][] }> {
  const { start, end, times } = periods(span, period);
  const results: Map<number, number>[] = lines.map(() => new Map());
  // GetMetricData takes up to 500 queries at a time.
  for (let from = 0; from < lines.length; from += 500) {
    const chunk = lines.slice(from, from + 500);
    const answer = await cloudwatch("GetMetricData", {
      MetricDataQueries: chunk.map((line, i) => ({
        Id: `m${from + i}`,
        MetricStat: {
          Metric: { Namespace: line.namespace, MetricName: line.metric, Dimensions: dimensionList(line.dimensions) },
          Period: period,
          Stat: line.stat,
        },
      })),
      StartTime: start,
      EndTime: end,
      ScanBy: "TimestampAscending",
    });
    for (const r of answer.MetricDataResults ?? []) {
      const points = results[Number(String(r.Id).slice(1))];
      (r.Timestamps ?? []).forEach((t: number, i: number) => points?.set(Math.round(t), r.Values[i]));
    }
  }
  const values = lines.map((line, i) => {
    // A count with no data in a period counted nothing; an average had nothing to average.
    const none = line.stat === "Sum" || line.stat === "SampleCount" ? 0 : null;
    return times.map((t) => results[i].get(t) ?? none);
  });
  return { times, values };
}

/** Reads graphs' data: their lines (split ones found first), drawn in colours. */
export async function read(graphs: Graph[], span: number, period: number): Promise<{ times: number[]; drawn: Drawn[][] }> {
  const all = await Promise.all(graphs.map(splitLines));
  const { times, values } = await readLines(all.flat(), span, period);
  let next = 0;
  const drawn = all.map((lines) => lines.map((line, l) => ({ label: line.label, color: COLORS[l % COLORS.length], values: values[next++] })));
  return { times, drawn };
}

/** The 1h…1w buttons. `chosen()` is the range picked; `onChange` runs when another is. */
export function rangePicker(onChange: () => void, start = 1): { el: HTMLElement; chosen(): [string, number, number] } {
  let range = start;
  const choices = RANGES.map(([label], i) =>
    h(
      "button",
      {
        class: i === range ? "on" : null,
        type: "button",
        onclick: () => {
          range = i;
          choices.forEach((c, j) => c.classList.toggle("on", j === i));
          onChange();
        },
      },
      label,
    ),
  );
  return { el: h("div", { class: "segmented", role: "group", "aria-label": "Time range" }, choices), chosen: () => RANGES[range] };
}

/** Every metric asked for (in a namespace, by name…), page after page. */
export async function listMetrics(input: object): Promise<Answer[]> {
  const out: Answer[] = [];
  let token: string | undefined;
  do {
    const answer = await cloudwatch("ListMetrics", { ...input, ...(token ? { NextToken: token } : {}) });
    out.push(...(answer.Metrics ?? []));
    token = answer.NextToken;
  } while (token);
  return out;
}
