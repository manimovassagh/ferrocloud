// How the console shows each service: its category, icon and one line
// about it, and the services still to come. The emulator says which
// services there are; this only says how they look. A service missing
// here still shows, under Other services.

import type { ServiceInventory } from "./types";

// The categories, in order, each with the gradient of its tiles.
// Security and identity comes last: tools use it behind the scenes.
export const CATEGORIES = [
  { name: "Storage", tile: "linear-gradient(135deg, #2e8b57, #7ac143)" },
  { name: "Application integration", tile: "linear-gradient(135deg, #b0084d, #ff4f8b)" },
  { name: "Databases", tile: "linear-gradient(135deg, #2e27ad, #527fff)" },
  { name: "Compute", tile: "linear-gradient(135deg, #c8511b, #ff9900)" },
  { name: "Management", tile: "linear-gradient(135deg, #116d5b, #3ba58f)" },
  { name: "Other services", tile: "linear-gradient(135deg, #545b64, #8d99a8)" },
  { name: "Security and identity", tile: "linear-gradient(135deg, #bd0816, #ff5252)" },
];

interface Entry {
  category: string;
  icon: string;
  about: string;
  /** For a service not here yet: "coming next", "planned". */
  planned?: string;
  title?: string;
}

const CATALOG: Record<string, Entry> = {
  s3: { category: "Storage", icon: "bucket", about: "Buckets and objects" },
  sqs: { category: "Application integration", icon: "queue", about: "Message queues" },
  sns: { title: "SNS", category: "Application integration", icon: "bell", about: "Topics and subscriptions", planned: "coming next" },
  rds: { title: "RDS", category: "Databases", icon: "database", about: "PostgreSQL, MySQL and MariaDB servers" },
  dynamodb: { title: "DynamoDB", category: "Databases", icon: "table", about: "Tables of items" },
  ec2: { title: "EC2", category: "Compute", icon: "chip", about: "Linux instances in their VPCs" },
  lambda: { title: "Lambda", category: "Compute", icon: "bolt", about: "Functions", planned: "planned" },
  cloudwatch: { title: "CloudWatch", category: "Management", icon: "chart", about: "Metrics, alarms and dashboards" },
  ssm: { title: "Systems Manager", category: "Management", icon: "sliders", about: "Parameter Store: settings by path" },
  secretsmanager: { title: "Secrets Manager", category: "Security and identity", icon: "lock", about: "Passwords and keys, with versions" },
  iam: { category: "Security and identity", icon: "key", about: "Roles, users and policies" },
  sts: { category: "Security and identity", icon: "badge", about: "Temporary credentials, used by tools" },
};

// Services shown in the bar under the top one, in order.
export const PINNED = ["ec2", "s3", "sqs", "dynamodb", "rds", "cloudwatch", "iam"];

// How a service looks, with defaults for one the catalog doesn't know.
export function look(name: string): Entry {
  return CATALOG[name] || { category: "Other services", icon: "cube", about: "" };
}

export function category(name: string): (typeof CATEGORIES)[number] {
  return CATEGORIES.find((c) => c.name === look(name).category) ?? CATEGORIES[4];
}

