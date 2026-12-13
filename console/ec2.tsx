// EC2's own pages: its side navigation (with the VPC pages under Network
// and security), the Dashboard, AMIs, Key pairs and Security groups, and
// what the other EC2 pages share: reading what's there from the
// inventory, names from tags, the state of an instance. Instances are in
// instances.tsx, one instance's page in instance.tsx, VPCs and the rest
// of the network in vpc.tsx.
//
// Pages: #/s/ec2 (Dashboard), instances[/+launch | /<id>/<tab>], amis,
// key-pairs, security-groups, vpcs, subnets, route-tables,
// internet-gateways.

import { useEffect, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator, { type StatusIndicatorProps } from "@cloudscape-design/components/status-indicator";
import Textarea from "@cloudscape-design/components/textarea";
import { type Answer, type Params, ec2, field as text, items } from "./aws";
import { Crumbs, closeDrawer, notice, openDrawer, openModal } from "./frame";
import { InstancePage } from "./instance";
import { InstancesPage, LaunchPage } from "./instances";
import { service, state, useConsole } from "./state";
import type { Browser } from "./types";
import { Code, DataTable, Empty, Facts, FormModal, PageHeader, confirmDanger } from "./ui";
import { GatewaysPage, RouteTablesPage, SubnetsPage, VpcsPage } from "./vpc";

/** A resource as the inventory has it: EC2's own fields, and `region`. */
export type Resource = Answer;

/** The resources of one of EC2's listings, from the inventory. */
export function listed(title: string, known = state): Resource[] {
  return service("ec2", known)?.listings.find((l) => l.title === title)?.items.map((i) => i.detail) ?? [];
}

export const instances = (known = state) => listed("Instances", known);
export const instance = (id: string, known = state) => instances(known).find((i) => i.instanceId === id);

/** A resource's Name tag, or "". */
export function nameOf(r: Resource | undefined): string {
  return ((r?.tagSet as { key: string; value: string }[] | undefined) ?? []).find((t) => t.key === "Name")?.value ?? "";
}

/** A resource's tags as `Tags` lists them, from DescribeTags. */
export async function tagsOf(id: string, region?: string): Promise<{ Key: string; Value: string }[]> {
  const reply = await ec2("DescribeTags", { "Filter.1.Name": "resource-id", "Filter.1.Value.1": id }, region);
  return items(reply, "tagSet").map((t) => ({ Key: text(t, "key"), Value: text(t, "value") }));
}

/** CreateTags' and DeleteTags' parameters for one tag. */
export const tagParams = (id: string, key: string, value?: string): Params => ({ "ResourceId.1": id, "Tag.1.Key": key, "Tag.1.Value": value });

export const instancePath = (id: string, tab = "details") => `#/s/ec2/instances/${encodeURIComponent(id)}/${tab}`;

export const stateOf = (i: Resource): string => String(i.instanceState?.name ?? "");

/** An instance's state as the console shows it: Running, Stopping… */
export function StateLabel({ state: s, note }: { state: string; note?: string }) {
  const type: StatusIndicatorProps.Type = s === "running" ? "success" : s === "stopped" ? "stopped" : s === "terminated" ? "stopped" : "in-progress";
  return (
    <span title={note || undefined}>
      <StatusIndicator type={type}>{s ? s[0].toUpperCase() + s.slice(1).replace(/-/g, " ") : ""}</StatusIndicator>
    </span>
  );
}

/** A monospaced ID, as the console shows one. */
export const Id = ({ id }: { id: unknown }) => <span className="mono">{String(id ?? "-")}</span>;

/** Runs an action, and says how it went. */
export async function act(run: () => Promise<unknown>, done: string): Promise<boolean> {
  try {
    await run();
    notice(done);
    return true;
  } catch (e) {
    notice((e as Error).message, "bad");
    return false;
  }
}

// --- Dashboard -------------------------------------------------------------

function Dashboard() {
  const known = useConsole();
  const all = instances(known);
  const by = (s: string) => all.filter((i) => stateOf(i) === s).length;
  const figures: [string, string, number][] = [
    ["#/s/ec2/instances", "Instances (running)", by("running")],
    ["#/s/ec2/instances", "Instances (stopped)", by("stopped")],
    ["#/s/ec2/key-pairs", "Key pairs", listed("Key pairs", known).length],
    ["#/s/ec2/security-groups", "Security groups", listed("Security groups", known).length],
    ["#/s/ec2/vpcs", "VPCs", listed("VPCs", known).length],
    ["#/s/ec2/subnets", "Subnets", listed("Subnets", known).length],
  ];
  return (
    <ContentLayout
      header={
        <PageHeader
          title="Dashboard"
          service="ec2"
          about="Linux instances, each a container on this computer at its private address in its VPC, behind EC2's API."
          actions={
            <Button variant="primary" iconName="add-plus" onClick={() => (location.hash = "#/s/ec2/instances/+launch")}>
              Launch instance
            </Button>
          }
        />
      }
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Dashboard", null]]} />}
    >
      <SpaceBetween size="l">
        <Container header={<Header>Resources</Header>}>
          <div className="figures-row six">
            {figures.map(([href, label, n]) => (
              <a key={label} className="figure" href={href}>
                <span>{label}</span>
                <strong>{n}</strong>
              </a>
            ))}
          </div>
        </Container>
        <Container header={<Header>Good to know</Header>}>
          <ul className="notes">
            <li>
              ferrocloud starts each instance through the container engine (Docker, Podman…). In a container, mount its socket: <code>-v /var/run/docker.sock:/var/run/docker.sock</code>.
            </li>
            <li>
              Each VPC is a network of its own, with the VPC's range when the engine can give it. Instances in a VPC reach each other at their private addresses, and other containers on the <code>ferrocloud</code> network by their instance ID.
            </li>
            <li>A security group's TCP rules from addresses publish those ports on this computer. Other rules, routes and network ACLs are kept, not enforced.</li>
            <li>An image is the operating system's official container image: no kernel of its own, no systemd. User data runs once, at the first boot.</li>
          </ul>
        </Container>
      </SpaceBetween>
    </ContentLayout>
  );
}

// --- AMIs ------------------------------------------------------------------

export interface Image {
  id: string;
  name: string;
  about: string;
  architecture: string;
  owner: string;
  platform: string;
}

/** The AMIs there are, from DescribeImages. */
export async function images(): Promise<Image[]> {
  const reply = await ec2("DescribeImages", { "Owner.1": "amazon", "Owner.2": "099720109477", "Owner.3": "136693071363" });
  return items(reply, "imagesSet").map((i) => ({
    id: text(i, "imageId"),
    name: text(i, "name"),
    about: text(i, "description"),
    architecture: text(i, "architecture"),
    owner: text(i, "imageOwnerAlias") || text(i, "ownerId"),
    platform: text(i, "platformDetails"),
  }));
}

function AmisPage() {
  const [all, setAll] = useState<Image[] | null>(null);
  useEffect(() => {
    images()
      .then(setAll)
      .catch((e: Error) => {
        setAll([]);
        notice(e.message, "bad");
      });
  }, []);
  return (
    <ContentLayout
      header={<PageHeader title="AMIs" service="ec2" about="The images instances start from: each is an operating system's official container image." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["AMIs", null]]} />}
    >
      <DataTable<Image>
        id="ec2.amis"
        title="Public images"
        items={all ?? []}
        loading={all === null}
        trackBy={(i) => i.id}
        filterText={(i) => `${i.id} ${i.name} ${i.about} ${i.architecture}`}
        filterPlaceholder="Find AMIs"
        columns={[
          { id: "name", header: "Name", cell: (i) => i.about, sort: (i) => i.about },
          { id: "id", header: "AMI ID", cell: (i) => <Id id={i.id} />, sort: (i) => i.id },
          { id: "image", header: "AMI name", cell: (i) => <span className="mono">{i.name}</span>, hidden: true },
          { id: "arch", header: "Architecture", cell: (i) => i.architecture, sort: (i) => i.architecture },
          { id: "owner", header: "Owner", cell: (i) => i.owner, sort: (i) => i.owner },
        ]}
        actions={
          <Button variant="primary" onClick={() => (location.hash = "#/s/ec2/instances/+launch")}>
            Launch instance from AMI
          </Button>
        }
        empty={<Empty title="No images" />}
      />
    </ContentLayout>
  );
}

