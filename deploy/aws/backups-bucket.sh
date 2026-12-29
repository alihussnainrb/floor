#!/usr/bin/env bash
# Makes the S3 bucket Floor's backups go to, and a key that reaches that bucket only
# (docs/backups.md). Run it once, signed in to AWS as someone who may make buckets and users: in
# AWS CloudShell, or anywhere with the aws command.
#
#   ./backups-bucket.sh BUCKET [REGION]        REGION: ap-south-1 (Mumbai) unless given
#
# The bucket is private and encrypted, and keeps what is deleted or overwritten for 14 more days:
# the server's key can't remove those copies, so someone who gets into the server can't destroy
# the backups at once.
set -euo pipefail
bucket=${1:?give the bucket a name, such as floor-backups-<something of yours>}
region=${2:-ap-south-1}
user=$bucket

where=()
[ "$region" = us-east-1 ] || where=(--create-bucket-configuration "LocationConstraint=$region")
aws s3api create-bucket --bucket "$bucket" --region "$region" "${where[@]}" >/dev/null
aws s3api put-public-access-block --bucket "$bucket" --region "$region" --public-access-block-configuration \
    BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
aws s3api put-bucket-versioning --bucket "$bucket" --region "$region" --versioning-configuration Status=Enabled
aws s3api put-bucket-lifecycle-configuration --bucket "$bucket" --region "$region" --lifecycle-configuration '{
  "Rules": [{
    "ID": "old-copies", "Status": "Enabled", "Filter": {"Prefix": ""},
    "NoncurrentVersionExpiration": {"NoncurrentDays": 14},
    "Expiration": {"ExpiredObjectDeleteMarker": true},
    "AbortIncompleteMultipartUpload": {"DaysAfterInitiation": 7}
  }]}' >/dev/null

aws iam create-user --user-name "$user" >/dev/null
aws iam put-user-policy --user-name "$user" --policy-name backups --policy-document '{
  "Version": "2012-10-17",
  "Statement": [
    {"Effect": "Allow", "Action": "s3:ListBucket", "Resource": "arn:aws:s3:::'"$bucket"'"},
    {"Effect": "Allow", "Action": ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"],
     "Resource": "arn:aws:s3:::'"$bucket"'/*"}
  ]}'
read -r id secret < <(aws iam create-access-key --user-name "$user" \
    --query 'AccessKey.[AccessKeyId,SecretAccessKey]' --output text)

password=$(head -c 96 /dev/urandom | base64 -w0 | tr -d '/+=' | head -c 40)

cat <<TEXT
Made the bucket $bucket in $region, and a key for it. AWS doesn't show the secret again.
  Access key id:      $id
  Secret access key:  $secret

A server you look after yourself: run this on it, and give it the key when it asks.
  sudo floor-backups s3 --bucket $bucket --region $region

A server that GitHub Actions deploys: add these secrets to the repository, and run Deploy.
  FLOOR_BACKUPS_BUCKET             $bucket
  FLOOR_BACKUPS_KEY_ID             $id
  FLOOR_BACKUPS_KEY_SECRET         $secret
  FLOOR_BACKUPS_RECOVERY_PASSWORD  $password
Keep the bucket's name and the recovery password in a password manager too: without that password
nobody can restore the backups.
TEXT
