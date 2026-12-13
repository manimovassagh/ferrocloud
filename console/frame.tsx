// The frame every page sits in: the top bar (Services menu, search,
// status), the pinned services, a service's own navigation on the left,
// notices on top, the panel that opens on the right, and dialogs. Pages
// open the last three from anywhere with `notice`, `openDrawer` and
// `openModal`.

import { type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from "react";
import AppLayout from "@cloudscape-design/components/app-layout";
import Autosuggest, { type AutosuggestProps } from "@cloudscape-design/components/autosuggest";
import BreadcrumbGroup from "@cloudscape-design/components/breadcrumb-group";
import Flashbar, { type FlashbarProps } from "@cloudscape-design/components/flashbar";
import HelpPanel from "@cloudscape-design/components/help-panel";
import SideNavigation, { type SideNavigationProps } from "@cloudscape-design/components/side-navigation";
import TopNavigation from "@cloudscape-design/components/top-navigation";
import { CATEGORIES, Icon, PINNED, ServiceTile, catalogue, category, look, ordered } from "./catalog";
import { type Known, services, useConsole } from "./state";
import type { Browser } from "./types";

/** Where the console is: from the address's #. */
export interface Route {
  page: "home" | "service" | "requests";
  /** The service, or for Requests the filter to start with. */
  name: string;
  path: string;
}

export function routeOf(hash: string): Route {
  const [, page, name, ...rest] = hash.split("/");
  if (page === "s" && name) return { page: "service", name: decodeURIComponent(name), path: rest.join("/") };
  if (page === "requests") return { page: "requests", name: decodeURIComponent(name ?? ""), path: "" };
  return { page: "home", name: "", path: "" };
}

function hashNow(): string {
  return location.hash;
}

function onHash(listen: () => void): () => void {
  addEventListener("hashchange", listen);
  return () => removeEventListener("hashchange", listen);
}

/** Where the console is, kept current. */
export function useRoute(): Route {
  return routeOf(useSyncExternalStore(onHash, hashNow));
}

/** Per service name, its browser, if it has one (S3, SQS). */
export const BROWSERS: Record<string, Browser> = {};

// --- A small store, for what the frame shows on a page's behalf -------------

export interface Store<T> {
  get(): T;
  set(value: T): void;
  use(): T;
}

export function store<T>(initial: T): Store<T> {
  let value = initial;
  const listeners = new Set<() => void>();
  const subscribe = (listen: () => void) => {
    listeners.add(listen);
    return () => {
      listeners.delete(listen);
    };
  };
  return {
    get: () => value,
    set(next) {
      value = next;
      listeners.forEach((listen) => listen());
    },
    use: () => useSyncExternalStore(subscribe, () => value),
  };
}

// --- Notices ----------------------------------------------------------------

const notices = store<FlashbarProps.MessageDefinition[]>([]);
let noticeId = 0;

/** A notice on top of the page, gone after a while or when closed. */
export function notice(text: string, kind: "ok" | "bad" = "ok"): void {
  const id = String(++noticeId);
  const remove = () => notices.set(notices.get().filter((n) => n.id !== id));
  notices.set([
    ...notices.get(),
    { id, type: kind === "ok" ? "success" : "error", content: text, dismissible: true, dismissLabel: "Close", onDismiss: remove },
  ]);
  setTimeout(remove, 6000);
}

// --- The panel on the right, and dialogs ------------------------------------

const drawer = store<{ title: string; content: ReactNode } | null>(null);

export function openDrawer(title: string, content: ReactNode): void {
  drawer.set({ title, content });
}

export function closeDrawer(): void {
  drawer.set(null);
}

/** Whether the panel on the right is open. */
export function drawerOpen(): boolean {
  return drawer.get() !== null;
}

const modal = store<ReactNode>(null);

/** Opens a dialog: `render` gets the function that closes it. */
export function openModal(render: (close: () => void) => ReactNode): void {
  const close = () => modal.set(null);
  modal.set(render(close));
}

/** Which listing each service shows, chosen in its side navigation. */
export const tabs = store<Record<string, number>>({});

// --- Top bar ----------------------------------------------------------------

const LOGO =
  "data:image/svg+xml," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">' +
      '<stop offset="0" stop-color="#ff5f6d"/><stop offset="1" stop-color="#c03a8a"/></linearGradient></defs>' +
      '<rect width="32" height="32" rx="8" fill="url(#g)"/><path transform="translate(4 4)" fill="none" stroke="#fff" stroke-width="2" ' +
      'stroke-linejoin="round" d="M7 18h10.5a4.5 4.5 0 0 0 .6-8.96A6 6 0 0 0 6.6 9.5 4.25 4.25 0 0 0 7 18Z"/></svg>',
  );

