// Console Home: how the emulator is doing, what it holds, its traffic,
// ways to start, the latest requests, and every service by category.

import { useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ButtonDropdown from "@cloudscape-design/components/button-dropdown";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Container from "@cloudscape-design/components/container";
import Grid from "@cloudscape-design/components/grid";
import Header from "@cloudscape-design/components/header";
import Link from "@cloudscape-design/components/link";
import SpaceBetween from "@cloudscape-design/components/space-between";
import { ServiceTile, Tile, catalogue, category, look, ordered } from "./catalog";
import { copy, duration } from "./format";
import { BROWSERS, notice } from "./frame";
import { REQUEST_COLUMNS } from "./requests";
import { API, type Known, refreshNow, services, useConsole } from "./state";
import type { RequestEvent, ServiceInventory } from "./types";
import { Copyable, DataTable, Empty, Facts, PageHeader, confirmDanger } from "./ui";

/** The window the traffic chart covers, in minutes. */
const MINUTES = 30;
/** How many requests Recent activity lists. */
const RECENT = 6;

/** The share of requests that worked, as a ring. */
function Ring({ share }: { share: number | null }) {
  const good = share == null || share >= 0.9;
  return (
    <svg viewBox="0 0 100 100" className="ring" role="img" aria-label={share == null ? "No requests" : `${Math.round(share * 100)}% succeeded`}>
      <circle cx="50" cy="50" r="42" fill="none" stroke="var(--line)" strokeWidth="9" />
      <circle
        cx="50"
        cy="50"
        r="42"
        fill="none"
        stroke={good ? "var(--ok)" : "var(--bad)"}
        strokeWidth="9"
        strokeLinecap="round"
        strokeDasharray="264"
        strokeDashoffset={264 * (1 - (share ?? 1))}
        transform="rotate(-90 50 50)"
      />
      <text x="50" y="52" textAnchor="middle" fontSize="20" className="big">
        {share == null ? "—" : `${Math.round(share * 100)}%`}
      </text>
      <text x="50" y="68" textAnchor="middle" fontSize="9" className="small">
        {share == null ? "no requests" : "succeeded"}
      </text>
    </svg>
  );
}

function Health({ known }: { known: Known }) {
  const h = known.health;
  const answered = known.requests.length;
  const ok = known.requests.filter((r) => r.status < 400).length;
  return (
    <Container header={<Header info={<Box variant="small" color="text-status-info">Live</Box>}>Emulator health</Header>} fitHeight>
      <div className="health">
        <Ring share={answered ? ok / answered : null} />
        <Facts
          items={[
            ["Endpoint", <Copyable text={location.origin} label={location.host} />],
            ["Up for", h ? duration(Date.now() - h.started) : "…"],
            ["Version", h ? `ferrocloud ${h.version}` : "…"],
            ["Region", h?.region ?? "…"],
          ]}
          columns={2}
        />
      </div>
      <div className="chips">
        {ordered(services(known)).map((s) => (
          <span key={s.name} className="chip">
            <i />
            {s.title}
          </span>
        ))}
      </div>
    </Container>
  );
}

/** One figure in Your resources. */
interface Figure {
  service: string;
  glyph: string;
  value: number;
  label: string;
  href: string;
}

function bytesShort(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = n / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`;
}

/** What every service holds, counted, plus what S3 and SQS keep inside. */
function figures(all: ServiceInventory[]): Figure[] {
  const out: Figure[] = [];
  for (const s of ordered(all)) {
    s.listings.forEach((listing, i) => {
      // A service's first kind always counts; the others once there are some.
      if (i > 0 && !listing.items.length) return;
      out.push({
        service: s.name,
        glyph: i === 0 ? look(s.name).icon : "cube",
        value: listing.items.length,
        label: `${s.title} ${listing.title.toLowerCase()}`,
        href: `#/s/${s.name}`,
      });
    });
    const items = s.listings[0]?.items ?? [];
    if (s.name === "s3" && items.length) {
      const objects = items.reduce((n, b) => n + (b.detail.objects ?? 0), 0);
      const size = items.reduce((n, b) => n + (b.detail.size ?? 0), 0);
      out.push({ service: "s3", glyph: "cube", value: objects, label: `Objects · ${bytesShort(size)}`, href: "#/s/s3" });
    }
    if (s.name === "sqs" && items.length) {
      const waiting = items.reduce((n, q) => n + (q.detail.counts?.visible ?? 0), 0);
      out.push({ service: "sqs", glyph: "messages", value: waiting, label: "Messages waiting", href: "#/s/sqs" });
    }
  }
  return out;
}

