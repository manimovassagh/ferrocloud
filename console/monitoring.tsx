// A resource's Monitoring tab: graphs of its CloudWatch metrics over a
// chosen time, and the alarms on them, which can be made and deleted
// here. Any service's page can use it: a DynamoDB table and an RDS
// database today.

import { useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import Container from "@cloudscape-design/components/container";
import Header from "@cloudscape-design/components/header";
import SpaceBetween from "@cloudscape-design/components/space-between";
import { StateLabel, changed, condition, createAlarm } from "./alarms";
import { type Answer, cloudwatch } from "./aws";
import { notice, openDrawer } from "./frame";
import { type Dimensions, type Drawn, type Graph, type Line, GraphCard, RANGES, RangePicker, read } from "./graphs";
import { DataTable, Empty, Facts, confirmDanger, useEvery } from "./ui";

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

/** Graphs are read again this often, in milliseconds. */
const FRESH_MS = 15_000;

/** A grid of graphs over a time range, read again now and then. */
export function Graphs({ graphs, range }: { graphs: Graph[]; range: number }) {
  const [data, setData] = useState<{ times: number[]; drawn: Drawn[][] } | null>(null);
  const [problem, setProblem] = useState("");
  const [, span, period] = RANGES[range];
  const key = JSON.stringify(graphs);
  const load = useCallback(async () => {
    try {
      setData(await read(graphs, span, period));
      setProblem("");
    } catch (e) {
      setProblem((e as Error).message);
    }
    // The graphs are compared by what they draw.
  }, [key, span, period]);
  useEffect(() => {
    void load();
  }, [load]);
  useEvery(FRESH_MS, () => void load());
  if (problem) return <Empty title="Couldn't read the metrics" line={problem} />;
  return (
    <div className="graphs">
      {graphs.map((graph, g) => (
        <GraphCard
          key={graph.title}
          title={graph.title}
          about={`${graph.about}${period >= 300 ? `, per ${period / 60} minutes` : ""}`}
          times={data?.times ?? []}
          drawn={data?.drawn[g] ?? []}
          long={span > 86400}
        />
      ))}
    </div>
  );
}

function openAlarm(a: Answer, reload: () => void): void {
  const name = String(a.AlarmName);
  openDrawer(
    name,
    <SpaceBetween size="m">
      <StateLabel state={String(a.StateValue)} />
      <Box>{String(a.StateReason ?? "")}</Box>
      <Facts
        items={[
          ["Metric", `${a.Namespace} ${a.MetricName}`],
          ["Condition", condition(a)],
          ["Updated", changed(a)],
        ]}
      />
      <SpaceBetween direction="horizontal" size="xs">
        <Button iconName="external" onClick={() => (location.hash = `#/s/cloudwatch/alarms/${encodeURIComponent(name)}`)}>
          Open in CloudWatch
        </Button>
        <Button
          iconName="remove"
          onClick={() =>
            confirmDanger({
              title: `Delete alarm ${name}?`,
              warning: "The alarm and its history are deleted.",
              action: "Delete",
              run: async () => {
                await cloudwatch("DeleteAlarms", { AlarmNames: [name] });
                notice(`Deleted alarm ${name}`);
                reload();
              },
            })
          }
        >
          Delete alarm
        </Button>
      </SpaceBetween>
    </SpaceBetween>,
  );
}

/** The Monitoring tab: graphs, a time range, and the alarms. */
export function Monitoring({
  graphs,
  alarms: target,
  note = "Every request is counted as it happens. Point at a graph to read its values.",
}: {
  graphs: Graph[];
  alarms: AlarmTarget;
  note?: string;
}) {
  const [range, setRange] = useState(0);
  const [tick, setTick] = useState(0);
  const [alarms, setAlarms] = useState<Answer[]>([]);
  const loadAlarms = useCallback(async () => {
    try {
      const answer = await cloudwatch("DescribeAlarms", { MaxRecords: 100 });
      setAlarms((answer.MetricAlarms ?? []).filter((a: Answer) => target.owns(Object.fromEntries(((a.Dimensions as { Name: string; Value: string }[]) ?? []).map((d) => [d.Name, d.Value])))));
    } catch {
      setAlarms([]);
    }
    // The target is the same while the page shows one resource.
  }, [target.prefix]);
  useEffect(() => {
    void loadAlarms();
  }, [loadAlarms]);
  useEvery(FRESH_MS, () => void loadAlarms());
  return (
    <SpaceBetween size="l">
      <Container
        header={
          <Header
            info={<Box variant="small" color="text-status-info">From CloudWatch</Box>}
            description={note}
            actions={
              <SpaceBetween direction="horizontal" size="xs">
                <RangePicker value={range} onChange={setRange} />
                <Button
                  iconName="refresh"
                  onClick={() => {
                    setTick(tick + 1);
                    void loadAlarms();
                  }}
                >
                  Refresh
                </Button>
              </SpaceBetween>
            }
          >
            Monitoring
          </Header>
        }
      >
        <Graphs key={tick} graphs={graphs} range={range} />
      </Container>
      <DataTable<Answer>
        id="monitoring.alarms"
        title="Alarms"
        items={alarms}
        trackBy={(a) => String(a.AlarmName)}
        columns={[
          { id: "name", header: "Name", cell: (a) => <span className="link-like">{String(a.AlarmName)}</span>, sort: (a) => String(a.AlarmName) },
          { id: "state", header: "State", cell: (a) => <StateLabel state={String(a.StateValue)} />, sort: (a) => String(a.StateValue) },
          { id: "metric", header: "Metric", cell: (a) => String(a.MetricName ?? "metric math") },
          { id: "condition", header: "Condition", cell: condition },
          { id: "changed", header: "Last change", cell: changed, sort: (a) => Number(a.StateUpdatedTimestamp) },
        ]}
        onOpen={(a) => openAlarm(a, () => void loadAlarms())}
        actions={
          <Button iconName="notification" onClick={() => createAlarm(target, () => void loadAlarms())}>
            Create alarm
          </Button>
        }
        empty={<Empty title="No alarms" line="An alarm watches a metric and changes state when it crosses a threshold." />}
      />
    </SpaceBetween>
  );
}
