// What the console knows of the emulator, refreshed in the background,
// and how pages ask for more. Pages read it with `useConsole()` and draw
// again whenever it changes.

import { useSyncExternalStore } from "react";
import type { Health, Inventory, RequestEvent, ServiceInventory } from "./types";

export const API = "/_ferrocloud/";

const REFRESH_MS = 2000;
const REQUESTS_MS = 1000;
/** The most requests the console keeps, like the emulator. */
const KEEP = 1000;

export interface Known {
  health: Health | null;
  down: boolean;
  inventory: Inventory | null;
  requests: RequestEvent[];
  /** The ID of the newest request seen. */
  last: number;
}

/** What's known now; replaced, never changed, so React sees each change. */
export let state: Known = { health: null, down: false, inventory: null, requests: [], last: 0 };

const listeners = new Set<() => void>();

function set(change: Partial<Known>): void {
  state = { ...state, ...change };
  listeners.forEach((listen) => listen());
}

function subscribe(listen: () => void): () => void {
  listeners.add(listen);
  return () => listeners.delete(listen);
}

/** What's known, kept current: the component draws again when it changes. */
export function useConsole(): Known {
  return useSyncExternalStore(subscribe, () => state);
}

export async function get<T>(path: string): Promise<T> {
  const response = await fetch(API + path, { cache: "no-store" });
  if (!response.ok) throw new Error(`${path}: ${response.status}`);
  return (await response.json()) as T;
}

export function services(known: Known = state): ServiceInventory[] {
  return known.inventory?.services ?? [];
}

export function service(name: string, known: Known = state): ServiceInventory | undefined {
  return services(known).find((s) => s.name === name);
}

/** Whether any of `fields` holds `filter`. */
export function matches(filter: string, fields: unknown[]): boolean {
  const needle = filter.trim().toLowerCase();
  return !needle || fields.some((f) => String(f).toLowerCase().includes(needle));
}

async function loadInventory(): Promise<void> {
  try {
    const [health, inventory] = await Promise.all([get<Health>("health"), get<Inventory>("inventory")]);
    const changed = JSON.stringify(inventory) !== JSON.stringify(state.inventory);
    const healthChanged = JSON.stringify(health) !== JSON.stringify(state.health);
    if (changed || healthChanged || state.down) set({ health, inventory: changed ? inventory : state.inventory, down: false });
  } catch {
    if (!state.down) set({ down: true });
  }
}

async function loadRequests(): Promise<void> {
  try {
    const answer = await get<{ last: number; requests: RequestEvent[] }>(`requests?after=${state.last}`);
    // A reset starts the count again.
    if (answer.last < state.last) {
      set({ requests: [], last: 0 });
      return;
    }
    if (answer.requests.length) {
      set({
        requests: state.requests.concat(answer.requests).slice(-KEEP),
        last: answer.requests[answer.requests.length - 1].id,
      });
    }
  } catch {
    // The inventory says when the emulator is down.
  }
}

/** Runs `load` now and every `ms` while the tab is visible. */
function every(ms: number, load: () => Promise<void>): void {
  void load();
  setInterval(() => {
    if (document.visibilityState === "visible") void load();
  }, ms);
}

/** Starts keeping the data fresh. */
export function startLoading(): void {
  every(REFRESH_MS, loadInventory);
  every(REQUESTS_MS, loadRequests);
}

/** Asks for the inventory now, after a change the page made. */
export function refreshNow(): void {
  void loadInventory();
}