function Resources({ known }: { known: Known }) {
  const list = figures(services(known));
  return (
    <Container header={<Header description="Everything the emulator holds">Your resources</Header>} fitHeight>
      {list.length ? (
        <div className="figures">
          {list.map((f) => (
            <a key={f.label} href={f.href}>
              <Tile glyph={f.glyph} gradient={category(f.service).tile} size={40} />
              <span>
                <strong>{f.value.toLocaleString()}</strong>
                <span className="link-like">{f.label}</span>
              </span>
            </a>
          ))}
        </div>
      ) : (
        <Box color="text-body-secondary">Nothing yet. Create a bucket or a queue and it shows here.</Box>
      )}
    </Container>
  );
}

/** Requests per minute over the window, and the errors among them. */
function perMinute(requests: RequestEvent[]): { all: number[]; bad: number[] } {
  const now = Date.now();
  const all = new Array<number>(MINUTES).fill(0);
  const bad = new Array<number>(MINUTES).fill(0);
  for (const r of requests) {
    const ago = Math.floor((now - r.time) / 60000);
    if (ago < 0 || ago >= MINUTES) continue;
    all[MINUTES - 1 - ago] += 1;
    if (r.status >= 400) bad[MINUTES - 1 - ago] += 1;
  }
  return { all, bad };
}

/** A line through `values`, scaled to `top`, in a 640 × 160 box. */
function line(values: number[], top: number, close: boolean): string {
  const step = 640 / (values.length - 1);
  const y = (v: number) => 150 - (v / top) * 130;
  const points = values.map((v, i) => `${(i * step).toFixed(1)} ${y(v).toFixed(1)}`);
  const path = `M${points.join(" L")}`;
  return close ? `${path} L640 160 L0 160 Z` : path;
}

