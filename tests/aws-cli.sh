#!/usr/bin/env bash
# What the real AWS CLI gets from a running ferrocloud. Each service adds
# its everyday commands here as it arrives.
#
# Needs AWS_ENDPOINT_URL (or the default, http://localhost:4566), and any
# credentials and region in the environment.
set -euo pipefail

export AWS_ENDPOINT_URL=${AWS_ENDPOINT_URL:-http://localhost:4566}
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-test}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-test}
export AWS_DEFAULT_REGION=${AWS_DEFAULT_REGION:-us-east-1}
export AWS_PAGER=""

# Runs a command that should fail, and checks the error the CLI prints.
fails_with() {
    local expected=$1
    shift
    local output
    if output=$("$@" 2>&1); then
        echo "expected '$*' to fail with $expected, but it worked:" >&2
        echo "$output" >&2
        exit 1
    fi
    if ! grep -q "$expected" <<<"$output"; then
        echo "expected '$*' to fail with $expected, got:" >&2
        echo "$output" >&2
        exit 1
    fi
    echo "ok: $* -> $expected"
}

# Runs a command and checks its output holds the text.
gives() {
    local expected=$1
    shift
    local output
    output=$("$@")
    if ! grep -q -- "$expected" <<<"$output"; then
        echo "expected '$*' to give $expected, got:" >&2
        echo "$output" >&2
        exit 1
    fi
    echo "ok: $* -> $expected"
}

trust='{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"Service":"lambda.amazonaws.com"},"Action":"sts:AssumeRole"}]}'
allow='{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"*"}]}'

# STS: who am I, and temporary credentials.
gives '"Account": "000000000000"' aws sts get-caller-identity
gives '"AccessKeyId": "ASIA' aws sts get-session-token
gives 'assumed-role/cli-role/me' aws sts assume-role \
    --role-arn arn:aws:iam::000000000000:role/cli-role --role-session-name me

# IAM: a role with tags, an inline policy and attached policies.
gives 'arn:aws:iam::000000000000:role/cli-role' aws iam create-role --role-name cli-role \
    --assume-role-policy-document "$trust" --description "made by the CLI" --tags Key=env,Value=dev
fails_with EntityAlreadyExists aws iam create-role --role-name cli-role --assume-role-policy-document "$trust"
fails_with MalformedPolicyDocument aws iam create-role --role-name broken --assume-role-policy-document 'not json'
gives 'lambda.amazonaws.com' aws iam get-role --role-name cli-role
gives 'made by the CLI' aws iam get-role --role-name cli-role
gives 'cli-role' aws iam list-roles
aws iam tag-role --role-name cli-role --tags Key=team,Value=core
gives '"Key": "team"' aws iam list-role-tags --role-name cli-role
aws iam untag-role --role-name cli-role --tag-keys env
fails_with NoSuchEntity aws iam get-role --role-name nobody

aws iam put-role-policy --role-name cli-role --policy-name inline --policy-document "$allow"
gives 's3:GetObject' aws iam get-role-policy --role-name cli-role --policy-name inline
gives '"inline"' aws iam list-role-policies --role-name cli-role

gives 'arn:aws:iam::000000000000:policy/cli-policy' aws iam create-policy --policy-name cli-policy --policy-document "$allow"
policy=arn:aws:iam::000000000000:policy/cli-policy
gives '"VersionId": "v2"' aws iam create-policy-version --policy-arn "$policy" --policy-document "$allow" --set-as-default
gives '"DefaultVersionId": "v2"' aws iam get-policy --policy-arn "$policy"
gives 's3:GetObject' aws iam get-policy-version --policy-arn "$policy" --version-id v2
aws iam attach-role-policy --role-name cli-role --policy-arn "$policy"
aws iam attach-role-policy --role-name cli-role --policy-arn arn:aws:iam::aws:policy/ReadOnlyAccess
gives 'ReadOnlyAccess' aws iam list-attached-role-policies --role-name cli-role
gives '"AttachmentCount": 1' aws iam get-policy --policy-arn "$policy"
gives '"RoleName": "cli-role"' aws iam list-entities-for-policy --policy-arn "$policy"
fails_with DeleteConflict aws iam delete-policy --policy-arn "$policy"
fails_with DeleteConflict aws iam delete-role --role-name cli-role

# An instance profile around the role.
gives 'instance-profile/cli-profile' aws iam create-instance-profile --instance-profile-name cli-profile
aws iam add-role-to-instance-profile --instance-profile-name cli-profile --role-name cli-role
gives '"RoleName": "cli-role"' aws iam get-instance-profile --instance-profile-name cli-profile
gives 'cli-profile' aws iam list-instance-profiles-for-role --role-name cli-role

# A user with an access key.
gives 'arn:aws:iam::000000000000:user/cli-user' aws iam create-user --user-name cli-user
gives '"AccessKeyId": "AKIA' aws iam create-access-key --user-name cli-user
key=$(aws iam list-access-keys --user-name cli-user --query 'AccessKeyMetadata[0].AccessKeyId' --output text)
fails_with DeleteConflict aws iam delete-user --user-name cli-user
aws iam delete-access-key --user-name cli-user --access-key-id "$key"
aws iam delete-user --user-name cli-user

# And everything taken down again, in the order IAM insists on.
aws iam remove-role-from-instance-profile --instance-profile-name cli-profile --role-name cli-role
aws iam delete-instance-profile --instance-profile-name cli-profile
aws iam detach-role-policy --role-name cli-role --policy-arn "$policy"
aws iam detach-role-policy --role-name cli-role --policy-arn arn:aws:iam::aws:policy/ReadOnlyAccess
aws iam delete-role-policy --role-name cli-role --policy-name inline
aws iam delete-role --role-name cli-role
aws iam delete-policy-version --policy-arn "$policy" --version-id v1
aws iam delete-policy --policy-arn "$policy"
gives '"Roles": \[\]' aws iam list-roles
gives '"Policies": \[\]' aws iam list-policies --scope Local

