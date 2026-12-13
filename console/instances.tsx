// EC2's instances: the list (with Instance state and Actions menus),
// Launch instance as a full page, and the actions an instance's own page
// shares with the list: start, stop, reboot, terminate. Everything goes
// through EC2's own API; what changes over time (state, address, ports)
// comes from the inventory, fresh every two seconds.
// Pages: #/s/ec2/instances, #/s/ec2/instances/+launch.

import { useEffect, useState } from "react";
import Alert from "@cloudscape-design/components/alert";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ButtonDropdown, { type ButtonDropdownProps } from "@cloudscape-design/components/button-dropdown";
import Checkbox from "@cloudscape-design/components/checkbox";
import ColumnLayout from "@cloudscape-design/components/column-layout";
import Container from "@cloudscape-design/components/container";
import ContentLayout from "@cloudscape-design/components/content-layout";
import ExpandableSection from "@cloudscape-design/components/expandable-section";
import Form from "@cloudscape-design/components/form";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import Link from "@cloudscape-design/components/link";
import Multiselect from "@cloudscape-design/components/multiselect";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import Textarea from "@cloudscape-design/components/textarea";
import Tiles from "@cloudscape-design/components/tiles";
import { type Params, ec2, field as text, items } from "./aws";
import { type Image, type Resource, Id, StateLabel, act, images, importKey, instancePath, instances, listed, nameOf, stateOf } from "./ec2";
import { Crumbs, notice, openModal } from "./frame";
import { state, useConsole } from "./state";
import { Code, DataTable, Empty, FormModal, PageHeader } from "./ui";

// --- Actions ---------------------------------------------------------------

const ids = (all: Resource[]) => all.map((i) => String(i.instanceId));

/** `InstanceId.1`, `InstanceId.2`…: the instances an action is for. */
const idParams = (all: Resource[]): Params => Object.fromEntries(ids(all).map((id, n) => [`InstanceId.${n + 1}`, id]));

const which = (all: Resource[]) => (all.length === 1 ? String(all[0].instanceId) : `${all.length} instances`);

export const start = (all: Resource[]) => act(() => ec2("StartInstances", idParams(all), all[0].region), `Starting ${which(all)}`);
export const stop = (all: Resource[]) => act(() => ec2("StopInstances", idParams(all), all[0].region), `Stopping ${which(all)}. Its disk stays; start it again any time.`);
export const reboot = (all: Resource[]) => act(() => ec2("RebootInstances", idParams(all), all[0].region), `Rebooting ${which(all)}`);

function TerminateModal({ all, after, close }: { all: Resource[]; after?: () => void; close(): void }) {
  return (
    <FormModal
      title={all.length === 1 ? `Terminate ${all[0].instanceId}?` : `Terminate ${all.length} instances?`}
      action="Terminate"
      danger
      close={close}
      confirm={async () => {
        await ec2("TerminateInstances", idParams(all), all[0].region);
        notice(`Terminating ${which(all)}`);
        after?.();
      }}
    >
      <Alert type="warning">
        {all.length === 1 ? "The instance's container and its disk are deleted." : `${ids(all).join(", ")}: their containers and disks are deleted.`} A terminated instance stays
        listed for an hour, as on AWS.
      </Alert>
    </FormModal>
  );
}

/** Terminates instances, asking first. */
export const terminate = (all: Resource[], after?: () => void) => openModal((close) => <TerminateModal all={all} after={after} close={close} />);

function TypeModal({ i, close }: { i: Resource; close(): void }) {
  const [types, setTypes] = useState<string[]>([]);
  const [type, setType] = useState(String(i.instanceType));
  useEffect(() => {
    void ec2("DescribeInstanceTypes", { "Filter.1.Name": "processor-info.supported-architecture", "Filter.1.Value.1": i.architecture }, i.region)
      .then((r) => setTypes(items(r, "instanceTypeSet").map((t) => text(t, "instanceType")).sort()))
      .catch(() => undefined);
  }, [i.instanceId]);
  const options = types.map((t) => ({ value: t, label: t }));
  return (
    <FormModal
      title={`Change the instance type of ${i.instanceId}`}
      action="Apply"
      close={close}
      confirm={async () => {
        await ec2("ModifyInstanceAttribute", { InstanceId: i.instanceId, "InstanceType.Value": type }, i.region);
        notice(`${i.instanceId} is now ${type}. Start it to run with its new CPUs and memory.`);
      }}
    >
      <Box color="text-body-secondary">The container's CPUs and memory follow the type when the instance starts again.</Box>
      <FormField label="Instance type">
        <Select selectedOption={options.find((o) => o.value === type) ?? null} options={options} filteringType="auto" onChange={({ detail }) => setType(String(detail.selectedOption.value))} />
      </FormField>
    </FormModal>
  );
}

