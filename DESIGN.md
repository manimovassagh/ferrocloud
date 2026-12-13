# ferrocloud design

What ferrocloud is, how it's built, what's done, and what's next. It
collects what was decided while ferrocloud grew inside Ferrodock, so the
work here goes on without doing any of it twice.

- [What it is](#what-it-is)
- [Principles](#principles)
- [Where it stands](#where-it-stands)
- [Architecture](#architecture)
- [The admin API](#the-admin-api)
- [The web console](#the-web-console)
- [Testing](#testing)
- [Releases](#releases)
- [How real each service is](#how-real-each-service-is)
- [Roadmap](#roadmap)
- [Lessons learned](#lessons-learned)

## What it is

A local emulator of AWS's APIs, written in Rust, for building and testing
against AWS without an account:

- **One small program.** About 3 MB, static (musl), SQLite compiled in.
  As an image it's `FROM scratch` with that one file.
- **Real wire protocols.** The AWS CLI, the SDKs, Terraform and CDK work
  unchanged; they only need the endpoint (`AWS_ENDPOINT_URL`). Any
  credentials are accepted.
- **One port**, 4566, conventional for AWS emulators. Each request is
  matched to its service the way AWS does it.
- **A web console** in the browser, laid out like a cloud console, that
  shows what each service holds and every request it answered.
- **Runs anywhere a container runs**: on its own, in docker compose, in
  any CI's services, and in Ferrodock like any other container.

### From a terminal

Installed with `install.sh` (macOS, Linux) or the release's `.zip`
(Windows), it's driven from the terminal, and the console is a page in
the browser: there's no desktop app.

```bash
ferrocloud start     # listens on 127.0.0.1:4566, opens the console
ferrocloud status    # running? where?
ferrocloud open      # the console in the browser
ferrocloud reset     # delete everything it holds
```

- `start` keeps data in the system's app data folder (macOS
  `~/Library/Application Support/ferrocloud`, Linux
  `$XDG_DATA_HOME/ferrocloud` or `~/.local/share/ferrocloud`, Windows
  `%APPDATA%\ferrocloud`), prints the endpoint and the variables to
  export, and stops on Ctrl-C. If one is already running on the port it
  only opens the console.
- The browser isn't opened with `--no-open`, with
  `FERROCLOUD_NO_BROWSER`, or on a Linux without a desktop.
- `status`, `open` and `reset` talk to the running one over HTTP, through
  the admin API.

### In a container

The bare `ferrocloud` is what the image runs: it listens on `0.0.0.0`
and keeps data in memory unless `--data` is given (the image sets
`FERROCLOUD_DATA=/var/lib/ferrocloud`, a volume).

Options: `--port` (`FERROCLOUD_PORT`), `--host`, `--data <DIR>`
(`FERROCLOUD_DATA`), `--ephemeral` (memory only, even with `--data`),
`--no-open`, `--check` (asks the instance on that port whether it's up:
the image's health check, with no other tool needed).

## Principles

These were agreed on; keep them unless the issue that changes one says
why.

1. **Cores without AWS.** Object storage, queues, and later tables and
   secrets are each written once with nothing AWS-specific inside. The
   AWS API is a thin layer on top. Google Cloud and Azure can be added
   later on the same cores (roadmap, "Later").
2. **Backed by real things where they exist.** Lambda, ECS, EKS, RDS
   and ElastiCache run as real containers (or k3s clusters) on a
   container engine, rather than being imitated.
3. **Everyday operations first.** Each service starts with what people
   use day to day. `/_ferrocloud/services`, the README and the docs say
   exactly which operations work; an unsupported one answers with an
   error that says so and where to look.
4. **Kept, not enforced.** IAM policies, bucket policies, CORS and the
   like are stored and given back exactly, but every request is allowed.
   Signatures aren't checked.
5. **Compatibility is tested with the real tools.** Every service's
   everyday commands run through the real AWS CLI in CI (`tests/aws-cli.sh`),
   against the built image.
6. **Close to the cloud console people know, with nothing that isn't
   ours.** See [The web console](#the-web-console).
7. **Small and dependency-light.** hyper, tokio, rusqlite (bundled),
   serde. No web framework, no AWS SDK inside the emulator.

## Where it stands

Version 0.17.0: twelve services, RDS's databases real servers, EC2's
instances real Linux machines and Lambda's functions real code in
containers, CloudWatch Logs holding what they print, and DynamoDB's,
CloudWatch's, RDS's and EC2's own pages in the console, which is React
with Cloudscape's components.

| Service | What works |
| --- | --- |
| S3 | Buckets, objects of any size (streamed to disk), uploads in parts, copying, versions, tags, metadata, presigned URLs; buckets by path (`localhost:4566/photos`) or by host (`photos.localhost:4566`). Bucket settings (CORS, policy, lifecycle, website…) are kept and given back. 72 operations |
| SQS | Standard and FIFO queues (message groups, deduplication by ID or by content), long polling, batches of up to ten, visibility timeouts and delays, dead-letter queues, message attributes with the MD5s the SDKs check, tags; in both the JSON and the query protocol. 18 operations |
| IAM | Roles, users, managed policies with versions, inline and attached policies, instance profiles, access keys, tags. 58 operations |
| STS | `GetCallerIdentity`, `GetSessionToken`, `AssumeRole`, `AssumeRoleWithWebIdentity` |
| Secrets Manager | Secrets with string or binary values, versions with `AWSCURRENT`/`AWSPREVIOUS` and custom stages, idempotent `ClientRequestToken`, by name, ARN or partial ARN; delete with a recovery window or at once, restore; filters, tags, batch get, random passwords. Resource policies and KMS keys kept. 18 operations |
| SSM Parameter Store | `String`, `StringList` and `SecureString` parameters; versions, history, labels and selectors (`name:3`, `name:label`); paths, recursive, paged by ten; filters, tags. A `SecureString` read without decryption is opaque. AWS's public parameters for the newest AMIs (`/aws/service/…`). KMS keys, tiers and policies kept. 13 operations |
| DynamoDB | Tables with a partition key and an optional sort key; items with every type, exact decimal numbers; conditions, update expressions (`SET`, `REMOVE`, `ADD`, `DELETE`, `if_not_exists`, `list_append`), projections, and the older `Expected`/`KeyConditions`/`AttributeUpdates` forms; queries and scans with filters, paging (`Limit`, 1 MB pages) and parallel segments; global and local secondary indexes with their projections; batches; transactions that happen whole or not at all, with `CancellationReasons`; TTL; tags. Capacity, streams, encryption and point-in-time recovery settings are kept. 24 operations |
| CloudWatch | `PutMetricData` (values, value lists, statistic sets), `GetMetricStatistics`, `GetMetricData` with percentiles and metric math, `ListMetrics`; metric alarms evaluated for real (datapoints to alarm, missing data treated four ways, `SetAlarmState`), their history, tags; dashboards. ferrocloud's own metrics: requests, errors and latency per service and operation, `AWS/S3`, `AWS/SQS`, `AWS/DynamoDB`, `AWS/RDS`, `AWS/EC2`, `AWS/Lambda`. In RPC v2 CBOR, JSON 1.0 and the query protocol. 19 operations |
| CloudWatch Logs | Log groups and streams; `PutLogEvents` with AWS's checks (order, too old, too new, retention), `GetLogEvents` both ways with tokens, `FilterLogEvents` with filter patterns (terms, `?`, `-`, quoted text, JSON conditions, space-separated fields), so `aws logs tail` and `--follow` work; Insights queries (`fields`, `filter`, `stats` by `bin()` and fields, `sort`, `limit`, `display`); metric filters writing to CloudWatch; retention that deletes; tags. Subscription filters, data protection and anomaly detection aren't here. In JSON 1.1 and CBOR. 28 operations |
| Lambda | Functions from a .zip (inline or S3) or an image, run in AWS's runtime images as containers that call ferrocloud's runtime API, kept warm and used again; invoke (waiting, as an event with retries and destinations to SQS or Lambda, dry run) with errors, timeouts, throttles and `X-Amz-Log-Result` as AWS gives them; logs to CloudWatch Logs with `START`/`END`/`REPORT`; memory, timeouts, environment, layers in `/opt`, reserved concurrency, versions, aliases with weights, function URLs, tags, event invoke configs, the `Pending`/`Active` states. Permissions, VPC settings, provisioned concurrency, code signing and SnapStart kept, not enforced. Event source mappings aren't here yet. 47 operations |
| EC2 | Instances as real Linux machines (Amazon Linux 2023, Ubuntu 24.04 and 22.04, Debian 12; x86_64 and arm64), each a container on its VPC's own network at its private address: run, describe, stop, start, reboot, terminate in AWS's states; the type's CPUs and memory; user data once; imported key pairs in the user's `authorized_keys`; the system log; protection, shutdown behaviour, status, credits, metadata options; root volumes; images, instance types and their offerings. Ports published from the TCP rules of the instance's security groups. The network: VPCs with each region's default VPC, subnets, security groups and rules, internet gateways, route tables, network ACLs, DHCP options, network interfaces, tags, zones and regions, with AWS's checks. Routes and network ACLs kept, not enforced. `CreateKeyPair`, Elastic IPs, launch templates, EBS volumes of their own, NAT gateways and spot instances aren't here. 65 operations |
| RDS | DB instances as real PostgreSQL, MySQL and MariaDB servers in containers: create, describe, modify, stop, start, reboot, delete with a final snapshot; snapshots that copy the data volume, restore from them; master passwords managed in Secrets Manager; subnet and parameter groups (kept), tags, engine versions; the server's log (`DescribeDBLogFiles`, `DownloadDBLogFilePortion`). Clusters (Aurora), read replicas and proxies aren't here. 27 operations |

The account is always `000000000000`; the region is whatever a request
is signed for, `us-east-1` when it names none.

## Architecture

```
request ─► server.rs ─► route.rs ──► service (s3/, sqs/, ssm/…) ──► core (objects/, queues/, secrets/, tables/)
              │            which service      AWS shapes in and out        no AWS inside
              │            and operation                                         │
              │                                                             store.rs
              └─► events.rs + capture.rs: the request log                (SQLite + files)
admin.rs: /_ferrocloud/…   console/: the web console's files, served by the program
```

### Files

`src/lib.rs` lists them; in short:

- `server.rs`: accepts connections (hyper, HTTP/1.1) and turns each
  request into a `Call`. (`main.rs` reads the options and stops at once
  on SIGTERM or Ctrl+C, so Docker's stop doesn't wait its ten seconds.)
- `route.rs`: which service and operation a request is for, the way AWS
  does: from the signature's credential scope, `X-Amz-Target`, or the
  query protocol's `Action` field. S3 also takes unsigned requests
  (public reads, presigned URLs).
- `protocol.rs`: what the AWS protocols share: how a reply and an error
  look in each (REST-XML, query/XML, JSON 1.0 and 1.1), request IDs,
  XML text. `Fault` is an error in AWS's shape, with a separate code for
  the query protocol where AWS uses another one. Smithy's RPC v2 CBOR,
  which today's SDKs send CloudWatch in, is routed by its path
  (`/service/<Service>/operation/<Operation>`); `cbor.rs` turns its
  bodies into JSON values and back.
- `query.rs`: the query protocol's form fields (`Attribute.1.Name`…)
  and XML replies.
- `service.rs`: the `Service` trait and the list of services. See the
  `add-service` skill.
- `store.rs`: a folder with a SQLite database for records and a `files`
  folder for large bodies; without `--data`, memory and a temporary
  folder. Each service creates its tables in `init`, which a reset calls
  again.
- `events.rs`: the last 1,000 requests, each with headers and the first
  16 KiB of each body, streamed to listeners (server-sent events).
- `capture.rs`: what the log keeps of a request, secrets masked
  (signatures, tokens, secret keys).
- `clock.rs`, `md5.rs`: timestamps in the APIs' formats; the MD5 that S3
  ETags and SQS checksums are made of.
- `admin.rs`: ferrocloud's own API (below).
- `console/` (Rust side): serves the console's files, built in with
  `include_str!`, and the inventory the console reads.
- `objects/`: object storage. `records.rs` (buckets, objects, versions,
  uploads in SQLite), `files.rs` (the bytes, written and read in pieces).
- `queues/`: message queues. `records.rs`: queues and messages, delay,
  visibility, retention, FIFO groups, deduplication, dead-letter moves.
- `secrets/`: named values with versions. `records.rs`: entries in
  spaces (one per service), numbered versions, labels on one version at
  a time, entries that go at a set time.
- `tables/`: tables of items. `number.rs` (exact decimals), `value.rs`
  (values and their typed JSON), `expression.rs` (conditions, updates
  and projections parsed into trees), `evaluate.rs` (running them on an
  item), `records.rs` (tables, items and index rows in SQLite, and
  expiry). An item is stored once; each secondary index keeps rows that
  point back to it, so a partition of an index is one lookup.
- `metrics/`: numbers over time. `records.rs` (series and per-second
  points in SQLite, kept 15 days), `statistics.rs` (periods, sums,
  averages, percentiles). Every request adds Requests, Errors and Latency
  for its service and operation; each service can add its own numbers
  from requests and, through `Service::gauges`, every minute. A ticker
  in `server.rs` runs every 10 seconds: gauges, forgetting old points,
  and each service's `tick` (CloudWatch's alarms).
- `engine/`: a client for Docker's Engine API (below), over a Unix
  socket, a Windows named pipe or TCP. `http.rs` (one request per
  connection, its errors, the multiplexed output of `exec` and logs),
  `containers.rs`, `images.rs`, `volumes.rs`, `networks.rs`, `tar.rs`
  (files put into a container).
- `databases/`: database servers in containers, with no AWS in them.
  `records.rs` (servers and snapshots in SQLite), `engines.rs`
  (PostgreSQL, MySQL and MariaDB: images, versions, settings, health
  checks, the commands that read their numbers), `runner.rs` (the worker
  that brings containers in line with the records), `steps.rs` (each
  status's step: pull, create, wait until ready, renew, modify, delete,
  take a snapshot; and the regular check).
- `machines/`: Linux machines in containers, with no AWS in them: a
  machine is made from a plan (image, CPUs and memory, its own network
  and address, the shared network, a user and a key, a script, ports),
  and `boot.rs` is the small shell script it runs as its first process
  (the user and their `authorized_keys`, user data once, then waiting
  to be stopped).
- `ec2/`: EC2's own query protocol (`Filter.N`, lists without
  `member`, `<item>`, replies without a result element). Resources are
  kept as JSON in EC2's own shape in one table (`records.rs`), written
  out by one XML writer (`xml.rs`) and described by one function with
  generic filters (`filters.rs`) and pages. `vpcs.rs`, `subnets.rs`,
  `security_groups.rs`, `gateways.rs`, `route_tables.rs`, `tags.rs`,
  `zones.rs`, `defaults.rs` (each region's default VPC, made the first
  time a region is used), `instances.rs`, `images.rs`, `types.rs`,
  `keys.rs`, `runner.rs` (the worker), `cidr.rs`, `input.rs`,
  `inventory.rs`. One lock makes operations (and the worker's changes)
  one at a time, as each reads what it changes and writes it back.
- `json_input.rs`, `base64.rs`: JSON-protocol fields, tags and times;
  binary values in JSON.
- `s3/`: `buckets.rs`, `objects.rs`, `list.rs`, `multipart.rs`,
  `chunked.rs` (the aws-chunked framing the CLI and SDKs put around
  uploads), `inventory.rs`, `xml.rs`.
- `sqs/`: `input.rs` (a request's fields whichever protocol), `queues.rs`,
  `messages.rs`, `attributes.rs`, `inventory.rs`, `xml.rs`. Each
  operation is written once, on JSON; the reply is written in the
  protocol the request came in. Long polling waits on a `Notify` woken
  by each send, and looks again every 250 ms for delayed messages.
- `iam/`: `principals.rs`, `policies.rs`, `profiles.rs`, `records.rs`,
  `inventory.rs`, `xml.rs`.
- `sts/`: caller identity and assumed-role credentials, made up but well
  formed.
- `secretsmanager/`: `secrets.rs` (create, describe, list, update,
  delete, restore, tags, policies), `values.rs` (values, versions,
  stages), `password.rs`, `inventory.rs`.
- `ssm/`: `parameters.rs` (put, get, by path, delete, describe),
  `history.rs` (versions and labels), `tags.rs`, `inventory.rs`.
- `dynamodb/`: `input.rs` (items, keys and expressions from a request),
  `tables.rs`, `items.rs` (one item; the write plan batches and
  transactions share), `reads.rs` (queries and scans), `many.rs`
  (batches, transactions), `legacy.rs` (the older parameters as
  expressions), `inventory.rs`. Each request runs in one SQLite
  transaction, so a write that fails changes nothing.
- `cloudwatch/`: `wire.rs` (the three protocols read into one input,
  replies written back), `metrics.rs`, `math.rs` (metric math),
  `alarms.rs` (evaluated every tick and before they're described),
  `dashboards.rs`, `records.rs`, `inventory.rs`.
- `journal/`: log lines with no AWS in them. `records.rs` (groups,
  streams, lines, metric filters and query runs in SQLite; AWS's checks
  on what's put; retention), `pattern.rs` (filter patterns), `query.rs`
  (the Insights language), `regex.rs` (a small regular expression engine
  for both, so no dependency).
- `logs/`: CloudWatch Logs over the journal: `groups.rs`, `events.rs`,
  `queries.rs` (Insights and metric filters), `inventory.rs`.
- `functions/`: code run on request in containers, with no AWS in it.
  `runtime.rs` (the runtime API each environment calls: the next
  request, its answer or error), `pool.rs` (environments: made for a
  request when none is free, used again, timed out, cleared when idle,
  at most so many at once, their output followed), `reach.rs` (how a
  container reaches ferrocloud), `zip.rs` (reading .zip archives, with
  `miniz_oxide` for deflate), `sha256.rs`.
- `lambda/`: Lambda's REST API over the functions core. `wire.rs`
  (routes), `records.rs`, `code.rs` (code kept by its digest, runtime
  images), `functions.rs`, `settings.rs` (aliases, concurrency,
  permissions, tags, event configs), `layers.rs`, `urls.rs` (function
  URLs, served when a request's host is one), `invoke.rs` (a run, its
  log lines and metrics), `worker.rs` (images pulled, events retried and
  sent on), `inventory.rs`.
- `rds/`: the query protocol over the databases core. `instances.rs`,
  `snapshots.rs`, `groups.rs` (subnet and parameter groups), `tags.rs`,
  `versions.rs`, `checks.rs` (identifiers, users, passwords as RDS checks
  them), `records.rs` (groups, tags), `xml.rs`, `inventory.rs`.

### Containers

RDS, EC2 and Lambda (and later ECS, ElastiCache) run real things in
containers. How (issue #17):

- **Docker's Engine API, spoken directly** with hyper's client: no
  `docker` program in the image, no Docker SDK. Any engine that speaks
  the API works: Docker, Podman, Colima, Rancher Desktop, Ferrodock.
  Found from `DOCKER_HOST`, else the usual sockets; in a container, the
  socket is mounted. Without one, the operations that need it say so
  with `ContainerEngineUnavailable` and how to mount it; the rest of
  ferrocloud works as before.
- **Labels make the records the truth.** Everything made carries
  `ferrocloud=1`, the service, the resource and the owner (the store's
  folder, so two ferrocloud instances on one engine leave each other
  alone). A worker checks every 30 seconds, and after a reset, that
  every labelled container and volume still has its record, and removes
  those that don't.
- **Requests change records; a worker does the slow part.**
  `Service::run` gives a future the server spawns. A request writes the
  record in its first status (`creating`) and wakes the worker, which
  pulls the image, creates the volume and container, and waits for the
  engine's health check before `available`. Status moves are
  compare-and-set, so a delete during a create wins.
- **The data is a volume per database**; a container is recreated from
  it on start, reboot, a port change, or when it's gone (after a restart
  of the computer). Snapshots copy the volume into another (the server
  paused for the copy) and restores copy it back.
- **Reachable two ways**: a port published on the computer (the
  endpoint), and the name on the `ferrocloud` network for other
  containers.
- **The version asked for is real**: a major version runs the official
  image's current release, and the endpoint reports what the server
  says it is.
- **An EC2 instance is a container**, from its AMI's official image
  (`amazonlinux:2023`, `ubuntu:24.04`…), with no kernel of its own and
  no systemd: its first process is ferrocloud's boot script. Its disk is
  the container's, so it stays while stopped and goes when terminated.
  Each VPC is a network in the engine (`ferrocloud-ec2-<vpc>`), with the
  VPC's range when the engine can give it, so instances get their
  private addresses and reach each other; when it can't (another network
  holds the range), the engine chooses one and the instance's record
  follows. Empty EC2 networks left by a ferrocloud that stopped are
  removed to free their range. Instances also join `ferrocloud`, by
  instance ID. Security groups' TCP rules from addresses (ranges of up
  to 20 ports) are published at launch; nothing else is filtered.
- **A Lambda environment is a container** from AWS's runtime image for
  the function (`public.ecr.aws/lambda/python:3.12`…), its code put in
  `/var/task` and layers in `/opt` before it starts. Its entrypoint
  asks the runtime API in `AWS_LAMBDA_RUNTIME_API` for requests: each
  environment gets its own on a port of ferrocloud's, so the port says
  which environment asks. Containers reach ferrocloud by name on the
  `ferrocloud` network when it runs in a container, else at
  `host.docker.internal`. An environment is kept warm ten minutes and
  used again while the function is unchanged; a change replaces it.
  What it prints is followed (`logs?follow`) and becomes the run's
  lines in CloudWatch Logs. Environments go when ferrocloud stops.

### Data

All in one folder (`/var/lib/ferrocloud` in the image, a volume):
`ferrocloud.db` (SQLite) and `files/` for object bodies. A reset
(`POST /_ferrocloud/reset`) drops everything and calls each service's
`init` again.

## The admin API

Under `/_ferrocloud/`, for the console, tools and scripts. JSON.

| Path | What it gives |
| --- | --- |
| `GET health` | Whether it's up, its version and its services |
| `GET services` | Each service and the operations it supports |
| `GET inventory` | What each service holds, as listings (title, columns, rows) |
| `GET browse/<service>/<path>` | More than the inventory, read-only: `browse/sqs/<queue>/messages` (messages looked at without receiving them) |
| `GET console/` | The web console |
| `GET requests?after=N` | The requests answered after number N |
| `GET requests/N` | One request's headers and bodies, secrets masked |
| `GET events` | The same requests as they happen (server-sent events) |
| `POST reset` | Deletes everything created, and the request log |

Scripts and tools may read it: keep it backwards compatible, and say
in the release notes when something changes.

## The web console

At `http://localhost:4566/_ferrocloud/console/`. The `console` skill
has the details for working on it.

### How it's built

React and TypeScript with Cloudscape's own components
(`@cloudscape-design/components`, `collection-hooks`, `global-styles`,
Apache-2.0): the tables, forms, side navigation, Actions menus and
dialogs of the console people know, without building each by hand, and
with their accessibility and keyboard handling. Why not WebAssembly
(Rust in the browser): a console is DOM work, which WASM does through
JavaScript anyway, with a bigger download and a slower build; the
emulator's speed is in the Rust server, which the CLI and SDKs talk to
directly.

- Flat files in `console/`, one per page or job, listed in `main.tsx`'s
  note. Shared pieces in `ui.tsx`: `DataTable` (Cloudscape's table with
  `useCollection`: filter, sorting by any column, pages, ⚙ columns and
  page size remembered in `localStorage`, selection), `FormModal`,
  `confirmDanger`, `PageHeader`.
- esbuild bundles it into `console/console.js` and `console/console.css`
  (minified, with the packages' licence comments kept at the end), which
  are committed, so building the emulator needs no Node. CI checks the
  types and that the committed bundle is the one its sources make.
- The Rust program serves `index.html`, `console.css` and `console.js`
  (built in). There's no server-side rendering: the page reads the admin
  API (`/_ferrocloud/`) with `fetch`, polling health and the inventory
  every 2 s and the request log every second, and calls the real AWS
  APIs (signed with dummy credentials) for what it does, so its actions
  show in the request log like any tool's.
- Pages draw from state: the inventory through one hook
  (`useConsole()`), what a page loads in its own state. A page never
  edits the DOM by hand.
- Routing by the address's `#` (`#/s/s3/<bucket>/<prefix>`,
  `#/s/sqs/<queue>`, `#/requests`), the same as before React.
- Graphs are our own SVG, not Cloudscape's charts.
- Cloudscape's typeface is replaced by the system font stack
  (`applyTheme`), and the CSS carries no font files (never Amazon Ember).
- Light and dark, following the system (`applyMode`).

### How it looks

The layout of the cloud console people know, so it feels familiar at
once: a dark top bar with Services, a search (⌘K / Ctrl+K), region and
account; pinned services under it; Console Home with emulator health,
resources, API traffic, ways to start and recent activity; a service's
page with side navigation, breadcrumbs, and panels with a count in the
title.

Where the line is (agreed, and kept in `console/NOTICE`):

- **Free to follow closely:** layout and patterns (top bar, services
  menu, breadcrumbs, side navigation, tables with selection, Actions
  menus and paging, full-page create forms, delete dialogs that ask for
  the name, flash notices, tabs on a resource's page); colours, spacing
  and type scale. Cloudscape (Apache-2.0) patterns and tokens directly,
  with its notice.
- **Not ours:** the AWS logo or smile; "Amazon Web Services" as our
  name; AWS's service icons (licensed for diagrams, not products); the
  Amazon Ember typeface (we use the system font stack); anything that
  could pass for a real AWS sign-in or account page. The console is
  **ferrocloud**, with its own name, logo and icons, and says it's an
  emulator of AWS's APIs.

### Done

- **Step 1** (0.7.0): Cloudscape-like look (tokens, pill buttons with an
  orange primary, focus rings); dialogs in the page instead of the
  browser's `prompt`/`confirm`/`alert`; form pieces (field with hint and
  error, text, number with unit, radio tiles, folding sections);
  anything that can't be undone asks for a typed word (the resource's
  name, `purge`, `empty`).
- **Step 2, tables** (0.15.0, with Cloudscape's table in the move to
  React): every table filters, sorts by any column, shows 50 rows a page,
  has a ⚙ menu for its columns and page size (remembered in
  `localStorage`), and chooses rows where something acts on them; the
  Create button on Console Home is a drop-down. Step 2's Actions menus
  for buckets, objects and queues are still to come (see the roadmap).
- **DynamoDB's pages** (0.11.0, built in TypeScript): the tables list
  with Create table (Default/Customize, capacity, global indexes, TTL, a
  tag, and the CLI command for the same table); a table's tabs:
  Overview, Indexes, Monitoring, Explore items, Additional settings;
  Explore items (scan or query, key conditions, filters, Load more,
  choosing items to delete, an item's drawer); creating and editing an
  item as a form or JSON. Every action calls DynamoDB's own API.
- **The Monitoring tab** (0.11.0): graphs drawn in SVG from CloudWatch's
  `GetMetricData` (1 hour to 1 week; point at a graph to read it), and
  the resource's alarms with Create alarm (`PutMetricAlarm`) and delete.
  ferrocloud's own metrics carry a `Resource` dimension (the bucket,
  queue or table a request was for), so each resource has its own
  requests, errors and latency. DynamoDB's tab is the first; the other
  services get theirs the same way (`monitoring.ts`).
- **CloudWatch's pages** (0.12.0): a service can have its own side
  navigation (`Browser.nav`). Overview (alarms now, requests and errors,
  each service's error rate and latency, the busiest resources),
  Metrics (namespaces, find, up to 8 metrics on one graph, a statistic,
  Create alarm, Add to dashboard), Alarms (state filter, an alarm's
  graph with its threshold and history, Set state, Edit, delete) and
  Dashboards (metric and text widgets on a 24-column grid, the source,
  delete). Graphs, alarms and dashboards are in `graphs.ts`,
  `alarms.ts`, `metrics.ts` and `dashboards.ts`; every action calls
  CloudWatch's own API. A metric's name is no longer taken for the
  resource a request was for.
- **RDS's pages** (0.14.0, mockups 13 to 18): Dashboard, Databases
  (status, engine, endpoint, connections and CPU, live; Actions: connect,
  stop or start, reboot, take a snapshot, modify, copy the endpoint,
  delete), Create database (engine and major version, credentials typed
  or managed in Secrets Manager, class and storage, port, parameter
  group, deletion protection, a tag, and the CLI command), a database's
  page (its numbers now, and tabs: Connectivity with the endpoints and
  code to connect in psql or mysql, a URL, Node, Python and Java;
  Monitoring from `AWS/RDS`; the server's Logs with Errors only and
  Download; Configuration; Snapshots; Tags), Snapshots (restore,
  delete), subnet and parameter groups. Every action calls RDS's own API
  in the query protocol (`aws.ts`'s `query`); what changes by the second
  comes from the inventory. Files: `rds.ts`, `databases.ts`,
  `database.ts`.
- **EC2's pages** (0.16.0): one side navigation with groups (Instances,
  Images, Network and security, Virtual private cloud; `Browser.nav`'s
  `group`). Dashboard, Instances (state, type, zone, address, published
  ports, live; Instance state for several at once: stop, start,
  reboot, terminate; Actions: connect, system log, change type,
  monitor), Launch an instance (OS tiles and AMI, type, key pair or
  import, subnet and groups, user data, protection, count, and the CLI
  command), an instance's page (its numbers now, and tabs: Details,
  Networking, Security, Connect, System log, Monitoring from `AWS/EC2`,
  Tags), AMIs, Key pairs, Security groups (rules in the drawer, added
  and removed), Your VPCs, Subnets, Route tables (routes and
  associations in the drawer) and Internet gateways (attach, detach).
  Every action calls EC2's own API in its own query protocol (`aws.ts`'s
  `ec2`, in the resource's region). Files: `ec2.tsx`, `instances.tsx`,
  `instance.tsx`, `vpc.tsx`.

Mockups of the agreed design are in `docs/mockups/`; screenshots of the
console as built are in `docs/`.

## Testing

- `cargo test`: unit tests inside the modules, and `tests/` (`server.rs`
  starts the program on a free port and talks HTTP to it; `s3.rs`,
  `sqs.rs`, `rds.rs` per service; `engine.rs` runs a container through
  the engine, and passes when there's none).
- `tests/aws-cli.sh` makes a real PostgreSQL server through RDS and signs
  in with `psql`; CI mounts the runner's Docker socket into the image.
- `tests/aws-cli.sh`: the real AWS CLI against a running instance; CI
  runs it against the built image, on amd64 and arm64. Each service adds
  its everyday commands, and the errors it should give.
- CI also checks a stop is honoured at once (under 5 seconds).
- For the console: drive it in Chromium (Playwright) with seeded data,
  check there are no page errors, and look at screenshots.

## Releases

The `release` skill has the details.

- `VERSION` holds the version to release next. A change users should
  get bumps it in the same PR.
- Every change builds the program for macOS (arm64, x86_64), Linux
  (static musl, x86_64 and arm64) and Windows (x86_64), builds the image
  from `Dockerfile`, and runs the AWS CLI checks against both the image
  and the program started with `ferrocloud start`.
- On main, a `VERSION` not released yet is published: a GitHub release
  `v<version>` with `ferrocloud-<version>-<target>.tar.gz` (`.zip` on
  Windows) and `ferrocloud-image-<arch>.tar.gz` (for `docker load`),
  each with a `.sha256`, never changed once out; and the image on GHCR,
  `ghcr.io/manimovassagh/ferrocloud:<version>` and `latest`, for amd64
  and arm64.
- `install.sh` downloads the latest release's program for the computer
  it runs on, checks its SHA-256 and puts it in `~/.local/bin`.
- Until the move, releases were `cloud-v<version>` in Ferrodock, and
  Ferrodock pinned each one by checksum. Those releases stay for the
  Ferrodock versions that use them. After the move Ferrodock has no
  emulator of its own (manimovassagh/Ferrodock#421).

## How real each service is

The balance between a useful local copy and over-engineering, the same
for every service:

- **Real:** the API exactly as AWS's (names, fields, errors,
  pagination, ARNs, the states SDK waiters poll for); and every
  behaviour the code under test can observe. Messages are delivered,
  Lambda runs the real code, the load balancer really forwards HTTP,
  API Gateway really invokes the function, ECS really starts the
  containers, DynamoDB really applies conditions, queries and indexes.
- **Kept, not enforced:** permissions (IAM, resource and key policies),
  quotas and limits, encryption settings. Stored and given back exactly.
- **Not built:** high availability, availability zones as separate
  places, autoscaling, real latency or throttling, billing.
- **Every service's Terraform resources apply and destroy**, and its
  everyday CLI commands run in CI.
- **Judged by developers' work:** a service is done when the things a
  developer does with it day to day work end to end, not when its
  operation count is high.

## Roadmap

About 25 services in phases, each phase building on the one before.
Each line is an issue here; the roadmap issue links them all.

### Phase 0: standalone

- **Move out of Ferrodock**: done. This repository standalone (code
  with its history, CI, releases on GitHub and GHCR, `ferrocloud start`
  and the install script); Ferrodock without the emulator since its
  1.46.4 (manimovassagh/Ferrodock#421, #428).
- **Actions menus for S3 and SQS** (the rest of step 2, designed on the
  `console-step2` branch): a bucket (open, copy ARN, empty, delete),
  chosen objects (download, copy URL, delete many with `DeleteObjects`
  in batches of 1,000), a queue (open, copy URL, purge, delete), with
  Cloudscape's `ButtonDropdown`.
- **Console steps 3 to 5**: create pages (`#/s/s3/create`,
  `#/s/sqs/create`: Standard/FIFO tiles, configuration with units,
  dead-letter queue, tags, then back to the list with a notice); a
  resource's own page with tabs (a queue: Details, Messages, Dead-letter
  queue, Tags, Monitoring; a bucket: Objects, Properties, Permissions;
  Edit opens the Create form filled in); polish (loading, empty and
  error states, "Requests to this service" on every page).
- **Compatibility suite**: every service's everyday commands through the
  real AWS CLI and boto3, and Terraform apply/destroy, in CI. Grows with
  each service.

### Done

S3, SQS, IAM, STS; Secrets Manager and SSM Parameter Store (0.9.0);
DynamoDB and CloudWatch (0.10.0); CloudWatch's console pages (0.12.0);
the container engine and RDS (0.13.0); RDS's console pages (0.14.0);
the console in React with Cloudscape's components (0.15.0); EC2, its
network and instances, with its console pages (0.16.0); CloudWatch
Logs and Lambda (0.17.0).

### Phase 1: data

- **DynamoDB**: done in 0.10.0, on the tables core. Still to come:
  **DynamoDB Streams** (with Lambda), PartiQL, backups.
- **Secrets Manager**: done in 0.9.0. Still to come: `RotateSecret`
  calling the rotation Lambda, once Lambda exists.
- **SSM Parameter Store**: done in 0.9.0, on the secrets core.
- **KMS**: keys and aliases, encrypt/decrypt, data keys, sign/verify,
  with local keys. SDKs and other services call it.

### Phase 2: events and observability

- **SNS**: topics, subscriptions (SQS, Lambda, HTTP), filter policies,
  FIFO topics, raw delivery.
- **EventBridge** and **EventBridge Scheduler**: buses, rules with event
  patterns, targets (SQS, SNS, Lambda, another bus), schedules; events
  from the other services (S3, the scheduler).
- **CloudWatch**: done in 0.10.0, on the metrics core. Still to come:
  alarm actions through SNS once it's here, composite alarms, anomaly
  detection, and Monitoring tabs for the other services like DynamoDB's
  (0.11.0). Its console pages are done (0.12.0). Lambda comes after.
- **CloudWatch Logs**: done in 0.17.0, on the journal core: groups,
  streams, lines, filter patterns, Insights queries, metric filters;
  where Lambda writes. Still to come: subscription filters (to Lambda,
  once event sources are here), its console pages.
- **CloudTrail**: every request kept as an event, `LookupEvents` with its
  attributes. In the console: Metrics, Dashboards, Alarms, Logs, Event
  history, and a Monitoring tab on each resource.
- **SES**: sending email (v1 and v2), identities kept; every message
  caught and shown in the console (HTML, text, attachments), never sent.

### Phase 3: compute

- **Container engine access**: done in 0.13.0 (see "Containers").
  Phase 3 all builds on it.
- **Lambda**: done in 0.17.0, on the functions core: functions from zip
  or image, in the official runtime images, run as containers kept
  warm; invoke (sync, async, with retries and destinations), versions,
  aliases, environment, layers, function URLs, logs to CloudWatch Logs.
  Still to come: response streaming, SnapStart, its console pages.
- **Event sources for Lambda**: S3 notifications, SQS, DynamoDB Streams,
  Kinesis, SNS, EventBridge, the scheduler.
- **API Gateway**: HTTP APIs (v2) and REST APIs (v1): routes, Lambda
  proxy and HTTP proxy integrations, stages, a local URL that really
  serves; authorizers (JWT, Lambda) checked.
- **ECR**: repositories, images pushed with `docker push`, as a real
  registry.
- **ECS**: clusters, task definitions, tasks and services run as real
  containers (Fargate-style), desired count kept, logs to CloudWatch
  Logs.
- **EC2**: done in 0.16.0, the network (VPCs, subnets, security
  groups, gateways, route tables) and instances as real Linux machines
  in their VPC's network. Still to come: Elastic IPs, launch templates,
  EBS volumes and snapshots of their own, NAT gateways, an instance
  metadata service, `CreateKeyPair`.
- **Elastic Load Balancing (ALB)**: load balancers, listeners, rules
  (path, host, header), target groups (IPs, ECS tasks, Lambda), health
  checks; really forwards HTTP on a local port.

### Phase 4: more of what apps use

- **RDS**: done in 0.13.0, PostgreSQL, MySQL and MariaDB, with its
  console pages in 0.14.0. Still to come: parameter groups applied
  to the servers, read replicas, Aurora clusters.
- **ElastiCache**: real Redis (Valkey) containers behind the API.
- **Route 53**: hosted zones and records, answered by a small DNS
  server for containers.
- **ACM**: certificates issued by a local authority, used by the ALB
  and API Gateway.
- **Step Functions**: state machines in Amazon States Language, run for
  real, calling Lambda and the other services.
- **Kinesis Data Streams**: streams, shards, put and get records.
- **Cognito user pools**: sign-up, sign-in, real JWTs an app and API
  Gateway can check.

### Later

- **EKS** on k3s, **CloudFormation**, and **Google Cloud and Azure** on
  the same cores.
- **Ready-made setups**: compose files and CI snippets (GitHub Actions
  `services:`, GitLab) to start ferrocloud next to an app's tests.

### Working together

What real apps do, each tested end to end with real code once both
sides exist:

- An upload to S3 starts a Lambda; the Lambda writes to DynamoDB.
- API Gateway → Lambda → DynamoDB, called with curl.
- SQS, DynamoDB Streams and Kinesis feed Lambda in batches, with
  partial failures and retries.
- SNS fans out to SQS and Lambda; EventBridge rules route events.
- An ALB in front of an ECS service; a new task definition rolls out.
- A CloudWatch alarm on a queue's depth notifies through SNS.

## Lessons learned

Things that cost time once; avoid them:

- **Release order.** In Ferrodock, an app release that went out before
  the emulator pin was merged shipped the old emulator. Anything that
  pins ferrocloud by version needs the pin in before its own release.
- **The console bundle.** A `.ts` change without `npm run build` leaves
  `console.js` stale; CI catches it. Always build and commit it.
- **Version bumps.** A change merged without a `VERSION` bump is built
  but never published; CI warns on a PR whose version is already out.
- **Advisories land on main between runs.** A new RustSec advisory
  (e.g. RUSTSEC-2026-0592 in `url`) turns every PR red at once; fix it in
  one PR, and fold Dependabot's updates into one PR too, so CI runs once.
- **Yanked crates** fail `cargo deny`; `cargo update -p <crate>` (with
  `--precise` when needed) clears them.
- **SQS's two protocols.** Older SDKs use the query protocol with other
  error codes (`AWS.SimpleQueueService.NonExistentQueue`): write each
  operation once and only the reply per protocol.
- **S3 uploads are framed.** The CLI and SDKs send `aws-chunked` bodies
  with trailing checksums; read them as a stream, never whole.
- **Queue URLs follow the caller's host**, so they work from the
  computer and from another container alike.
- **Stopping fast.** Handle SIGTERM directly; Docker otherwise waits ten
  seconds on every stop.
- **Disk in CI sandboxes is small.** Clear `target/debug/incremental`,
  `website/build` and npm caches when space runs out.