// Icon outlines, drawn on a 24-unit square.
const ICONS: Record<string, string> = {
  bucket: "M4 7c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zm0 0 1.6 11.2c.2 1.6 3 2.8 6.4 2.8s6.2-1.2 6.4-2.8L20 7",
  queue: "M3 7h12M3 12h12M3 17h8m6-10 4 5-4 5",
  bell: "M6 16V11a6 6 0 1 1 12 0v5l1.5 2h-15zM10 20a2 2 0 0 0 4 0",
  table: "M4 5h16v14H4zM4 10h16M4 15h16M10 5v14",
  database: "M5 6c0-1.7 3.1-3 7-3s7 1.3 7 3-3.1 3-7 3-7-1.3-7-3zm0 0v12c0 1.7 3.1 3 7 3s7-1.3 7-3V6M5 12c0 1.7 3.1 3 7 3s7-1.3 7-3",
  camera: "M4 8h3l2-3h6l2 3h3v11H4zm8 9a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
  stop: "M7 7h10v10H7z",
  play: "M8 5v14l11-7z",
  chip: "M7 7h10v10H7zM10 10h4v4h-4zM10 3v4m4-4v4m-4 10v4m4-4v4M3 10h4m-4 4h4m10-4h4m-4 4h4",
  network: "M12 3v6m0 0-7 4m7-4 7 4M5 13v4m14-4v4M3 17h4v4H3zm14 0h4v4h-4zM10 3h4v4h-4z",
  terminal: "M4 5h16v14H4zM7 9l3 3-3 3m5 0h5",
  bolt: "M13 3 5 14h6l-1 7 8-11h-6z",
  key: "M8 16a4 4 0 1 1 3.9-5H21v3h-2v2h-3v-2h-4.1A4 4 0 0 1 8 16zm0-4h.01",
  badge: "M12 3 5 6v5c0 4.5 3 8.3 7 10 4-1.7 7-5.5 7-10V6zm-3 9 2 2 4-4",
  cube: "M12 3 4 7.5v9L12 21l8-4.5v-9zM4 7.5 12 12l8-4.5M12 12v9",
  chart: "M4 4v16h16M7 15l4-5 3 3 5-6",
  sliders: "M4 6h9m4 0h3M4 12h3m4 0h9M4 18h11m4 0h1M15 4v4M9 10v4M17 16v4",
  messages: "M5 4h14v16H5zM8 8h8M8 12h8M8 16h5",
  activity: "M3 12h4l3-7 4 14 3-7h4",
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  file: "M7 3h7l5 5v13H7zM14 3v5h5",
  upload: "M12 16V4m0 0-5 5m5-5 5 5M5 20h14",
  download: "M12 4v12m0 0-5-5m5 5 5-5M5 20h14",
  copy: "M9 9h10v10H9zM5 15V5h10",
  grid: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
  search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zm5-2 4 4",
  cloud: "M7 18h10.5a4.5 4.5 0 0 0 .6-8.96A6 6 0 0 0 6.6 9.5 4.25 4.25 0 0 0 7 18Z",
  plus: "M12 5v14M5 12h14",
  refresh: "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7",
  lock: "M6 11h12v9H6zM8 11V8a4 4 0 0 1 8 0v3",
  send: "M4 12 20 4l-6 16-3-7z",
  trash: "M5 7h14M10 7V4h4v3m-7 0 1 13h8l1-13",
};

/** An icon, in the current text colour. */
export function Icon({ name, size = 18 }: { name: string; size?: number }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d={ICONS[name] || ICONS.cube} />
    </svg>
  );
}

/** An icon on a tile of a category's gradient. */
export function Tile({ glyph, gradient, size }: { glyph: string; gradient: string; size: number }) {
  return (
    <span className="tile" style={{ background: gradient, width: size, height: size }}>
      <Icon name={glyph} size={Math.round(size * 0.56)} />
    </span>
  );
}

/** A service's icon on its category's tile. */
export function ServiceTile({ name, size = 40 }: { name: string; size?: number }) {
  return <Tile glyph={look(name).icon} gradient={category(name).tile} size={size} />;
}

/** Services in the catalogue's order: storage first, security last. */
export function ordered<T extends { name: string }>(list: T[]): T[] {
  const rank = (name: string) => CATEGORIES.indexOf(category(name));
  return [...list].sort((a, b) => rank(a.name) - rank(b.name));
}

/** A service in the catalogue: one the emulator has, or one planned. */
export interface Listed {
  name: string;
  title: string;
  planned?: string;
  service?: ServiceInventory;
}

// The services by category, in order: those the emulator has, then the
// planned ones.
export function catalogue(services: ServiceInventory[]): { category: string; services: Listed[] }[] {
  const have = new Set(services.map((s) => s.name));
  const planned: Listed[] = Object.entries(CATALOG)
    .filter(([name, entry]) => entry.planned && !have.has(name))
    .map(([name, entry]) => ({ name, title: entry.title ?? name, planned: entry.planned }));
  const all: Listed[] = [...services.map((s) => ({ name: s.name, title: s.title, service: s })), ...planned];
  return CATEGORIES.map((c) => ({ category: c.name, services: all.filter((s) => look(s.name).category === c.name) })).filter(
    (g) => g.services.length,
  );
}