function Traffic({ known }: { known: Known }) {
  const recent = known.requests.filter((r) => r.time >= Date.now() - MINUTES * 60000);
  const { all, bad } = perMinute(recent);
  const top = Math.max(4, ...all);
  const errors = recent.filter((r) => r.status >= 400).length;
  const took = recent.map((r) => r.duration_ms).sort((a, b) => a - b);
  const median = took.length ? took[Math.floor(took.length / 2)] : 0;
  const kpi = (label: string, value: string, bad = false) => (
    <div className={bad ? "bad" : ""}>
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
  return (
    <Container header={<Header description={`Last ${MINUTES} minutes`}>API traffic</Header>} fitHeight>
      <div className="kpis">
        {kpi("Requests", recent.length.toLocaleString())}
        {kpi("In the last minute", String(all[MINUTES - 1]))}
        {kpi("Errors", String(errors), errors > 0)}
        {kpi("Median time", `${median} ms`)}
      </div>
      <div className="legend">
        <span>
          <i className="requests" />
          Requests
        </span>
        <span>
          <i className="errors" />
          Errors
        </span>
      </div>
      <svg viewBox="0 0 640 160" preserveAspectRatio="none" className="chart" aria-hidden="true">
        <defs>
          <linearGradient id="fill" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="#ec7211" stopOpacity=".35" />
            <stop offset="1" stopColor="#ec7211" stopOpacity="0" />
          </linearGradient>
        </defs>
        <g className="grid-lines">
          <line x1="0" y1="20" x2="640" y2="20" />
          <line x1="0" y1="85" x2="640" y2="85" />
          <line x1="0" y1="150" x2="640" y2="150" />
        </g>
        <path d={line(all, top, true)} className="area" />
        <path d={line(all, top, false)} className="requests" />
        <path d={line(bad, top, false)} className="errors" />
      </svg>
    </Container>
  );
}

/** Ways to start, each with the command to copy. */
function Start() {
  const [copied, setCopied] = useState("");
  const ways: [React.ReactNode, string, string, string][] = [
    [<ServiceTile name="s3" size={34} />, "Create a bucket", "Store files", "aws s3 mb s3://photos"],
    [<ServiceTile name="sqs" size={34} />, "Create a queue", "Send work between services", "aws sqs create-queue --queue-name jobs"],
    [<ServiceTile name="iam" size={34} />, "Create a role", "For your app or Terraform", "aws iam create-role --role-name app …"],
    [
      <Tile glyph="lock" gradient="linear-gradient(135deg, #c8511b, #ff9900)" size={34} />,
      "Connect your tools",
      "CLI, SDKs, Terraform",
      `export AWS_ENDPOINT_URL=${location.origin}`,
    ],
  ];
  return (
    <Container header={<Header description="Click to copy">Build something</Header>} fitHeight>
      <div className="ways">
        {ways.map(([tile, title, about, command]) => (
          <button
            key={title}
            type="button"
            className={`way ${copied === command ? "done" : ""}`}
            title="Copy the command"
            onClick={() => {
              void copy(command);
              setCopied(command);
              setTimeout(() => setCopied(""), 1400);
            }}
          >
            {tile}
            <span>
              <b>{title}</b>
              <small>{about}</small>
            </span>
            <code>{copied === command ? "Copied" : command}</code>
          </button>
        ))}
      </div>
    </Container>
  );
}

function Recent({ known }: { known: Known }) {
  const latest = known.requests.slice(-RECENT).reverse();
  return (
    <DataTable<RequestEvent>
      id="home.recent"
      title="Recent activity"
      counter=""
      info={<Box variant="small" color="text-status-info">Live</Box>}
      actions={<Link href="#/requests">View all requests</Link>}
      items={latest}
      trackBy={(r) => String(r.id)}
      columns={REQUEST_COLUMNS}
      unsorted
      onOpen={() => (location.hash = "#/requests")}
      empty={
        <Empty title="Waiting for the first request" line="Point a tool here:" command={`export AWS_ENDPOINT_URL=${location.origin}`} />
      }
    />
  );
}

function AllServices({ known }: { known: Known }) {
  return (
    <Container header={<Header description="What this emulator speaks">All services</Header>}>
      <div className="catalogue">
        {catalogue(services(known)).map(({ category: name, services: list }) => (
          <section key={name}>
            <h3>{name}</h3>
            {list.map((s) => {
              const held = s.service?.listings.reduce((n, l) => n + l.items.length, 0) ?? 0;
              return (
                <a key={s.name} href={s.planned ? undefined : `#/s/${s.name}`} className={s.planned ? "soon" : undefined}>
                  <ServiceTile name={s.name} size={36} />
                  <span>
                    <b>{s.title}</b>
                    <small>{s.planned ? `${look(s.name).about} · ${s.planned}` : look(s.name).about}</small>
                  </span>
                  {held ? <span className="badge">{held}</span> : null}
                </a>
              );
            })}
          </section>
        ))}
      </div>
    </Container>
  );
}

function reset(): void {
  confirmDanger({
    title: "Empty the emulator?",
    warning: "Every bucket, object, queue, message, role and request it holds is deleted. This can't be undone.",
    typeName: "empty",
    action: "Empty the emulator",
    run: async () => {
      const response = await fetch(`${API}reset`, { method: "POST" });
      if (!response.ok) throw new Error("The emulator couldn't be emptied.");
      notice("The emulator is empty.");
      refreshNow();
    },
  });
}

/** The Create menu: what each service with a browser can make. */
function CreateMenu() {
  const makers = Object.entries(BROWSERS).filter(([, b]) => b.create);
  if (!makers.length) return null;
  return (
    <ButtonDropdown
      variant="primary"
      items={makers.map(([name, b]) => ({ id: name, text: `Create ${b.noun ?? "one"}`, iconSvg: <ServiceTile name={name} size={20} /> }))}
      onItemClick={({ detail }) => BROWSERS[detail.id]?.create?.()}
    >
      Create
    </ButtonDropdown>
  );
}

export function Home() {
  const known = useConsole();
  return (
    <ContentLayout
      header={
        <PageHeader
          title="Console Home"
          about="An emulator of AWS's APIs, on this computer. Nothing here leaves it, and nothing is billed."
          actions={
            <>
              <Button iconName="refresh" onClick={reset}>
                Reset data
              </Button>
              <CreateMenu />
            </>
          }
        />
      }
    >
      <SpaceBetween size="l">
        <Grid gridDefinition={[{ colspan: { default: 12, m: 4 } }, { colspan: { default: 12, m: 8 } }, { colspan: { default: 12, m: 7 } }, { colspan: { default: 12, m: 5 } }]}>
          <Health known={known} />
          <Resources known={known} />
          <Traffic known={known} />
          <Start />
        </Grid>
        <Recent known={known} />
        <AllServices known={known} />
      </SpaceBetween>
    </ContentLayout>
  );
}
