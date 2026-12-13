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
| SSM Parameter Store | `String`, `StringList` and `SecureString` parameters; versions, history, labels and selectors (`name:3`, `name:label`); paths, recursive and paged; filters, tags. A `SecureString` read without `--with-decryption` comes back unreadable, as on AWS. AWS's public parameters for the newest AMIs (`/aws/service/ami-amazon-linux-latest/…`, `/aws/service/canonical/ubuntu/server/…`, `/aws/service/debian/release/…`) are there too |
| DynamoDB | Tables with partition and sort keys; conditions, update expressions, projections; queries and scans with filters and paging; global and local secondary indexes; batches; transactions that happen whole or not at all; TTL; tags. Numbers are exact decimals, as on AWS |
| RDS | Real database servers: PostgreSQL (13 to 18), MySQL (8.0, 8.4) and MariaDB (10.6 to 11.8), each in its own container, that your app and `psql` or `mysql` sign in to with the master user and password. Create, describe, modify (password, port, settings kept), stop, start, reboot, delete (with a final snapshot or deletion protection); snapshots that copy the data, and restoring from them; the server's log; the master password kept in Secrets Manager when asked (`--manage-master-user-password`); subnet and parameter groups, tags, `DescribeDBEngineVersions`. The statuses SDK waiters poll for, in AWS's order. Metrics in `AWS/RDS` (CPU, memory, connections, network, size), measured from the server. Needs a container engine (below) |
| EC2 | Instances that are real Linux machines: Amazon Linux 2023, Ubuntu 24.04 and 22.04, and Debian 12 (x86_64 and arm64), each in its own container on its VPC's network at its private address, so instances in a VPC reach each other. Run (up to 20 at once, idempotent with a client token), describe, stop, start, reboot and terminate, with the states and codes SDK waiters poll for in AWS's order; the instance type's CPUs and memory, changed while stopped; user data run once at the first boot; key pairs imported from `ssh-keygen` (the user's `authorized_keys`); the system log (`GetConsoleOutput`); termination and stop protection, the shutdown behaviour, instance status, credit specifications, metadata options; root volumes; `DescribeImages` and `DescribeInstanceTypes`. TCP rules from addresses in an instance's security groups publish those ports on this computer. The network around them: VPCs (each region has its default VPC, with subnets in three zones and an internet gateway), subnets, security groups and their rules, internet gateways, route tables and routes, network ACLs, DHCP options, network interfaces, tags, Availability Zones and regions, with AWS's checks (ranges inside their VPC and not overlapping, what can't be deleted while it's used), filters and pages. Routes and network ACLs are kept, not enforced. Metrics in `AWS/EC2` (CPU, network, disk). Needs a container engine (below) |
| CloudWatch | Custom metrics (`PutMetricData` with values, value lists or statistic sets), `GetMetricStatistics` and `GetMetricData` with percentiles and metric math (`+ - * /`, `SUM`, `AVG`, `MIN`, `MAX`, `ABS`, `METRICS()`); `ListMetrics`; alarms that are really evaluated against the data (OK, ALARM, INSUFFICIENT_DATA; datapoints to alarm, missing data), with history and tags; dashboards. ferrocloud publishes metrics of its own: requests, errors and latency for every service and operation, per resource (a bucket, a queue, a table: dimension `Resource`), and `AWS/S3`, `AWS/SQS`, `AWS/DynamoDB`, `AWS/RDS`, `AWS/EC2` and `AWS/Lambda` metrics. Kept for 15 days |
| CloudWatch Logs | Log groups and streams, lines put and read back (`GetLogEvents` both ways, with tokens), `aws logs tail` and `--follow`; filter patterns (terms, `?any`, `-none`, quoted text, JSON conditions like `{ $.status >= 500 && $.path = "/api*" }`, and space-separated fields); Logs Insights queries (`fields`, `filter` with `like /regex/`, `stats` with `count`, `sum`, `avg`, `min`, `max` and `count_distinct` `by bin(1m)` and fields, `sort`, `limit`, `display`); metric filters that write to CloudWatch; retention that really deletes old lines; tags; AWS's rules for what `PutLogEvents` refuses (lines out of order, too old, too new). Lambda's output lands here |
| Lambda | Functions that really run, in AWS's own runtime images (Python, Node.js, Java, .NET, Ruby, and `provided` for Go and Rust) or your container image: from a .zip (in the request or in S3) or an image. Invoke and wait for the answer (with `--log-type Tail`), as an event (retried as its settings say, then sent on to an SQS queue or another function, or a dead-letter queue), or a dry run; errors and timeouts as AWS reports them. Each run's lines go to CloudWatch Logs (`/aws/lambda/<name>`) with `START`, `END` and `REPORT`; warm environments are used again and cold starts show `Init Duration`. Memory, timeouts, environment variables, layers in `/opt`, reserved concurrency (with throttling), versions, aliases with weights, function URLs served on ferrocloud's own port, tags, and the `Pending` to `Active` states SDK waiters poll for. Code inside reaches ferrocloud through `AWS_ENDPOINT_URL`. Permissions, VPC settings and provisioned concurrency are kept, not enforced. Metrics in `AWS/Lambda`. Needs a container engine (below) |

