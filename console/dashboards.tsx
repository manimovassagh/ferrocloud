// CloudWatch's dashboards: the list, and a dashboard drawn from its body
// (what put-dashboard was given): metric widgets as graphs, text widgets
// as text, laid out on its 24-column grid.
//
// #/s/cloudwatch/dashboards[/<name>].

import { useCallback, useEffect, useState } from "react";
import Button from "@cloudscape-design/components/button";
import ContentLayout from "@cloudscape-design/components/content-layout";
import { type Answer, cloudwatch } from "./aws";
import { Crumbs, notice, openDrawer } from "./frame";
import { COLORS, type Line, GraphCard, RANGES, RangePicker, readLines } from "./graphs";
import { Code, DataTable, Empty, PageHeader, confirmDanger, useEvery } from "./ui";

type Row = (string | Answer)[];

/** A widget's metrics as lines: `...` and `.` stand for the row before's parts, as in CloudWatch. */
export function widgetLines(properties: Answer): Line[] {
  const out: Line[] = [];
  let before: string[] = [];
  for (const row of (properties.metrics ?? []) as Row[]) {
    if (!Array.isArray(row)) continue;
    const options = (typeof row[row.length - 1] === "object" ? row[row.length - 1] : {}) as Answer;
    let parts = row.filter((p): p is string => typeof p === "string");
    if (parts[0] === "...") {
      const rest = parts.slice(1);
      parts = [...before.slice(0, Math.max(0, before.length - rest.length)), ...rest];
    }
    parts = parts.map((p, i) => (p === "." ? (before[i] ?? p) : p));
    before = parts;
    // Metric math and hidden lines aren't drawn.
    if (options.expression || options.visible === false || parts.length < 2) continue;
    const [namespace, metric, ...pairs] = parts;
    const dimensions: Record<string, string> = {};
    for (let i = 0; i + 1 < pairs.length; i += 2) dimensions[pairs[i]] = pairs[i + 1];
    out.push({
      label: String(options.label ?? (pairs.length ? `${metric} · ${pairs.filter((_, i) => i % 2).join(", ")}` : metric)),
      namespace,
      metric,
      dimensions,
      stat: String(options.stat ?? properties.stat ?? "Average"),
    });
  }
  return out;
}

