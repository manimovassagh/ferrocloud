// Pieces the pages share, over Cloudscape's components: a page's header,
// a table with finding, sorting, pages and chosen columns, the empty
// state, dialogs with a main button (and the one that asks for a typed
// word before something that can't be undone), facts as label and value.

import { Fragment, type ReactNode, isValidElement, useEffect, useRef, useState } from "react";
import { useCollection } from "@cloudscape-design/collection-hooks";
import Alert from "@cloudscape-design/components/alert";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import CollectionPreferences, { type CollectionPreferencesProps } from "@cloudscape-design/components/collection-preferences";
import CopyToClipboard from "@cloudscape-design/components/copy-to-clipboard";
import FormField from "@cloudscape-design/components/form-field";
import Header from "@cloudscape-design/components/header";
import Input from "@cloudscape-design/components/input";
import KeyValuePairs from "@cloudscape-design/components/key-value-pairs";
import Modal from "@cloudscape-design/components/modal";
import Pagination from "@cloudscape-design/components/pagination";
import SpaceBetween from "@cloudscape-design/components/space-between";
import Table, { type TableProps } from "@cloudscape-design/components/table";
import TextFilter from "@cloudscape-design/components/text-filter";
import { ServiceTile } from "./catalog";
import { openModal } from "./frame";

/** Buttons in a row with Cloudscape's gap; a fragment's buttons count one by one. */
export function Buttons({ children }: { children: ReactNode }) {
  const inner = isValidElement<{ children?: ReactNode }>(children) && children.type === Fragment ? children.props.children : children;
  return (
    <SpaceBetween direction="horizontal" size="xs">
      {inner}
    </SpaceBetween>
  );
}

/** A page's title with its service's tile, a line under it, and buttons. */
export function PageHeader({ title, service, about, actions, counter }: { title: ReactNode; service?: string; about?: ReactNode; actions?: ReactNode; counter?: string }) {
  return (
    <Header
      variant="h1"
      description={about}
      counter={counter}
      actions={actions ? <Buttons>{actions}</Buttons> : undefined}
    >
      {service ? (
        <span className="with-tile">
          <ServiceTile name={service} size={36} />
          {title}
        </span>
      ) : (
        title
      )}
    </Header>
  );
}

/** What an empty table says: a title, a line, and a command or a button. */
export function Empty({ title, line, command, action }: { title: string; line?: ReactNode; command?: string; action?: ReactNode }) {
  return (
    <Box textAlign="center" color="inherit" padding={{ vertical: "l" }}>
      <SpaceBetween size="xs">
        <Box variant="strong" color="inherit">
          {title}
        </Box>
        {line ? <Box variant="p" color="text-body-secondary">{line}</Box> : null}
        {command ? <Box variant="code">{command}</Box> : null}
        {action}
      </SpaceBetween>
    </Box>
  );
}

/** Text with a button that copies it. */
export function Copyable({ text, mono = true, label }: { text: string; mono?: boolean; label?: string }) {
  return (
    <CopyToClipboard
      variant="inline"
      textToCopy={text}
      textToDisplay={mono ? <span className="mono">{label ?? text}</span> : (label ?? text)}
      copyButtonAriaLabel="Copy"
      copySuccessText="Copied"
      copyErrorText="Couldn't copy"
    />
  );
}

/** Facts as label and value, in `columns` columns. */
export function Facts({ items, columns = 1 }: { items: [string, ReactNode][]; columns?: 1 | 2 | 3 | 4 }) {
  return (
    <KeyValuePairs
      columns={columns}
      items={items.filter(([, v]) => v !== null && v !== undefined && v !== "").map(([label, value]) => ({ label, value }))}
    />
  );
}

/** Code or a body, in a box that keeps its lines. */
export function Code({ children }: { children: ReactNode }) {
  return <pre className="code">{children}</pre>;
}

/** Runs `run` every `ms` while the page shows and the tab is visible. */
export function useEvery(ms: number, run: () => void): void {
  const latest = useRef(run);
  latest.current = run;
  useEffect(() => {
    const id = setInterval(() => {
      if (document.visibilityState === "visible") latest.current();
    }, ms);
    return () => clearInterval(id);
  }, [ms]);
}

// --- Dialogs ----------------------------------------------------------------

interface ModalOptions {
  title: string;
  /** The main button's label: "Delete", "Create bucket". */
  action: string;
  danger?: boolean;
  /** The main button is off while this is true. */
  disabled?: boolean;
  size?: "small" | "medium" | "large";
  close(): void;
  /** Called on the main button; resolve to close, throw to stay open with the error shown. */
  confirm(): Promise<void> | void;
  children: ReactNode;
}