// --- Key pairs -------------------------------------------------------------

function ImportKey({ close }: { close(): void }) {
  const [name, setName] = useState("");
  const [key, setKey] = useState("");
  return (
    <FormModal
      title="Import key pair"
      action="Import key pair"
      close={close}
      disabled={!name.trim() || !key.trim()}
      confirm={async () => {
        // EC2 takes the key's text in base64.
        const material = btoa(String.fromCharCode(...new TextEncoder().encode(key.trim())));
        await ec2("ImportKeyPair", { KeyName: name.trim(), PublicKeyMaterial: material });
        notice(`Imported key pair ${name.trim()}`);
      }}
    >
      <Box color="text-body-secondary">
        Make one with <code>ssh-keygen -t ed25519</code>, and paste its public key (the <code>.pub</code> file). An instance launched with it lets its user in with the private key.
      </Box>
      <FormField label="Name">
        <Input value={name} placeholder="my-laptop" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="Public key" constraintText="ssh-ed25519 or ssh-rsa, in OpenSSH's format.">
        <Textarea value={key} rows={4} placeholder="ssh-ed25519 AAAA… you@computer" onChange={({ detail }) => setKey(detail.value)} />
      </FormField>
    </FormModal>
  );
}

export const importKey = () => openModal((close) => <ImportKey close={close} />);

