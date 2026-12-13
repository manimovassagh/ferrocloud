// One EC2 instance's page: the summary (state, addresses, type, its
// container and numbers now), then tabs: Details, Networking, Security,
// Connect (into it from this computer), System log (GetConsoleOutput),
// Monitoring (AWS/EC2 graphs and alarms) and Tags.
// Pages: #/s/ec2/instances/<id>/<tab>.

import { type ReactNode, useCallback, useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ColumnLayout from "@cloudscape-design/components/column-layout";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Header from "@cloudscape-design/components/header";
import Link from "@cloudscape-design/components/link";
import SpaceBetween from "@cloudscape-design/components/space-between";
import Tabs from "@cloudscape-design/components/tabs";
import { ec2, field as text } from "./aws";
import { Tags } from "./dynamodb";
import { type Resource, Id, StateLabel, instance, instancePath, listed, nameOf, stateOf, tagParams, tagsOf } from "./ec2";
import { bytes, duration } from "./format";
import { Crumbs, notice } from "./frame";
import { Actions, StateMenu, portsLine } from "./instances";
import { Monitoring } from "./monitoring";
import { useConsole } from "./state";
import { Code, Copyable, DataTable, Empty, Facts, PageHeader, useEvery } from "./ui";

const TABS: [string, string][] = [
  ["details", "Details"],
  ["networking", "Networking"],
  ["security", "Security"],
  ["connect", "Connect"],
  ["console", "System log"],
  ["monitoring", "Monitoring"],
  ["tags", "Tags"],
];

/** A measure now, or "-" when it's not running. */
function measure(i: Resource, key: string): string {
  const v = i.ferrocloud?.stats?.[key];
  if (stateOf(i) !== "running" || v == null) return "-";
  if (key === "cpu") return `${Math.round(Number(v))}%`;
  return bytes(Number(v));
}

function Figure({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <Box variant="awsui-key-label">{label}</Box>
      <div className="big-figure">{value}</div>
    </div>
  );
}

function Summary({ i }: { i: Resource }) {
  const launched = Date.parse(i.launchTime);
  const running = stateOf(i) === "running" && launched > 0 ? `launched ${duration(Date.now() - launched)} ago` : "";
  return (
    <Container header={<Header>Instance summary</Header>}>
      <SpaceBetween size="l">
        <Facts
          columns={4}
          items={[
            ["Instance state", <StateLabel state={stateOf(i)} note={i.ferrocloud?.note ?? i.stateReason?.message} />],
            ["Private IPv4 address", <Copyable text={String(i.privateIpAddress || "-")} />],
            ["Instance type", <span className="mono">{String(i.instanceType)}</span>],
            [
              "Container",
              <>
                <span className="mono">{String(i.ferrocloud?.container ?? "")}</span>
                <Box variant="small" color="text-body-secondary">
                  {running}
                </Box>
              </>,
            ],
          ]}
        />
        <ColumnLayout columns={4} variant="text-grid">
          <Figure label="CPU" value={measure(i, "cpu")} />
          <Figure label="Memory" value={measure(i, "memory")} />
          <Figure label="Network in" value={measure(i, "network_in")} />
          <Figure label="Network out" value={measure(i, "network_out")} />
        </ColumnLayout>
      </SpaceBetween>
    </Container>
  );
}

function Details({ i }: { i: Resource }) {
  const reason = i.stateReason?.message;
  return (
    <Container header={<Header>Details</Header>}>
      <Facts
        columns={3}
        items={[
          ["Instance ID", <Copyable text={String(i.instanceId)} />],
          ["AMI ID", <Id id={i.imageId} />],
          ["Platform", String(i.platformDetails ?? "Linux/UNIX")],
          ["Architecture", String(i.architecture ?? "")],
          ["Key pair assigned at launch", String(i.keyName || "-")],
          ["User", <span className="mono">{String(i.ferrocloud?.user ?? "")}</span>],
          ["Launch time", new Date(i.launchTime).toLocaleString()],
          ["Availability Zone", String(i.placement?.availabilityZone ?? "")],
          ["Region", String(i.region ?? "")],
          ["Root device", `${i.rootDeviceName} (${i.blockDeviceMapping?.[0]?.ebs?.volumeId ?? "-"})`],
          ["Metadata version", i.metadataOptions?.httpTokens === "required" ? "IMDSv2 (required)" : "IMDSv1 and v2"],
          ["State reason", reason ? String(reason) : "-"],
        ]}
      />
    </Container>
  );
}

function Networking({ i }: { i: Resource }) {
  const enis = (i.networkInterfaceSet as Resource[] | undefined) ?? [];
  return (
    <SpaceBetween size="l">
      <Container header={<Header>Networking details</Header>}>
        <Facts
          columns={3}
          items={[
            ["Private IPv4 address", <Copyable text={String(i.privateIpAddress || "-")} />],
            ["Private DNS name", <span className="mono">{String(i.privateDnsName || "-")}</span>],
            ["VPC ID", <Link href="#/s/ec2/vpcs">{String(i.vpcId)}</Link>],
            ["Subnet ID", <Link href="#/s/ec2/subnets">{String(i.subnetId)}</Link>],
            ["Ports on this computer", portsLine(i)],
            ["On the ferrocloud network", <span className="mono">{String(i.instanceId)}</span>],
          ]}
        />
      </Container>
      <DataTable<Resource>
        id="ec2.instance.enis"
        title="Network interfaces"
        items={enis}
        trackBy={(e) => String(e.networkInterfaceId)}
        columns={[
          { id: "id", header: "Interface ID", cell: (e) => <Id id={e.networkInterfaceId} /> },
          { id: "ip", header: "Private IPv4 address", cell: (e) => <Id id={e.privateIpAddress} /> },
          { id: "subnet", header: "Subnet ID", cell: (e) => <Id id={e.subnetId} /> },
          { id: "mac", header: "MAC address", cell: (e) => <Id id={e.macAddress} /> },
        ]}
        empty={<Empty title="No network interfaces" line="A terminated instance has none." />}
      />
    </SpaceBetween>
  );
}

interface Rule {
  group: string;
  egress: boolean;
  protocol: string;
  ports: string;
  peer: string;
}

function Security({ i }: { i: Resource }) {
  const known = useConsole();
  const mine = ((i.groupSet as { groupId: string }[] | undefined) ?? []).map((g) => g.groupId);
  const groups = listed("Security groups", known).filter((g) => mine.includes(g.groupId));
  const [rules, setRules] = useState<Rule[] | null>(null);
  useEffect(() => {
    void (async () => {
      try {
        const params = Object.fromEntries(mine.map((g, n) => [`Filter.1.Value.${n + 1}`, g]));
        const reply = await ec2("DescribeSecurityGroupRules", { "Filter.1.Name": "group-id", ...params }, i.region);
        setRules(
          [...reply.getElementsByTagName("securityGroupRuleSet")[0]?.children ?? []].map((r) => {
            const from = text(r, "fromPort");
            const to = text(r, "toPort");
            const protocol = text(r, "ipProtocol");
            return {
              group: text(r, "groupId"),
              egress: text(r, "isEgress") === "true",
              protocol: protocol === "-1" ? "All" : protocol.toUpperCase(),
              ports: protocol === "-1" || from === "-1" ? "All" : from === to ? from : `${from} - ${to}`,
              peer: text(r, "cidrIpv4") || text(r, "cidrIpv6") || text(r, "prefixListId") || text(r.getElementsByTagName("referencedGroupInfo")[0], "groupId"),
            };
          }),
        );
      } catch (e) {
        setRules([]);
        notice((e as Error).message, "bad");
      }
    })();
  }, [mine.join(",")]);
  const table = (egress: boolean) => (
    <DataTable<Rule>
      id={egress ? "ec2.instance.out" : "ec2.instance.in"}
      title={egress ? "Outbound rules" : "Inbound rules"}
      items={(rules ?? []).filter((r) => r.egress === egress)}
      loading={rules === null}
      trackBy={(r) => `${r.group}${r.protocol}${r.ports}${r.peer}`}
      columns={[
        { id: "group", header: "Security group", cell: (r) => <Id id={r.group} /> },
        { id: "protocol", header: "Protocol", cell: (r) => r.protocol },
        { id: "ports", header: "Port range", cell: (r) => r.ports },
        { id: "peer", header: egress ? "Destination" : "Source", cell: (r) => <span className="mono">{r.peer}</span> },
      ]}
      empty={<Box color="text-body-secondary">No rules</Box>}
    />
  );
  return (
    <SpaceBetween size="l">
      <Container header={<Header>Security details</Header>}>
        <Facts
          columns={2}
          items={[
            ["Security groups", groups.map((g) => `${g.groupId} (${g.groupName})`).join(", ") || mine.join(", ") || "-"],
            ["Owner ID", String(i.networkInterfaceSet?.[0]?.ownerId ?? "000000000000")],
          ]}
        />
      </Container>
      {table(false)}
      {table(true)}
    </SpaceBetween>
  );
}

function Connect({ i }: { i: Resource }) {
  const container = String(i.ferrocloud?.container ?? "");
  const user = String(i.ferrocloud?.user ?? "ec2-user");
  const ports = (i.ferrocloud?.ports as { port: number; hostPort: number }[] | undefined) ?? [];
  return (
    <SpaceBetween size="l">
      <Container header={<Header description="From this computer, a shell in the instance as its user.">Shell</Header>}>
        <SpaceBetween size="m">
          <Code>{`docker exec -it -u ${user} ${container} /bin/sh -l`}</Code>
          <Box color="text-body-secondary">
            As root: <code>docker exec -it {container} /bin/sh</code>. The images don't run an SSH server; with your key pair's public key in the user's <code>authorized_keys</code>, one you install
            (and a TCP 22 rule in its security group) lets you in with <code>ssh</code>.
          </Box>
        </SpaceBetween>
      </Container>
      <Container header={<Header description="A security group's TCP rules from addresses publish these on this computer.">Ports</Header>}>
        {ports.length ? (
          <Facts items={ports.map((p): [string, ReactNode] => [`Port ${p.port}`, <Copyable text={`localhost:${p.hostPort}`} />])} />
        ) : (
          <Box color="text-body-secondary">None published. Add a TCP rule from 0.0.0.0/0 to one of its security groups, then stop and start it.</Box>
        )}
      </Container>
      <Container header={<Header description="Other instances in its VPC, and other containers on the ferrocloud network.">From other machines</Header>}>
        <Facts
          items={[
            ["In its VPC", <Copyable text={String(i.privateIpAddress || "-")} />],
            ["On the ferrocloud network", <Copyable text={String(i.instanceId)} />],
          ]}
        />
      </Container>
    </SpaceBetween>
  );
}

/** What the instance printed: its boot, user data, and what it runs. */
function SystemLog({ i }: { i: Resource }) {
  const [output, setOutput] = useState<string | null>(null);
  const load = useCallback(async () => {
    try {
      const reply = await ec2("GetConsoleOutput", { InstanceId: i.instanceId, Latest: true }, i.region);
      const encoded = text(reply, "output");
      setOutput(encoded ? new TextDecoder().decode(Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0))) : "");
    } catch (e) {
      setOutput("");
      notice((e as Error).message, "bad");
    }
  }, [i.instanceId]);
  useEffect(() => {
    void load();
  }, [load]);
  useEvery(5000, () => void load());
  return (
    <Container
      header={
        <Header
          description="What the instance printed: its boot, its user data's output and exit code, and what it runs in the foreground."
          actions={<Button iconName="refresh" ariaLabel="Refresh" onClick={() => void load()} />}
        >
          System log
        </Header>
      }
    >
      {output === null ? <Box color="text-body-secondary">Loading…</Box> : output ? <Code>{output}</Code> : <Box color="text-body-secondary">Nothing yet.</Box>}
    </Container>
  );
}

