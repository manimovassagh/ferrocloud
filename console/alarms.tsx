// CloudWatch's alarms: the Alarms page (their states, one alarm's data
// against its threshold, its history), and the dialogs that create, edit
// and set an alarm, which the Metrics page and Monitoring tabs use too.

import { useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ColumnLayout from "@cloudscape-design/components/column-layout";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import SegmentedControl from "@cloudscape-design/components/segmented-control";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator from "@cloudscape-design/components/status-indicator";
import Table from "@cloudscape-design/components/table";
import { type Answer, cloudwatch } from "./aws";
import { Crumbs, notice, openModal } from "./frame";
import { type Drawn, type Line, GraphCard, dimensionList, dimensionText, dimensionsOf, readLines } from "./graphs";
import { DataTable, Empty, FormModal, PageHeader, confirmDanger, useEvery } from "./ui";

export const OPERATORS: Record<string, string> = {
  GreaterThanThreshold: ">",
  GreaterThanOrEqualToThreshold: "≥",
  LessThanThreshold: "<",
  LessThanOrEqualToThreshold: "≤",
};

export function StateLabel({ state }: { state: string }) {
  if (state === "ALARM") return <StatusIndicator type="error">In alarm</StatusIndicator>;
  if (state === "OK") return <StatusIndicator type="success">OK</StatusIndicator>;
  return <StatusIndicator type="pending">Insufficient data</StatusIndicator>;
}

/** `Sum > 5 for 1 of 1 minutes`. */
export function condition(a: Answer): string {
  const minutes = Number(a.Period) / 60;
  const unit = minutes === 1 ? "minute" : `${minutes}-minute periods`;
  const of = a.DatapointsToAlarm && a.DatapointsToAlarm !== a.EvaluationPeriods ? `${a.DatapointsToAlarm} of ${a.EvaluationPeriods}` : `${a.EvaluationPeriods}`;
  return `${a.Statistic ?? a.ExtendedStatistic ?? ""} ${OPERATORS[String(a.ComparisonOperator)] ?? a.ComparisonOperator} ${a.Threshold} for ${of} ${unit}`;
}

/** When an alarm last changed, for people. */
export function changed(a: Answer): string {
  return new Date(Number(a.StateUpdatedTimestamp) * 1000).toLocaleString();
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

const slug = (label: string) =>
  label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

function AlarmForm({ target, done, existing, close }: { target: { prefix: string; metrics: Line[] }; done(): void; existing?: Answer; close(): void }) {
  const [metric, setMetric] = useState(0);
  const [operator, setOperator] = useState(existing ? String(existing.ComparisonOperator) : "GreaterThanThreshold");
  const [threshold, setThreshold] = useState(existing ? String(existing.Threshold) : "1");
  const [minutes, setMinutes] = useState(existing ? String(existing.EvaluationPeriods) : "1");
  const [name, setName] = useState(existing ? String(existing.AlarmName) : `${target.prefix}-${slug(target.metrics[0]?.label ?? "alarm")}`);
  const period = existing ? Number(existing.Period) : 60;
  const thresholdOk = threshold.trim() !== "" && Number.isFinite(Number(threshold));
  const minutesOk = /^\d+$/.test(minutes.trim()) && Number(minutes) >= 1;
  const metricOptions = target.metrics.map((m, i) => ({ value: String(i), label: `${m.label} (${m.stat})` }));
  const operatorOptions = Object.entries(OPERATORS).map(([value, label]) => ({ value, label }));
  return (
    <FormModal
      title={existing ? `Edit alarm ${existing.AlarmName}` : "Create alarm"}
      action={existing ? "Save" : "Create alarm"}
      disabled={!thresholdOk || !minutesOk || !name.trim()}
      close={close}
      confirm={async () => {
        const line = target.metrics[metric];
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
          AlarmName: name.trim(),
          Namespace: line.namespace,
          MetricName: line.metric,
          Dimensions: dimensionList(line.dimensions),
          ...(percentile ? { ExtendedStatistic: line.stat } : { Statistic: line.stat }),
          Period: period,
          EvaluationPeriods: Number(minutes),
          Threshold: Number(threshold),
          ComparisonOperator: operator,
        });
        notice(existing ? `Saved alarm ${name.trim()}` : `Created alarm ${name.trim()}`);
        done();
      }}
    >
      <FormField label="Metric">
        <Select
          selectedOption={metricOptions[metric] ?? null}
          options={metricOptions}
          onChange={({ detail }) => {
            const i = Number(detail.selectedOption.value);
            setMetric(i);
            if (!existing) setName(`${target.prefix}-${slug(target.metrics[i].label)}`);
          }}
        />
      </FormField>
      <FormField label="Threshold" errorText={thresholdOk ? null : "A number."}>
        <div className="inline">
          <Select
            selectedOption={operatorOptions.find((o) => o.value === operator) ?? null}
            options={operatorOptions}
            onChange={({ detail }) => setOperator(String(detail.selectedOption.value))}
            ariaLabel="Comparison"
          />
          <Input value={threshold} onChange={({ detail }) => setThreshold(detail.value)} inputMode="decimal" ariaLabel="Threshold" />
        </div>
      </FormField>
      <FormField label="For" errorText={minutesOk ? null : "A whole number, 1 or more."}>
        <div className="inline">
          <Input value={minutes} onChange={({ detail }) => setMinutes(detail.value)} inputMode="numeric" ariaLabel="Periods" />
          <Box color="text-body-secondary">{period === 60 ? "minutes in a row" : `periods of ${period / 60} minutes in a row`}</Box>
        </div>
      </FormField>
      <FormField label="Alarm name" constraintText="Unique in the account. Its actions are kept; with no SNS here yet, nothing is sent.">
        <Input value={name} onChange={({ detail }) => setName(detail.value)} readOnly={Boolean(existing)} ariaLabel="Alarm name" />
      </FormField>
    </FormModal>
  );
}

