// The network around EC2's instances, under its side navigation's
// Virtual private cloud: Your VPCs, Subnets, Route tables (with their
// routes and subnets) and Internet gateways (attaching and detaching).
// Each list reads the inventory; what's done goes through EC2's API.
// Pages: #/s/ec2/vpcs, subnets, route-tables, internet-gateways.

import { useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Input from "@cloudscape-design/components/input";
import Select from "@cloudscape-design/components/select";
import SpaceBetween from "@cloudscape-design/components/space-between";
import StatusIndicator from "@cloudscape-design/components/status-indicator";
import { type Params, ec2 } from "./aws";
import { type Resource, Id, act, listed, nameOf, showRecord } from "./ec2";
import { Crumbs, closeDrawer, notice, openDrawer, openModal } from "./frame";
import { state, useConsole } from "./state";
import { DataTable, Empty, Facts, FormModal, PageHeader, confirmDanger } from "./ui";

const here = () => state.health?.region ?? "us-east-1";

/** The Name tag a new resource gets, as TagSpecification. */
const named = (kind: string, name: string): Params =>
  name.trim() ? { "TagSpecification.1.ResourceType": kind, "TagSpecification.1.Tag.1.Key": "Name", "TagSpecification.1.Tag.1.Value": name.trim() } : {};

/** The VPCs of the console's region, for choosing one. */
function vpcOptions() {
  return listed("VPCs")
    .filter((v) => v.region === here())
    .map((v) => ({ value: String(v.vpcId), label: `${v.vpcId}${nameOf(v) ? ` (${nameOf(v)})` : v.isDefault ? " (default)" : ""}`, description: String(v.cidrBlock) }));
}

/** Deletes resources one by one, asking first. */
function removeAll(kind: string, all: Resource[], idOf: (r: Resource) => string, action: string, param: string, warning: string, after: () => void) {
  const ids = all.map(idOf);
  confirmDanger({
    title: ids.length === 1 ? `Delete ${kind} ${ids[0]}?` : `Delete ${ids.length} ${kind}s?`,
    warning,
    typeName: ids.length === 1 ? ids[0] : "delete",
    action: "Delete",
    run: async () => {
      for (const r of all) await ec2(action, { [param]: idOf(r) }, r.region);
      notice(ids.length === 1 ? `Deleted ${kind} ${ids[0]}` : `Deleted ${ids.length} ${kind}s`);
      after();
    },
  });
}

// --- VPCs ------------------------------------------------------------------

function NewVpc({ close }: { close(): void }) {
  const [name, setName] = useState("");
  const [cidr, setCidr] = useState("10.0.0.0/16");
  return (
    <FormModal
      title="Create VPC"
      action="Create VPC"
      close={close}
      confirm={async () => {
        await ec2("CreateVpc", { CidrBlock: cidr.trim(), ...named("vpc", name) });
        notice(`Created VPC ${name.trim() || cidr.trim()}, with its main route table, network ACL and default security group`);
      }}
    >
      <Box color="text-body-secondary">Its instances get a network of their own, with this range when the container engine can give it.</Box>
      <FormField label="Name tag" description="Optional">
        <Input value={name} placeholder="my-vpc" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="IPv4 CIDR" constraintText="A /16 to /28 range: 10.0.0.0/16.">
        <Input value={cidr} onChange={({ detail }) => setCidr(detail.value)} />
      </FormField>
    </FormModal>
  );
}

export function VpcsPage() {
  const known = useConsole();
  const all = listed("VPCs", known);
  const [chosen, setChosen] = useState<string[]>([]);
  const selected = all.filter((v) => chosen.includes(v.vpcId));
  return (
    <ContentLayout
      header={<PageHeader title="Your VPCs" service="ec2" about="Networks of their own for instances. Each region has a default VPC, as on AWS." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Your VPCs", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.vpcs"
        title="Your VPCs"
        items={all}
        loading={!known.inventory}
        trackBy={(v) => String(v.vpcId)}
        select="multi"
        selected={selected}
        onSelect={(x) => setChosen(x.map((v) => String(v.vpcId)))}
        onOpen={(v) => showRecord(String(v.vpcId), v)}
        filterText={(v) => `${nameOf(v)} ${v.vpcId} ${v.cidrBlock} ${v.region}`}
        filterPlaceholder="Find VPCs"
        columns={[
          { id: "name", header: "Name", cell: (v) => nameOf(v) || "-", sort: nameOf },
          { id: "id", header: "VPC ID", cell: (v) => <span className="link-like mono">{v.vpcId}</span>, sort: (v) => String(v.vpcId) },
          { id: "state", header: "State", cell: () => <StatusIndicator type="success">Available</StatusIndicator> },
          { id: "cidr", header: "IPv4 CIDR", cell: (v) => <Id id={v.cidrBlock} />, sort: (v) => String(v.cidrBlock) },
          { id: "default", header: "Default VPC", cell: (v) => (v.isDefault ? "Yes" : "No") },
          { id: "dhcp", header: "DHCP option set", cell: (v) => <Id id={v.dhcpOptionsId} />, hidden: true },
          { id: "region", header: "Region", cell: (v) => String(v.region ?? "") },
        ]}
        actions={
          <>
            <Button
              disabled={!selected.length}
              onClick={() => removeAll("VPC", selected, (v) => String(v.vpcId), "DeleteVpc", "VpcId", "Its main route table, network ACL and default group go with it. Subnets and gateways have to go first.", () => setChosen([]))}
            >
              Delete VPC
            </Button>
            <Button variant="primary" onClick={() => openModal((close) => <NewVpc close={close} />)}>
              Create VPC
            </Button>
          </>
        }
        empty={<Empty title="No VPCs" command="aws ec2 create-vpc --cidr-block 10.0.0.0/16" />}
      />
    </ContentLayout>
  );
}

// --- Subnets ---------------------------------------------------------------

function NewSubnet({ close }: { close(): void }) {
  const options = vpcOptions();
  const [vpc, setVpc] = useState(options.find((o) => !o.label.includes("(default)"))?.value ?? options[0]?.value ?? "");
  const [name, setName] = useState("");
  const [cidr, setCidr] = useState("");
  const [zone, setZone] = useState("a");
  const zones = ["a", "b", "c"].map((z) => ({ value: z, label: `${here()}${z}` }));
  const base = listed("VPCs").find((v) => v.vpcId === vpc)?.cidrBlock ?? "";
  return (
    <FormModal
      title="Create subnet"
      action="Create subnet"
      close={close}
      confirm={async () => {
        await ec2("CreateSubnet", { VpcId: vpc, CidrBlock: cidr.trim(), AvailabilityZone: `${here()}${zone}`, ...named("subnet", name) });
        notice(`Created subnet ${name.trim() || cidr.trim()}`);
      }}
    >
      <FormField label="VPC ID">
        <Select selectedOption={options.find((o) => o.value === vpc) ?? null} options={options} onChange={({ detail }) => setVpc(String(detail.selectedOption.value))} />
      </FormField>
      <FormField label="Subnet name" description="Optional">
        <Input value={name} placeholder="public-a" onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="Availability Zone">
        <Select selectedOption={zones.find((z) => z.value === zone) ?? null} options={zones} onChange={({ detail }) => setZone(String(detail.selectedOption.value))} />
      </FormField>
      <FormField label="IPv4 subnet CIDR block" constraintText={base ? `Inside the VPC's ${base}, not overlapping another subnet.` : undefined}>
        <Input value={cidr} placeholder={base ? base.replace(/\.0\.0\/\d+$/, ".1.0/24") : "10.0.1.0/24"} autoFocus onChange={({ detail }) => setCidr(detail.value)} />
      </FormField>
    </FormModal>
  );
}

export function SubnetsPage() {
  const known = useConsole();
  const all = listed("Subnets", known);
  const [chosen, setChosen] = useState<string[]>([]);
  const selected = all.filter((s) => chosen.includes(s.subnetId));
  return (
    <ContentLayout
      header={<PageHeader title="Subnets" service="ec2" about="Ranges of a VPC's addresses, in an Availability Zone. An instance takes the next free address of its subnet." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Subnets", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.subnets"
        title="Subnets"
        items={all}
        loading={!known.inventory}
        trackBy={(s) => String(s.subnetId)}
        select="multi"
        selected={selected}
        onSelect={(x) => setChosen(x.map((s) => String(s.subnetId)))}
        onOpen={(s) => showRecord(String(s.subnetId), s)}
        filterText={(s) => `${nameOf(s)} ${s.subnetId} ${s.vpcId} ${s.cidrBlock} ${s.availabilityZone}`}
        filterPlaceholder="Find subnets"
        columns={[
          { id: "name", header: "Name", cell: (s) => nameOf(s) || "-", sort: nameOf },
          { id: "id", header: "Subnet ID", cell: (s) => <span className="link-like mono">{s.subnetId}</span>, sort: (s) => String(s.subnetId) },
          { id: "vpc", header: "VPC", cell: (s) => <Id id={s.vpcId} />, sort: (s) => String(s.vpcId) },
          { id: "cidr", header: "IPv4 CIDR", cell: (s) => <Id id={s.cidrBlock} />, sort: (s) => String(s.cidrBlock) },
          { id: "free", header: "Available IPv4 addresses", cell: (s) => String(s.availableIpAddressCount ?? "") },
          { id: "zone", header: "Availability Zone", cell: (s) => String(s.availabilityZone), sort: (s) => String(s.availabilityZone) },
          { id: "default", header: "Default subnet", cell: (s) => (s.defaultForAz ? "Yes" : "No"), hidden: true },
        ]}
        actions={
          <>
            <Button
              disabled={!selected.length}
              onClick={() => removeAll("subnet", selected, (s) => String(s.subnetId), "DeleteSubnet", "SubnetId", "It can't be deleted while an instance is in it.", () => setChosen([]))}
            >
              Delete subnet
            </Button>
            <Button variant="primary" onClick={() => openModal((close) => <NewSubnet close={close} />)}>
              Create subnet
            </Button>
          </>
        }
        empty={<Empty title="No subnets" command="aws ec2 create-subnet --vpc-id vpc-… --cidr-block 10.0.1.0/24" />}
      />
    </ContentLayout>
  );
}

// --- Route tables ----------------------------------------------------------

/** A route's target, whichever kind it is. */
const targetOf = (r: Resource) => String(r.gatewayId ?? r.natGatewayId ?? r.networkInterfaceId ?? r.instanceId ?? r.transitGatewayId ?? r.vpcPeeringConnectionId ?? "-");

function AddRoute({ table, close }: { table: Resource; close(): void }) {
  const gateways = listed("Internet gateways").filter((g) => (g.attachmentSet as Resource[] | undefined)?.some((a) => a.vpcId === table.vpcId));
  const [destination, setDestination] = useState("0.0.0.0/0");
  const [target, setTarget] = useState(String(gateways[0]?.internetGatewayId ?? ""));
  return (
    <FormModal
      title={`Add a route to ${table.routeTableId}`}
      action="Add route"
      close={close}
      confirm={async () => {
        const kind = target.startsWith("igw-") ? "GatewayId" : target.startsWith("eni-") ? "NetworkInterfaceId" : target.startsWith("i-") ? "InstanceId" : "GatewayId";
        await ec2("CreateRoute", { RouteTableId: table.routeTableId, DestinationCidrBlock: destination.trim(), [kind]: target.trim() }, table.region);
        notice(`Added a route to ${destination.trim()}`);
        closeDrawer();
      }}
    >
      <Box color="text-body-secondary">Routes are kept and given back, as Terraform expects; they don't change where instances' packets go.</Box>
      <FormField label="Destination">
        <Input value={destination} onChange={({ detail }) => setDestination(detail.value)} />
      </FormField>
      <FormField label="Target" constraintText={gateways.length ? undefined : "The VPC has no internet gateway attached: attach one, or give another target's ID."}>
        <Input value={target} placeholder="igw-…" onChange={({ detail }) => setTarget(detail.value)} />
      </FormField>
    </FormModal>
  );
}

function TablePanel({ table }: { table: Resource }) {
  const routes = (table.routeSet as Resource[] | undefined) ?? [];
  const links = ((table.associationSet as Resource[] | undefined) ?? []).filter((a) => a.subnetId);
  const subnets = listed("Subnets").filter((s) => s.vpcId === table.vpcId);
  const main = ((table.associationSet as Resource[] | undefined) ?? []).some((a) => a.main);
  const [subnet, setSubnet] = useState("");
  const options = subnets.filter((s) => !links.some((l) => l.subnetId === s.subnetId)).map((s) => ({ value: String(s.subnetId), label: `${s.subnetId} (${s.cidrBlock})` }));
  return (
    <SpaceBetween size="l">
      <Facts
        items={[
          ["VPC", <Id id={table.vpcId} />],
          ["Main", main ? "Yes" : "No"],
        ]}
      />
      <DataTable<Resource>
        id="ec2.routes"
        title="Routes"
        variant="embedded"
        items={routes}
        trackBy={(r) => String(r.destinationCidrBlock ?? r.destinationIpv6CidrBlock ?? r.destinationPrefixListId)}
        columns={[
          { id: "destination", header: "Destination", cell: (r) => <Id id={r.destinationCidrBlock ?? r.destinationIpv6CidrBlock ?? r.destinationPrefixListId} /> },
          { id: "target", header: "Target", cell: (r) => <Id id={targetOf(r)} /> },
          {
            id: "remove",
            header: "",
            cell: (r) =>
              r.gatewayId === "local" ? null : (
                <Button
                  variant="inline-icon"
                  iconName="remove"
                  ariaLabel="Remove route"
                  onClick={() =>
                    void act(() => ec2("DeleteRoute", { RouteTableId: table.routeTableId, DestinationCidrBlock: r.destinationCidrBlock }, table.region), `Removed the route to ${r.destinationCidrBlock}`).then(
                      closeDrawer,
                    )
                  }
                />
              ),
          },
        ]}
        actions={<Button onClick={() => openModal((close) => <AddRoute table={table} close={close} />)}>Add route</Button>}
        empty={<Box color="text-body-secondary">No routes</Box>}
      />
      <DataTable<Resource>
        id="ec2.route-table.subnets"
        title="Subnet associations"
        variant="embedded"
        items={links}
        trackBy={(a) => String(a.routeTableAssociationId)}
        columns={[
          { id: "subnet", header: "Subnet ID", cell: (a) => <Id id={a.subnetId} /> },
          {
            id: "remove",
            header: "",
            cell: (a) => (
              <Button
                variant="inline-icon"
                iconName="remove"
                ariaLabel="Disassociate"
                onClick={() => void act(() => ec2("DisassociateRouteTable", { AssociationId: a.routeTableAssociationId }, table.region), `Disassociated ${a.subnetId}`).then(closeDrawer)}
              />
            ),
          },
        ]}
        empty={<Box color="text-body-secondary">{main ? "Subnets with no table of their own use this one." : "No subnets"}</Box>}
      />
      {options.length ? (
        <div className="inline">
          <Select selectedOption={options.find((o) => o.value === subnet) ?? null} options={options} placeholder="A subnet of the VPC" onChange={({ detail }) => setSubnet(String(detail.selectedOption.value))} />
          <Button
            disabled={!subnet}
            onClick={() => void act(() => ec2("AssociateRouteTable", { RouteTableId: table.routeTableId, SubnetId: subnet }, table.region), `Associated ${subnet}`).then(closeDrawer)}
          >
            Associate
          </Button>
        </div>
      ) : null}
      <Button
        iconName="remove"
        disabled={main}
        onClick={() =>
          confirmDanger({
            title: `Delete route table ${table.routeTableId}?`,
            warning: "It can't be deleted while a subnet is associated with it.",
            typeName: String(table.routeTableId),
            action: "Delete",
            run: async () => {
              await ec2("DeleteRouteTable", { RouteTableId: table.routeTableId }, table.region);
              notice(`Deleted route table ${table.routeTableId}`);
              closeDrawer();
            },
          })
        }
      >
        Delete route table
      </Button>
    </SpaceBetween>
  );
}

function NewTable({ close }: { close(): void }) {
  const options = vpcOptions();
  const [vpc, setVpc] = useState(options[0]?.value ?? "");
  const [name, setName] = useState("");
  return (
    <FormModal
      title="Create route table"
      action="Create route table"
      close={close}
      confirm={async () => {
        await ec2("CreateRouteTable", { VpcId: vpc, ...named("route-table", name) });
        notice(`Created route table ${name.trim()}`.trim());
      }}
    >
      <FormField label="Name" description="Optional">
        <Input value={name} placeholder="public" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
      <FormField label="VPC">
        <Select selectedOption={options.find((o) => o.value === vpc) ?? null} options={options} onChange={({ detail }) => setVpc(String(detail.selectedOption.value))} />
      </FormField>
    </FormModal>
  );
}

export function RouteTablesPage() {
  const known = useConsole();
  const all = listed("Route tables", known);
  return (
    <ContentLayout
      header={<PageHeader title="Route tables" service="ec2" about="Where a subnet's traffic goes. Kept as AWS keeps them; packets here go straight to the computer's network." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Route tables", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.route-tables"
        title="Route tables"
        info={<Box variant="small" color="text-status-info">Kept</Box>}
        items={all}
        loading={!known.inventory}
        trackBy={(t) => String(t.routeTableId)}
        onOpen={(t) => openDrawer(String(t.routeTableId), <TablePanel key={t.routeTableId} table={t} />)}
        filterText={(t) => `${nameOf(t)} ${t.routeTableId} ${t.vpcId}`}
        filterPlaceholder="Find route tables"
        columns={[
          { id: "name", header: "Name", cell: (t) => nameOf(t) || "-", sort: nameOf },
          { id: "id", header: "Route table ID", cell: (t) => <span className="link-like mono">{t.routeTableId}</span>, sort: (t) => String(t.routeTableId) },
          { id: "vpc", header: "VPC", cell: (t) => <Id id={t.vpcId} />, sort: (t) => String(t.vpcId) },
          { id: "main", header: "Main", cell: (t) => (((t.associationSet as Resource[] | undefined) ?? []).some((a) => a.main) ? "Yes" : "No") },
          { id: "subnets", header: "Explicit subnet associations", cell: (t) => String(((t.associationSet as Resource[] | undefined) ?? []).filter((a) => a.subnetId).length) },
          { id: "routes", header: "Routes", cell: (t) => String(((t.routeSet as Resource[] | undefined) ?? []).length) },
        ]}
        actions={
          <Button variant="primary" onClick={() => openModal((close) => <NewTable close={close} />)}>
            Create route table
          </Button>
        }
        empty={<Empty title="No route tables" />}
      />
    </ContentLayout>
  );
}

// --- Internet gateways -----------------------------------------------------

const attachedTo = (g: Resource): string => String(((g.attachmentSet as Resource[] | undefined) ?? [])[0]?.vpcId ?? "");

function Attach({ gateway, close }: { gateway: Resource; close(): void }) {
  const options = vpcOptions().filter((o) => !listed("Internet gateways").some((g) => attachedTo(g) === o.value));
  const [vpc, setVpc] = useState(options[0]?.value ?? "");
  return (
    <FormModal
      title={`Attach ${gateway.internetGatewayId} to a VPC`}
      action="Attach internet gateway"
      close={close}
      confirm={async () => {
        await ec2("AttachInternetGateway", { InternetGatewayId: gateway.internetGatewayId, VpcId: vpc }, gateway.region);
        notice(`Attached ${gateway.internetGatewayId} to ${vpc}`);
      }}
    >
      <FormField label="Available VPCs" constraintText={options.length ? "A VPC has one internet gateway at most." : "Every VPC has one already."}>
        <Select selectedOption={options.find((o) => o.value === vpc) ?? null} options={options} onChange={({ detail }) => setVpc(String(detail.selectedOption.value))} />
      </FormField>
    </FormModal>
  );
}

function NewGateway({ close }: { close(): void }) {
  const [name, setName] = useState("");
  return (
    <FormModal
      title="Create internet gateway"
      action="Create internet gateway"
      close={close}
      confirm={async () => {
        await ec2("CreateInternetGateway", named("internet-gateway", name));
        notice("Created an internet gateway. Attach it to a VPC.");
      }}
    >
      <FormField label="Name tag" description="Optional">
        <Input value={name} placeholder="my-igw" autoFocus onChange={({ detail }) => setName(detail.value)} />
      </FormField>
    </FormModal>
  );
}

export function GatewaysPage() {
  const known = useConsole();
  const all = listed("Internet gateways", known);
  const [chosen, setChosen] = useState<string[]>([]);
  const selected = all.filter((g) => chosen.includes(g.internetGatewayId));
  const one = selected.length === 1 ? selected[0] : undefined;
  return (
    <ContentLayout
      header={<PageHeader title="Internet gateways" service="ec2" about="A VPC's way out, kept as AWS keeps it. Instances here reach what the computer reaches." />}
      breadcrumbs={<Crumbs parts={[["EC2", "#/s/ec2"], ["Internet gateways", null]]} />}
    >
      <DataTable<Resource>
        id="ec2.internet-gateways"
        title="Internet gateways"
        items={all}
        loading={!known.inventory}
        trackBy={(g) => String(g.internetGatewayId)}
        select="multi"
        selected={selected}
        onSelect={(x) => setChosen(x.map((g) => String(g.internetGatewayId)))}
        onOpen={(g) => showRecord(String(g.internetGatewayId), g)}
        filterText={(g) => `${nameOf(g)} ${g.internetGatewayId} ${attachedTo(g)}`}
        filterPlaceholder="Find internet gateways"
        columns={[
          { id: "name", header: "Name", cell: (g) => nameOf(g) || "-", sort: nameOf },
          { id: "id", header: "Internet gateway ID", cell: (g) => <span className="link-like mono">{g.internetGatewayId}</span>, sort: (g) => String(g.internetGatewayId) },
          { id: "state", header: "State", cell: (g) => (attachedTo(g) ? <StatusIndicator type="success">Attached</StatusIndicator> : <StatusIndicator type="stopped">Detached</StatusIndicator>) },
          { id: "vpc", header: "VPC ID", cell: (g) => <Id id={attachedTo(g) || "-"} /> },
        ]}
        actions={
          <>
            <Button disabled={!one || Boolean(attachedTo(one))} onClick={() => one && openModal((close) => <Attach gateway={one} close={close} />)}>
              Attach to VPC
            </Button>
            <Button
              disabled={!one || !attachedTo(one)}
              onClick={() =>
                one && void act(() => ec2("DetachInternetGateway", { InternetGatewayId: one.internetGatewayId, VpcId: attachedTo(one) }, one.region), `Detached ${one.internetGatewayId}`)
              }
            >
              Detach from VPC
            </Button>
            <Button
              disabled={!selected.length}
              onClick={() =>
                removeAll("internet gateway", selected, (g) => String(g.internetGatewayId), "DeleteInternetGateway", "InternetGatewayId", "An attached gateway has to be detached first.", () => setChosen([]))
              }
            >
              Delete
            </Button>
            <Button variant="primary" onClick={() => openModal((close) => <NewGateway close={close} />)}>
              Create internet gateway
            </Button>
          </>
        }
        empty={<Empty title="No internet gateways" command="aws ec2 create-internet-gateway" />}
      />
    </ContentLayout>
  );
}
