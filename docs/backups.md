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
- **Where.** Cloudflare R2 in production (no egress fees, so restores are free); a Docker volume
  in development.

Files and media in blob storage are not part of these backups; R2 keeps its own durability.

## How it fits together

| Piece | Where | What it does |
|---|---|---|
| `archive_command` | Postgres (`deploy/compose.yml`) | `pgbackrest archive-push` for every WAL segment |
| `deploy/pgbackrest/pgbackrest.conf` | mounted into the Postgres container | repository, retention, encryption, data directory |
| floord (`crates/data/src/backups.rs`) | Floor | runs `pgbackrest` through Postgres (`COPY … FROM PROGRAM`, which needs the superuser login Floor already uses), schedules backups, reports status |
| `deploy/backup/restore-drill.sh` | any machine with Docker | rebuilds the server from the repository in a throwaway container and checks it |

floord also creates the repository's stanza (pgBackRest's name for a backed-up server) on its
first check, about 30 seconds after it starts.

## Production setup (R2)

1. Create an R2 bucket (e.g. `floor-backups`) and an API token with read and write access to it
   only.
2. In `deploy/pgbackrest/pgbackrest.conf`, replace `repo1-path=/home/postgres/pgbackrest-repo`
   with the R2 block at the bottom of the file, and delete the dev `repo1-cipher-pass` line.
3. Give the Postgres container the secrets (and keep a copy of the passphrase in the password
   manager: **without it the backups cannot be read**):

   ```env
   PGBACKREST_REPO1_S3_KEY=<R2 access key id>
   PGBACKREST_REPO1_S3_KEY_SECRET=<R2 secret>
   PGBACKREST_REPO1_CIPHER_PASS=<long random passphrase>
   ```

4. Tell floord where backups go, so it schedules them and shows them:

   ```env
   FLOORD_DATA__BACKUPS__REPOSITORY=Cloudflare R2 · floor-backups
   ```

5. Start everything, then confirm in the console (**Data → Databases & KV → Backups**) or with
   `floor backups status` that WAL is being shipped and the first backup appeared.

Only turn on `archive_mode` with a working repository: if archiving keeps failing, Postgres keeps
the unshipped WAL on disk until it succeeds. The console shows "Failing since …" in red as soon
as that happens.

## Watching it

```bash
floor backups status     # backups, last WAL shipped, restore window, next run, recent drills
floor backups now        # a differential backup now (--full for a full one)
floor cron list          # the "backup" platform task: last run and what it did
```

## Restore drill (do it every quarter, and after any change to backups)

```bash
sh deploy/backup/restore-drill.sh                               # to the latest point
sh deploy/backup/restore-drill.sh "2026-11-12 09:30:00+05"      # to a point in time
```

The script starts a throwaway container from the same image, restores the newest backup plus
all WAL into it (with archiving off, so the repository is untouched), starts Postgres, waits for
recovery to finish and compares the restored projects and databases with the live server. It
never touches the live data volume. With the `floor` CLI signed in (or `FLOOR_TOKEN` set), it
records the result in Floor, and the console shows **Last restore drill**.

In development the drill reads the `floor_pgbackrest-repo` volume. For production, run it on a
scratch VM with the same image, `FLOOR_REPO_VOLUME=` (empty) and the three `PGBACKREST_REPO1_*`
secrets in the environment, so it reads R2 like a real restore would.

## Restore to a new server

Use this to move to another server (a Pakistani data centre, say) or to recover from losing
the current one.

1. **Start a server** with Docker, copy `deploy/` and the production environment file to it.
   Don't start the stack yet.
2. **Check the backups** with a drill (above).
3. **Restore** into the new, empty data volume. pgBackRest fetches the newest backup and every
   WAL segment after it:

   ```bash
   docker compose -f deploy/compose.yml run --rm --no-deps \
     --entrypoint pgbackrest postgres restore
   ```

   To stop at an earlier moment (before a bad migration, say), add
   `--type=time --target="2026-11-12 09:30:00+05" --target-action=promote`.

4. **Start the platform**: `docker compose -f deploy/compose.yml up -d`. Postgres finishes
   recovery, starts a new timeline and keeps archiving to the same repository.
5. **Move traffic**: point the DNS records for Floor and the product hostnames at the new
   server. Devices reconnect on their own; their tokens are signed by keys stored in the
   restored database.
6. **Take a full backup** (`floor backups now --full`) so the new server's backups don't depend
   on the old one's.

Restores on the old server work the same way after stopping Postgres and emptying its data
volume, but a new server is safer: the old one stays as it was until you're sure.