/** Asks what to watch and when to alarm, and makes (or, given `existing`, changes) the alarm with PutMetricAlarm. */
export function createAlarm(target: { prefix: string; metrics: Line[] }, done: () => void, existing?: Answer): void {
  openModal((close) => <AlarmForm target={target} done={done} existing={existing} close={close} />);
}

const STATES = [
  { value: "ALARM", label: "In alarm" },
  { value: "OK", label: "OK" },
  { value: "INSUFFICIENT_DATA", label: "Insufficient data" },
];

function SetState({ a, done, close }: { a: Answer; done(): void; close(): void }) {
  const [state, setState] = useState(STATES[0]);
  const [reason, setReason] = useState("Set from the console");
  return (
    <FormModal
      title={`Set the state of ${a.AlarmName}`}
      action="Set state"
      close={close}
      confirm={async () => {
        await cloudwatch("SetAlarmState", { AlarmName: a.AlarmName, StateValue: state.value, StateReason: reason || "Set from the console" });
        notice(`${a.AlarmName} is now ${state.label}`);
        done();
      }}
    >
      <FormField label="State" description="Kept until the alarm is next worked out against its data, as SetAlarmState does.">
        <Select selectedOption={state} options={STATES} onChange={({ detail }) => setState(STATES.find((s) => s.value === detail.selectedOption.value) ?? STATES[0])} />
      </FormField>
      <FormField label="Reason">
        <Input value={reason} onChange={({ detail }) => setReason(detail.value)} />
      </FormField>
    </FormModal>
  );
}

/** One alarm: its state and why, its data against the threshold, and its history. */
function AlarmDetail({ a, reload }: { a: Answer; reload(): void }) {
  const name = String(a.AlarmName);
  const period = Number(a.Period) || 60;
  const span = Math.max(30, Number(a.EvaluationPeriods) * 3) * period;
  const [data, setData] = useState<{ times: number[]; values: (number | null)[][] } | null | undefined>(undefined);
  const [items, setItems] = useState<Answer[]>([]);
  const stamp = String(a.StateUpdatedTimestamp);
  useEffect(() => {
    let live = true;
    void Promise.all([
      readLines([watched(a)], span, period).catch(() => null),
      cloudwatch("DescribeAlarmHistory", { AlarmName: name, MaxRecords: 20 }).catch(() => ({}) as Answer),
    ]).then(([d, past]) => {
      if (!live) return;
      setData(d);
      setItems(past.AlarmHistoryItems ?? []);
    });
    return () => {
      live = false;
    };
    // Read again when the alarm changes.
  }, [name, stamp, span, period]);
  const drawn: Drawn[] = data ? [{ label: String(a.MetricName), color: "#c33d69", values: data.values[0] }] : [];
  return (
    <Container
      header={
        <Header
          actions={
            <SpaceBetween direction="horizontal" size="xs">
              <Button onClick={() => openModal((close) => <SetState a={a} done={reload} close={close} />)}>Set state</Button>
              <Button onClick={() => createAlarm({ prefix: "", metrics: [watched(a)] }, reload, a)}>Edit</Button>
            </SpaceBetween>
          }
        >
          {name}
        </Header>
      }
    >
      <ColumnLayout columns={2} variant="text-grid">
        <SpaceBetween size="s">
          <StateLabel state={String(a.StateValue)} />
          <Box color="text-body-secondary">{String(a.StateReason ?? "")}</Box>
          {data === undefined ? (
            <StatusIndicator type="loading">Loading</StatusIndicator>
          ) : data ? (
            <GraphCard
              title={`${a.MetricName}${a.Dimensions?.length ? ` · ${a.Dimensions.map((d: { Value: string }) => d.Value).join(", ")}` : ""}`}
              about={`${a.Statistic ?? a.ExtendedStatistic} per ${period === 60 ? "minute" : `${period / 60} minutes`}, and the threshold (red)`}
              times={data.times}
              drawn={drawn}
              long={span > 86400}
              threshold={Number(a.Threshold)}
              width={560}
            />
          ) : (
            <Empty title="Couldn't read the metric" />
          )}
        </SpaceBetween>
        <SpaceBetween size="s">
          <Box variant="h3">History</Box>
          <Table
            variant="embedded"
            items={items}
            columnDefinitions={[
              { id: "time", header: "Time", cell: (i) => <span className="mono">{new Date(Number(i.Timestamp) * 1000).toLocaleTimeString()}</span> },
              { id: "type", header: "Type", cell: (i) => i.HistoryItemType },
              { id: "summary", header: "Summary", cell: (i) => i.HistorySummary },
            ]}
            empty={<Box color="text-body-secondary">Nothing yet.</Box>}
          />
        </SpaceBetween>
      </ColumnLayout>
    </Container>
  );
}

