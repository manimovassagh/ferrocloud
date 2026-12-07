// CloudWatch's dashboards: the list, and a dashboard drawn from its body
// (what put-dashboard was given): metric widgets as graphs, text widgets
// as text, laid out on its 24-column grid.
//
// #/s/cloudwatch/dashboards[/<name>].

import { type Answer, cloudwatch } from "./aws";
import { confirmDanger } from "./dialog";
import { h } from "./dom";
import { button, container, crumbs, empty, heading, iconButton, notice, openDrawer, table } from "./frame";
import { COLORS, type Line, graphCard, rangePicker, readLines } from "./graphs";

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
function markdown(text: string): HTMLElement {
  return h(
    "div",
    { class: "markdown" },
    text.split("\n").map((line) => {
      const heading = /^(#{1,3})\s+(.*)$/.exec(line);
      return heading ? h(heading[1].length === 1 ? "h2" : "h3", null, heading[2]) : line.trim() ? h("p", null, line) : null;
    }),
  );
}

function list(main: HTMLElement): () => void {
  let rows: Answer[] = [];
  const shown = table(
    ["Name", "Last changed", "Size"],
    () =>
      rows.map((d) => ({
        key: String(d.DashboardName),
        cells: [String(d.DashboardName), new Date(Number(d.LastModified) * 1000).toLocaleString(), `${Number(d.Size ?? 0).toLocaleString()} bytes`],
        open: () => (location.hash = `#/s/cloudwatch/dashboards/${encodeURIComponent(String(d.DashboardName))}`),
      })),
    () => empty("No dashboards yet", "Choose metrics on the Metrics page and add them to one, or put one from your code:", "aws cloudwatch put-dashboard --dashboard-name shop --dashboard-body file://dashboard.json"),
  );
  const count = h("span", { class: "count" }, " (0)");
  const panel = container("Dashboards", { actions: [iconButton("chart", "Choose metrics", () => (location.hash = "#/s/cloudwatch/metrics"))] }, shown.el);
  panel.querySelector("h2")?.append(count);
  main.replaceChildren(crumbs(["CloudWatch", "#/s/cloudwatch"], ["Dashboards", null]), heading("Dashboards", "Graphs of chosen metrics, kept together."), panel);
  void (async () => {
    try {
      rows = (await cloudwatch("ListDashboards", {})).DashboardEntries ?? [];
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    count.textContent = ` (${rows.length})`;
    shown.update();
  })();
  return () => {};
}

function dashboard(main: HTMLElement, name: string): () => void {
  const picker = rangePicker(() => void draw());
  const grid = h("div", { class: "dashboard" });
  let body: Answer = {};
  let source = "";
  let loaded = 0;

  async function draw(): Promise<void> {
    loaded = Date.now();
    const widgets: Answer[] = [...(body.widgets ?? [])].sort((a, b) => Number(a.y ?? 0) - Number(b.y ?? 0) || Number(a.x ?? 0) - Number(b.x ?? 0));
    const [, span, period] = picker.chosen();
    const lines = widgets.map((w) => (w.type === "metric" ? widgetLines(w.properties ?? {}) : []));
    let values: (number | null)[][] = [];
    let times: number[] = [];
    try {
      ({ times, values } = await readLines(lines.flat(), span, period));
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    let next = 0;
    grid.replaceChildren(
      ...widgets.map((w, i) => {
        const span24 = Math.min(24, Math.max(3, Number(w.width ?? 6)));
        const style = `grid-column: span ${span24}`;
        const p: Answer = w.properties ?? {};
        if (w.type === "text") return h("div", { class: "graph text-widget", style }, markdown(String(p.markdown ?? "")));
        if (w.type !== "metric") return h("div", { class: "graph", style }, h("h3", null, p.title ?? w.type), h("div", { class: "graph-empty" }, `A ${w.type} widget: not drawn here yet`));
        const drawn = lines[i].map((l, k) => ({ label: `${l.label}${lines[i].some((o) => o.stat !== l.stat) ? ` (${l.stat})` : ""}`, color: COLORS[k % COLORS.length], values: values[next++] ?? [] }));
        const about = [...new Set(lines[i].map((l) => l.namespace))].join(", ") + ` · ${[...new Set(lines[i].map((l) => l.stat))].join(", ")}`;
        // Drawn as wide as the widget, so its text keeps its size.
        const card = graphCard(p.title ?? lines[i][0]?.metric ?? "Graph", about, times, drawn, span > 86400, { width: span24 * 45 });
        card.setAttribute("style", style);
        return card;
      }),
    );
    if (!widgets.length) grid.replaceChildren(empty("This dashboard has no widgets", "Add graphs from the Metrics page."));
  }

  async function load(): Promise<void> {
    try {
      const answer = await cloudwatch("GetDashboard", { DashboardName: name });
      source = String(answer.DashboardBody ?? "{}");
      body = JSON.parse(source);
    } catch (e) {
      grid.replaceChildren(empty("Couldn't read the dashboard", (e as Error).message));
      return;
    }
    await draw();
  }

  main.replaceChildren(
    crumbs(["CloudWatch", "#/s/cloudwatch"], ["Dashboards", "#/s/cloudwatch/dashboards"], [name, null]),
    heading(
      name,
      ["A dashboard put with ", h("code", null, "put-dashboard"), ": its metric widgets drawn as graphs."],
      picker.el,
      iconButton("refresh", "Refresh", () => void load()),
      button("View source", () => openDrawer(name, h("pre", null, JSON.stringify(JSON.parse(source || "{}"), null, 2)))),
      iconButton("trash", "Delete", () =>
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
        }),
      ),
    ),
    grid,
  );
  void load();
  return () => {
    if (Date.now() - loaded > 15_000 && main.contains(grid)) void draw();
  };
}

export function dashboardsPage(main: HTMLElement, name: string): () => void {
  return name ? dashboard(main, name) : list(main);
}