export const changeType = (i: Resource) => openModal((close) => <TypeModal i={i} close={close} />);

/** The Instance state menu for the instances chosen, as they are now. */
export function StateMenu({ chosen, after }: { chosen: Resource[]; after?: () => void }) {
  const states = chosen.map(stateOf);
  const all = (s: string) => chosen.length > 0 && states.every((x) => x === s);
  const entries: (ButtonDropdownProps.Item & { run(): void })[] = [
    { id: "stop", text: "Stop instance", disabled: !all("running"), run: () => void stop(chosen) },
    { id: "start", text: "Start instance", disabled: !all("stopped"), run: () => void start(chosen) },
    { id: "reboot", text: "Reboot instance", disabled: !all("running"), run: () => void reboot(chosen) },
    { id: "terminate", text: "Terminate instance", disabled: !chosen.length || states.some((s) => s === "terminated" || s === "shutting-down"), run: () => terminate(chosen, after) },
  ];
  return (
    <ButtonDropdown
      items={entries.map(({ id, text: label, disabled }) => ({ id, text: label, disabled }))}
      disabled={!chosen.length}
      onItemClick={({ detail }) => entries.find((x) => x.id === detail.id)?.run()}
    >
      Instance state
    </ButtonDropdown>
  );
}

/** The Actions menu for one instance. */
export function Actions({ i }: { i: Resource | undefined }) {
  const s = i ? stateOf(i) : "";
  const entries: (ButtonDropdownProps.Item & { run(): void })[] = i
    ? [
        { id: "connect", text: "Connect", run: () => (location.hash = instancePath(i.instanceId, "connect")) },
        { id: "output", text: "Get system log", run: () => (location.hash = instancePath(i.instanceId, "console")) },
        { id: "type", text: "Change instance type", disabled: s !== "stopped", run: () => changeType(i) },
        { id: "monitor", text: "Monitor", run: () => (location.hash = instancePath(i.instanceId, "monitoring")) },
      ]
    : [];
  return (
    <ButtonDropdown items={entries.map(({ id, text: label, disabled }) => ({ id, text: label, disabled }))} disabled={!i} onItemClick={({ detail }) => entries.find((x) => x.id === detail.id)?.run()}>
      Actions
    </ButtonDropdown>
  );
}

// --- The list --------------------------------------------------------------

/** The published ports, as `80 → 32770`. */
export function portsLine(i: Resource): string {
  const ports = (i.ferrocloud?.ports as { port: number; hostPort: number }[] | undefined) ?? [];
  return ports.length ? ports.map((p) => `${p.port} → ${p.hostPort}`).join(", ") : "-";
}