/** A text widget's Markdown, kept simple: headings, and paragraphs as written. */
function Markdown({ text }: { text: string }) {
  return (
    <div className="markdown">
      {text.split("\n").map((line, i) => {
        const heading = /^(#{1,3})\s+(.*)$/.exec(line);
        if (heading) return heading[1].length === 1 ? <h2 key={i}>{heading[2]}</h2> : <h3 key={i}>{heading[2]}</h3>;
        return line.trim() ? <p key={i}>{line}</p> : null;
      })}
    </div>
  );
}

function List() {
  const [rows, setRows] = useState<Answer[]>([]);
  const [loading, setLoading] = useState(true);
  useEffect(() => {
    void (async () => {
      try {
        setRows((await cloudwatch("ListDashboards", {})).DashboardEntries ?? []);
      } catch (e) {
        notice((e as Error).message, "bad");
      }
      setLoading(false);
    })();
  }, []);
  const href = (d: Answer) => `#/s/cloudwatch/dashboards/${encodeURIComponent(String(d.DashboardName))}`;
  return (
    <ContentLayout
      header={<PageHeader title="Dashboards" about="Graphs of chosen metrics, kept together." />}
      breadcrumbs={<Crumbs parts={[["CloudWatch", "#/s/cloudwatch"], ["Dashboards", null]]} />}
    >
      <DataTable<Answer>
        id="cloudwatch.dashboards"
        title="Dashboards"
        items={rows}
        loading={loading}
        trackBy={(d) => String(d.DashboardName)}
        columns={[
          { id: "name", header: "Name", cell: (d) => <span className="link-like">{String(d.DashboardName)}</span>, sort: (d) => String(d.DashboardName) },
          { id: "changed", header: "Last changed", cell: (d) => new Date(Number(d.LastModified) * 1000).toLocaleString(), sort: (d) => Number(d.LastModified) },
          { id: "size", header: "Size", cell: (d) => `${Number(d.Size ?? 0).toLocaleString()} bytes`, sort: (d) => Number(d.Size ?? 0) },
        ]}
        filterText={(d) => String(d.DashboardName)}
        onOpen={(d) => (location.hash = href(d))}
        actions={
          <Button iconName="add-plus" onClick={() => (location.hash = "#/s/cloudwatch/metrics")}>
            Choose metrics
          </Button>
        }
        empty={
          <Empty
            title="No dashboards yet"
            line="Choose metrics on the Metrics page and add them to one, or put one from your code:"
            command="aws cloudwatch put-dashboard --dashboard-name shop --dashboard-body file://dashboard.json"
          />
        }
      />
    </ContentLayout>
  );
}

function Dashboard({ name }: { name: string }) {
  const [range, setRange] = useState(0);
  const [source, setSource] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  const [data, setData] = useState<{ times: number[]; values: (number | null)[][] }>({ times: [], values: [] });
  const [, span, period] = RANGES[range];
  const load = useCallback(async () => {
    try {
      const answer = await cloudwatch("GetDashboard", { DashboardName: name });
      setSource(String(answer.DashboardBody ?? "{}"));
      setProblem("");
    } catch (e) {
      setProblem((e as Error).message);
    }
  }, [name]);
  useEffect(() => {
    void load();
  }, [load]);
  let body: Answer = {};
  try {
    body = JSON.parse(source ?? "{}");
  } catch {
    body = {};
  }
  const widgets: Answer[] = [...(body.widgets ?? [])].sort((a, b) => Number(a.y ?? 0) - Number(b.y ?? 0) || Number(a.x ?? 0) - Number(b.x ?? 0));
  const lines = widgets.map((w) => (w.type === "metric" ? widgetLines(w.properties ?? {}) : []));
  const key = JSON.stringify(lines);
  const draw = useCallback(async () => {
    try {
      setData(await readLines(lines.flat(), span, period));
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    // The lines are compared by what they draw.
  }, [key, span, period]);
  useEffect(() => {
    if (source !== null) void draw();
  }, [draw, source]);
  useEvery(15_000, () => void draw());

  let next = 0;
  const cards = widgets.map((w, i) => {
    const span24 = Math.min(24, Math.max(3, Number(w.width ?? 6)));
    const style = { gridColumn: `span ${span24}` };
    const p: Answer = w.properties ?? {};
    if (w.type === "text")
      return (
        <div key={i} className="graph text-widget" style={style}>
          <Markdown text={String(p.markdown ?? "")} />
        </div>
      );
    if (w.type !== "metric")
      return (
        <div key={i} className="graph" style={style}>
          <h3>{p.title ?? w.type}</h3>
          <div className="graph-empty">A {w.type} widget: not drawn here yet</div>
        </div>
      );
    const drawn = lines[i].map((l, k) => ({
      label: `${l.label}${lines[i].some((o) => o.stat !== l.stat) ? ` (${l.stat})` : ""}`,
      color: COLORS[k % COLORS.length],
      values: data.values[next++] ?? [],
    }));
    const about = [...new Set(lines[i].map((l) => l.namespace))].join(", ") + ` · ${[...new Set(lines[i].map((l) => l.stat))].join(", ")}`;
    return (
      <div key={i} style={style} className="widget">
        {/* Drawn as wide as the widget, so its text keeps its size. */}
        <GraphCard title={p.title ?? lines[i][0]?.metric ?? "Graph"} about={about} times={data.times} drawn={drawn} long={span > 86400} width={span24 * 45} />
      </div>
    );
  });

  return (
    <ContentLayout
      header={
        <PageHeader
          title={name}
          about={
            <>
              A dashboard put with <code>put-dashboard</code>: its metric widgets drawn as graphs.
            </>
          }
          actions={
            <>
              <RangePicker value={range} onChange={setRange} />
              <Button iconName="refresh" onClick={() => void load().then(() => draw())}>
                Refresh
              </Button>
              <Button onClick={() => openDrawer(name, <Code>{JSON.stringify(body, null, 2)}</Code>)}>View source</Button>
              <Button
                onClick={() =>
                  confirmDanger({
                    title: `Delete dashboard ${name}?`,
                    warning: "The dashboard is deleted; the metrics it shows are kept.",
                    typeName: name,
                    action: "Delete",
                    run: async () => {
                      await cloudwatch("DeleteDashboards", { DashboardNames: [name] });
                      notice(`Deleted dashboard ${name}`);
                      location.hash = "#/s/cloudwatch/dashboards";
                    },
                  })
                }
              >
                Delete
              </Button>
            </>
          }
        />
      }
      breadcrumbs={
        <Crumbs
          parts={[
            ["CloudWatch", "#/s/cloudwatch"],
            ["Dashboards", "#/s/cloudwatch/dashboards"],
            [name, null],
          ]}
        />
      }
    >
      {problem ? (
        <Empty title="Couldn't read the dashboard" line={problem} />
      ) : source !== null && !widgets.length ? (
        <Empty title="This dashboard has no widgets" line="Add graphs from the Metrics page." />
      ) : (
        <div className="dashboard">{cards}</div>
      )}
    </ContentLayout>
  );
}

export function DashboardsPage({ opened }: { opened: string }) {
  return opened ? <Dashboard name={opened} /> : <List />;
}
