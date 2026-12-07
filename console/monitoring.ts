// A resource's Monitoring tab: graphs of its CloudWatch metrics over a
// chosen time, and the alarms on them, which can be made and deleted
// here. Any service's page can use it: a DynamoDB table and an RDS
// database today.

import { createAlarm, condition, stateLabel } from "./alarms";
import { cloudwatch } from "./aws";
import { confirmDanger } from "./dialog";
import { h } from "./dom";
import { container, empty, iconButton, notice, openDrawer, table } from "./frame";
import { type Dimensions, type Graph, type Line, graphCard, rangePicker, read } from "./graphs";

export type { Dimensions, Graph, Line };

/** What an alarm made here watches, and how it's described. */
export interface AlarmTarget {
  /** The alarm names it suggests start with this: the resource's name. */
  prefix: string;
  /** The metrics an alarm can watch. */
  metrics: Line[];
  /** Whether an alarm's dimensions are this resource's. */
  owns(dimensions: Dimensions): boolean;
}

/** Graphs are read again at most this often, in milliseconds. */
const FRESH_MS = 15_000;

/** The Monitoring tab: graphs, a time range, and the alarms. Gives back its element and how to refresh it. */
export function monitoring(graphs: Graph[], alarms: AlarmTarget, note = "Every request is counted as it happens. Point at a graph to read its values."): { el: HTMLElement; update(): void } {
  let loaded = 0;
  const grid = h("div", { class: "graphs" });
  const picker = rangePicker(() => void load());
  async function load(): Promise<void> {
    loaded = Date.now();
    const [, span, period] = picker.chosen();
    try {
      const { times, drawn } = await read(graphs, span, period);
      grid.replaceChildren(
        ...graphs.map((graph, g) => graphCard(graph.title, `${graph.about}${period >= 300 ? `, per ${period / 60} minutes` : ""}`, times, drawn[g], span > 86400)),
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
          condition(a),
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
      h("dl", null, h("dt", null, "Metric"), h("dd", null, `${a.Namespace} ${a.MetricName}`), h("dt", null, "Condition"), h("dd", null, condition(a)), h("dt", null, "Updated"), h("dd", null, new Date(Number(a.StateUpdatedTimestamp) * 1000).toLocaleString())),
      h(
        "div",
        { class: "actions" },
        iconButton("chart", "Open in CloudWatch", () => (location.hash = `#/s/cloudwatch/alarms/${encodeURIComponent(name)}`)),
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
        actions: [picker.el, iconButton("refresh", "Refresh", () => void load())],
      },
      h("div", { class: "body" }, h("p", { class: "muted graph-note" }, note), grid),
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