IAM keeps what you create and gives it back; it doesn't enforce it. Every
request is allowed, whatever the policies say. Encryption settings (KMS
keys) are kept the same way: values are stored as given. Alarm actions
are kept, but nothing is sent until SNS is here; the alarm's history
says so.

### RDS, EC2 and Lambda need a container engine

RDS starts real servers, EC2 real machines and Lambda your functions,
through Docker's API (or
any engine that speaks it: Podman, Colima, Rancher Desktop, Ferrodock).
`ferrocloud start`
finds the engine on its own (`DOCKER_HOST`, or the usual sockets). In a
container, mount the socket:

```bash
docker run -p 4566:4566 -v /var/run/docker.sock:/var/run/docker.sock ghcr.io/manimovassagh/ferrocloud
aws rds create-db-instance --db-instance-identifier shop --engine postgres --engine-version 17 \
    --db-instance-class db.t4g.micro --master-username app --master-user-password s3cret-pass --db-name shop
aws rds wait db-instance-available --db-instance-identifier shop
psql "postgres://app:s3cret-pass@localhost:$(aws rds describe-db-instances --db-instance-identifier shop \
    --query 'DBInstances[0].Endpoint.Port' --output text)/shop"
```

Each database is published on a port of this computer (the one asked
for with `--port`, or a free one): the endpoint says which. From another
container, join the `ferrocloud` network and use `<identifier>:<engine's
port>` (`shop:5432`). Data lives in a volume per database, so it
survives restarts; deleting the database or `ferrocloud reset` removes
it. Pass `--endpoint-url` to version 1 of the CLI: it ignores
`AWS_ENDPOINT_URL` for RDS, EC2 and Lambda.

An EC2 instance is a container running the image's operating system,
with no kernel of its own and no systemd:

```bash
ami=$(aws ssm get-parameter --name /aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64 \
    --query Parameter.Value --output text)
aws ec2 import-key-pair --key-name me --public-key-material fileb://~/.ssh/id_ed25519.pub
aws ec2 run-instances --image-id "$ami" --instance-type t3.micro --key-name me --count 2 \
    --user-data '#!/bin/sh
echo hello from user data'
aws ec2 wait instance-running --instance-ids i-…
aws ec2 get-console-output --instance-id i-… --output text
docker exec -it -u ec2-user ferrocloud-ec2-i-… /bin/sh -l
```

Each VPC gets a network of its own in the engine, with the VPC's range
when the engine can give it (else one it chooses, and the instance's
address follows). Instances join the `ferrocloud` network too, where
other containers reach them by instance ID. Stopping keeps an instance's
disk; terminating deletes it. ferrocloud doesn't make key pairs
(`CreateKeyPair`): make one with `ssh-keygen` and import it.

A Lambda function runs in AWS's official image for its runtime, which
is pulled the first time (the function is `Pending` until then):

```bash
zip fn.zip app.py
aws lambda create-function --function-name hello --runtime python3.12 --handler app.handler \
    --role arn:aws:iam::000000000000:role/any --zip-file fileb://fn.zip
aws lambda wait function-active-v2 --function-name hello
aws lambda invoke --function-name hello --payload '{"name":"me"}' --cli-binary-format raw-in-base64-out out.json
aws logs tail /aws/lambda/hello --follow
```

Each environment is a container (`ferrocloud-lambda-…`) that asks
ferrocloud's runtime API for requests, as on AWS. It's kept warm for ten
minutes and used again; a change to the function replaces it. The code
in it calls ferrocloud's APIs through `AWS_ENDPOINT_URL`, with dummy
credentials. A function URL is `http://<id>.lambda-url.<region>.localhost:4566/`.

