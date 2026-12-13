//! ferrocloud: a local emulator of AWS's APIs.
//!
//! One HTTP server on one port. Each request is matched to a service the
//! way AWS does (its headers say which), handled by that service, and
//! recorded for the request log.
//!
//! - `server.rs`: accepts connections and turns each request into a call.
//! - `route.rs`: works out which service and operation a request is for.
//! - `protocol.rs`: what the AWS protocols share: errors, request IDs, XML.
//! - `service.rs`: what a service is, and the list of those there are.
//! - `admin.rs`: ferrocloud's own API under `/_ferrocloud/`.
//! - `console/`: the web console, served under `/_ferrocloud/console/`.
//! - `events.rs`: the record of requests, kept and streamed live.
//! - `capture.rs`: what the record keeps of each request, secrets masked.
//! - `engine/`: running containers, through a Docker-compatible engine,
//!   for the services that run real things (RDS, EC2, Lambda).
//! - `store.rs`: where data lives: a folder with a SQLite database.
//! - `local.rs`: running it on a computer: its data folder, the browser,
//!   and asking a running one things (`ferrocloud start`, `status`…).
//! - `clock.rs`: timestamps in the formats the APIs use.
//! - `base64.rs`: binary values in JSON, both ways.
//! - `cbor.rs`: CBOR bodies (Smithy's RPC v2) to and from JSON values.
//! - `md5.rs`: the hash S3's ETags and SQS's checksums are made of.
//! - `json_input.rs`: a JSON-protocol request's fields, tags and times.
//! - `query.rs`: the query protocol's form fields and XML replies.
//! - `sts/`, `iam/`, `s3/`, `sqs/`, `secretsmanager/`, `ssm/`,
//!   `dynamodb/`, `cloudwatch/`, `logs/`, `rds/`, `ec2/`, `lambda/`: the
//!   services, one folder each.
//! - `objects/`: object storage with no AWS in it, which S3 is built on.
//! - `queues/`: message queues with no AWS in it, which SQS is built on.
//! - `secrets/`: named values with versions, with no AWS in it, which
//!   Secrets Manager and Parameter Store are built on.
//! - `tables/`: tables of items with keys and indexes, with no AWS in
//!   it, which DynamoDB is built on.
//! - `databases/`: database servers running in containers, with no AWS
//!   in it, which RDS is built on.
//! - `machines/`: Linux machines running in containers, with no AWS in
//!   it, which EC2's instances are built on.
//! - `metrics/`: numbers over time and their statistics, with no AWS in
//!   it, which CloudWatch is built on.
//! - `journal/`: log lines in groups and streams, filter patterns and
//!   queries, with no AWS in it, which CloudWatch Logs is built on.
//! - `functions/`: code run in containers on request, with a runtime API
//!   and warm environments, with no AWS in it, which Lambda is built on.

pub mod admin;
pub mod base64;
pub mod capture;
pub mod cbor;
pub mod clock;
pub mod cloudwatch;
pub mod console;
pub mod databases;
pub mod dynamodb;
pub mod ec2;
pub mod engine;
pub mod events;
pub mod functions;
pub mod iam;
pub mod journal;
pub mod json_input;
pub mod lambda;
pub mod local;
pub mod logs;
pub mod machines;
pub mod md5;
pub mod metrics;
pub mod objects;
pub mod protocol;
pub mod query;
pub mod queues;
pub mod rds;
pub mod route;
pub mod s3;
pub mod secrets;
pub mod secretsmanager;
pub mod server;
pub mod service;
pub mod sqs;
pub mod ssm;
pub mod store;
pub mod sts;
pub mod tables;

/// The account every resource belongs to.
pub const ACCOUNT: &str = "000000000000";
/// The region of a request that names none.
pub const DEFAULT_REGION: &str = "us-east-1";
/// The port AWS emulators conventionally listen on.
pub const DEFAULT_PORT: u16 = 4566;