# S3: buckets and objects, the way people use them.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/site/img"
echo "hello" > "$work/hello.txt"
echo "<h1>hi</h1>" > "$work/site/index.html"
echo "png" > "$work/site/img/logo.png"
# Bigger than the CLI's 8 MiB threshold, so it goes up in parts.
head -c 20000000 /dev/urandom > "$work/big.bin"
s3="aws s3 --only-show-errors"

gives 'make_bucket: cli-bucket' aws s3 mb s3://cli-bucket
fails_with BucketAlreadyOwnedByYou aws s3api create-bucket --bucket cli-bucket
fails_with InvalidBucketName aws s3api create-bucket --bucket Not_A_Bucket
gives 'cli-bucket' aws s3 ls
aws s3api head-bucket --bucket cli-bucket > /dev/null
fails_with 404 aws s3api head-bucket --bucket no-such-bucket
gives '/cli-bucket-eu' aws s3api create-bucket --bucket cli-bucket-eu \
    --create-bucket-configuration LocationConstraint=eu-west-1 --region eu-west-1
gives '"LocationConstraint": "eu-west-1"' aws s3api get-bucket-location --bucket cli-bucket-eu

$s3 cp "$work/hello.txt" s3://cli-bucket/hello.txt
gives 'hello' aws s3 cp s3://cli-bucket/hello.txt -
gives '6 hello.txt' aws s3 ls s3://cli-bucket/
# The ETag is the MD5 of the content.
gives 'b1946ac92492d2347c6235b4d2611184' aws s3api head-object --bucket cli-bucket --key hello.txt
fails_with NoSuchKey aws s3api get-object --bucket cli-bucket --key nope.txt "$work/nope"
fails_with NoSuchBucket aws s3 ls s3://no-such-bucket/

# A folder, synced up and back down.
$s3 sync "$work/site" s3://cli-bucket/site
gives 'PRE img/' aws s3 ls s3://cli-bucket/site/
gives 'site/img/logo.png' aws s3 ls s3://cli-bucket --recursive
$s3 sync s3://cli-bucket/site "$work/back"
diff -r "$work/site" "$work/back"
gives '"KeyCount": 2' aws s3api list-objects-v2 --bucket cli-bucket --delimiter / --max-keys 2 --no-paginate
gives 'NextContinuationToken' aws s3api list-objects-v2 --bucket cli-bucket --max-keys 1 --no-paginate

# A large file goes up in parts and comes back the same.
$s3 cp "$work/big.bin" s3://cli-bucket/big.bin
gives '"ContentLength": 20000000' aws s3api head-object --bucket cli-bucket --key big.bin
$s3 cp s3://cli-bucket/big.bin "$work/big.out"
cmp "$work/big.bin" "$work/big.out"
aws s3api get-object --bucket cli-bucket --key hello.txt --range bytes=1-3 "$work/part" > /dev/null
[ "$(cat "$work/part")" = "ell" ]

# Metadata, tags and copies.
aws s3api put-object --bucket cli-bucket --key meta.txt --body "$work/hello.txt" \
    --content-type text/plain --metadata owner=me --tagging 'env=dev' > /dev/null
gives '"owner": "me"' aws s3api head-object --bucket cli-bucket --key meta.txt
gives '"Value": "dev"' aws s3api get-object-tagging --bucket cli-bucket --key meta.txt
aws s3api put-object-tagging --bucket cli-bucket --key meta.txt --tagging 'TagSet=[{Key=team,Value=core}]'
gives '"Key": "team"' aws s3api get-object-tagging --bucket cli-bucket --key meta.txt
$s3 cp s3://cli-bucket/meta.txt s3://cli-bucket-eu/copy.txt
gives '"ContentType": "text/plain"' aws s3api head-object --bucket cli-bucket-eu --key copy.txt
$s3 mv s3://cli-bucket-eu/copy.txt s3://cli-bucket-eu/moved.txt
gives 'moved.txt' aws s3 ls s3://cli-bucket-eu/
fails_with 'Not Found' aws s3api head-object --bucket cli-bucket-eu --key copy.txt