function InstanceMonitoring({ id }: { id: string }) {
  const dims = { InstanceId: id };
  const line = (label: string, metric: string, stat = "Average") => ({ label, namespace: "AWS/EC2", metric, dimensions: dims, stat });
  return (
    <Monitoring
      graphs={[
        { title: "CPU utilization", about: "Percent of the instance's vCPUs, average", lines: [line("CPUUtilization", "CPUUtilization")] },
        { title: "Network", about: "Bytes, since it started", lines: [line("In", "NetworkIn", "Maximum"), line("Out", "NetworkOut", "Maximum")] },
        { title: "Disk", about: "Bytes, since it started", lines: [line("Read", "EBSReadBytes", "Maximum"), line("Write", "EBSWriteBytes", "Maximum")] },
      ]}
      alarms={{ prefix: id, metrics: [line("CPUUtilization", "CPUUtilization"), line("NetworkIn", "NetworkIn"), line("NetworkOut", "NetworkOut")], owns: (d) => d.InstanceId === id }}
      note="Measured from the running container, and kept in CloudWatch as AWS/EC2 metrics every minute. Point at a graph to read its values."
    />
  );
}

export function InstancePage({ id, tab }: { id: string; tab: string }) {
  const known = useConsole();
  const i = instance(id, known);
  const title = i && nameOf(i) ? `${id} (${nameOf(i)})` : id;
  const crumbs = (
    <Crumbs
      parts={[
        ["EC2", "#/s/ec2"],
        ["Instances", "#/s/ec2/instances"],
        [id, null],
      ]}
    />
  );
  if (!i)
    return (
      <ContentLayout header={<PageHeader title={id} service="ec2" />} breadcrumbs={crumbs}>
        <Container>
          <Empty title={known.inventory ? "There's no instance by that ID" : "Loading…"} line={known.inventory ? "A terminated instance is listed for an hour." : undefined} />
        </Container>
      </ContentLayout>
    );
  const active = TABS.some(([t]) => t === tab) ? tab : "details";
  const content = (t: string) => {
    if (t !== active) return null;
    if (t === "networking") return <Networking i={i} />;
    if (t === "security") return <Security i={i} />;
    if (t === "connect") return <Connect i={i} />;
    if (t === "console") return <SystemLog i={i} />;
    if (t === "monitoring") return <InstanceMonitoring id={id} />;
    if (t === "tags")
      return (
        <Tags
          list={() => tagsOf(id, i.region)}
          add={async (key, value) => void (await ec2("CreateTags", tagParams(id, key, value), i.region))}
          remove={async (key) => void (await ec2("DeleteTags", tagParams(id, key), i.region))}
        />
      );
    return <Details i={i} />;
  };
  return (
    <ContentLayout
      header={
        <PageHeader
          title={title}
          service="ec2"
          actions={
            <>
              <Button onClick={() => (location.hash = instancePath(id, "connect"))}>Connect</Button>
              <StateMenu chosen={[i]} after={() => undefined} />
              <Actions i={i} />
            </>
          }
        />
      }
      breadcrumbs={crumbs}
    >
      <SpaceBetween size="l">
        <Summary i={i} />
        <Tabs
          activeTabId={active}
          onChange={({ detail }) => (location.hash = instancePath(id, detail.activeTabId))}
          tabs={TABS.map(([t, label]) => ({ id: t, label, href: instancePath(id, t), content: content(t) }))}
        />
      </SpaceBetween>
    </ContentLayout>
  );
}
