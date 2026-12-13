---
name: add-service
description: How to add an AWS service to ferrocloud, or operations to one that's there - the core, the AWS layer, routing, the console's listing, tests with the real AWS CLI and Terraform, and docs. Use when starting any service issue (DynamoDB, SNS, Lambda, API Gateway, ELB…).
---

# Adding a service

A service is a thin AWS-shaped layer over a core that has no AWS in it.
S3 over `src/objects/` and SQS over `src/queues/` are the examples to
copy. Read DESIGN.md's "How real each service is" first: it decides
what to build and what to leave out.

## 1. Decide the scope, in the issue

- Take the request and reply shapes from AWS's Smithy models
  (Apache-2.0), and error codes from AWS's API reference. Note the
  protocol: `protocol.rs`'s `Protocol` says which services use which
  (JSON 1.0, JSON 1.1, query, REST-XML; REST-JSON for Lambda, API
  Gateway and others is added the first time it's needed).
- List the everyday operations: what the CLI's common commands, the SDK
  getting-started guides and the service's Terraform resources call
  (read the Terraform provider's resource docs: the Create/Read/Update/
  Delete of each resource, and what it reads back after creating). Those
  are the scope. Others answer ferrocloud's "doesn't support X yet"
  error (see `sqs/mod.rs`'s `run`).
- Write down what's real and what's only kept (per DESIGN.md), and the
  "done when" commands.

## 2. The core (when the service holds a new kind of data)

- A folder `src/<core>/` (`tables/`, `secrets/`, `streams/`…) with a
  `mod.rs` note and flat files: `records.rs` for the SQLite tables and
  the rules.
- Nothing about AWS inside: no ARNs, AWS error codes or AWS names. Its
  errors are its own enum (like `queues::Problem`); the service maps
  them to AWS faults.
- Large bodies go in the store's `files` folder, read and written in
  pieces (`objects/files.rs`), never held whole in memory.
- Work that runs on its own (deliveries, schedules, retries, TTL) is a
  task started at boot that wakes on a `Notify` and on a timer, like
  SQS's long polling. Keep it in the core, testable without HTTP.

## 3. The service

- A folder `src/<service>/` whose `mod.rs` starts with the note listing
  its files; flat files by responsibility: input parsing, one file per
  group of operations, `inventory.rs`, `xml.rs` when it speaks XML.
- Implement `service::Service`:
  - `name` (as in ARNs), `title`, `signing_names`, `target_prefixes`
    (JSON services: e.g. `DynamoDB_20120810`), `operations` (sorted; it
    feeds `/_ferrocloud/services` and the docs).
  - `init`: create its tables; called again after a reset.
  - `handle`: dispatch on `call.route.operation`.
  - `streams`/`handle_stream` only for large uploads.
  - `inventory` (one `Listing` per kind of thing, for the console) and
    `browse` (read-only detail the console asks for).
- Register it in `service.rs`'s list; check `route.rs` finds it (signing
  name, target prefix, or path for REST services).
- Write each operation once; with two protocols (SQS), parse both into
  one input and write only the reply per protocol.
- Errors: `Fault::bad_request(code, message)`, `.query_code(...)` where
  the query protocol's code differs. Match AWS's codes and HTTP statuses:
  SDKs branch on them.
- ARNs: account `crate::ACCOUNT`, the request's region. URLs from the
  request's `Host`, so they work from another container too.
- Resources the SDK waiters poll (`CREATING` → `ACTIVE`) may become
  ready at once, but must report the states in the order AWS does.

## 4. Services that run things (Lambda, ECS, ALB, RDS…)

- Go through the container-engine module (`src/engine/`), never
  `docker` commands. Containers carry labels naming ferrocloud, the
  service, the resource and the store (`ferrocloud.owner`), so a reset
  and a restart find and remove those whose record is gone.
- Background work (pulling images, waiting for a server, checks) runs in
  the service's worker: `Service::run` gives a future the server spawns
  and stops with it. Requests only change records and wake the worker;
  the worker moves each record through its states with compare-and-set
  (see `databases/runner.rs` and `steps.rs`).
- Answer `ContainerEngineUnavailable` with how to give it one (mount the
  socket) when no engine answers, before keeping anything.
- What listens on a port (API Gateway, ALB, function URLs) is served by
  ferrocloud itself on 4566 under a path or a host name
  (`<id>.execute-api.localhost:4566`), so nothing else needs publishing.
  `Service::serves_host` claims such hosts before any other routing
  (Lambda's `*.lambda-url.*`).
- Code in a container that calls ferrocloud (a runtime API, the AWS
  APIs) finds it with `functions::reach`: by name on the `ferrocloud`
  network when ferrocloud is in a container, else
  `host.docker.internal`. Give it `AWS_ENDPOINT_URL` and dummy keys.
- What's printed in a container goes to CloudWatch Logs with
  `journal::records::append` (the group and stream are made when
  missing), as Lambda's runs do.
- Containers that are no use once ferrocloud stops (warm environments)
  go in `Service::stop`; it has three seconds.

## 5. Tests

- Unit tests next to the rules in the core.
- `tests/<service>.rs`: start the server (`tests/server.rs`) and send
  real requests.
- `tests/aws-cli.sh`: the everyday CLI commands, and at least one error
  each (its `fails` helper). CI runs it against the built image.
- The compatibility suite: the service's boto3 calls and a Terraform
  config that applies and destroys.
- Wiring between services ("Working together" in DESIGN.md): one end to
  end test per pair as soon as both sides exist.

## 6. The console

- The inventory gives the service its listing for free (Services menu,
  its page, the search).
- A service with its own pages: follow the `console` skill, mockup
  first. Its tile and icon in `console/catalog.ts`: our own icons, never
  AWS's.

## 7. Docs and version

- `README.md`: the service's row in the Services table.
- `DESIGN.md`: "Where it stands", and its roadmap line.
- The docs page and screenshots when the console changed.
- Bump `VERSION`.

## Done when

- The issue's "done when" commands work with the real CLI, boto3 and
  Terraform.
- `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test` and `cargo deny check advisories licenses` pass.
- `/_ferrocloud/services` lists exactly the operations that work.