# A presigned URL works with no credentials, and so does the bucket's
# name in the host.
url=$(aws s3 presign s3://cli-bucket/hello.txt --expires-in 60)
[ "$(curl -fsS "$url")" = "hello" ]
host=${AWS_ENDPOINT_URL#http://}
[ "$(curl -fsS -H "Host: cli-bucket.localhost:${host##*:}" "$AWS_ENDPOINT_URL/hello.txt")" = "hello" ]

# Versions: old ones are kept, a delete only hides, and both come back.
aws s3api put-bucket-versioning --bucket cli-bucket --versioning-configuration Status=Enabled
gives '"Status": "Enabled"' aws s3api get-bucket-versioning --bucket cli-bucket
echo "second" > "$work/hello.txt"
$s3 cp "$work/hello.txt" s3://cli-bucket/hello.txt
first=$(aws s3api list-object-versions --bucket cli-bucket --prefix hello.txt \
    --query 'Versions[?IsLatest==`false`].VersionId | [0]' --output text)
aws s3api get-object --bucket cli-bucket --key hello.txt --version-id "$first" "$work/v1" > /dev/null
[ "$(cat "$work/v1")" = "hello" ]
gives '"DeleteMarker": true' aws s3api delete-object --bucket cli-bucket --key hello.txt
fails_with 'Not Found' aws s3api head-object --bucket cli-bucket --key hello.txt
gives '"DeleteMarkers"' aws s3api list-object-versions --bucket cli-bucket --prefix hello.txt
marker=$(aws s3api list-object-versions --bucket cli-bucket --prefix hello.txt \
    --query 'DeleteMarkers[0].VersionId' --output text)
aws s3api delete-object --bucket cli-bucket --key hello.txt --version-id "$marker" > /dev/null
gives 'second' aws s3 cp s3://cli-bucket/hello.txt -

# What Terraform sets on a bucket and reads back.
aws s3api put-bucket-tagging --bucket cli-bucket --tagging 'TagSet=[{Key=env,Value=dev}]'
gives '"Value": "dev"' aws s3api get-bucket-tagging --bucket cli-bucket
aws s3api put-bucket-cors --bucket cli-bucket --cors-configuration \
    'CORSRules=[{AllowedMethods=[GET],AllowedOrigins=[*]}]'
gives '"AllowedMethods"' aws s3api get-bucket-cors --bucket cli-bucket
aws s3api delete-bucket-cors --bucket cli-bucket
fails_with NoSuchCORSConfiguration aws s3api get-bucket-cors --bucket cli-bucket
aws s3api put-bucket-policy --bucket cli-bucket --policy "$allow"
gives 's3:GetObject' aws s3api get-bucket-policy --bucket cli-bucket
fails_with NoSuchLifecycleConfiguration aws s3api get-bucket-lifecycle-configuration --bucket cli-bucket
fails_with ServerSideEncryptionConfigurationNotFoundError aws s3api get-bucket-encryption --bucket cli-bucket
gives 'FULL_CONTROL' aws s3api get-bucket-acl --bucket cli-bucket
aws s3api get-bucket-notification-configuration --bucket cli-bucket > /dev/null

# An upload left unfinished can be seen and abandoned.
upload=$(aws s3api create-multipart-upload --bucket cli-bucket --key half --query UploadId --output text)
gives "$upload" aws s3api list-multipart-uploads --bucket cli-bucket
aws s3api abort-multipart-upload --bucket cli-bucket --key half --upload-id "$upload"
fails_with NoSuchUpload aws s3api list-parts --bucket cli-bucket --key half --upload-id "$upload"

# A bucket goes only once it's empty, versions included.
fails_with BucketNotEmpty aws s3 rb s3://cli-bucket
$s3 rm s3://cli-bucket-eu --recursive
gives 'remove_bucket: cli-bucket-eu' aws s3 rb s3://cli-bucket-eu
aws s3api put-bucket-versioning --bucket cli-bucket --versioning-configuration Status=Suspended
aws s3api list-object-versions --bucket cli-bucket --output json \
    --query '{Objects: [Versions, DeleteMarkers][][].{Key: Key, VersionId: VersionId}, Quiet: `true`}' > "$work/all.json"
aws s3api delete-objects --bucket cli-bucket --delete "file://$work/all.json" > /dev/null
gives 'remove_bucket: cli-bucket' aws s3 rb s3://cli-bucket
gives '"Buckets": \[\]' aws s3api list-buckets

# SQS: a queue, messages with attributes (the CLI checks their MD5s),
# long polling, batches, a dead-letter queue and a FIFO queue. Version 1
# of the CLI ignores AWS_ENDPOINT_URL for SQS, so it's given here.
sqs() { aws --endpoint-url "$AWS_ENDPOINT_URL" sqs "$@"; }
gives '000000000000/cli-jobs' sqs create-queue --queue-name cli-jobs \
    --attributes VisibilityTimeout=1 --tags team=shop
jobs=$(sqs get-queue-url --queue-name cli-jobs --query QueueUrl --output text)
gives '"MD5OfMessageAttributes"' sqs send-message --queue-url "$jobs" --message-body '{"order": 7}' \
    --message-attributes 'kind={DataType=String,StringValue=order}'
gives '"Body": "{\\"order\\": 7}"' sqs receive-message --queue-url "$jobs" \
    --message-attribute-names All --attribute-names All --wait-time-seconds 1
gives '"ApproximateNumberOfMessagesNotVisible": "1"' sqs get-queue-attributes --queue-url "$jobs" --attribute-names All
sleep 1.2
receipt=$(sqs receive-message --queue-url "$jobs" --query 'Messages[0].ReceiptHandle' --output text)
sqs delete-message --queue-url "$jobs" --receipt-handle "$receipt"
gives '"ApproximateNumberOfMessages": "0"' sqs get-queue-attributes --queue-url "$jobs" --attribute-names All
gives '"team": "shop"' sqs list-queue-tags --queue-url "$jobs"
gives '"Id": "b"' sqs send-message-batch --queue-url "$jobs" \
    --entries Id=a,MessageBody=one Id=b,MessageBody=two
sqs purge-queue --queue-url "$jobs"
# A receive that waits gets a message sent while it waits.
(sleep 1; sqs send-message --queue-url "$jobs" --message-body late > /dev/null) &
gives '"Body": "late"' sqs receive-message --queue-url "$jobs" --wait-time-seconds 5
wait

# Dead letters after two receives.
dlq_arn=$(sqs get-queue-attributes --queue-url "$(sqs create-queue --queue-name cli-dlq \
    --query QueueUrl --output text)" --attribute-names QueueArn --query Attributes.QueueArn --output text)
work_q=$(sqs create-queue --queue-name cli-work --query QueueUrl --output text \
    --attributes "{\"VisibilityTimeout\":\"0\",\"RedrivePolicy\":\"{\\\"deadLetterTargetArn\\\":\\\"$dlq_arn\\\",\\\"maxReceiveCount\\\":\\\"2\\\"}\"}")
sqs send-message --queue-url "$work_q" --message-body poison > /dev/null
sqs receive-message --queue-url "$work_q" > /dev/null
sqs receive-message --queue-url "$work_q" > /dev/null
sqs receive-message --queue-url "$work_q" > /dev/null
gives '"Body": "poison"' sqs receive-message --queue-url "$(sqs get-queue-url --queue-name cli-dlq --query QueueUrl --output text)"
gives 'cli-work' sqs list-dead-letter-source-queues --queue-url "$(sqs get-queue-url --queue-name cli-dlq --query QueueUrl --output text)"

# FIFO: order within a group, and duplicates dropped.
fifo=$(sqs create-queue --queue-name cli-orders.fifo --query QueueUrl --output text \
    --attributes FifoQueue=true,ContentBasedDeduplication=true)
gives '"SequenceNumber"' sqs send-message --queue-url "$fifo" --message-body first --message-group-id a
sqs send-message --queue-url "$fifo" --message-body first --message-group-id a > /dev/null
sqs send-message --queue-url "$fifo" --message-body second --message-group-id a > /dev/null
gives '"Body": "first"' sqs receive-message --queue-url "$fifo" --max-number-of-messages 10
fails_with 'MissingParameter' sqs send-message --queue-url "$fifo" --message-body x

fails_with 'NonExistentQueue' sqs get-queue-url --queue-name nope
gives 'cli-orders.fifo' sqs list-queues --queue-name-prefix cli-
for q in "$jobs" "$work_q" "$fifo"; do sqs delete-queue --queue-url "$q"; done
sqs delete-queue --queue-url "$(sqs get-queue-url --queue-name cli-dlq --query QueueUrl --output text)"
gives '"QueueUrls": \[\]\|^$' sqs list-queues --output json

# Secrets Manager: values with versions and stages, deleting with a
# recovery window, and restoring.
sm() { aws secretsmanager "$@"; }
gives 'cli/db' sm create-secret --name cli/db --secret-string '{"user":"app","password":"one"}' \
    --tags Key=team,Value=web
fails_with ResourceExistsException sm create-secret --name cli/db --secret-string x
gives '"SecretString": "{\\"user\\":\\"app\\",\\"password\\":\\"one\\"}"' sm get-secret-value --secret-id cli/db
sm put-secret-value --secret-id cli/db --secret-string two > /dev/null
gives '"SecretString": "two"' sm get-secret-value --secret-id cli/db
gives '"SecretString": "{' sm get-secret-value --secret-id cli/db --version-stage AWSPREVIOUS
gives 'cli/db' sm list-secrets --filters Key=tag-key,Values=team
gives '"RandomPassword"' sm get-random-password --password-length 24
gives 'DeletionDate' sm delete-secret --secret-id cli/db --recovery-window-in-days 7
fails_with 'InvalidRequestException.*marked for deletion' sm get-secret-value --secret-id cli/db
sm restore-secret --secret-id cli/db > /dev/null
gives '"SecretString": "two"' sm get-secret-value --secret-id cli/db
sm delete-secret --secret-id cli/db --force-delete-without-recovery > /dev/null
fails_with ResourceNotFoundException sm get-secret-value --secret-id cli/db

# Parameter Store: paths, versions, labels, and SecureString read with
# and without decryption.
ssm() { aws ssm "$@"; }
gives '"Version": 1' ssm put-parameter --name /cli/db/url --value postgres://db --type String
ssm put-parameter --name /cli/db/password --value hunter2 --type SecureString > /dev/null
ssm put-parameter --name /cli/name --value one > /dev/null
fails_with ParameterAlreadyExists ssm put-parameter --name /cli/name --value two
gives '"Version": 2' ssm put-parameter --name /cli/name --value two --overwrite
gives '"Value": "hunter2"' ssm get-parameter --name /cli/db/password --with-decryption
gives '/cli/db/password' ssm get-parameters-by-path --path /cli --recursive
gives '"Value": "one"' ssm get-parameter --name /cli/name:1
ssm label-parameter-version --name /cli/name --parameter-version 1 --labels stable > /dev/null
gives '"Value": "one"' ssm get-parameter --name /cli/name:stable
gives '"Version": 2' ssm get-parameter-history --name /cli/name
gives '/cli/db/url' ssm describe-parameters --parameter-filters Key=Name,Option=BeginsWith,Values=/cli/db
ssm delete-parameters --names /cli/db/url /cli/db/password /cli/name > /dev/null
fails_with ParameterNotFound ssm get-parameter --name /cli/name

# DynamoDB: a table with a sort key and an index; writes with
# conditions, updates, queries, scans, a transaction, expiry.
ddb() { aws dynamodb "$@"; }
gives '"CREATING"' ddb create-table --table-name cli-orders \
    --attribute-definitions AttributeName=pk,AttributeType=S AttributeName=sk,AttributeType=N AttributeName=status,AttributeType=S \
    --key-schema AttributeName=pk,KeyType=HASH AttributeName=sk,KeyType=RANGE --billing-mode PAY_PER_REQUEST \
    --global-secondary-indexes 'IndexName=by-status,KeySchema=[{AttributeName=status,KeyType=HASH}],Projection={ProjectionType=ALL}'
ddb wait table-exists --table-name cli-orders
fails_with ResourceInUseException ddb create-table --table-name cli-orders \
    --attribute-definitions AttributeName=pk,AttributeType=S --key-schema AttributeName=pk,KeyType=HASH --billing-mode PAY_PER_REQUEST
for i in 1 2 3; do
    ddb put-item --table-name cli-orders --item "{\"pk\":{\"S\":\"ada\"},\"sk\":{\"N\":\"$i\"},\"status\":{\"S\":\"open\"},\"total\":{\"N\":\"${i}0\"}}"
done
fails_with ConditionalCheckFailedException ddb put-item --table-name cli-orders \
    --item '{"pk":{"S":"ada"},"sk":{"N":"1"}}' --condition-expression 'attribute_not_exists(pk)'
gives '"N": "15"' ddb update-item --table-name cli-orders --key '{"pk":{"S":"ada"},"sk":{"N":"1"}}' \
    --update-expression 'SET total = total + :five' --expression-attribute-values '{":five":{"N":"5"}}' --return-values UPDATED_NEW
gives '"Count": 2' ddb query --table-name cli-orders --key-condition-expression 'pk = :p AND sk >= :two' \
    --expression-attribute-values '{":p":{"S":"ada"},":two":{"N":"2"}}'
gives '"Count": 3' ddb query --table-name cli-orders --index-name by-status \
    --key-condition-expression '#s = :open' --expression-attribute-names '{"#s":"status"}' --expression-attribute-values '{":open":{"S":"open"}}'
gives '"Count": 1' ddb scan --table-name cli-orders --filter-expression 'total > :x' --expression-attribute-values '{":x":{"N":"20"}}'
fails_with ValidationException ddb get-item --table-name cli-orders --key '{"pk":{"S":"ada"}}'
fails_with TransactionCanceledException ddb transact-write-items --transact-items \
    '[{"Delete":{"TableName":"cli-orders","Key":{"pk":{"S":"ada"},"sk":{"N":"2"}}}},{"ConditionCheck":{"TableName":"cli-orders","Key":{"pk":{"S":"ada"},"sk":{"N":"3"}},"ConditionExpression":"attribute_not_exists(pk)"}}]'
gives '"sk"' ddb get-item --table-name cli-orders --key '{"pk":{"S":"ada"},"sk":{"N":"2"}}'
gives '"Enabled": true' ddb update-time-to-live --table-name cli-orders --time-to-live-specification Enabled=true,AttributeName=expires
gives '"ItemCount": 3' ddb describe-table --table-name cli-orders
gives cli-orders ddb list-tables
ddb delete-table --table-name cli-orders > /dev/null
fails_with ResourceNotFoundException ddb describe-table --table-name cli-orders

# CloudWatch: custom metrics, statistics, an alarm that fires, a
# dashboard; and the request metrics every service gets.
cw() { aws cloudwatch "$@"; }
cw put-metric-data --namespace CliApp --metric-name Hits --dimensions Page=home --unit Count --value 3
cw put-metric-data --namespace CliApp --metric-name Hits --dimensions Page=home --unit Count --value 5
gives '"Sum": 8.0' cw get-metric-statistics --namespace CliApp --metric-name Hits --dimensions Name=Page,Value=home \
    --statistics Sum Maximum --period 60 --start-time "$(date -u -d '-5 min' +%FT%TZ)" --end-time "$(date -u -d '+1 min' +%FT%TZ)"
gives '"Hits"' cw list-metrics --namespace CliApp
gives '"Values"' cw get-metric-data --start-time "$(date -u -d '-5 min' +%FT%TZ)" --end-time "$(date -u -d '+1 min' +%FT%TZ)" \
    --metric-data-queries '[{"Id":"h","MetricStat":{"Metric":{"Namespace":"CliApp","MetricName":"Hits","Dimensions":[{"Name":"Page","Value":"home"}]},"Period":60,"Stat":"Sum"},"ReturnData":false},{"Id":"double","Expression":"h * 2"}]'
fails_with InvalidParameterValue cw put-metric-data --namespace AWS/Mine --metric-name x --value 1
cw put-metric-alarm --alarm-name cli-hits --namespace CliApp --metric-name Hits --dimensions Name=Page,Value=home \
    --statistic Sum --period 60 --evaluation-periods 2 --datapoints-to-alarm 1 --threshold 5 --comparison-operator GreaterThanThreshold
gives '"StateValue": "ALARM"' cw describe-alarms --alarm-names cli-hits
gives StateUpdate cw describe-alarm-history --alarm-name cli-hits
cw set-alarm-state --alarm-name cli-hits --state-value OK --state-reason "by hand"
gives '"StateValue": "OK"' cw describe-alarms --alarm-names cli-hits
cw delete-alarms --alarm-names cli-hits
fails_with ResourceNotFound cw delete-alarms --alarm-names cli-hits
gives '"DashboardValidationMessages": \[\]' cw put-dashboard --dashboard-name cli-board --dashboard-body '{"widgets":[]}'
gives cli-board cw list-dashboards
fails_with ResourceNotFound cw get-dashboard --dashboard-name nope
cw delete-dashboards --dashboard-names cli-board
gives '"Requests"' cw list-metrics --namespace ferrocloud --dimensions Name=Service,Value=dynamodb

# RDS: a real PostgreSQL server, which psql signs in to; a snapshot, a
# new password, a reboot, a restore, and deleting with a last snapshot.
# Needs a container engine: without one, the error says how to give it
# one. (`--endpoint-url`: version 1 of the CLI ignores AWS_ENDPOINT_URL
# for RDS.)
rds() { aws rds --endpoint-url "$AWS_ENDPOINT_URL" "$@"; }
# psql from the official image, on the computer's network.
psql_in() { docker run --rm --network host -e PGPASSWORD="$1" "${FERROCLOUD_IMAGE_REGISTRY:+$FERROCLOUD_IMAGE_REGISTRY/}postgres:17-alpine" \
    psql -qtA -h localhost -p "$2" -U app -d shop -c "$3"; }
# Waits for an instance's or a snapshot's status (the CLI's waiters look
# only every 30 seconds); `gone` for an instance deleted.
until_status() {
    local kind=$1 id=$2 wanted=$3 now=""
    for _ in $(seq 300); do
        if [ "$kind" = instance ]; then
            now=$(rds describe-db-instances --db-instance-identifier "$id" --query 'DBInstances[0].DBInstanceStatus' --output text 2>&1) \
                || { grep -q DBInstanceNotFound <<<"$now" && now=gone; }
        else
            now=$(rds describe-db-snapshots --db-snapshot-identifier "$id" --query 'DBSnapshots[0].Status' --output text 2>&1)
        fi
        [ "$now" = "$wanted" ] && return 0
        sleep 1
    done
    echo "$kind $id is $now, not $wanted, after 5 minutes" >&2
    exit 1
}
db=cli-pg-$RANDOM
if output=$(rds create-db-instance --db-instance-identifier "$db" --engine postgres --engine-version 17 \
    --db-instance-class db.t4g.micro --master-username app --master-user-password 's3cret-pass' --db-name shop \
    --tags Key=env,Value=dev 2>&1); then
    gives '"DBInstanceStatus": "creating"' echo "$output"
    until_status instance "$db" available
    port=$(rds describe-db-instances --db-instance-identifier "$db" --query 'DBInstances[0].Endpoint.Port' --output text)
    gives '^3$' psql_in 's3cret-pass' "$port" "CREATE TABLE t (n int); INSERT INTO t VALUES (1), (2); SELECT sum(n) FROM t"
    gives '"Key": "env"' rds list-tags-for-resource --resource-name "arn:aws:rds:us-east-1:000000000000:db:$db"
    # The server's own log, as RDS gives it.
    gives 'error/postgresql.log' rds describe-db-log-files --db-instance-identifier "$db"
    gives 'ready to accept connections' rds download-db-log-file-portion --db-instance-identifier "$db" \
        --log-file-name error/postgresql.log --number-of-lines 50 --output text
    fails_with DBLogFileNotFoundFault rds download-db-log-file-portion --db-instance-identifier "$db" --log-file-name error/nope.log
    fails_with DBInstanceAlreadyExists rds create-db-instance --db-instance-identifier "$db" --engine postgres \
        --db-instance-class db.t4g.micro --master-username app --master-user-password 's3cret-pass'
    rds create-db-snapshot --db-instance-identifier "$db" --db-snapshot-identifier "$db-snap" > /dev/null
    until_status snapshot "$db-snap" available
    until_status instance "$db" available
    gives '"MasterUserPassword"' rds modify-db-instance --db-instance-identifier "$db" --master-user-password 'n3w-password' --apply-immediately
    until_status instance "$db" available
    gives '^3$' psql_in 'n3w-password' "$port" "SELECT sum(n) FROM t"
    gives '"DBInstanceStatus": "rebooting"' rds reboot-db-instance --db-instance-identifier "$db"
    until_status instance "$db" available
    rds restore-db-instance-from-db-snapshot --db-instance-identifier "$db-copy" --db-snapshot-identifier "$db-snap" > /dev/null
    until_status instance "$db-copy" available
    copy_port=$(rds describe-db-instances --db-instance-identifier "$db-copy" --query 'DBInstances[0].Endpoint.Port' --output text)
    gives '^3$' psql_in 's3cret-pass' "$copy_port" "SELECT sum(n) FROM t"
    fails_with InvalidParameterCombination rds delete-db-instance --db-instance-identifier "$db"
    rds delete-db-instance --db-instance-identifier "$db" --final-db-snapshot-identifier "$db-last" > /dev/null
    rds delete-db-instance --db-instance-identifier "$db-copy" --skip-final-snapshot > /dev/null
    until_status instance "$db" gone
    until_status instance "$db-copy" gone
    gives "$db-last" rds describe-db-snapshots --db-instance-identifier "$db"
    rds delete-db-snapshot --db-snapshot-identifier "$db-snap" > /dev/null
    rds delete-db-snapshot --db-snapshot-identifier "$db-last" > /dev/null
    fails_with DBInstanceNotFound rds describe-db-instances --db-instance-identifier "$db"
else
    gives ContainerEngineUnavailable echo "$output"
    echo "skipped: RDS's servers (no container engine)"
fi
fails_with "Invalid DB engine" rds create-db-instance --db-instance-identifier other --engine oracle-ee \
    --db-instance-class db.t4g.micro --master-username app --master-user-password 's3cret-pass'
gives '"Engine": "mariadb"' rds describe-db-engine-versions --engine mariadb --default-only

# EC2: a VPC with a subnet, an internet gateway, a route and a security
# group, with the checks AWS makes; then two real Linux instances in it
# that reach each other, with user data, a key pair, stop, resize, start
# and terminate. The instances need a container engine, as RDS's servers
# do. (`--endpoint-url`: version 1 of the CLI ignores AWS_ENDPOINT_URL
# for EC2.)
ec2() { aws ec2 --endpoint-url "$AWS_ENDPOINT_URL" "$@"; }
gives '"IsDefault": true' ec2 describe-vpcs --filters Name=is-default,Values=true
vpc=$(ec2 create-vpc --cidr-block 10.9.0.0/16 --tag-specifications 'ResourceType=vpc,Tags=[{Key=Name,Value=cli}]' --query Vpc.VpcId --output text)
subnet=$(ec2 create-subnet --vpc-id "$vpc" --cidr-block 10.9.1.0/24 --availability-zone us-east-1a --query Subnet.SubnetId --output text)
fails_with InvalidSubnet.Conflict ec2 create-subnet --vpc-id "$vpc" --cidr-block 10.9.1.0/25
fails_with InvalidSubnet.Range ec2 create-subnet --vpc-id "$vpc" --cidr-block 10.8.0.0/24
igw=$(ec2 create-internet-gateway --query InternetGateway.InternetGatewayId --output text)
ec2 attach-internet-gateway --internet-gateway-id "$igw" --vpc-id "$vpc"
rtb=$(ec2 describe-route-tables --filters "Name=vpc-id,Values=$vpc" Name=association.main,Values=true --query 'RouteTables[0].RouteTableId' --output text)
gives '"Return": true' ec2 create-route --route-table-id "$rtb" --destination-cidr-block 0.0.0.0/0 --gateway-id "$igw"
sg=$(ec2 create-security-group --group-name cli-web --description web --vpc-id "$vpc" --query GroupId --output text)
ec2 authorize-security-group-ingress --group-id "$sg" --protocol tcp --port 80 --cidr 0.0.0.0/0 > /dev/null
fails_with InvalidPermission.Duplicate ec2 authorize-security-group-ingress --group-id "$sg" --protocol tcp --port 80 --cidr 0.0.0.0/0
fails_with DependencyViolation ec2 delete-vpc --vpc-id "$vpc"
ami=$(aws ssm get-parameter --name /aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64 --query Parameter.Value --output text)
gives al2023-ami ec2 describe-images --image-ids "$ami"
gives '"VCpuInfo"' ec2 describe-instance-types --instance-types t3.micro
key_file=$(mktemp)
python3 -c "import base64,os,struct; b=lambda x: struct.pack('>I',len(x))+x; print('ssh-ed25519 '+base64.b64encode(b(b'ssh-ed25519')+b(os.urandom(32))).decode())" > "$key_file"
gives '"KeyFingerprint"' ec2 import-key-pair --key-name cli-key --public-key-material "fileb://$key_file"
fails_with InvalidKeyPair.Duplicate ec2 import-key-pair --key-name cli-key --public-key-material "fileb://$key_file"
user_data=$(mktemp)
printf '#!/bin/sh\necho hello from user data\nmkdir -p /www && echo hi from $(cat /etc/hostname) > /www/index.html\ncd /www && nohup python3 -m http.server 80 > /dev/null 2>&1 &\n' > "$user_data"
if output=$(ec2 run-instances --image-id "$ami" --instance-type t3.micro --count 2 --subnet-id "$subnet" \
    --security-group-ids "$sg" --key-name cli-key --user-data "file://$user_data" \
    --query 'Instances[].InstanceId' --output text 2>&1); then
    read -r one two <<<"$output"
    ec2 wait instance-running --instance-ids "$one" "$two"
    two_ip=$(ec2 describe-instances --instance-ids "$two" --query 'Reservations[0].Instances[0].PrivateIpAddress' --output text)
    gives '^10\.9\.1\.' echo "$two_ip"
    for _ in $(seq 30); do
        ec2 get-console-output --instance-id "$two" --output text | grep -q 'instance is up' && break
        sleep 1
    done
    gives 'hello from user data' ec2 get-console-output --instance-id "$one" --output text
    # Its image's user, with the key pair's public key.
    gives "^/home/ec2-user$" docker exec -u ec2-user "ferrocloud-ec2-$one" sh -c 'echo $HOME'
    gives ssh-ed25519 docker exec "ferrocloud-ec2-$one" cat /home/ec2-user/.ssh/authorized_keys
    # They reach each other at their private addresses.
    gives "hi from ip-${two_ip//./-}" docker exec "ferrocloud-ec2-$one" curl -s -m 5 "http://$two_ip/"
    gives '"Name": "stopping"' ec2 stop-instances --instance-ids "$one"
    ec2 wait instance-stopped --instance-ids "$one"
    ec2 modify-instance-attribute --instance-id "$one" --instance-type '{"Value":"t3.small"}'
    ec2 start-instances --instance-ids "$one" > /dev/null
    ec2 wait instance-running --instance-ids "$one"
    gives t3.small ec2 describe-instances --instance-ids "$one" --query 'Reservations[0].Instances[0].InstanceType'
    fails_with DependencyViolation ec2 delete-subnet --subnet-id "$subnet"
    ec2 terminate-instances --instance-ids "$one" "$two" > /dev/null
    ec2 wait instance-terminated --instance-ids "$one" "$two"
else
    gives ContainerEngineUnavailable echo "$output"
    echo "skipped: EC2's instances (no container engine)"
fi
ec2 delete-key-pair --key-name cli-key
rm -f "$key_file" "$user_data"
ec2 delete-security-group --group-id "$sg"
ec2 delete-subnet --subnet-id "$subnet"
ec2 detach-internet-gateway --internet-gateway-id "$igw" --vpc-id "$vpc"
ec2 delete-internet-gateway --internet-gateway-id "$igw"
ec2 delete-vpc --vpc-id "$vpc"
fails_with InvalidVpcID.NotFound ec2 describe-vpcs --vpc-ids "$vpc"

# CloudWatch Logs: a group with a stream and lines, read back, filtered
# by pattern and counted by an Insights query.
aws logs create-log-group --log-group-name /cli/app --tags team=core
fails_with ResourceAlreadyExistsException aws logs create-log-group --log-group-name /cli/app
aws logs put-retention-policy --log-group-name /cli/app --retention-in-days 7
aws logs create-log-stream --log-group-name /cli/app --log-stream-name web
now_ms=$(( $(date +%s) * 1000 ))
lines_file=$(mktemp)
cat > "$lines_file" <<EOF
[{"timestamp": $now_ms, "message": "INFO started"},
 {"timestamp": $((now_ms + 1)), "message": "ERROR disk full"},
 {"timestamp": $((now_ms + 2)), "message": "{\"level\": \"error\", \"ms\": 12}"}]
EOF
aws logs put-log-events --log-group-name /cli/app --log-stream-name web --log-events "file://$lines_file" > /dev/null
rm -f "$lines_file"
gives '"retentionInDays": 7' aws logs describe-log-groups --log-group-name-prefix /cli/
gives 'disk full' aws logs get-log-events --log-group-name /cli/app --log-stream-name web
gives 'disk full' aws logs filter-log-events --log-group-name /cli/app --filter-pattern ERROR
gives 'ms..: 12' aws logs filter-log-events --log-group-name /cli/app --filter-pattern '{ $.level = "error" }'
query=$(aws logs start-query --log-group-name /cli/app --start-time $(( $(date +%s) - 600 )) \
    --end-time $(( $(date +%s) + 60 )) --query-string 'filter @message like /ERROR|error/ | stats count(*) as errors by bin(1m)' \
    --query queryId --output text)
gives '"value": "2"' aws logs get-query-results --query-id "$query"
fails_with MalformedQueryException aws logs start-query --log-group-name /cli/app --start-time 0 --end-time 1 \
    --query-string 'nonsense here'
if aws --version 2>&1 | grep -q '^aws-cli/2'; then
    gives 'disk full' aws logs tail /cli/app --since 10m
fi
aws logs delete-log-group --log-group-name /cli/app
fails_with ResourceNotFoundException aws logs describe-log-streams --log-group-name /cli/app

# Lambda: a Python and a Node.js function that really run, in AWS's
# runtime images, with their output in CloudWatch Logs; versions, an
# alias, a URL, and events sent on to SQS. (Needs a container engine.)
fails_with ResourceNotFoundException aws lambda get-function --function-name nope
fn_dir=$(mktemp -d)
cat > "$fn_dir/app.py" <<'EOF'
import json
print("loading")
def handler(event, context):
    print("got", json.dumps(event))
    if event.get("fail"):
        raise ValueError("asked to fail")
    return {"hello": event.get("name"), "fn": context.function_name}
EOF
cat > "$fn_dir/index.js" <<'EOF'
exports.handler = async (event) => {
  console.log("node got", JSON.stringify(event));
  if (event.rawPath !== undefined) return { statusCode: 201, body: "hi from " + event.rawPath };
  return { sum: (event.a || 0) + (event.b || 0) };
};
EOF
python3 - "$fn_dir" <<'EOF'
import sys, zipfile
d = sys.argv[1]
for name, file in [("py.zip", "app.py"), ("node.zip", "index.js")]:
    with zipfile.ZipFile(f"{d}/{name}", "w") as z:
        z.write(f"{d}/{file}", file)
EOF
# Version 2 of the CLI reads --payload as base64 unless told otherwise.
invoke() {
    if aws --version 2>&1 | grep -q '^aws-cli/2'; then
        aws lambda invoke --cli-binary-format raw-in-base64-out "$@"
    else
        aws lambda invoke "$@"
    fi
}
role=arn:aws:iam::000000000000:role/cli-role
if output=$(aws lambda create-function --function-name cli-py --runtime python3.12 --handler app.handler \
    --role "$role" --zip-file "fileb://$fn_dir/py.zip" --timeout 10 2>&1); then
    aws lambda wait function-active-v2 --function-name cli-py
    invoke --function-name cli-py --payload '{"name":"cli"}' \
        --log-type Tail --query LogResult --output text "$fn_dir/out.json" | base64 -d > "$fn_dir/tail.txt"
    gives '"hello": "cli"' cat "$fn_dir/out.json"
    gives 'got {"name": "cli"}' cat "$fn_dir/tail.txt"
    gives Unhandled invoke --function-name cli-py --payload '{"fail":true}' "$fn_dir/out.json"
    gives 'asked to fail' cat "$fn_dir/out.json"
    gives 'REPORT RequestId' aws logs filter-log-events --log-group-name /aws/lambda/cli-py
    gives 'loading' aws logs filter-log-events --log-group-name /aws/lambda/cli-py --filter-pattern loading

    aws lambda create-function --function-name cli-node --runtime nodejs20.x --handler index.handler \
        --role "$role" --zip-file "fileb://$fn_dir/node.zip" --publish > /dev/null
    aws lambda wait function-active-v2 --function-name cli-node
    invoke --function-name cli-node --payload '{"a":2,"b":40}' "$fn_dir/out.json" > /dev/null
    gives '"sum":42' cat "$fn_dir/out.json"
    gives '"1"' aws lambda list-versions-by-function --function-name cli-node --query 'Versions[1].Version'
    aws lambda create-alias --function-name cli-node --name live --function-version 1 > /dev/null
    gives '"1"' invoke --function-name cli-node:live "$fn_dir/out.json" --query ExecutedVersion
    url=$(aws lambda create-function-url-config --function-name cli-node --auth-type NONE --query FunctionUrl --output text)
    gives 'hi from /a/b' curl -sS "${url}a/b"

    aws sqs --endpoint-url "$AWS_ENDPOINT_URL" create-queue --queue-name cli-done > /dev/null
    aws lambda put-function-event-invoke-config --function-name cli-py --maximum-retry-attempts 0 \
        --destination-config '{"OnFailure":{"Destination":"arn:aws:sqs:us-east-1:000000000000:cli-done"}}' > /dev/null
    gives 202 invoke --function-name cli-py --invocation-type Event --payload '{"fail":true}' "$fn_dir/out.json"
    gives RetriesExhausted aws sqs --endpoint-url "$AWS_ENDPOINT_URL" receive-message --queue-url "$AWS_ENDPOINT_URL/000000000000/cli-done" \
        --wait-time-seconds 20
    aws sqs --endpoint-url "$AWS_ENDPOINT_URL" delete-queue --queue-url "$AWS_ENDPOINT_URL/000000000000/cli-done"
    aws lambda delete-function --function-name cli-py > /dev/null
    aws lambda delete-function --function-name cli-node > /dev/null
    aws logs delete-log-group --log-group-name /aws/lambda/cli-py
    aws logs delete-log-group --log-group-name /aws/lambda/cli-node
else
    gives ContainerEngineUnavailable echo "$output"
    echo "skipped: Lambda's functions (no container engine)"
fi
fails_with ResourceNotFoundException aws lambda get-function --function-name cli-py
rm -rf "$fn_dir"

# Services that aren't here yet: each protocol's "not supported" error
# reaches the CLI in a form it understands, naming the service.
fails_with "UnknownOperationException.*the service 'kinesis'" aws kinesis list-streams

echo "all good"
