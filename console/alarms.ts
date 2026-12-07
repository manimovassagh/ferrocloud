// CloudWatch's alarms: the Alarms page (their states, one alarm's data
// against its threshold, its history), and the dialogs that create, edit
// and set an alarm, which the Metrics page and Monitoring tabs use too.

import { type Answer, cloudwatch } from "./aws";
import { confirmDanger, dialog } from "./dialog";
import { h } from "./dom";
import { button, container, crumbs, empty, heading, iconButton, notice, table } from "./frame";
import { field, textInput } from "./form";
import { type Line, dimensionList, dimensionText, dimensionsOf, graphCard, readLines } from "./graphs";

export const OPERATORS: Record<string, string> = {
  GreaterThanThreshold: ">",
  GreaterThanOrEqualToThreshold: "≥",
  LessThanThreshold: "<",
  LessThanOrEqualToThreshold: "≤",
};

export function stateLabel(state: string): HTMLElement {
  const [kind, text] = state === "ALARM" ? ["bad", "In alarm"] : state === "OK" ? ["ok", "OK"] : ["info", "Insufficient data"];
  return h("span", { class: `status ${kind}` }, text);
}

/** `Sum > 5 for 1 of 1 minutes`. */
export function condition(a: Answer): string {
  const minutes = Number(a.Period) / 60;
  const unit = minutes === 1 ? "minute" : `${minutes}-minute periods`;
  const of = a.DatapointsToAlarm && a.DatapointsToAlarm !== a.EvaluationPeriods ? `${a.DatapointsToAlarm} of ${a.EvaluationPeriods}` : `${a.EvaluationPeriods}`;
  return `${a.Statistic ?? a.ExtendedStatistic ?? ""} ${OPERATORS[String(a.ComparisonOperator)] ?? a.ComparisonOperator} ${a.Threshold} for ${of} ${unit}`;
}

/** The metric an alarm watches, as a line to draw. */
function watched(a: Answer): Line {
  return {
    label: String(a.MetricName),
    namespace: String(a.Namespace),
    metric: String(a.MetricName),
    dimensions: dimensionsOf(a.Dimensions),
    stat: String(a.Statistic ?? a.ExtendedStatistic ?? "Average"),
  };
}

function select(options: [string, string][], chosen = options[0]?.[0]): HTMLSelectElement {
  return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
}

/** Asks what to watch and when to alarm, and makes (or, given `existing`, changes) the alarm with PutMetricAlarm. */
export function createAlarm(target: { prefix: string; metrics: Line[] }, done: () => void, existing?: Answer): void {
  const metric = select(target.metrics.map((m, i) => [String(i), `${m.label} (${m.stat})`]));
  const operator = select(Object.entries(OPERATORS), existing ? String(existing.ComparisonOperator) : undefined);
  const threshold = textInput({ value: existing ? String(existing.Threshold) : "1" });
  const minutes = textInput({ value: existing ? String(existing.EvaluationPeriods) : "1" });
  const slug = (label: string) => label.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  const name = textInput({ value: existing ? String(existing.AlarmName) : `${target.prefix}-${slug(target.metrics[0]?.label ?? "alarm")}`, mono: true });
  if (existing) name.readOnly = true;
  metric.addEventListener("change", () => {
    name.value = `${target.prefix}-${slug(target.metrics[Number(metric.value)].label)}`;
  });
  const period = existing ? Number(existing.Period) : 60;
  const thresholdField = field("Threshold", h("div", { class: "inline" }, operator, threshold));
  const minutesField = field("For", h("div", { class: "inline" }, minutes, h("span", { class: "muted" }, period === 60 ? "minutes in a row" : `periods of ${period / 60} minutes in a row`)));
  const open = dialog({
    title: existing ? `Edit alarm ${existing.AlarmName}` : "Create alarm",
    body: [
      field("Metric", metric).el,
      thresholdField.el,
      minutesField.el,
      field("Alarm name", name, { constraint: "Unique in the account. Its actions are kept; with no SNS here yet, nothing is sent." }).el,
    ],
    action: existing ? "Save" : "Create alarm",
    confirm: async () => {
      const line = target.metrics[Number(metric.value)];
      const percentile = /^p\d/.test(line.stat);
      await cloudwatch("PutMetricAlarm", {
        ...(existing
          ? {
              AlarmDescription: existing.AlarmDescription,
              DatapointsToAlarm: existing.DatapointsToAlarm,
              TreatMissingData: existing.TreatMissingData,
              AlarmActions: existing.AlarmActions,
              OKActions: existing.OKActions,
              InsufficientDataActions: existing.InsufficientDataActions,
            }
          : { TreatMissingData: "notBreaching" }),
        AlarmName: name.value.trim(),
        Namespace: line.namespace,
        MetricName: line.metric,
        Dimensions: dimensionList(line.dimensions),
        ...(percentile ? { ExtendedStatistic: line.stat } : { Statistic: line.stat }),
        Period: period,
        EvaluationPeriods: Number(minutes.value),
        Threshold: Number(threshold.value),
        ComparisonOperator: operator.value,
      });
      notice(existing ? `Saved alarm ${name.value.trim()}` : `Created alarm ${name.value.trim()}`);
      done();
    },
  });
  const check = () => {
    const t = threshold.value.trim() !== "" && Number.isFinite(Number(threshold.value));
    const m = /^\d+$/.test(minutes.value.trim()) && Number(minutes.value) >= 1;
    thresholdField.error(t ? null : "A number.");
    minutesField.error(m ? null : "A whole number, 1 or more.");
    open.enable(t && m && name.value.trim() !== "");
  };
  [threshold, minutes, name].forEach((input) => input.addEventListener("input", check));
}