/** The Alarms page: `#/s/cloudwatch/alarms`, or `alarms/<name>` with one opened. */
export function AlarmsPage({ opened }: { opened: string }) {
  const [alarms, setAlarms] = useState<Answer[]>([]);
  const [loading, setLoading] = useState(true);
  const [shown, setShown] = useState("");
  const [chosen, setChosen] = useState(opened);
  const [selected, setSelected] = useState<Answer[]>([]);
  const load = useCallback(async () => {
    try {
      const answer = await cloudwatch("DescribeAlarms", { MaxRecords: 100 });
      setAlarms(answer.MetricAlarms ?? []);
    } catch (e) {
      notice((e as Error).message, "bad");
    }
    setLoading(false);
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  // Alarms change on their own: read them again now and then.
  useEvery(10_000, () => void load());
  const remove = () => {
    const names = selected.map((a) => String(a.AlarmName));
    confirmDanger({
      title: names.length === 1 ? `Delete alarm ${names[0]}?` : `Delete ${names.length} alarms?`,
      warning: "The alarms and their history are deleted.",
      typeName: names.length > 1 ? "delete" : undefined,
      action: "Delete",
      run: async () => {
        await cloudwatch("DeleteAlarms", { AlarmNames: names });
        notice(names.length === 1 ? `Deleted alarm ${names[0]}` : `Deleted ${names.length} alarms`);
        if (names.includes(chosen)) setChosen("");
        setSelected([]);
        await load();
      },
    });
  };
  const open = alarms.find((x) => x.AlarmName === chosen);
  return (
    <ContentLayout
      header={<PageHeader title="Alarms" about="Each one watches a metric and changes state when it crosses its threshold." />}
      breadcrumbs={<Crumbs parts={[["CloudWatch", "#/s/cloudwatch"], ["Alarms", null]]} />}
    >
      <SpaceBetween size="l">
        <DataTable<Answer>
          id="cloudwatch.alarms"
          title="Alarms"
          description="Worked out every 10 seconds against the data, the way CloudWatch does."
          items={alarms.filter((a) => !shown || a.StateValue === shown)}
          counter={`(${alarms.length})`}
          loading={loading}
          trackBy={(a) => String(a.AlarmName)}
          select="multi"
          selected={selected}
          onSelect={setSelected}
          columns={[
            { id: "name", header: "Name", cell: (a) => <span className="link-like">{String(a.AlarmName)}</span>, sort: (a) => String(a.AlarmName) },
            { id: "state", header: "State", cell: (a) => <StateLabel state={String(a.StateValue)} />, sort: (a) => String(a.StateValue) },
            {
              id: "metric",
              header: "Metric",
              cell: (a) => <span className="mono">{`${a.Namespace} · ${a.MetricName}${a.Dimensions?.length ? ` · ${dimensionText(dimensionsOf(a.Dimensions))}` : ""}`}</span>,
              sort: (a) => `${a.Namespace} ${a.MetricName}`,
            },
            { id: "condition", header: "Condition", cell: condition },
            { id: "changed", header: "Last change", cell: changed, sort: (a) => Number(a.StateUpdatedTimestamp) },
          ]}
          filterText={(a) => `${a.AlarmName} ${a.Namespace} ${a.MetricName}`}
          filterPlaceholder="Find alarms"
          onOpen={(a) => {
            setChosen(String(a.AlarmName));
            history.replaceState(null, "", `#/s/cloudwatch/alarms/${encodeURIComponent(String(a.AlarmName))}`);
          }}
          actions={
            <>
              <SegmentedControl
                selectedId={shown || "all"}
                onChange={({ detail }) => setShown(detail.selectedId === "all" ? "" : detail.selectedId)}
                label="State"
                options={[{ id: "all", text: "All" }, ...STATES.map((s) => ({ id: s.value, text: s.label }))]}
              />
              <Button disabled={!selected.length} onClick={remove}>
                Delete
              </Button>
              <Button
                variant="primary"
                iconName="add-plus"
                onClick={() => {
                  location.hash = "#/s/cloudwatch/metrics";
                  notice("Choose the metric to watch, then Create alarm");
                }}
              >
                Create alarm
              </Button>
            </>
          }
          empty={
            alarms.length ? (
              <Empty title="No alarms in this state" />
            ) : (
              <Empty
                title="No alarms yet"
                line="An alarm watches a metric and changes state when it crosses a threshold. Choose a metric to watch on the Metrics page, or:"
                command="aws cloudwatch put-metric-alarm --alarm-name … --namespace … --metric-name …"
              />
            )
          }
        />
        {open ? <AlarmDetail key={chosen} a={open} reload={() => void load()} /> : null}
      </SpaceBetween>
    </ContentLayout>
  );
}