function KeyPairsPage() {
  const known = useConsole();
  const all = listed("Key pairs", known);
  const [chosen, setChosen] = useState<string[]>([]);
  const names = all.filter((k) => chosen.includes(k.keyName)).map((k) => String(k.keyName));
  const removeChosen = () =>
    confirmDanger({
      title: names.length === 1 ? `Delete key pair ${names[0]}?` : `Delete ${names.length} key pairs?`,
      warning: "Instances launched with them keep the key they were given.",
      typeName: names.length === 1 ? names[0] : "delete",
      action: "Delete",
      run: async () => {
        for (const n of names) await ec2("DeleteKeyPair", { KeyName: n });
        notice(names.length === 1 ? `Deleted key pair ${names[0]}` : `Deleted ${names.length} key pairs`);
        setChosen([]);
      },
    });
  return (
    <ContentLayout
      header={<PageHeader title="Key pairs" service="ec2" about="Public keys an instance's user lets in. Make the key with ssh-keygen, and import its public half." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Key pairs", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.key-pairs"
        title="Key pairs"
        items={all}
        loading={!known.inventory}
        trackBy={(k) => String(k.keyName)}
        select="multi"
        selected={all.filter((k) => chosen.includes(k.keyName))}
        onSelect={(x) => setChosen(x.map((k) => String(k.keyName)))}
        filterText={(k) => `${k.keyName} ${k.keyPairId}`}
        filterPlaceholder="Find key pairs"
        columns={[
          { id: "name", header: "Name", cell: (k) => String(k.keyName), sort: (k) => String(k.keyName) },
          { id: "type", header: "Type", cell: (k) => String(k.keyType ?? "") },
          { id: "id", header: "ID", cell: (k) => <Id id={k.keyPairId} /> },
          { id: "fingerprint", header: "Fingerprint", cell: (k) => <span className="mono">{String(k.keyFingerprint ?? "")}</span> },
          { id: "region", header: "Region", cell: (k) => String(k.region ?? ""), hidden: true },
        ]}
        actions={
          <>
            <Button disabled={!names.length} onClick={removeChosen}>
              Delete
            </Button>
            <Button variant="primary" onClick={importKey}>
              Import key pair
            </Button>
          </>
        }
        empty={
          <Empty
            title="No key pairs"
            line="ferrocloud doesn't make keys: make one with ssh-keygen and import its public key."
            command="aws ec2 import-key-pair --key-name me --public-key-material fileb://~/.ssh/id_ed25519.pub"
          />
        }
      />
    </ContentLayout>
  );
}

// --- Security groups -------------------------------------------------------

interface Rule {
  id: string;
  egress: boolean;
  protocol: string;
  from: number;
  to: number;
  peer: string;
  about: string;
}

/** A rule's ports as the console shows them. */
export function portsText(r: { protocol: string; from: number; to: number }): string {
  if (r.protocol === "-1") return "All";
  if (r.from === r.to) return String(r.from);
  return r.from === -1 ? "All" : `${r.from} - ${r.to}`;
}

export const protocolText = (p: string) => ({ "-1": "All", tcp: "TCP", udp: "UDP", icmp: "ICMP", "6": "TCP", "17": "UDP", "1": "ICMP" })[p] ?? p;

async function rulesOf(group: Resource): Promise<Rule[]> {
  const reply = await ec2("DescribeSecurityGroupRules", { "Filter.1.Name": "group-id", "Filter.1.Value.1": group.groupId }, group.region);
  return items(reply, "securityGroupRuleSet").map((r) => ({
    id: text(r, "securityGroupRuleId"),
    egress: text(r, "isEgress") === "true",
    protocol: text(r, "ipProtocol"),
    from: Number(text(r, "fromPort") || -1),
    to: Number(text(r, "toPort") || -1),
    peer: text(r, "cidrIpv4") || text(r, "cidrIpv6") || text(r, "prefixListId") || text(r.getElementsByTagName("referencedGroupInfo")[0], "groupId"),
    about: text(r, "description"),
  }));
}

const PROTOCOLS = [
  { value: "tcp", label: "TCP" },
  { value: "udp", label: "UDP" },
  { value: "icmp", label: "ICMP" },
  { value: "-1", label: "All traffic" },
];

function AddRule({ group, egress, close, done }: { group: Resource; egress: boolean; close(): void; done(): void }) {
  const [protocol, setProtocol] = useState("tcp");
  const [ports, setPorts] = useState("22");
  const [peer, setPeer] = useState("0.0.0.0/0");
  const [about, setAbout] = useState("");
  const all = protocol === "-1";
  return (
    <FormModal
      title={egress ? "Add outbound rule" : "Add inbound rule"}
      action="Add rule"
      close={close}
      confirm={async () => {
        const [from, to] = all ? ["-1", "-1"] : ports.includes("-") ? ports.split("-").map((p) => p.trim()) : [ports.trim(), ports.trim()];
        const toGroup = peer.trim().startsWith("sg-");
        await ec2(
          egress ? "AuthorizeSecurityGroupEgress" : "AuthorizeSecurityGroupIngress",
          {
            GroupId: group.groupId,
            "IpPermissions.1.IpProtocol": protocol,
            "IpPermissions.1.FromPort": from,
            "IpPermissions.1.ToPort": to,
            ...(toGroup
              ? { "IpPermissions.1.Groups.1.GroupId": peer.trim(), "IpPermissions.1.Groups.1.Description": about }
              : peer.includes(":")
                ? { "IpPermissions.1.Ipv6Ranges.1.CidrIpv6": peer.trim(), "IpPermissions.1.Ipv6Ranges.1.Description": about }
                : { "IpPermissions.1.IpRanges.1.CidrIp": peer.trim(), "IpPermissions.1.IpRanges.1.Description": about }),
          },
          group.region,
        );
        notice(`Added a rule to ${group.groupName}`);
        done();
      }}
    >
      {egress ? null : <Box color="text-body-secondary">A TCP rule from addresses publishes its ports on this computer for instances launched with this group.</Box>}
      <FormField label="Protocol">
        <Select selectedOption={PROTOCOLS.find((p) => p.value === protocol) ?? null} options={PROTOCOLS} onChange={({ detail }) => setProtocol(String(detail.selectedOption.value))} />
      </FormField>
      {all ? null : (
        <FormField label="Port range" constraintText="One port, or a range: 8000-8080. For ICMP, -1.">
          <Input value={ports} onChange={({ detail }) => setPorts(detail.value)} />
        </FormField>
      )}
      <FormField label={egress ? "Destination" : "Source"} constraintText="An IPv4 or IPv6 range, or a security group ID.">
        <Input value={peer} onChange={({ detail }) => setPeer(detail.value)} />
      </FormField>
      <FormField label="Description" description="Optional">
        <Input value={about} onChange={({ detail }) => setAbout(detail.value)} />
      </FormField>
    </FormModal>
  );
}

/** A security group in the drawer: its rules, adding and removing them, and deleting it. */
function GroupPanel({ group }: { group: Resource }) {
  const [rules, setRules] = useState<Rule[] | null>(null);
  const load = () =>
    rulesOf(group)
      .then(setRules)
      .catch((e: Error) => {
        setRules([]);
        notice(e.message, "bad");
      });
  useEffect(() => {
    void load();
  }, [group.groupId]);
  const table = (egress: boolean) => (
    <DataTable<Rule>
      id={egress ? "ec2.rules.out" : "ec2.rules.in"}
      title={egress ? "Outbound rules" : "Inbound rules"}
      variant="embedded"
      items={(rules ?? []).filter((r) => r.egress === egress)}
      loading={rules === null}
      trackBy={(r) => r.id}
      columns={[
        { id: "protocol", header: "Protocol", cell: (r) => protocolText(r.protocol) },
        { id: "ports", header: "Ports", cell: portsText },
        { id: "peer", header: egress ? "Destination" : "Source", cell: (r) => <span className="mono">{r.peer}</span> },
        {
          id: "remove",
          header: "",
          cell: (r) => (
            <Button
              variant="inline-icon"
              iconName="remove"
              ariaLabel={`Remove ${r.id}`}
              onClick={() =>
                void act(
                  () => ec2(egress ? "RevokeSecurityGroupEgress" : "RevokeSecurityGroupIngress", { GroupId: group.groupId, "SecurityGroupRuleId.1": r.id }, group.region),
                  `Removed rule ${r.id}`,
                ).then(load)
              }
            />
          ),
        },
      ]}
      actions={
        <Button onClick={() => openModal((close) => <AddRule group={group} egress={egress} close={close} done={() => void load()} />)}>
          Add rule
        </Button>
      }
      empty={<Box color="text-body-secondary">No rules</Box>}
    />
  );
  return (
    <SpaceBetween size="l">
      <Facts
        items={[
          ["Group ID", <Id id={group.groupId} />],
          ["VPC", <Id id={group.vpcId} />],
          ["Description", String(group.groupDescription ?? "")],
        ]}
      />
      {table(false)}
      {table(true)}
      <Button
        iconName="remove"
        disabled={group.groupName === "default"}
        onClick={() =>
          confirmDanger({
            title: `Delete security group ${group.groupName}?`,
            warning: "It can't be deleted while an instance or another group's rule uses it.",
            typeName: String(group.groupName),
            action: "Delete",
            run: async () => {
              await ec2("DeleteSecurityGroup", { GroupId: group.groupId }, group.region);
              notice(`Deleted security group ${group.groupName}`);
              closeDrawer();
            },
          })
        }
      >
        Delete security group
      </Button>
    </SpaceBetween>
  );
}

/** Asks for a new security group's name, description and VPC. */
function NewGroup({ close }: { close(): void }) {
  const vpcs = listed("VPCs").filter((v) => v.region === (state.health?.region ?? "us-east-1"));
  const [name, setName] = useState("");
  const [about, setAbout] = useState("");
  const [vpc, setVpc] = useState(String(vpcs.find((v) => v.isDefault)?.vpcId ?? vpcs[0]?.vpcId ?? ""));
  const options = vpcs.map((v) => ({ value: String(v.vpcId), label: `${v.vpcId}${nameOf(v) ? ` (${nameOf(v)})` : v.isDefault ? " (default)" : ""}` }));
  return (
    <FormModal
      title="Create security group"
      action="Create security group"
      close={close}
      disabled={!name.trim() || !about.trim()}
      confirm={async () => {
        const reply = await ec2("CreateSecurityGroup", { GroupName: name.trim(), GroupDescription: about.trim(), VpcId: vpc });
        notice(`Created security group ${name.trim()} (${text(reply, "groupId")}). Add its rules from its panel.`);
      }}
    >
      <FormField label="Name">
        <Input value={name} placeholder="web" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="Description">
        <Input value={about} placeholder="Web servers" onChange={({ detail }) => setAbout(detail.value)} />
      </FormField>
      <FormField label="VPC">
        <Select selectedOption={options.find((o) => o.value === vpc) ?? null} options={options} onChange={({ detail }) => setVpc(String(detail.selectedOption.value))} />
      </FormField>
    </FormModal>
  );
}

function SecurityGroupsPage() {
  const known = useConsole();
  const all = listed("Security groups", known);
  return (
    <ContentLayout
      header={<PageHeader title="Security groups" service="ec2" about="Rules for what may reach an instance. Their TCP rules from addresses publish ports on this computer." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Security groups", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.security-groups"
        title="Security groups"
        items={all}
        loading={!known.inventory}
        trackBy={(g) => String(g.groupId)}
        filterText={(g) => `${g.groupId} ${g.groupName} ${g.vpcId} ${g.groupDescription}`}
        filterPlaceholder="Find security groups"
        onOpen={(g) => openDrawer(String(g.groupName), <GroupPanel key={g.groupId} group={g} />)}
        columns={[
          { id: "name", header: "Name", cell: (g) => nameOf(g) || "-", hidden: true },
          { id: "id", header: "Security group ID", cell: (g) => <span className="link-like mono">{g.groupId}</span>, sort: (g) => String(g.groupId) },
          { id: "group", header: "Security group name", cell: (g) => String(g.groupName), sort: (g) => String(g.groupName) },
          { id: "vpc", header: "VPC ID", cell: (g) => <Id id={g.vpcId} />, sort: (g) => String(g.vpcId) },
          { id: "about", header: "Description", cell: (g) => String(g.groupDescription ?? "") },
          { id: "region", header: "Region", cell: (g) => String(g.region ?? ""), hidden: true },
        ]}
        actions={
          <Button variant="primary" onClick={() => openModal((close) => <NewGroup close={close} />)}>
            Create security group
          </Button>
        }
        empty={<Empty title="No security groups" command="aws ec2 create-security-group --group-name web --description 'Web servers'" />}
      />
    </ContentLayout>
  );
}

/** A record in the drawer, as EC2 keeps it. */
export const showRecord = (title: string, r: Resource) => openDrawer(title, <Code>{JSON.stringify(r, null, 2)}</Code>);

export const ec2Browser: Browser = {
  noun: "instance",
  nav: [
    { label: "Dashboard", path: "" },
    { label: "Instances", path: "instances", listing: "Instances", group: "Instances" },
    { label: "AMIs", path: "amis", group: "Images" },
    { label: "Security groups", path: "security-groups", listing: "Security groups", group: "Network and security" },
    { label: "Key pairs", path: "key-pairs", listing: "Key pairs", group: "Network and security" },
    { label: "Your VPCs", path: "vpcs", listing: "VPCs", group: "Virtual private cloud" },
    { label: "Subnets", path: "subnets", listing: "Subnets", group: "Virtual private cloud" },
    { label: "Route tables", path: "route-tables", listing: "Route tables", group: "Virtual private cloud" },
    { label: "Internet gateways", path: "internet-gateways", listing: "Internet gateways", group: "Virtual private cloud" },
  ],
  create: () => (location.hash = "#/s/ec2/instances/+launch"),
  page: (path) => {
    const [page, ...rest] = path.split("/");
    if (page === "instances") {
      const [id, tab] = rest.map(decodeURIComponent);
      if (id === "+launch") return <LaunchPage key="launch" />;
      return id ? <InstancePage key={`i/${id}`} id={id} tab={tab ?? ""} /> : <InstancesPage key="instances" />;
    }
    if (page === "amis") return <AmisPage key="amis" />;
    if (page === "key-pairs") return <KeyPairsPage key="key-pairs" />;
    if (page === "security-groups") return <SecurityGroupsPage key="security-groups" />;
    if (page === "vpcs") return <VpcsPage key="vpcs" />;
    if (page === "subnets") return <SubnetsPage key="subnets" />;
    if (page === "route-tables") return <RouteTablesPage key="route-tables" />;
    if (page === "internet-gateways") return <GatewaysPage key="internet-gateways" />;
    if (page?.startsWith("i-")) return <InstancePage key={`i/${page}`} id={decodeURIComponent(page)} tab={rest[0] ?? ""} />;
    return <Dashboard key="dashboard" />;
  },
};