/** A dialog with Cancel and one main button; Enter presses it. */
export function FormModal(options: ModalOptions) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const go = async () => {
    if (busy || options.disabled) return;
    setBusy(true);
    setProblem("");
    try {
      await options.confirm();
      options.close();
    } catch (e) {
      setProblem((e as Error).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      visible
      size={options.size ?? "medium"}
      header={options.title}
      onDismiss={options.close}
      closeAriaLabel="Close"
      footer={
        <Box float="right">
          <SpaceBetween direction="horizontal" size="xs">
            <Button variant="link" onClick={options.close}>
              Cancel
            </Button>
            <Button variant="primary" loading={busy} disabled={options.disabled} onClick={() => void go()}>
              {options.action}
            </Button>
          </SpaceBetween>
        </Box>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void go();
        }}
      >
        <SpaceBetween size="m">
          {problem ? <Alert type="error">{problem}</Alert> : null}
          {options.children}
        </SpaceBetween>
        {/* Enter in a field sends the form. */}
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

interface DangerOptions {
  title: string;
  warning: ReactNode;
  /** The word to type before the button turns on. */
  typeName?: string;
  action: string;
  run(): Promise<void>;
  /** More in the dialog, under the warning. */
  extra?: ReactNode;
}

function DangerModal({ options, close }: { options: DangerOptions; close(): void }) {
  const [typed, setTyped] = useState("");
  return (
    <FormModal
      title={options.title}
      action={options.action}
      danger
      disabled={Boolean(options.typeName) && typed !== options.typeName}
      close={close}
      confirm={options.run}
    >
      <Alert type="warning">{options.warning}</Alert>
      {options.extra}
      {options.typeName ? (
        <FormField label={`To confirm, type "${options.typeName}" in the field.`}>
          <Input value={typed} onChange={({ detail }) => setTyped(detail.value)} placeholder={options.typeName} autoFocus ariaLabel="Confirm" />
        </FormField>
      ) : null}
    </FormModal>
  );
}

/**
 * Asks before something that can't be undone. With `typeName`, the button
 * waits until that word is typed, as cloud consoles ask for a delete.
 */
export function confirmDanger(options: DangerOptions): void {
  openModal((close) => <DangerModal options={options} close={close} />);
}

// --- Tables -----------------------------------------------------------------

/** One column: what it's called and how a row shows in it. */
export interface Column<T> {
  id: string;
  header: string;
  cell(item: T): ReactNode;
  /** What it sorts by, when it can. */
  sort?(item: T): string | number;
  /** Hidden until chosen in the ⚙ menu. */
  hidden?: boolean;
  width?: number;
}

interface TableOptions<T> {
  /** Remembers this table's chosen columns and page size under this name. */
  id: string;
  items: T[];
  columns: Column<T>[];
  trackBy(item: T): string;
  title: string;
  /** Shown after the title, e.g. "(12)". Defaults to the number of items. */
  counter?: string;
  description?: ReactNode;
  actions?: ReactNode;
  info?: ReactNode;
  /** The words the filter looks in. Without it, no filter box. */
  filterText?(item: T): string;
  filterPlaceholder?: string;
  /** The filter's text to start with. */
  initialFilter?: string;
  empty: ReactNode;
  select?: "single" | "multi";
  selected?: T[];
  onSelect?(items: T[]): void;
  /** Clicking a row (not its checkbox). */
  onOpen?(item: T): void;
  /** Which row is open, to mark it. */
  opened?: string | null;
  loading?: boolean;
  loadingText?: string;
  variant?: TableProps.Variant;
  /** Rows a page; the ⚙ menu changes it. */
  pageSize?: number;
  /** More under the table (Load more). */
  footer?: ReactNode;
  /** Keeps the order given, with no sorting. */
  unsorted?: boolean;
  wrapLines?: boolean;
}

interface Preferences {
  pageSize: number;
  /** Columns turned off; new ones show (a table's columns can grow, as an item explorer's do). */
  hidden: string[];
}

function remembered(id: string, fallback: Preferences): Preferences {
  try {
    const saved = JSON.parse(localStorage.getItem(`ferrocloud.table.${id}`) ?? "null");
    if (saved && typeof saved.pageSize === "number" && Array.isArray(saved.hidden)) return saved;
  } catch {
    // No storage here (a private window): the defaults.
  }
  return fallback;
}

function remember(id: string, value: Preferences): void {
  try {
    localStorage.setItem(`ferrocloud.table.${id}`, JSON.stringify(value));
  } catch {
    // Remembering is only a convenience.
  }
}

/** A table: a filter box, sorting by a column, pages, and the ⚙ menu for columns and page size. */
export function DataTable<T>(o: TableOptions<T>) {
  const [prefs, setPrefs] = useState<Preferences>(() =>
    remembered(o.id, { pageSize: o.pageSize ?? 50, hidden: o.columns.filter((c) => c.hidden).map((c) => c.id) }),
  );
  const { items, collectionProps, filterProps, paginationProps, filteredItemsCount } = useCollection(o.items, {
    filtering: o.filterText
      ? {
          filteringFunction: (item, text) => !text.trim() || o.filterText!(item).toLowerCase().includes(text.trim().toLowerCase()),
          defaultFilteringText: o.initialFilter,
          empty: o.empty,
          noMatch: <Empty title="Nothing matches the filter" />,
        }
      : { empty: o.empty },
    sorting: o.unsorted ? undefined : {},
    pagination: { pageSize: prefs.pageSize },
    selection: o.select ? { trackBy: (item) => o.trackBy(item), keepSelection: true } : undefined,
  });
  const columns: TableProps.ColumnDefinition<T>[] = o.columns.map((c) => ({
    id: c.id,
    header: c.header,
    cell: c.cell,
    sortingComparator: c.sort
      ? (a: T, b: T) => {
          const x = c.sort!(a);
          const y = c.sort!(b);
          return typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true });
        }
      : undefined,
    sortingField: c.sort ? c.id : undefined,
    width: c.width,
  }));
  const display = o.columns.map((c) => ({ id: c.id, visible: !prefs.hidden.includes(c.id) }));
  const counter = o.counter ?? `(${o.items.length})`;
  const filterLabel = o.filterText && filteredItemsCount !== undefined && filterProps.filteringText ? `${filteredItemsCount} found` : undefined;
  return (
    <Table
      {...collectionProps}
      items={items}
      columnDefinitions={columns}
      columnDisplay={display}
      trackBy={(item) => o.trackBy(item)}
      variant={o.variant ?? "container"}
      loading={o.loading}
      loadingText={o.loadingText ?? "Loading"}
      wrapLines={o.wrapLines}
      selectionType={o.select}
      selectedItems={o.select ? (o.selected ?? []) : undefined}
      onSelectionChange={o.select ? ({ detail }) => o.onSelect?.(detail.selectedItems) : undefined}
      onRowClick={o.onOpen ? ({ detail }) => o.onOpen!(detail.item) : undefined}
      ariaLabels={{
        selectionGroupLabel: "Choose",
        allItemsSelectionLabel: () => "Choose all",
        itemSelectionLabel: (_, item) => `Choose ${o.trackBy(item)}`,
        tableLabel: o.title,
      }}
      header={
        <Header
          counter={counter}
          description={o.description}
          info={o.info}
          actions={o.actions ? <Buttons>{o.actions}</Buttons> : undefined}
        >
          {o.title}
        </Header>
      }
      filter={
        o.filterText ? (
          <TextFilter
            {...filterProps}
            filteringPlaceholder={o.filterPlaceholder ?? "Find by name"}
            filteringAriaLabel={o.filterPlaceholder ?? "Find by name"}
            countText={filterLabel}
          />
        ) : undefined
      }
      pagination={<Pagination {...paginationProps} ariaLabels={{ nextPageLabel: "Next page", previousPageLabel: "Previous page", pageLabel: (n) => `Page ${n}` }} />}
      preferences={
        <CollectionPreferences
          title="Preferences"
          confirmLabel="Confirm"
          cancelLabel="Cancel"
          preferences={{ pageSize: prefs.pageSize, contentDisplay: display }}
          pageSizePreference={{
            title: "Rows a page",
            options: [10, 25, 50, 100].map((n) => ({ value: n, label: `${n} rows` })),
          }}
          contentDisplayPreference={{
            title: "Columns",
            options: o.columns.map((c) => ({ id: c.id, label: c.header, alwaysVisible: c === o.columns[0] })),
          }}
          onConfirm={({ detail }: { detail: CollectionPreferencesProps.Preferences }) => {
            const next = {
              pageSize: detail.pageSize ?? prefs.pageSize,
              hidden: (detail.contentDisplay ?? []).filter((c) => !c.visible).map((c) => c.id),
            };
            setPrefs(next);
            remember(o.id, next);
          }}
        />
      }
      footer={o.footer}
      empty={o.empty}
    />
  );
}
