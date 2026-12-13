---
name: console
description: How ferrocloud's web console is built and designed - React and TypeScript with Cloudscape's components, the committed esbuild bundle, the Cloudscape look and where the licensing line is, the shared pieces (DataTable, FormModal, confirmDanger, the drawer), mockups first, and checking it in a browser. Use for any change under console/.
---

# The web console

Served by ferrocloud at `/_ferrocloud/console/`. DESIGN.md's "The web
console" has the what and why; this is the how.

## How it's built

React and TypeScript with Cloudscape's own components
(`@cloudscape-design/components`, `@cloudscape-design/collection-hooks`,
`@cloudscape-design/global-styles`, Apache-2.0), bundled by esbuild into
committed `console.js` and `console.css`. A page talks to the emulator
with `fetch`: the admin API (`/_ferrocloud/...`) for what's there, and
the real AWS APIs for what it does. There is no server-side rendering.

- Cloudscape's components rather than hand-built ones: `AppLayout`,
  `TopNavigation`, `SideNavigation`, `BreadcrumbGroup`, `Table` (through
  `DataTable` in `ui.tsx`), `ButtonDropdown` for Actions and Create,
  `Modal` (through `FormModal` and `confirmDanger`), `Form`/`FormField`,
  `Tiles`, `Tabs`, `SegmentedControl`, `Flashbar`, `HelpPanel` for the
  drawer.
- Cloudscape's font is replaced by the system font stack with
  `applyTheme` in `main.tsx`, and `index-base.css` brings no font files:
  check the built CSS has no Amazon Ember. Our own logo and icons.
- Graphs are our own SVG (`graphs.tsx`), not Cloudscape's charts.

## Files

Flat in `console/`, one file per page or job, listed in `main.tsx`'s note:

| File | Job |
| --- | --- |
| `main.tsx` | Start: the theme, the services' pages, routing to a page |
| `state.ts` | What's known (health, inventory, requests), polled; `useConsole()` to read it |
| `types.ts` | The admin API's shapes; `Browser` (a service's own pages) |
| `format.ts` | Numbers, bytes, times; `copy()` to the clipboard |
| `catalog.tsx` | How services look: tiles, icons (our own), categories |
| `frame.tsx` | The frame: routing by `#`, top bar, pins, side navigation (a service's own with `Browser.nav`, in groups with `group`), breadcrumbs, notices, the drawer and dialogs (`openDrawer`, `openModal`) |
| `ui.tsx` | Shared pieces: `PageHeader`, `Empty`, `Facts`, `Copyable`, `Code`, `FormModal`, `confirmDanger` (type a word to confirm), `DataTable` (filter, sort, pages, ⚙ columns, selection), `useEvery` |
| `home.tsx`, `service.tsx`, `requests.tsx` | Console Home, a service's listing, the request log |
| `s3.tsx`, `sqs.tsx` | Those services' own pages |
| `dynamodb.tsx` | DynamoDB's pages: tables, Create table, a table's tabs, `Tags` |
| `items.tsx` | A table's items: scan and query, the item editor (form and JSON) |
| `monitoring.tsx` | The Monitoring tab: CloudWatch graphs, the resource's alarms |
| `graphs.tsx` | Graphs in SVG, sparklines, time ranges, reading `GetMetricData` and `ListMetrics` |
| `alarms.tsx` | Create or edit an alarm, set its state, CloudWatch's Alarms page |
| `cloudwatch.tsx`, `metrics.tsx`, `dashboards.tsx` | CloudWatch's pages: Overview, Metrics, Dashboards |
| `rds.tsx`, `databases.tsx`, `database.tsx` | RDS's pages: Dashboard, Snapshots, groups; the databases list, Create database and the actions; one database's page and tabs |
| `ec2.tsx`, `instances.tsx`, `instance.tsx`, `vpc.tsx` | EC2's pages: Dashboard, AMIs, Key pairs, Security groups and what they share (`listed`, `nameOf`, `StateLabel`); Instances with Instance state and Actions, Launch an instance; one instance's page and tabs; Your VPCs, Subnets, Route tables, Internet gateways |
| `aws.ts` | Calls to a service's JSON API (`x-amz-target`) or query API (`query`, form in and XML out, read with `field` and `items`; `ec2` for EC2's own, in a resource's region) |
| `style.css` | What's ours on top of Cloudscape: tiles, pins, Home's panels, graphs, a few layouts |

Rules:

- Runtime dependencies are React and Cloudscape's packages only; add
  another only with a reason, and list it in `console/NOTICE`.
- Pages draw from state: read the inventory with `useConsole()`, keep
  what the page loads in `useState`, and never touch the DOM by hand.
- Everything a page does goes through the real AWS APIs (signed with
  dummy credentials), so it shows in the request log; reads that AWS has
  no way to do without side effects use `/_ferrocloud/browse/...`.
- Never the browser's `prompt`, `confirm` or `alert`: use `FormModal` or
  `confirmDanger`. What can't be undone asks for a typed word (the
  resource's name, `purge`, `delete me`).
- Tables use `DataTable`; don't build one from `Table` by hand.
- `localStorage` only for per-browser conveniences (a table's columns
  and page size), always in try/catch.

## Building

```bash
cd console
npm ci
npm run check   # tsc, types only
npm run build   # esbuild → console.js and console.css
```

Commit `console.js` and `console.css` with the source change. CI fails
when they're stale. The Rust program builds the files in with
`include_str!`, so rebuild ferrocloud to see a change; or serve
`console/` in front of a running ferrocloud while working.

## The look

As close as possible to the cloud console people know, with nothing
that isn't ours (also in `console/NOTICE`):

- **Follow closely:** layout and patterns (dark top bar, Services menu,
  search, breadcrumbs, side navigation, panels with a count in the
  title, tables with selection, Actions menus, paging, full-page create
  forms, delete dialogs asking for the name, flash notices, tabs on a
  resource's page); Cloudscape's tokens: colours, spacing, type scale,
  radius, pill buttons with an orange primary, focus rings. Cloudscape
  is Apache-2.0; keep its notice.
- **Never:** the AWS logo or smile, "Amazon Web Services" as our name,
  AWS service or architecture icons, the Amazon Ember typeface (use the
  system font stack), anything that could pass for an AWS sign-in or
  account page. The console is ferrocloud, says it's an emulator of
  AWS's APIs, and uses its own name, logo and icons.
- Light and dark, from the system: Cloudscape's `applyMode`, and our
  colours as CSS variables on `:root` and `.awsui-dark-mode`.

## Working on a screen

1. **Mockup first**, light and dark, in `docs/mockups/` (`make.py`
   writes pages from one frame and `shell.css`; render with Playwright).
   Agree on it in the issue before building.
2. Build it with the pieces above.
3. Check it in Chromium with seeded data: start ferrocloud with
   `--ephemeral`, create buckets, objects, queues and messages with
   curl or the CLI, drive the pages with Playwright, and fail on any
   page error. Try the actions for real (create, delete many, purge).
4. Screenshots at deviceScaleFactor 2 for the docs.
5. Bump `VERSION`.
