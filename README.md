# ferrocloud

A local emulator of AWS's APIs, written in Rust. One small program (and a
container image of it) that the AWS CLI, the SDKs and Terraform talk to
unchanged, so you can build and test against AWS on your own computer,
without an account.

> **Moving in.** ferrocloud grew inside
> [Ferrodock](https://github.com/manimovassagh/Ferrodock) and is moving
> here to be its own app. The code arrives with its history in the first
> step of the plan; until then it lives in Ferrodock's `crates/cloud`.

## What works today

| Service | What works |
| --- | --- |
| S3 | Buckets, objects of any size, uploads in parts, copying, versions, tags, presigned URLs; buckets by path or by host |
| SQS | Standard and FIFO queues, long polling, batches, visibility timeouts and delays, dead-letter queues; JSON and query protocols |
| IAM | Roles, users, managed and inline policies, instance profiles, access keys, tags (kept, not enforced) |
| STS | `GetCallerIdentity`, `GetSessionToken`, `AssumeRole`, `AssumeRoleWithWebIdentity` |

A web console in the browser shows what each service holds and every
request it answered.

![Console Home](docs/console-home.png)

## What's next

About 25 services in phases: DynamoDB, Secrets Manager, Parameter Store
and KMS; SNS, EventBridge, CloudWatch, CloudTrail and SES; Lambda, API
Gateway, ECR, ECS and load balancers that really run your code and
forward your requests; then RDS, ElastiCache, Route 53, ACM, Step
Functions, Kinesis and Cognito. See [DESIGN.md](DESIGN.md) for the
design and the roadmap, and the issues for the plan.

## Licence

MIT. The console follows the patterns of Cloudscape (Apache-2.0); see
`console/NOTICE` once the code is here. ferrocloud is an emulator of
AWS's APIs and is not affiliated with Amazon Web Services.
