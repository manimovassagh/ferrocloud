// Graphs of CloudWatch metrics, shared by every page that draws them: the
// lines' data read with GetMetricData, drawn in SVG with axes and a
// read-out that follows the mouse, and the time range to show.

import { type Answer, cloudwatch } from "./aws";
import { useState } from "react";
import SegmentedControl from "@cloudscape-design/components/segmented-control";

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

/** Draws lines over `times`, with axes, and a read-out that follows the mouse. */
export function Chart({
  times,
  lines,
  long,
  threshold,
  width = 360,
  height,
}: {
  times: number[];
  lines: Drawn[];
  long: boolean;
  threshold?: number;
  width?: number;
  height?: number;
}) {
  const [at, setAt] = useState<number | null>(null);
  const [w, ht, left, bottom, upper] = [width, height ?? 150, 34, 18, 8];
  const values = lines.flatMap((l) => l.values.filter((v): v is number => v != null));
  if (threshold != null) values.push(threshold);
  const max = top(Math.max(0, ...values));
  const x = (i: number) => left + (times.length > 1 ? (i * (w - left - 4)) / (times.length - 1) : 0);
  const y = (v: number) => upper + (1 - v / max) * (ht - bottom - upper);
  const paths = lines.map((line) => {
    // A gap where there's no data, so a line isn't drawn through it.
    let d = "";
    line.values.forEach((v, i) => {
      if (v == null) return;
      d += `${d && line.values[i - 1] != null ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
    });
    return d;
  });
  const move = (e: React.MouseEvent<SVGSVGElement>) => {
    if (!times.length) return;
    const box = e.currentTarget.getBoundingClientRect();
    const px = ((e.clientX - box.left) / box.width) * w;
    setAt(Math.max(0, Math.min(times.length - 1, Math.round(((px - left) / (w - left - 4)) * (times.length - 1)))));
  };
  const right = at != null && x(at) / w > 0.5;
  return (
    <div className="graph-plot">
      <svg viewBox={`0 0 ${w} ${ht}`} className="graph-svg" role="img" style={height ? { height } : undefined} onMouseMove={move} onMouseLeave={() => setAt(null)}>
        {[0, 1, 2, 3].map((i) => {
          const v = max - (i * max) / 3;
          return (
            <g key={i}>
              <line x1={left} x2={w} y1={y(v)} y2={y(v)} className="rule" />
              <text x={left - 6} y={y(v) + 3} textAnchor="end" className="tick">
                {short(v)}
              </text>
            </g>
          );
        })}
        {times.length > 1
          ? [0, 1, 2, 3, 4].map((i) => {
              const t = Math.round((i * (times.length - 1)) / 4);
              return (
                <text key={i} x={x(t)} y={ht - 4} textAnchor={i === 0 ? "start" : i === 4 ? "end" : "middle"} className="tick">
                  {clock(times[t], long)}
                </text>
              );
            })
          : null}
        {paths.map((d, i) => (d ? <path key={i} d={d} stroke={lines[i].color} className="series" /> : null))}
        {threshold != null ? <line x1={left} x2={w} y1={y(threshold)} y2={y(threshold)} className="threshold" /> : null}
        {at != null ? <line x1={x(at)} x2={x(at)} y1={upper} y2={ht - bottom} className="cursor" /> : null}
      </svg>
      {at != null ? (
        <div className="graph-tip" style={right ? { right: `${100 - (x(at) / w) * 100 + 2}%` } : { left: `${(x(at) / w) * 100 + 2}%` }}>
          <b>{clock(times[at], true)}</b>
          {lines.map((l) => (
            <span key={l.label}>
              <i style={{ background: l.color }} />
              {l.label}: {l.values[at] == null ? "no data" : number(l.values[at] as number)}
            </span>
          ))}
        </div>
      ) : null}
    </div>
  );
}

/** A small line with no axes, for a table's row. */
export function Sparkline({ values, color }: { values: (number | null)[]; color: string }) {
  const [w, ht] = [120, 28];
  const max = Math.max(1e-9, ...values.filter((v): v is number => v != null));
  let d = "";
  values.forEach((v, i) => {
    if (v == null) return;
    const px = values.length > 1 ? (i * w) / (values.length - 1) : 0;
    d += `${d && values[i - 1] != null ? "L" : "M"}${px.toFixed(1)},${(ht - 2 - (v / max) * (ht - 4)).toFixed(1)}`;
  });
  return <svg viewBox={`0 0 ${w} ${ht}`} className="spark">{d ? <path d={d} stroke={color} className="series" /> : null}</svg>;
}

/** The line under each graph: what each colour is. */
export function Legend({ lines }: { lines: Drawn[] }) {
  return (
    <div className="graph-legend">
      {lines.map((l) => (
        <span key={l.label}>
          <i style={{ background: l.color }} />
          {l.label}
        </span>
      ))}
    </div>
  );
}

/** A graph's card: title, a line about it, the chart and its legend. */
export function GraphCard({
  title,
  about,
  times,
  drawn,
  long,
  threshold,
  width,
}: {
  title: React.ReactNode;
  about: React.ReactNode;
  times: number[];
  drawn: Drawn[];
  long: boolean;
  threshold?: number;
  width?: number;
}) {
  return (
    <div className="graph">
      <h3>{title}</h3>
      <div className="graph-about">{about}</div>
      {drawn.length ? <Chart times={times} lines={drawn} long={long} threshold={threshold} width={width} /> : <div className="graph-empty">No data yet</div>}
      <Legend lines={drawn} />
    </div>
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

/** The 1h…1w buttons: `value` is the index of the range in RANGES. */
export function RangePicker({ value, onChange }: { value: number; onChange(index: number): void }) {
  return (
    <SegmentedControl
      selectedId={String(value)}
      onChange={({ detail }) => onChange(Number(detail.selectedId))}
      label="Time range"
      options={RANGES.map(([label], i) => ({ id: String(i), text: label }))}
    />
  );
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
