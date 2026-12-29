# Backups and restore (runbook)

Floor backs up its whole Postgres server (Floor's own database and every project database)
with [pgBackRest](https://pgbackrest.org/), which ships in the `timescaledb-ha` image:

- **Continuous WAL archiving.** Postgres hands every WAL segment (its change log) to pgBackRest
  as it fills, and at least once a minute (`archive_timeout=60`). A restore loses at most about
  a minute.
- **Base backups.** floord takes one daily at 02:15 Pakistan time: a full backup on Sundays (or
  whenever the last full is a week old) and a differential one (only what changed since the last
  full) on other days. "Back up now" in the console or `floor backups now` takes one at once.
- **Retention.** Two full backups and everything that depends on them, so a restore can go back
  to any point in the last 7-14 days.
- **Encryption.** Backups and WAL are encrypted (AES-256) before they leave the server, with a
  passphrase that never goes to the repository.
- **The projects' files.** Once backups are in S3, floord also copies everything in blob storage
  there every hour, encrypted ([below](#the-projects-files)).
- **Where.** An S3 bucket of their own in production, on AWS in Mumbai; a Docker volume in
  development. `install.sh` can't make a bucket, so **a new server keeps its backups on its own
  disk until `floor-backups s3` moves them**: until then, losing the disk loses the data and the
  backups. The console, `floor backups status` and `floor-backups status` say so.

**Not in these backups:** `/etc/floor` (`floor-backups recovery` shows the parts a restore needs),
the builds of apps and functions in `/var/lib/floor` (deploy them again), and camera recordings on
the server's disk. While backups are on the server's own disk, neither are the projects' files:
Garage keeps one copy of them, on the same disk.

## How it fits together

| Piece | Where | What it does |
|---|---|---|
| `archive_command` | Postgres (`deploy/server/config/postgresql.conf`; `deploy/compose.yml`) | `pgbackrest archive-push` for every WAL segment |
| `/etc/pgbackrest/pgbackrest.conf`, `conf.d/secrets.conf` | a server | repository, retention, encryption, data directory; the passphrase and the bucket's key |
| `/usr/local/sbin/floor-backups` (`deploy/server/`) | a server | moves the backups to S3, drills a restore, restores onto a new server |
| `deploy/pgbackrest/pgbackrest.conf` | development, mounted into the Postgres container | the same settings, for the dev volume |
| floord (`crates/data/src/files_backup.rs`) | Floor | copies the projects' files to the bucket every hour, and puts them back (`floord files-restore`) |
| floord (`crates/data/src/backups.rs`) | Floor | runs `pgbackrest` through Postgres (`COPY … FROM PROGRAM`, which needs the superuser login Floor already uses), schedules backups, reports status |
| `deploy/backup/restore-drill.sh` | development, with Docker | rebuilds the dev server from its repository in a throwaway container and checks it |

floord also creates the repository's stanza (pgBackRest's name for a backed-up server) on its
first check, about 30 seconds after it starts.

## Keep them in S3

On a server that GitHub Actions deploys, such as Floor's own, [the deploy does
it](#on-a-server-that-github-actions-deploys). By hand, on any other:

**1. The bucket and its key.** Signed in to AWS as someone who may make buckets and users, open
[CloudShell](https://console.aws.amazon.com/cloudshell/home?region=ap-south-1), upload
`deploy/aws/backups-bucket.sh` (Actions › Upload file) and run it with a name nobody else has taken:

```bash
bash backups-bucket.sh floor-backups-<something of yours> ap-south-1
```

It makes a private bucket and a key that can list, read, write and delete in that bucket and do
nothing else, and prints the key once. The bucket keeps deleted and overwritten files for 14 more
days, which the server's key can't remove: someone who gets into the server can't destroy the
backups at once. The region should be the server's own, for speed and for free traffic to it.

**2. Move the backups.** On the server:

```bash
sudo floor-backups s3 --bucket <the bucket> --region ap-south-1
```

It asks for the key, then:
- tries the bucket with the new settings before it changes anything;
- switches pgBackRest to it, and has Postgres send a WAL segment there. If that doesn't arrive, the
  old settings go back;
- takes a full backup, which takes minutes for a small server;
- changes `[data.backups] repository` in `floord.toml`, adds `[data.backups.files]` so that the
  projects' files are copied there too (`--no-files` leaves them out), and restarts floord (about a
  second).

Postgres isn't restarted. The restore window starts again from that backup; the earlier ones stay
in `/var/lib/pgbackrest` until you empty it, which is safe after two weeks.

**3. Keep what a restore needs.** `sudo floor-backups recovery` prints the bucket, the backups'
passphrase and Floor's master key. Put them in a password manager now: **without the passphrase
the backups can't be read, and without the master key the secrets in them can't**. Both exist only
on the server otherwise.

**4. Prove it.** `sudo floor-backups drill` ([below](#restore-drill-do-it-every-quarter-and-after-any-change-to-backups)).

To change the key, run `sudo floor-backups s3` again without options. For another S3-compatible
store (Cloudflare R2, a Garage or MinIO elsewhere) add `--endpoint <host>`, and `--path-style` or
`--ca-file <file>` if it needs them. It has to answer on HTTPS, port 443.

### On a server that GitHub Actions deploys

Nobody types a command on the server. Make the bucket and its key as in step 1, and add what the
script prints as four secrets of the repository (Settings › Secrets and variables › Actions):

| Secret | What |
|---|---|
| `FLOOR_BACKUPS_BUCKET` | the bucket's name |
| `FLOOR_BACKUPS_KEY_ID`, `FLOOR_BACKUPS_KEY_SECRET` | the key |
| `FLOOR_BACKUPS_RECOVERY_PASSWORD` | the recovery password, 20 characters or more. **Keep it in a password manager too** |

The region is `BACKUPS_REGION` in `.github/workflows/deploy.yml`. The next deploy then runs
`floor-backups auto`, which does what isn't done yet:
- moves the backups to the bucket, as step 2 does, or changes the key;
- has floord copy the projects' files there every hour;
- puts what a restore needs (step 3) in the bucket as `postgres.recovery`, encrypted with the
  recovery password, and reads it back;
- runs a restore drill, until one from this bucket has passed. Without room on the disk for a copy
  it says so and skips it.

If one of these fails, Floor itself is installed and running, the deploy shows as failed, and the
next one tries again. With a wrong key, or when the change log doesn't arrive, the backups stay
where they were. While a secret is missing the deploy changes nothing, and warns.

This repository's deploy logs are public, so `auto` prints no project's name and no secret; the
drill's details are in the admin panel. The key travels in the release as `backups.env`, which
install.sh deletes as soon as it has read it.

To read the recovery details yourself, download `postgres.recovery` from the bucket, and:

```bash
openssl enc -d -aes-256-cbc -pbkdf2 -iter 600000 -base64 -in postgres.recovery
```

What it costs: S3 charges for storage, for about one or two requests a minute while the server
is in use, and for the files: one request for each new one, and one for every 1,000 files in every
pass. 250,000 files of 24 GB together come to about $1.50 once and $2 a month in Mumbai.

## The projects' files

On a server set up by `install.sh`, blob storage (files, firmware, sites) is Garage, with one copy
on the server's own disk. With `[data.backups.files]` in `floord.toml`, floord keeps a second one
in the bucket, under `files/`. `floor-backups` writes that section when the backups move to S3.
Blob storage that isn't on this server (R2, S3) is left to its provider.

**Every hour**, starting two minutes after floord does, a pass lists both sides and:
- copies what is new or changed. A file that was written less than 15 minutes before its copy is
  copied once more by the next pass, so that a write during the copy isn't missed;
- deletes the copies of files that are gone. The bucket keeps those for 14 more days;
- reads back ten copies picked at random, and compares them with the files.

So losing the server loses at most the files of about the last hour, or more while a pass has much
to copy: the first one takes as long as everything takes to send.

**It doesn't trust a sudden emptiness.** When blob storage is empty, or more than half of over 100
files are gone at once, the copies stay for 7 days and the alert goes off. If it was meant, do
nothing: after that they are deleted.

**Encryption.** The contents are encrypted on the server (XChaCha20-Poly1305) with Floor's master
key, which is in the recovery details, and each copy is bound to its name. The names, sizes and
times aren't hidden from someone who can read the bucket.

**Put files back** on a running server with `sudo floor-backups restore-files`. It writes only what
is missing or has another size here, and leaves the rest alone. It also brings back a file that a
project deleted since the last pass. One file from an earlier day has to come from the bucket's
older versions, which the server's key can't read: use an AWS administrator's.

## Watching it

```bash
floor backups status        # backups, last WAL shipped, restore window, files, next run, recent drills
floor backups now           # a differential backup now (--full for a full one)
floor cron list             # the "backup" platform task: last run and what it did
sudo floor-backups status   # on the server: where they are, and pgBackRest's own list
```

Three built-in alerts watch it: **Backups not shipping** (Postgres can't send its WAL for 10
minutes), **Backup missed** (no finished backup in 26 hours) and **Files not backed up** (the copy
of the projects' files has failed for more than 2 hours; the console and `floor backups status` say
why). While WAL can't be sent, Postgres
keeps it on its own disk, 16 MB a segment and up to one a minute, so act on the first one the same
day: a key that was deleted in AWS is the usual cause.

A super user's AI tool can ask too: the MCP's `backup_status` ([mcp.md](mcp.md)).

## Restore drill (do it every quarter, and after any change to backups)

On the server:

```bash
sudo floor-backups drill                               # to the latest point
sudo floor-backups drill "2026-11-12 09:30:00+05"      # to a point in time
```

It downloads the newest backup and all WAL after it into a folder beside the live data, starts a
second Postgres on it (no network, no archiving, 128 MB), waits until every change is replayed,
compares the projects and databases with the live server's, reads every database's tables, and
removes it all. The live server and the repository stay as they are. It needs free disk for twice
the databases, and says so when there isn't. The result shows in the console (**Last restore
drill**) and in `floor backups status`.

In development, `sh deploy/backup/restore-drill.sh` does the same from the
`floor_pgbackrest-repo` volume, in a throwaway container.

## Restore to a new server

Use this to recover from losing the server, or to move to another one. You need what
`floor-backups recovery` printed, or the recovery password if a deploy moved the backups, and a key
to the bucket (make a new one in AWS under IAM › Users › the bucket's name, if the old one is
gone).

1. **Install Floor** on a new server, with the same hostname ([server.md](server.md#installing)).
   Don't make projects on it.
2. **Restore:**

   ```bash
   sudo floor-backups restore --bucket <the bucket> --region ap-south-1
   ```

   It asks for the key, then for the recovery password (or for the passphrase and the master key,
   when the bucket has no recovery details), looks in the bucket, stops Floor, sets
   the new server's empty databases aside, restores, replays the WAL, starts Floor and puts the
   projects' files back from their copies. Floor works in the meantime; files show up as they
   arrive. If that part stops, `sudo floor-backups restore-files` goes on where it was: until all
   of them are back, nothing is copied to the bucket or deleted there. Add `--time "2026-11-12 09:30:00+05"` to stop at an earlier moment (before a bad migration, say).
   It refuses a server that has projects.
3. **Move traffic:** point the DNS records for Floor and the product hostnames at the new server.
   Devices reconnect on their own; their tokens are signed by keys in the restored database.
4. **Turn the old server off** if it still runs: two servers must not write to one bucket.
5. **Take a full backup** (`floor backups now --full`), and put back what isn't in the backups:
   the rest of `/etc/floor` (SMTP, AI keys and other settings). Apps and functions need a deploy.

With `--time`, the databases go back to that moment and the files don't: those are as they were in
the last pass.

## Tested

On 2026-12-25, against a stand-in for S3 that checks signatures and the key's policy (moto), with
the bucket and key `backups-bucket.sh` made. On Ubuntu 24.04 with
Postgres 16: the move, a wrong key, a changed key, a key that stopped working (the alert's metric),
drills to the latest point and to a point in time, and a restore onto an emptied server with other
passwords. The drill also passed on Postgres 17 with a TimescaleDB database.

On 2026-12-29, the same way, what a deploy does: `floor-deploy` with a release packed by
`deploy.yml`'s own step, and install.sh cut down to its backups part. The move, the same deploy
again, a wrong key, a missing secret, a change log that doesn't arrive, a deploy stopped halfway,
another pgBackRest at work, a changed recovery password, no room for the drill, a drill that fails,
and a restore with the recovery password.

Later that day it ran against AWS itself: the deploy that moved the live server's backups to S3 in
Mumbai, whose drill from there passed in 149 seconds. A restore onto a new server hasn't been done
from AWS yet.

On 2026-12-29, the files, with a Garage as blob storage and the same stand-in as the bucket: a
deploy that turns the copying on (on a server whose databases were in S3 already, and on one whose
weren't), the same deploy again, a restore onto an emptied server, blob storage that doesn't answer
in the middle of a restore, and turning it off. With 250,000 small files, from one Garage bucket to
another, the first pass took about 6 minutes and floord stayed at 68 MB of memory. Copying the
files to AWS itself: not yet.