export function InstancesPage() {
  const known = useConsole();
  const all = instances(known);
  const [chosen, setChosen] = useState<string[]>([]);
  const selected = all.filter((i) => chosen.includes(i.instanceId));
  return (
    <ContentLayout
      header={<PageHeader title="Instances" service="ec2" about="Each one is a Linux container on this computer, at its private address in its VPC." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Instances", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.instances"
        title="Instances"
        info={<Box variant="small" color="text-status-info">Real machines</Box>}
        items={all}
        loading={!known.inventory}
        trackBy={(i) => String(i.instanceId)}
        select="multi"
        selected={selected}
        onSelect={(x) => setChosen(ids(x))}
        onOpen={(i) => (location.hash = instancePath(i.instanceId))}
        filterText={(i) => `${nameOf(i)} ${i.instanceId} ${stateOf(i)} ${i.instanceType} ${i.privateIpAddress} ${i.vpcId}`}
        filterPlaceholder="Find instances by name, ID, state or address"
        columns={[
          { id: "name", header: "Name", cell: (i) => nameOf(i) || "-", sort: nameOf },
          { id: "id", header: "Instance ID", cell: (i) => <Link href={instancePath(i.instanceId)}>{i.instanceId}</Link>, sort: (i) => String(i.instanceId) },
          { id: "state", header: "Instance state", cell: (i) => <StateLabel state={stateOf(i)} note={i.ferrocloud?.note ?? i.stateReason?.message} />, sort: stateOf },
          { id: "type", header: "Instance type", cell: (i) => <span className="mono">{String(i.instanceType)}</span>, sort: (i) => String(i.instanceType) },
          { id: "zone", header: "Availability Zone", cell: (i) => String(i.placement?.availabilityZone ?? "") },
          { id: "ip", header: "Private IPv4 address", cell: (i) => <Id id={i.privateIpAddress || "-"} /> },
          { id: "ports", header: "Ports on this computer", cell: portsLine },
          { id: "image", header: "AMI ID", cell: (i) => <Id id={i.imageId} />, hidden: true },
          { id: "vpc", header: "VPC ID", cell: (i) => <Id id={i.vpcId} />, hidden: true },
          { id: "launched", header: "Launch time", cell: (i) => new Date(i.launchTime).toLocaleString(), sort: (i) => Date.parse(i.launchTime), hidden: true },
        ]}
        actions={
          <>
            <Button iconName="refresh" ariaLabel="Refresh" onClick={() => setChosen([])} />
            <Button disabled={selected.length !== 1} onClick={() => (location.hash = instancePath(selected[0].instanceId, "connect"))}>
              Connect
            </Button>
            <StateMenu chosen={selected} after={() => setChosen([])} />
            <Actions i={selected.length === 1 ? selected[0] : undefined} />
            <Button variant="primary" onClick={() => (location.hash = "#/s/ec2/instances/+launch")}>
              Launch instances
            </Button>
          </>
        }
        empty={<Empty title="No instances" line="Each one is a real Linux machine, in a container on this computer." command="aws ec2 run-instances --image-id ami-… --instance-type t3.micro" />}
      />
    </ContentLayout>
  );
}

// --- Launch instance -------------------------------------------------------

interface Type {
  name: string;
  vcpus: number;
  memory: number;
  architecture: string[];
}

/** A word for the shell: quoted when it needs to be. */
const shell = (s: string) => (/^[A-Za-z0-9_./=:,@-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

/** The images by operating system, for the tiles. */
const SYSTEMS: { label: string; match: RegExp; about: string }[] = [
  { label: "Amazon Linux", match: /^al2023/, about: "The amazonlinux:2023 image; user ec2-user" },
  { label: "Ubuntu", match: /^ubuntu/, about: "The ubuntu images; user ubuntu" },
  { label: "Debian", match: /^debian/, about: "The debian:12 image; user admin" },
];

/** UTF-8 text in base64, as EC2 takes user data. */
const base64 = (s: string) => btoa(String.fromCharCode(...new TextEncoder().encode(s)));

export function LaunchPage() {
  const region = state.health?.region ?? "us-east-1";
  const here = (r: Resource) => r.region === region;
  const known = useConsole();
  const keys = listed("Key pairs", known).filter(here);
  const subnets = listed("Subnets", known).filter(here);
  const groups = listed("Security groups", known).filter(here);
  const vpcs = listed("VPCs", known).filter(here);
  const [all, setAll] = useState<Image[]>([]);
  const [types, setTypes] = useState<Type[]>([]);
  const [name, setName] = useState("");
  const [system, setSystem] = useState("Amazon Linux");
  const [image, setImage] = useState("");
  const [type, setType] = useState("t3.micro");
  const [key, setKey] = useState("");
  const [subnet, setSubnet] = useState("");
  const [chosenGroups, setChosenGroups] = useState<string[]>([]);
  const [count, setCount] = useState("1");
  const [userData, setUserData] = useState("");
  const [protect, setProtect] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void (async () => {
      try {
        const [found, offered] = await Promise.all([images(), ec2("DescribeInstanceTypes")]);
        setAll(found);
        setTypes(
          items(offered, "instanceTypeSet").map((t) => ({
            name: text(t, "instanceType"),
            vcpus: Number(text(t.getElementsByTagName("vCpuInfo")[0], "defaultVCpus")),
            memory: Number(text(t.getElementsByTagName("memoryInfo")[0], "sizeInMiB")),
            architecture: items(t.getElementsByTagName("processorInfo")[0], "supportedArchitectures").map((a) => a.textContent ?? ""),
          })),
        );
      } catch (e) {
        notice((e as Error).message, "bad");
      }
    })();
  }, []);
  const choices = all.filter((i) => SYSTEMS.find((s) => s.label === system)?.match.test(i.name));
  const picked = all.find((i) => i.id === image) ?? choices.find((i) => i.architecture === "x86_64") ?? choices[0];
  const fits = types.filter((t) => !picked || t.architecture.includes(picked.architecture)).sort((a, b) => a.vcpus - b.vcpus || a.memory - b.memory || a.name.localeCompare(b.name));
  // A type that doesn't run the image's architecture: the smallest that does.
  useEffect(() => {
    if (fits.length && !fits.some((t) => t.name === type)) setType(fits.find((t) => t.name.endsWith(".micro"))?.name ?? fits[0].name);
  }, [picked?.id, types.length]);
  // A subnet of the default VPC to start with, and its default group.
  const defaultVpc = vpcs.find((v) => v.isDefault)?.vpcId;
  const subnetNow = subnet || String(subnets.find((s) => s.vpcId === defaultVpc && s.defaultForAz)?.subnetId ?? subnets[0]?.subnetId ?? "");
  const vpcNow = subnets.find((s) => s.subnetId === subnetNow)?.vpcId;
  const groupsHere = groups.filter((g) => g.vpcId === vpcNow);
  const groupsNow = chosenGroups.filter((g) => groupsHere.some((x) => x.groupId === g));
  const n = Number(count);
  const ok = Boolean(picked && type && subnetNow) && Number.isInteger(n) && n >= 1 && n <= 20;
  const params: Params = {
    ImageId: picked?.id,
    InstanceType: type,
    MinCount: n,
    MaxCount: n,
    KeyName: key || undefined,
    SubnetId: subnetNow,
    UserData: userData.trim() ? base64(userData) : undefined,
    DisableApiTermination: protect ? true : undefined,
    ...Object.fromEntries(groupsNow.map((g, k) => [`SecurityGroupId.${k + 1}`, g])),
    ...(name.trim() ? { "TagSpecification.1.ResourceType": "instance", "TagSpecification.1.Tag.1.Key": "Name", "TagSpecification.1.Tag.1.Value": name.trim() } : {}),
  };
  const command = [
    "aws ec2 run-instances",
    `--image-id ${picked?.id ?? "<ami>"}`,
    `--instance-type ${type}`,
    n > 1 ? `--count ${n}` : "",
    key ? `--key-name ${shell(key)}` : "",
    subnetNow ? `--subnet-id ${subnetNow}` : "",
    groupsNow.length ? `--security-group-ids ${groupsNow.join(" ")}` : "",
    userData.trim() ? "--user-data file://user-data.sh" : "",
    protect ? "--disable-api-termination" : "",
    name.trim() ? `--tag-specifications ${shell(`ResourceType=instance,Tags=[{Key=Name,Value=${name.trim()}}]`)}` : "",
  ]
    .filter(Boolean)
    .join(" ");
  const submit = async () => {
    if (!ok || busy) return;
    setBusy(true);
    try {
      const reply = await ec2("RunInstances", params);
      const made = items(reply, "instancesSet").map((i) => text(i, "instanceId"));
      notice(`Launching ${made.join(", ")}. The first time, the image is downloaded.`);
      location.hash = made.length === 1 ? instancePath(made[0]) : "#/s/ec2/instances";
    } catch (e) {
      notice((e as Error).message, "bad");
      setBusy(false);
    }
  };
  const imageOptions = choices.map((i) => ({ value: i.id, label: i.about, description: `${i.id} · ${i.architecture}`, tags: [i.name] }));
  const typeOptions = fits.map((t) => ({ value: t.name, label: t.name, description: `${t.vcpus} vCPU · ${t.memory >= 1024 ? `${t.memory / 1024} GiB` : `${t.memory} MiB`} memory` }));
  const keyOptions = [{ value: "", label: "Proceed without a key pair" }, ...keys.map((k) => ({ value: String(k.keyName), label: String(k.keyName), description: String(k.keyType ?? "") }))];
  const subnetOptions = subnets.map((s) => ({
    value: String(s.subnetId),
    label: `${s.subnetId}${nameOf(s) ? ` (${nameOf(s)})` : ""}`,
    description: `${s.cidrBlock} · ${s.availabilityZone} · ${s.vpcId}${s.vpcId === defaultVpc ? " (default VPC)" : ""}`,
  }));
  const groupOptions = groupsHere.map((g) => ({ value: String(g.groupId), label: String(g.groupName), description: String(g.groupId) }));
  return (
    <ContentLayout
      header={<PageHeader title="Launch an instance" service="ec2" about="A Linux machine starts in a container, at its own address in the subnet's VPC." />}
      breadcrumbs={
        <Crumbs
          parts={[
            ["EC2", "#/s/ec2"],
            ["Instances", "#/s/ec2/instances"],
            ["Launch an instance", null],
          ]}
        />
      }
    >
      <div className="narrow">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <Form
            actions={
              <SpaceBetween direction="horizontal" size="xs">
                <Button variant="link" formAction="none" onClick={() => (location.hash = "#/s/ec2/instances")}>
                  Cancel
                </Button>
                <Button variant="primary" disabled={!ok} loading={busy}>
                  Launch instance
                </Button>
              </SpaceBetween>
            }
          >
            <SpaceBetween size="l">
              <Container header={<Header>Name and tags</Header>}>
                <FormField label="Name">
                  <Input value={name} placeholder="web-server" autoFocus onChange={({ detail }) => setName(detail.value)} />
                </FormField>
              </Container>
              <Container header={<Header description="An image is an operating system's official container image.">Application and OS Images (Amazon Machine Image)</Header>}>
                <SpaceBetween size="m">
                  <Tiles
                    value={system}
                    columns={3}
                    onChange={({ detail }) => {
                      setSystem(detail.value);
                      setImage("");
                    }}
                    items={SYSTEMS.map((s) => ({ value: s.label, label: s.label, description: s.about }))}
                  />
                  <FormField label="Amazon Machine Image (AMI)">
                    <Select selectedOption={imageOptions.find((o) => o.value === picked?.id) ?? null} options={imageOptions} placeholder="Loading…" onChange={({ detail }) => setImage(String(detail.selectedOption.value))} />
                  </FormField>
                </SpaceBetween>
              </Container>
              <Container header={<Header description="The container gets the type's CPUs and memory.">Instance type</Header>}>
                <FormField label="Instance type">
                  <Select selectedOption={typeOptions.find((o) => o.value === type) ?? null} options={typeOptions} filteringType="auto" placeholder="Loading…" onChange={({ detail }) => setType(String(detail.selectedOption.value))} />
                </FormField>
              </Container>
              <Container header={<Header description="Its public key goes in the user's authorized_keys.">Key pair (login)</Header>}>
                <SpaceBetween size="xs">
                  <FormField label="Key pair name">
                    <Select selectedOption={keyOptions.find((o) => o.value === key) ?? null} options={keyOptions} onChange={({ detail }) => setKey(String(detail.selectedOption.value))} />
                  </FormField>
                  <Button variant="link" formAction="none" onClick={importKey}>
                    Import key pair
                  </Button>
                </SpaceBetween>
              </Container>
              <Container header={<Header>Network settings</Header>}>
                <ColumnLayout columns={2}>
                  <FormField label="Subnet" description="Its VPC is the instance's network.">
                    <Select selectedOption={subnetOptions.find((o) => o.value === subnetNow) ?? null} options={subnetOptions} onChange={({ detail }) => setSubnet(String(detail.selectedOption.value))} />
                  </FormField>
                  <FormField label="Security groups" description="None: the VPC's default group. TCP rules from addresses publish ports here.">
                    <Multiselect
                      selectedOptions={groupOptions.filter((o) => groupsNow.includes(o.value))}
                      options={groupOptions}
                      placeholder="The default group"
                      onChange={({ detail }) => setChosenGroups(detail.selectedOptions.map((o) => String(o.value)))}
                    />
                  </FormField>
                </ColumnLayout>
              </Container>
              <ExpandableSection variant="container" headerText="Advanced details">
                <SpaceBetween size="m">
                  <FormField label="User data" description="Run once, at the first boot, when it starts with #!. Its output is the instance's system log.">
                    <Textarea value={userData} rows={6} placeholder={"#!/bin/sh\necho hello from $(cat /etc/hostname)"} onChange={({ detail }) => setUserData(detail.value)} />
                  </FormField>
                  <Checkbox checked={protect} onChange={({ detail }) => setProtect(detail.checked)}>
                    Termination protection: it can't be terminated until this is off
                  </Checkbox>
                </SpaceBetween>
              </ExpandableSection>
              <Container header={<Header>Summary</Header>}>
                <SpaceBetween size="m">
                  <FormField label="Number of instances" constraintText="1 to 20">
                    <Input value={count} inputMode="numeric" onChange={({ detail }) => setCount(detail.value)} />
                  </FormField>
                  <Box variant="awsui-key-label">The same with the AWS CLI</Box>
                  <Code>{command}</Code>
                </SpaceBetween>
              </Container>
            </SpaceBetween>
          </Form>
        </form>
      </div>
    </ContentLayout>
  );
}