/** What the search finds: services, and anything a service holds by name. */
function searchOptions(known: Known, text: string): AutosuggestProps.Option[] {
  const needle = text.trim().toLowerCase();
  if (!needle) return [];
  const found: AutosuggestProps.Option[] = [];
  for (const s of ordered(services(known))) {
    if (`${s.title} ${s.name} ${look(s.name).about}`.toLowerCase().includes(needle)) {
      found.push({ value: `#/s/${s.name}`, label: s.title, description: look(s.name).about, iconSvg: <ServiceTile name={s.name} size={24} /> });
    }
    for (const listing of s.listings) {
      for (const item of listing.items) {
        const name = item.cells[0] ?? "";
        if (!name.toLowerCase().includes(needle)) continue;
        const browser = BROWSERS[s.name];
        const href = browser?.page ? `#/s/${s.name}/${encodeURIComponent(name)}/` : `#/s/${s.name}`;
        found.push({ value: href, label: name, description: `${s.title} · ${listing.title}`, iconSvg: <ServiceTile name={s.name} size={24} /> });
      }
    }
  }
  return found.slice(0, 12);
}

function Search() {
  const known = useConsole();
  const [text, setText] = useState("");
  const box = useRef<AutosuggestProps.Ref>(null);
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        box.current?.focus();
      }
    };
    addEventListener("keydown", keys);
    return () => removeEventListener("keydown", keys);
  }, []);
  return (
    <Autosuggest
      ref={box}
      value={text}
      onChange={({ detail }) => setText(detail.value)}
      onSelect={({ detail }) => {
        location.hash = detail.value;
        setText("");
      }}
      options={searchOptions(known, text)}
      filteringType="manual"
      placeholder="Search services, buckets, queues, roles… (⌘ K)"
      ariaLabel="Search"
      enteredTextLabel={(value) => `Find "${value}"`}
      empty="Nothing here by that name."
      virtualScroll={false}
    />
  );
}

function TopBar() {
  const known = useConsole();
  const health = known.health;
  const account = health ? `Account ${health.account.replace(/(\d{4})(?=\d)/g, "$1-")}` : "";
  return (
    <TopNavigation
      identity={{ href: "#/", title: "ferrocloud", logo: { src: LOGO, alt: "ferrocloud" } }}
      search={<Search />}
      utilities={[
        {
          type: "menu-dropdown",
          text: "Services",
          iconSvg: <Icon name="grid" size={16} />,
          items: catalogue(services(known)).map(({ category: name, services: list }) => ({
            id: name,
            text: name,
            items: list.map((s) => ({
              id: s.name,
              text: s.planned ? `${s.title} (${s.planned})` : s.title,
              description: look(s.name).about,
              href: s.planned ? undefined : `#/s/${s.name}`,
              disabled: Boolean(s.planned),
              iconSvg: <ServiceTile name={s.name} size={20} />,
            })),
          })),
        },
        {
          type: "button",
          text: known.down ? "Not answering" : "Running",
          iconSvg: <span className={`dot ${known.down ? "down" : ""}`} />,
          disableUtilityCollapse: true,
        },
        ...(health && !known.down
          ? [
              {
                // One menu for where requests land, so the name keeps its room.
                type: "menu-dropdown" as const,
                text: health.region,
                description: account,
                items: [
                  { id: "region", text: `Region: ${health.region}` },
                  { id: "account", text: account },
                ],
              },
            ]
          : []),
      ]}
    />
  );
}

/** The bar of pinned services under the top one. */
function Pins() {
  const known = useConsole();
  const have = new Map(services(known).map((s) => [s.name, s.title]));
  return (
    <nav className="pins" aria-label="Pinned services">
      {PINNED.filter((name) => have.has(name)).map((name) => (
        <a key={name} href={`#/s/${name}`}>
          <ServiceTile name={name} size={18} />
          {have.get(name)}
        </a>
      ))}
      <span className="sep" />
      <a href="#/requests" className="muted">
        <Icon name="activity" size={15} />
        Requests
      </a>
      <span className="about">An emulator of AWS's APIs, on this computer</span>
    </nav>
  );
}