| Variable | What it does |
| --- | --- |
| `DOCKER_HOST` | The engine: `unix:///path`, `npipe:////./pipe/name` or `tcp://host:port` |
| `FERROCLOUD_IMAGE_REGISTRY` | Where database and instance images come from, such as a mirror (`mirror.gcr.io/library`). Docker Hub when not set |
| `FERROCLOUD_DATABASE_HOST` | The host endpoints name, `localhost` when not set |
| `FERROCLOUD_LAMBDA_REGISTRY` | What goes before a runtime image's name (`python:3.12`): `public.ecr.aws/lambda/` when not set, or `docker.io/amazon/aws-lambda-` for the same images on Docker Hub |
| `FERROCLOUD_HOST_FOR_CONTAINERS` | How a function's container reaches ferrocloud, when it can't on its own: `host.docker.internal` on a computer, `ferrocloud` in a container |

## The web console

At `http://localhost:4566/_ferrocloud/console/`: what each service holds,
and every request it answered with its headers and bodies, live. It's
built with React and Cloudscape's components, so every table filters,
sorts by any column, pages, and lets you choose its columns and page
size (remembered in your browser), in light and dark.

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

RDS's pages, with their own side navigation, show the real servers:

- **Databases**: each one's status, engine, endpoint, connections and
  CPU, live; Actions to connect, stop or start, reboot, take a
  snapshot, modify (password, port, class, deletion protection), copy
  the endpoint or delete (with a final snapshot).
- **Create database**: PostgreSQL, MySQL or MariaDB and the major
  version, the master user and a password typed or kept in Secrets
  Manager, the port, and the matching `aws rds create-db-instance`
  command.
- **A database's page**: CPU, connections, memory and data size now,
  and tabs: Connectivity (from this computer and from containers, and
  code to connect with psql or mysql, a URL, Node, Python or Java),
  Monitoring (`AWS/RDS` graphs and alarms), Logs (the server's own log,
  errors only, download), Configuration, Snapshots and Tags.
- **Snapshots** (restore to a new database, delete), and subnet and
  parameter groups.

![RDS's databases](docs/console-rds-databases.png)

![A database's Connectivity tab](docs/console-rds-database.png)

![A database's Monitoring tab](docs/console-rds-monitoring.png)

![A database's server log](docs/console-rds-logs.png)

EC2's pages, with their own side navigation, show the real machines and
the network around them:

- **Instances**: each one's name, state, type, zone, private address and
  the ports published for it, live; Instance state to stop, start,
  reboot or terminate several at once; Actions to connect, read its
  system log, change its type or monitor it.
- **Launch an instance**: Amazon Linux, Ubuntu or Debian and the AMI,
  the instance type (its CPUs and memory), a key pair (or import one),
  the subnet and security groups, user data and termination protection,
  and the matching `aws ec2 run-instances` command.
- **An instance's page**: CPU, memory and network now, and tabs:
  Details, Networking, Security (its groups' rules), Connect (a shell in
  it from this computer, its published ports, its addresses), System
  log, Monitoring (`AWS/EC2` graphs and alarms) and Tags.
- **AMIs**, **Key pairs** (import, delete) and **Security groups** (their
  inbound and outbound rules: add and remove them).
- **Your VPCs**, **Subnets**, **Route tables** (routes and subnet
  associations) and **Internet gateways** (attach and detach).

![EC2's instances](docs/console-ec2-instances.png)

![Launch an instance](docs/console-ec2-launch.png)

![An instance's page](docs/console-ec2-instance.png)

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

About 25 services in phases: KMS; SNS, EventBridge, CloudTrail and
SES; API Gateway, ECR, ECS and load balancers that really run your code
and forward your requests (Lambda is here); then
ElastiCache, Route 53, ACM, Step Functions, Kinesis and Cognito. Each service gets a Monitoring tab like DynamoDB's. See [DESIGN.md](DESIGN.md) for the
design and the roadmap, and the issues for the plan.

## Building it

```bash
cargo build --release      # target/release/ferrocloud
cargo test
```

The console is React and TypeScript in [`console/`](console), with
Cloudscape's components, bundled into `console/console.js` and
`console/console.css`. The bundle is committed, so building ferrocloud
needs no Node. After changing the console:

```bash
cd console
npm ci
npm run check   # types
npm run build   # console.js and console.css
```

ferrocloud grew inside [Ferrodock](https://github.com/manimovassagh/Ferrodock),
the native container manager, written in Rust, and moved here with its
history.

## Licence

MIT. The console is built with Cloudscape's components (Apache-2.0)
and React (MIT); see [`console/NOTICE`](console/NOTICE). ferrocloud is an emulator of AWS's
APIs and is not affiliated with Amazon Web Services.
