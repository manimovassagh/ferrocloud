// CloudWatch's Metrics page: every metric by namespace, found by name or
// dimension; the chosen ones drawn together on one graph, then watched
// with an alarm or added to a dashboard.
//
// #/s/cloudwatch/metrics[/<namespace>].

import { useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Grid from "@cloudscape-design/components/grid";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import Select from "@cloudscape-design/components/select";
import SideNavigation from "@cloudscape-design/components/side-navigation";
import SpaceBetween from "@cloudscape-design/components/space-between";
import { createAlarm } from "./alarms";
import { type Answer, cloudwatch } from "./aws";
import { Crumbs, notice, openModal } from "./frame";
import { COLORS, type Drawn, type Line, Chart, Legend, RANGES, RangePicker, dimensionText, dimensionsOf, listMetrics, readLines } from "./graphs";
import { state } from "./state";
import { DataTable, Empty, FormModal, PageHeader } from "./ui";

const STATS = ["Sum", "Average", "Minimum", "Maximum", "SampleCount", "p50", "p90", "p99"];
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

function linesOf(chosen: Metric[], stat: string): Line[] {
  return chosen.map((m) => ({
    label: `${m.name}${Object.keys(m.dimensions).length ? ` · ${Object.values(m.dimensions).join(", ")}` : ""}`,
    namespace: m.namespace,
    metric: m.name,
    dimensions: m.dimensions,
    stat: stat || natural(m.name),
  }));
}

function AddToDashboard({ shown, period, names, close }: { shown: Line[]; period: number; names: string[]; close(): void }) {
  const NEW = "";
  const [which, setWhich] = useState(names[0] ?? NEW);
  const [fresh, setFresh] = useState(names.length ? "" : "my-dashboard");
  const [title, setTitle] = useState(shown.length === 1 ? shown[0].label : `${shown[0].metric} and ${shown.length - 1} more`);
  const options = [...names.map((n) => ({ value: n, label: n })), { value: NEW, label: "A new dashboard…" }];
  return (
    <FormModal
      title="Add to dashboard"
      action="Add"
      close={close}
      confirm={async () => {
        const name = which || fresh.trim();
        if (!name) throw new Error("Give the new dashboard a name.");
        let body: Answer = { widgets: [] };
        if (which) body = JSON.parse((await cloudwatch("GetDashboard", { DashboardName: name })).DashboardBody ?? "{}");
        body.widgets = body.widgets ?? [];
        const y = body.widgets.reduce((m: number, w: Answer) => Math.max(m, Number(w.y ?? 0) + Number(w.height ?? 6)), 0);
        body.widgets.push({
          type: "metric",
          x: (body.widgets.length % 3) * 8,
          y,
          width: 8,
          height: 6,
          properties: {
            title: title || shown[0].label,
            region: state.health?.region ?? "us-east-1",
            period,
            stat: shown[0].stat,
            metrics: shown.map((l) => [l.namespace, l.metric, ...Object.entries(l.dimensions).flat(), ...(l.stat !== shown[0].stat ? [{ stat: l.stat }] : [])]),
          },
        });
        await cloudwatch("PutDashboard", { DashboardName: name, DashboardBody: JSON.stringify(body) });
        notice(`Added to dashboard ${name}`);
        location.hash = `#/s/cloudwatch/dashboards/${encodeURIComponent(name)}`;
      }}
    >
      <FormField label="Dashboard">
        <Select selectedOption={options.find((o) => o.value === which) ?? null} options={options} onChange={({ detail }) => setWhich(String(detail.selectedOption.value))} />
      </FormField>
      {which === NEW ? (
        <FormField label="New dashboard's name">
          <Input value={fresh} onChange={({ detail }) => setFresh(detail.value)} />
        </FormField>
      ) : null}
      <FormField label="Graph's title">
        <Input value={title} onChange={({ detail }) => setTitle(detail.value)} />
      </FormField>
    </FormModal>
  );
}

export function MetricsPage({ opened }: { opened: string }) {
  const [all, setAll] = useState<Metric[]>([]);
  const [loading, setLoading] = useState(true);
  const [namespace, setNamespace] = useState(opened);
  const [chosen, setChosen] = useState<Metric[]>([]);
  const [stat, setStat] = useState("");
  const [range, setRange] = useState(0);
  const [tick, setTick] = useState(0);
  const [graph, setGraph] = useState<{ times: number[]; drawn: Drawn[] } | null>(null);
  const [problem, setProblem] = useState("");
  const [, span, period] = RANGES[range];

  useEffect(() => {
    void (async () => {
      try {
        const found = await listMetrics({});
        setAll(
          found
            .map((m) => {
              const dimensions = dimensionsOf(m.Dimensions);
              return { key: `${m.Namespace}|${m.MetricName}|${dimensionText(dimensions)}`, namespace: String(m.Namespace), name: String(m.MetricName), dimensions };
            })
            .sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key)),
        );
      } catch (e) {
        notice((e as Error).message, "bad");
      }
      setLoading(false);
    })();
  }, []);

  const shown = linesOf(chosen, stat);
  const key = JSON.stringify(shown);
  const draw = useCallback(async () => {
    if (!shown.length) {
      setGraph(null);
      return;
    }
    try {
      const { times, values } = await readLines(shown, span, period);
      setGraph({ times, drawn: shown.map((l, i) => ({ label: `${l.label} (${l.stat})`, color: COLORS[i % COLORS.length], values: values[i] })) });
      setProblem("");
    } catch (e) {
      setProblem((e as Error).message);
    }
    // The lines are compared by what they draw.
  }, [key, span, period, tick]);
  useEffect(() => {
    void draw();
  }, [draw]);

  const counts = new Map<string, number>();
  for (const m of all) counts.set(m.namespace, (counts.get(m.namespace) ?? 0) + 1);
  const spaces = [...counts.keys()].sort((a, b) => (a === "ferrocloud" ? -1 : b === "ferrocloud" ? 1 : a.localeCompare(b)));
  const space = spaces.includes(namespace) ? namespace : (spaces[0] ?? "");
  const inSpace = all.filter((m) => m.namespace === space);

  const alarm = () => {
    const first = chosen[0];
    const prefix = first ? (Object.values(first.dimensions).pop() ?? first.namespace).toLowerCase().replace(/[^a-z0-9]+/g, "-") : "alarm";
    createAlarm({ prefix, metrics: shown }, () => (location.hash = "#/s/cloudwatch/alarms"));
  };
  const addToDashboard = async () => {
    let names: string[] = [];
    try {
      names = ((await cloudwatch("ListDashboards", {})).DashboardEntries ?? []).map((d: Answer) => String(d.DashboardName));
    } catch {
      names = [];
    }
    openModal((close) => <AddToDashboard shown={shown} period={period} names={names} close={close} />);
  };
  const statOptions = [{ value: "", label: "Statistic: each its own" }, ...STATS.map((s) => ({ value: s, label: s }))];

  return (
    <ContentLayout
      header={
        <PageHeader
          title="Metrics"
          about={
            <>
              Every metric ferrocloud keeps: its own, the services', and what your code puts with <code>put-metric-data</code>.
            </>
          }
          actions={
            <>
              <Button iconName="add-plus" disabled={!shown.length} onClick={() => void addToDashboard()}>
                Add to dashboard
              </Button>
              <Button iconName="notification" disabled={!shown.length} onClick={alarm}>
                Create alarm
              </Button>
            </>
          }
        />
      }
      breadcrumbs={<Crumbs parts={[["CloudWatch", "#/s/cloudwatch"], ["Metrics", null]]} />}
    >
      <SpaceBetween size="l">
        <Container
          header={
            <Header
              actions={
                <SpaceBetween direction="horizontal" size="xs">
                  <Select selectedOption={statOptions.find((o) => o.value === stat) ?? null} options={statOptions} onChange={({ detail }) => setStat(String(detail.selectedOption.value))} ariaLabel="Statistic" />
                  <RangePicker value={range} onChange={setRange} />
                  <Button iconName="refresh" ariaLabel="Refresh" onClick={() => setTick(tick + 1)} />
                </SpaceBetween>
              }
            >
              Graph
            </Header>
          }
        >
          {problem ? (
            <Empty title="Couldn't read the metrics" line={problem} />
          ) : graph ? (
            <div className="metric-plot">
              <Chart times={graph.times} lines={graph.drawn} long={span > 86400} width={1000} height={260} />
              <Legend lines={graph.drawn} />
            </div>
          ) : (
            <Empty title="Choose metrics to graph" line="Tick one or more in the list below: they're drawn here together." />
          )}
        </Container>
        <Grid gridDefinition={[{ colspan: { default: 12, m: 3 } }, { colspan: { default: 12, m: 9 } }]}>
          <Container header={<Header>Namespaces</Header>}>
            {spaces.length ? (
              <SideNavigation
                activeHref={`#${space}`}
                items={spaces.map((n) => ({ type: "link", text: n, href: `#${n}`, info: <span className="count">{counts.get(n)}</span> }))}
                onFollow={(e) => {
                  e.preventDefault();
                  const n = e.detail.href.slice(1);
                  setNamespace(n);
                  history.replaceState(null, "", `#/s/cloudwatch/metrics/${encodeURIComponent(n)}`);
                }}
              />
            ) : (
              <Box color="text-body-secondary">{loading ? "Loading…" : "None yet."}</Box>
            )}
          </Container>
          <DataTable<Metric>
            key={space}
            id="cloudwatch.metrics"
            wrapLines
            title={space || "Metrics"}
            counter={`(${inSpace.length})`}
            items={inSpace}
            loading={loading}
            trackBy={(m) => m.key}
            select="multi"
            selected={chosen}
            onSelect={(items) => {
              // The graph follows the ticks, in the order they were ticked.
              const keys = items.map((m) => m.key);
              const next = [...chosen.filter((m) => keys.includes(m.key)), ...items.filter((m) => !chosen.some((c) => c.key === m.key))];
              if (next.length > MOST) notice(`The graph shows the first ${MOST} chosen`);
              setChosen(next.slice(0, MOST));
            }}
            onOpen={(m) => setChosen(chosen.some((c) => c.key === m.key) ? chosen.filter((c) => c.key !== m.key) : [...chosen, m].slice(0, MOST))}
            columns={[
              { id: "metric", header: "Metric", cell: (m) => m.name, sort: (m) => m.name },
              { id: "dimensions", header: "Dimensions", cell: (m) => <span className="mono">{dimensionText(m.dimensions) || "-"}</span>, sort: (m) => dimensionText(m.dimensions) },
            ]}
            filterText={(m) => `${m.name} ${dimensionText(m.dimensions)}`}
            filterPlaceholder="Find by name or dimension"
            empty={
              all.length ? (
                <Empty title="No metrics here" />
              ) : (
                <Empty
                  title="No metrics yet"
                  line="Every request to ferrocloud makes some; your code can put its own:"
                  command="aws cloudwatch put-metric-data --namespace MyApp --metric-name Signups --value 1"
                />
              )
            }
          />
        </Grid>
      </SpaceBetween>
    </ContentLayout>
  );
}