/** Sets an alarm's state by hand, until it's next worked out. */
function setState(a: Answer, done: () => void): void {
  const state = select([
    ["ALARM", "In alarm"],
    ["OK", "OK"],
    ["INSUFFICIENT_DATA", "Insufficient data"],
  ]);
  const reason = textInput({ value: "Set from the console" });
  dialog({
    title: `Set the state of ${a.AlarmName}`,
    body: [field("State", state, { hint: "Kept until the alarm is next worked out against its data, as SetAlarmState does." }).el, field("Reason", reason).el],
    action: "Set state",
    confirm: async () => {
      await cloudwatch("SetAlarmState", { AlarmName: a.AlarmName, StateValue: state.value, StateReason: reason.value || "Set from the console" });
      notice(`${a.AlarmName} is now ${state.selectedOptions[0].textContent}`);
      done();
    },
  });
}

const FILTERS: [string, string][] = [
  ["", "All"],
  ["ALARM", "In alarm"],
  ["OK", "OK"],
  ["INSUFFICIENT_DATA", "Insufficient data"],
];

/** The Alarms page: `#/s/cloudwatch/alarms`, or `alarms/<name>` with one opened. */
export function alarmsPage(main: HTMLElement, opened: string): () => void {
  let alarms: Answer[] = [];
  let shown = "";
  let chosen = opened;
  const filters = FILTERS.map(([value, label]) =>
    h(
      "button",
      {
        type: "button",
        class: value === shown ? "on" : null,
        onclick: () => {
          shown = value;
          filters.forEach((b, i) => b.classList.toggle("on", FILTERS[i][0] === value));
          list.update();
        },
      },
      label,
    ),
  );
  const remove = iconButton("trash", "Delete", () => {
    const names = list.selected().map(String);
    confirmDanger({
      title: names.length === 1 ? `Delete alarm ${names[0]}?` : `Delete ${names.length} alarms?`,
      warning: "The alarms and their history are deleted.",
      typeName: names.length > 1 ? "delete" : undefined,
      action: "Delete",
      run: async () => {
        await cloudwatch("DeleteAlarms", { AlarmNames: names });
        notice(names.length === 1 ? `Deleted alarm ${names[0]}` : `Deleted ${names.length} alarms`);
        if (names.includes(chosen)) chosen = "";
        await load();
      },
    });
  });
  remove.disabled = true;
  const list = table(
    ["Name", "State", "Metric", "Condition", "Last change"],
    () =>
      alarms
        .filter((a) => !shown || a.StateValue === shown)
        .map((a) => ({
          key: String(a.AlarmName),
          cells: [
            String(a.AlarmName),
            stateLabel(String(a.StateValue)),
            `${a.Namespace} · ${a.MetricName}${a.Dimensions?.length ? ` · ${dimensionText(dimensionsOf(a.Dimensions))}` : ""}`,
            condition(a),
            new Date(Number(a.StateUpdatedTimestamp) * 1000).toLocaleString(),
          ],
          mono: [2],
          open: () => {
            chosen = String(a.AlarmName);
            history.replaceState(null, "", `#/s/cloudwatch/alarms/${encodeURIComponent(chosen)}`);
            void detail();
          },
        })),
    () =>
      alarms.length
        ? empty("No alarms in this state")
        : empty("No alarms yet", "An alarm watches a metric and changes state when it crosses a threshold. Choose a metric to watch on the Metrics page, or:", "aws cloudwatch put-metric-alarm --alarm-name … --namespace … --metric-name …"),
    {
      select: true,
      onSelect: (keys) => {
        remove.disabled = !keys.length;
      },
    },
  );
  const count = h("span", { class: "count" }, " (0)");
  const below = h("div");

  async function detail(): Promise<void> {
    const a = alarms.find((x) => x.AlarmName === chosen);
    if (!a) {
      below.replaceChildren();
      return;
    }
    const period = Number(a.Period) || 60;
    const span = Math.max(30, Number(a.EvaluationPeriods) * 3) * period;
    const [data, past] = await Promise.all([
      readLines([watched(a)], span, period).catch(() => null),
      cloudwatch("DescribeAlarmHistory", { AlarmName: chosen, MaxRecords: 20 }).catch(() => ({}) as Answer),
    ]);
    if (chosen !== a.AlarmName) return;
    const graph = data
      ? graphCard(
          `${a.MetricName}${a.Dimensions?.length ? ` · ${a.Dimensions.map((d: { Value: string }) => d.Value).join(", ")}` : ""}`,
          `${a.Statistic ?? a.ExtendedStatistic} per ${period === 60 ? "minute" : `${period / 60} minutes`}, and the threshold (red)`,
          data.times,
          [{ label: String(a.MetricName), color: "#c33d69", values: data.values[0] }],
          span > 86400,
          { threshold: Number(a.Threshold), width: 560 },
        )
      : empty("Couldn't read the metric");
    const items: Answer[] = past.AlarmHistoryItems ?? [];
    below.replaceChildren(
      container(
        chosen,
        {
          actions: [
            button("Set state…", () => setState(a, () => void load())),
            button("Edit", () => createAlarm({ prefix: "", metrics: [watched(a)] }, () => void load(), a)),
          ],
        },
        h(
          "div",
          { class: "body alarm-detail" },
          h("div", null, stateLabel(String(a.StateValue)), h("p", { class: "muted" }, String(a.StateReason ?? "")), graph),
          h(
            "div",
            null,
            h("h3", { class: "sub" }, "History"),
            items.length
              ? h(
                  "table",
                  { class: "attributes" },
                  h(
                    "tbody",
                    null,
                    items.map((i) =>
                      h("tr", null, h("td", { class: "mono" }, new Date(Number(i.Timestamp) * 1000).toLocaleTimeString()), h("td", null, i.HistoryItemType), h("td", null, i.HistorySummary)),
                    ),
                  ),
                )
              : h("p", { class: "muted" }, "Nothing yet."),
          ),
        ),
      ),
    );
  }

  async function load(): Promise<void> {
    try {
      const answer = await cloudwatch("DescribeAlarms", { MaxRecords: 100 });
      alarms = answer.MetricAlarms ?? [];
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    count.textContent = ` (${alarms.length})`;
    list.update();
    await detail();
  }

  const panel = container(
    "Alarms",
    {
      actions: [
        h("div", { class: "segmented", role: "group", "aria-label": "State" }, filters),
        remove,
        iconButton("plus", "Create alarm", () => {
          location.hash = "#/s/cloudwatch/metrics";
          notice("Choose the metric to watch, then Create alarm");
        }, "primary"),
      ],
    },
    h("p", { class: "muted graph-note" }, "Worked out every 10 seconds against the data, the way CloudWatch does."),
    list.el,
  );
  panel.querySelector("h2")?.append(count);
  main.replaceChildren(crumbs(["CloudWatch", "#/s/cloudwatch"], ["Alarms", null]), heading("Alarms", "Each one watches a metric and changes state when it crosses its threshold."), panel, below);
  void load();
  let loaded = Date.now();
  return () => {
    // Alarms change on their own: read them again now and then.
    if (Date.now() - loaded > 10_000 && main.contains(panel)) {
      loaded = Date.now();
      void load();
    }
  };
}
