---
name: console
description: How ferrocloud's web console is built and designed - TypeScript today, moving to React with Cloudscape's components, the committed esbuild bundle, the Cloudscape-like look and where the licensing line is, the building blocks (dialog, form, table, menu), mockups first, and checking it in a browser. Use for any change under console/.
---

# The web console

Served by ferrocloud at `/_ferrocloud/console/`. DESIGN.md's "The web
console" has the what and why; this is the how.

## Moving to React

Decided: the console moves to React and TypeScript with Cloudscape's own
components (`@cloudscape-design/components`, `@cloudscape-design/global-styles`,
Apache-2.0). Until that's done, the files below are the console. When
doing the move:

- Use Cloudscape's components rather than hand-built ones: `AppLayout`,
  `TopNavigation`, `SideNavigation`, `BreadcrumbGroup`, `Table` (with
  `useCollection` for sorting, paging and filtering, and
  `CollectionPreferences` for the ⚙ columns), `ButtonDropdown` for
  Actions and Create, `Modal`, `Form`/`FormField`, `Tiles`, `Tabs`,
  `Flashbar`.
- Keep the routes (`#/s/s3/...`, `#/requests`), the admin API calls,
  and the rule that actions go through the real AWS APIs.
- Override Cloudscape's font with the system font stack, and check the
  built CSS has no Amazon Ember. Our own logo and icons, never AWS's.
- Bundle with esbuild into committed files (`console.js`, `console.css`),
  minified, built into the program as now. Keep the bundle size in the
  PR description.
- Rebuild step 2's tables and menus (branch `console-step2`) with
  `Table` and `ButtonDropdown` rather than porting `table.ts`/`menu.ts`.
- Update `console/NOTICE` for the Cloudscape packages, and this skill.

## Files

TypeScript in `console/`, one file per job, listed in `main.ts`'s note:

| File | Job |
| --- | --- |
| `main.ts` | Start, routing by `#`, keeping data fresh |
| `types.ts` | The admin API's shapes; `Browser` (a service's own pages) |
| `dom.ts` | `h()` to build elements, `fill()`, `$()` |
| `state.ts` | What's known, and fetching |
| `catalog.ts` | How services look: tiles, icons (our own), categories |
| `frame.ts` | The frame: top bar, navigation (a service's own with `Browser.nav`), breadcrumbs, `container()` panels, notices, drawer, `table()` (with checkbox selection; `keep` keeps choices that are only filtered out) |
| `dialog.ts`, `form.ts` | Dialogs in the page, `confirmDanger` (type a word to confirm); form fields |
| `table.ts`, `menu.ts` | On the `console-step2` branch only: sortable tables with chosen columns; drop-down menus |
| `home.ts`, `service.ts`, `requests.ts` | Console Home, a service's page, the request log |
| `s3.ts`, `sqs.ts` | Those services' own pages |
| `dynamodb.ts` | DynamoDB's pages: tables, Create table, a table's tabs |
| `items.ts` | A table's items: scan and query, the item editor (form and JSON) |
| `monitoring.ts` | The Monitoring tab: CloudWatch graphs, the resource's alarms |
| `graphs.ts` | Graphs in SVG, sparklines, time ranges, reading `GetMetricData` and `ListMetrics` |
| `alarms.ts` | Create or edit an alarm, set its state, CloudWatch's Alarms page |
| `cloudwatch.ts`, `metrics.ts`, `dashboards.ts` | CloudWatch's pages: Overview, Metrics, Dashboards |
| `rds.ts`, `databases.ts`, `database.ts` | RDS's pages: Dashboard, Snapshots, groups; the databases list, Create database and the actions; one database's page and tabs |
| `aws.ts` | Calls to a service's JSON API (`x-amz-target`) or query API (`query`, form in and XML out, read with `field` and `items`), for pages that change things |

Rules:

- No framework, no runtime dependencies. esbuild and TypeScript are the
  only dev dependencies.
- Everything a page does goes through the real AWS APIs (signed with
  dummy credentials), so it shows in the request log; reads that AWS has
  no way to do without side effects use `/_ferrocloud/browse/...`.
- Never the browser's `prompt`, `confirm` or `alert`: use `dialog.ts`.
  What can't be undone asks for a typed word (the resource's name,
  `purge`, `permanently delete`).
- Tables use `table()` in `frame.ts` (or `table.ts` once step 2 lands); don't hand-build one.
- `localStorage` only for per-browser conveniences, always in try/catch.

## Building

```bash
cd console
npm ci
npm run check   # tsc, types only
npm run build   # esbuild → console.js
```

Commit `console.js` with the `.ts` change. CI fails when it's stale.
The Rust program builds the files in with `include_str!`, so rebuild
ferrocloud to see a change.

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
- Light and dark, from the system, with the colours as CSS variables on
  `:root`.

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