// --- A service's navigation -------------------------------------------------

function count(n: number | undefined): ReactNode {
  return n == null ? undefined : <span className="count">{n}</span>;
}

/** On a service's pages, its own navigation: its pages, or what it holds by kind. */
function ServiceNav({ route }: { route: Route }) {
  const known = useConsole();
  const chosen = tabs.use();
  const s = services(known).find((x) => x.name === route.name);
  if (!s) return null;
  const nav = BROWSERS[s.name]?.nav;
  const items: SideNavigationProps.Item[] = [];
  let active = "";
  if (nav) {
    // The first part of the path names the page: `alarms/<name>` is Alarms.
    const at = route.path.split("/")[0];
    for (const n of nav) {
      const href = `#/s/${s.name}${n.path ? `/${n.path}` : ""}`;
      if (n.path === at) active = href;
      const listing = n.listing ? s.listings.find((l) => l.title === n.listing) : undefined;
      const link: SideNavigationProps.Item = { type: "link", text: n.label, href, info: count(listing?.items.length) };
      // Pages under a group go in its section, in the order given.
      const last = items[items.length - 1];
      if (!n.group) items.push(link);
      else if (last?.type === "section" && last.text === n.group) (last.items as SideNavigationProps.Item[]).push(link);
      else items.push({ type: "section", text: n.group, items: [link] });
    }
  } else {
    s.listings.forEach((l, i) => {
      const href = `#/s/${s.name}#${i}`;
      if (i === (chosen[s.name] ?? 0) && !route.path) active = href;
      items.push({ type: "link", text: l.title, href, info: count(l.items.length) });
    });
  }
  items.push({ type: "divider" }, { type: "link", text: `Requests to ${s.title}`, href: `#/requests/${s.name}` });
  return (
    <SideNavigation
      header={{ text: s.title, href: `#/s/${s.name}` }}
      activeHref={active}
      items={items}
      onFollow={(e) => {
        const [base, tab] = e.detail.href.split("#").slice(1);
        if (tab === undefined) return;
        // A listing of the service: remembered, then its page.
        e.preventDefault();
        tabs.set({ ...tabs.get(), [s.name]: Number(tab) });
        location.hash = `#${base}`;
      }}
    />
  );
}

// --- The frame --------------------------------------------------------------

/** `Console Home › S3 › Buckets`: links, the last one where you are. */
export function Crumbs({ parts }: { parts: [string, string | null][] }) {
  const items = [{ text: "Console Home", href: "#/" }, ...parts.map(([text, href]) => ({ text, href: href ?? "#" }))];
  return <BreadcrumbGroup items={items} ariaLabel="Breadcrumbs" />;
}

export function Frame({ route, children }: { route: Route; children: ReactNode }) {
  const known = useConsole();
  const flash = notices.use();
  const panel = drawer.use();
  const dialog = modal.use();
  const withSide = route.page === "service" && services(known).some((s) => s.name === route.name);
  // A new page closes what the last one opened.
  const where = `${route.page}/${route.name}/${route.path}`;
  useEffect(() => {
    closeDrawer();
    modal.set(null);
    window.scrollTo(0, 0);
  }, [where]);
  return (
    <>
      <div id="top">
        <TopBar />
        <Pins />
      </div>
      <AppLayout
        headerSelector="#top"
        navigation={withSide ? <ServiceNav route={route} /> : undefined}
        navigationHide={!withSide}
        notifications={<Flashbar items={flash} stackItems={flash.length > 2} />}
        tools={panel ? <HelpPanel header={<h2>{panel.title}</h2>}>{panel.content}</HelpPanel> : undefined}
        toolsHide={!panel}
        toolsOpen={Boolean(panel)}
        toolsWidth={460}
        onToolsChange={({ detail }) => {
          if (!detail.open) closeDrawer();
        }}
        content={children}
        contentType="default"
        maxContentWidth={Number.MAX_VALUE}
        ariaLabels={{ navigation: "This service", tools: "Details", toolsClose: "Close", navigationClose: "Close", navigationToggle: "Open" }}
      />
      {dialog}
    </>
  );
}

export { CATEGORIES, category };
