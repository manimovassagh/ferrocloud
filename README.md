# ferrocloud

A local emulator of AWS's APIs, written in Rust. One small program (and a
container image of it) that the AWS CLI, the SDKs and Terraform talk to
unchanged, so you can build and test against AWS on your own computer,
without an account.

## Get started

Install it on macOS or Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/manimovassagh/ferrocloud/main/install.sh | sh
```

Then start it:

```bash
ferrocloud start
```

It listens on `http://localhost:4566`, opens its web console in your
browser, and keeps what you create between runs. Point your tools at it:

```bash
export AWS_ENDPOINT_URL=http://localhost:4566
export AWS_ACCESS_KEY_ID=test AWS_SECRET_ACCESS_KEY=test AWS_REGION=us-east-1

aws s3 mb s3://photos
aws sqs create-queue --queue-name jobs
aws secretsmanager create-secret --name app/db --secret-string '{"password":"pw"}'
aws ssm put-parameter --name /app/url --value https://example.com --type String
aws dynamodb create-table --table-name users --billing-mode PAY_PER_REQUEST \
    --attribute-definitions AttributeName=id,AttributeType=S --key-schema AttributeName=id,KeyType=HASH
aws cloudwatch put-metric-data --namespace MyApp --metric-name Signups --value 1
```

Any credentials are accepted. On Windows, download the `.zip` from the
[releases](https://github.com/manimovassagh/ferrocloud/releases) and run
`ferrocloud.exe start`.

### As a container

The same program, in an image of nothing else:

```bash
docker run -p 4566:4566 ghcr.io/manimovassagh/ferrocloud
```

Mount a volume at `/var/lib/ferrocloud` to keep data between containers.
In compose or CI, wait for its health check before using it.

## Commands

| Command | What it does |
| --- | --- |
| `ferrocloud start` | Runs it on this computer: listens on `127.0.0.1`, keeps data in the system's app data folder, opens the console. Ctrl-C stops it |
| `ferrocloud status` | Says whether it's running, and where |
| `ferrocloud open` | Opens the running one's console in the browser |
| `ferrocloud reset` | Deletes everything the running one holds |
| `ferrocloud` | Runs it the container way: listens on `0.0.0.0`, data in memory unless `--data` |

Options: `--port` (default 4566), `--host`, `--data <dir>`, `--ephemeral`
(memory only), `--no-open`. `ferrocloud --help` lists them all.

## What works today

| Service | What works |
| --- | --- |
| S3 | Buckets, objects of any size (streamed to disk), uploads in parts, copying, versions, tags, metadata, presigned URLs; buckets by path (`localhost:4566/photos`) or by host (`photos.localhost:4566`). Bucket settings (CORS, policy, lifecycle, website…) are kept and given back |
| SQS | Standard and FIFO queues (message groups, deduplication by ID or by content), long polling, batches of up to ten, visibility timeouts and delays, dead-letter queues, message attributes with the MD5s the SDKs check, tags; in both the JSON and the query protocol |
| IAM | Roles, users, managed policies with versions, inline and attached policies, instance profiles, access keys, tags |
| STS | `GetCallerIdentity`, `GetSessionToken`, `AssumeRole`, `AssumeRoleWithWebIdentity` |
| Secrets Manager | Secrets with string or binary values, versions with `AWSCURRENT`, `AWSPREVIOUS` and your own stages, by name or ARN; delete with a recovery window or at once, and restore; filters, tags, batch get, random passwords. Resource policies and KMS keys are kept |
| SSM Parameter Store | `String`, `StringList` and `SecureString` parameters; versions, history, labels and selectors (`name:3`, `name:label`); paths, recursive and paged; filters, tags. A `SecureString` read without `--with-decryption` comes back unreadable, as on AWS |
| DynamoDB | Tables with partition and sort keys; conditions, update expressions, projections; queries and scans with filters and paging; global and local secondary indexes; batches; transactions that happen whole or not at all; TTL; tags. Numbers are exact decimals, as on AWS |
| CloudWatch | Custom metrics (`PutMetricData` with values, value lists or statistic sets), `GetMetricStatistics` and `GetMetricData` with percentiles and metric math (`+ - * /`, `SUM`, `AVG`, `MIN`, `MAX`, `ABS`, `METRICS()`); `ListMetrics`; alarms that are really evaluated against the data (OK, ALARM, INSUFFICIENT_DATA; datapoints to alarm, missing data), with history and tags; dashboards. ferrocloud publishes metrics of its own: requests, errors and latency for every service and operation, per resource (a bucket, a queue, a table: dimension `Resource`), and `AWS/S3`, `AWS/SQS` and `AWS/DynamoDB` metrics. Kept for 15 days |

IAM keeps what you create and gives it back; it doesn't enforce it. Every
request is allowed, whatever the policies say. Encryption settings (KMS
keys) are kept the same way: values are stored as given. Alarm actions
are kept, but nothing is sent until SNS is here; the alarm's history
says so.

## The web console

At `http://localhost:4566/_ferrocloud/console/`: what each service holds,
and every request it answered with its headers and bodies, live.

![Console Home](docs/console-home.png)

DynamoDB has its own pages, and everything on them goes through
DynamoDB's real API, so it shows in the request log:

- **Tables**: create one (keys, capacity mode, global indexes, TTL, a
  tag), with the matching `aws dynamodb create-table` command shown as
  you fill the form; delete one.
- **A table's tabs**: Overview, Indexes (add or delete a global index),
  Monitoring, Explore items, and Additional settings (TTL, tags).
- **Explore items**: scan or query the table or an index, with key
  conditions and filters, 50 items at a time; choose items to delete
  them together; create, edit or duplicate an item in a form or as JSON.
- **Monitoring**: graphs from CloudWatch of the table's requests,
  errors, latency, capacity used, requests by operation and failed
  conditions, over 1 hour to 1 week, and the table's alarms (create and
  delete them).

![A table's items](docs/console-dynamodb-items.png)

![A table's Monitoring tab](docs/console-dynamodb-monitoring.png)

CloudWatch has its own pages too, with their own side navigation:

- **Overview**: alarms in alarm right now, requests and errors across
  all services, each service's requests, error rate and latency with a
  small graph, and the busiest buckets, queues and tables.
- **Metrics**: every metric by namespace (ferrocloud's own, `AWS/…`, and
  yours from `put-metric-data`); find one by name or dimension, choose up
  to 8 to draw together, pick a statistic and a time range, then create
  an alarm on them or add them to a dashboard.
- **Alarms**: filter by state; open one for its graph with the
  threshold, why it's in its state, and its history; set its state,
  edit it, or delete alarms.
- **Dashboards**: the dashboards put with `put-dashboard`, their metric
  and text widgets drawn on a 24-column grid, their source, and delete.

![CloudWatch's Overview](docs/console-cloudwatch-overview.png)

![CloudWatch's Metrics](docs/console-cloudwatch-metrics.png)

![An alarm](docs/console-cloudwatch-alarms.png)

![A dashboard](docs/console-cloudwatch-dashboard.png)

## Its own API

Under `/_ferrocloud/`, for the console and for scripts:

| Path | What it gives |
| --- | --- |
| `GET health` | Whether it's up, its version and its services |
| `GET services` | Each service and the operations it supports |
| `GET inventory` | What each service holds, for the console |
| `GET browse/<service>/<path>` | More than the inventory, without changing anything: `browse/sqs/<queue>/messages`, `browse/dynamodb/<table>/items`, and `browse/cloudwatch/monitoring/<service>` (a service's requests, errors and latency per minute) |
| `GET console/` | The web console |
| `GET requests?after=N` | The requests answered after number N |
| `GET requests/N` | One request's headers and bodies, secrets masked |
| `GET events` | The same requests as they happen (server-sent events) |
| `POST reset` | Deletes everything created, and the request log |

## What's next

About 25 services in phases: KMS; SNS, EventBridge, CloudWatch
Logs, CloudTrail and SES; Lambda, API Gateway, ECR, ECS and load
balancers that really run your code and forward your requests; then
RDS (real Postgres and MySQL), ElastiCache, Route 53, ACM, Step Functions, Kinesis and Cognito. Each service gets a Monitoring tab like DynamoDB's. See [DESIGN.md](DESIGN.md) for the
design and the roadmap, and the issues for the plan.

## Building it

```bash
cargo build --release      # target/release/ferrocloud
cargo test
```

The console is TypeScript in [`console/`](console), bundled into
`console/console.js`. The bundle is committed, so building ferrocloud
needs no Node. After changing the console:

```bash
cd console
npm ci
npm run check   # types
npm run build   # console.js
```

ferrocloud grew inside [Ferrodock](https://github.com/manimovassagh/Ferrodock),
the native container manager, written in Rust, and moved here with its
history.

## Licence

MIT. The console follows the patterns of Cloudscape (Apache-2.0); see
[`console/NOTICE`](console/NOTICE). ferrocloud is an emulator of AWS's
APIs and is not affiliated with Amazon Web Services.
