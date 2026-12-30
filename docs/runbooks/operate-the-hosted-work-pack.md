# How to operate the hosted Work Pack

Use this guide when you run the hosted Work Pack for a client: to set it up, back it up, restore it, watch it and update
it. The client's PCs sync through this server when they do not share a folder. To try the containers on your own PC, use
[Docker and ngrok](docker-and-ngrok.md).

The server holds sealed data only. It sees identifiers, sizes and times, and no words of a tender. You cannot read a
tender, and you cannot recover one: a lost key is a matter for the client's
[recovery kit](recover-with-the-recovery-kit.md).

**Status.** Built and tested on a server program with the `fs` store. The restore below was tried in containers on
29 December 2026. Nobody has run the service for a client yet. This guide does not cover the `sia-s3d` store: its backup,
its restore and its check for a full disk are not built or tried, so do not use it for a client.

## Before you start

- A Linux server in the region that the client chose, with Docker Compose or Podman, and an encrypted disk (ext4 or XFS).
- A host name with a TLS certificate, and a proxy on the server that ends TLS. The app refuses an address without
  `https`. The containers listen on `127.0.0.1` only.
- A second place for the backups, in the same region, that the server cannot delete from.
- From the client's Authority: the device entry of each PC, and the ID of each Work Pack.

The commands in this guide say `docker`. On a server that has Podman and no Docker, enter this in each shell that you
use, in the folder of the repository, and write it at the top of the script that makes your daily backup:

```bash
docker() {
  if [ "$1" = compose ]; then
    shift
    podman compose -f docker-compose.yml -f docker-compose.podman.yml "$@"
  else
    podman "$@"
  fi
}
```

Then every command below works as it stands. Podman also needs
[its own unit to start the containers after a reboot](docker-and-ngrok.md#podman-with-podman-compose).

Agree with the client in writing on these numbers. The third one limits how long a deleted tender lives on in a backup.

| What | Suggested |
|---|---|
| How often you back up | every day |
| How long the service may be away | one working day. The PCs work without it and sync later |
| How long you keep a backup | 30 days |

## Set it up

1. Copy the settings and create a folder for the registry, outside the repository:

   ```bash
   install -m 0600 .env.example .env
   sudo install -d -m 0755 /etc/koteviq && sudo install -m 0644 docker/config/registry.json /etc/koteviq/
   ```

2. In `.env`, set `KOTEV_CONFIG_DIR=/etc/koteviq` and a `KOTEV_METRICS_TOKEN` from `openssl rand -hex 24`. Leave
   `KOTEV_STORE=fs`. The value `sia-sim` is for tests: it loses everything when the server stops.
3. List the PCs and the Work Packs in `registry.json`
   ([the format](../../services/workpack-api/src/registry.rs)). The server reads the file again when it changes. Write a
   new file beside it and rename it, so that the server never reads half a file:

   ```bash
   sudo cp /etc/koteviq/registry.json /etc/koteviq/next.json   # edit next.json
   python3 -m json.tool /etc/koteviq/next.json > /dev/null && sudo mv /etc/koteviq/next.json /etc/koteviq/registry.json
   ```

4. Start the service with `bash scripts/install-stack.sh`.
5. Point the TLS proxy at `http://127.0.0.1:8080`. It has to pass the path and the query on unchanged, because each
   request is signed over them. It also has to take bodies of 130 MB without storing them first, and to wait 2,200 seconds
   for the server. A shorter time cuts off large files on slow links. The settings to copy are in
   [the gateway's own file](../../docker/nginx/default.conf).
6. Check both answers from outside. Each is `200`:

   ```bash
   curl -s -o /dev/null -w '%{http_code}\n' https://workpack.example.org/healthz
   curl -s -o /dev/null -w '%{http_code}\n' https://workpack.example.org/readyz
   ```

   `/healthz` says that the program runs. `/readyz` says that an upload would be stored now. With the `sia-s3d` store it
   says only that the index can be read.

## When a tender starts, or a PC joins or leaves

The client's Authority tells you about each change. The server does not read the client's own list of PCs.

- **A tender starts:** the client sends you its ID, 64 letters and digits. Add an entry to `workpacks` with that
  `workpack_id`, the ID of the Authority's PC in `authority_device_id`, and the IDs of the team's other PCs in
  `team_device_ids`. Until then the server refuses every request for the tender, and the client's PCs show a warning.
- **A PC joins:** add its entry to `devices`, and its ID to `team_device_ids` of each Work Pack.
- **A PC leaves or is lost:** move its ID from `team_device_ids` to `former_device_ids`. Leave its entry in `devices`.
  It is refused from then on. The events that it wrote still count, so they come back after a restore.
- **The Authority's PC is replaced:** add the entry of the new PC to `devices`, put its ID in `authority_device_id` and
  the old one in `former_device_ids`. Leave the old entry in `devices`. Do this at once: until then the lost PC can delete
  the client's Work Packs from the server.

The server reads a changed registry at the next request for a Work Pack, and not before. It refuses a file that is no valid
JSON or that has an ID that `devices` does not have, and goes on with the one before. So make that request yourself after
each change, and read before and after it how many files the server has refused
(`adr_0090_a_request_without_a_signature_makes_the_server_read_a_changed_registry`):

```bash
TOKEN=$(sed -n 's/^KOTEV_METRICS_TOKEN=//p' .env)
refused() {
  docker compose exec web sh -c 'wget -qO- --header "Authorization: Bearer $0" http://workpack-api:8080/metrics' \
    "$TOKEN" | grep '^kotev_workpack_registry_reload_errors_total'
}
refused
curl -s -o /dev/null -w '%{http_code}\n' "https://workpack.example.org/v1/workpacks/$(printf '%064d' 0)/index"
refused
```

The request prints `401`, because it is not signed. When both numbers are there and are the same, the new file is in
force. When the second one is higher, a PC that you removed still gets in: correct the file at once, and do this again.
`docker compose logs workpack-api | grep registry` says why the file was refused, unless `RUST_LOG` is `off`. Only when
the numbers are the same, tell the client that the tender is in force or that the PC is out, or ask the new PC to sync.

## Back it up

Copy the volume and the registry each day. The server can go on running: an object never changes once it is stored.

```bash
stamp=$(date -u +%Y%m%dT%H%M%SZ)
docker run --rm -v koteviq_workpack_data:/data:ro docker.io/library/nginx:1.30-alpine \
  tar -C /data -cf - workpacks deleted > "workpacks-$stamp.tar" &&
  tar -tf "workpacks-$stamp.tar" | grep '^workpacks/.*/events/.*json$' > /dev/null &&
  sha256sum "workpacks-$stamp.tar" > "workpacks-$stamp.tar.sha256" &&
  sudo cp /etc/koteviq/registry.json "registry-$stamp.json" &&
  echo "backup $stamp is complete"
```

The backup is good only if the last line appears. An archive without events is not a backup: the name of the volume can be
wrong, or the disk is new and waits for its restore. If a deletion happens at that moment, `tar` says that a file is gone.
Run it again.

Then copy the files to the second place, and delete the ones that are older than you agreed. A backup holds the sealed keys
of the tenders that the client deleted after it, so this number of days is a promise to the client.

## Restore it

Do this when the disk is lost or damaged, or when a thief deleted a Work Pack. Try it once before the first client uses the
service, and then twice a year. A new service has no events, and a backup without events is refused. So put two PCs of your
own in the registry for the first try, create a tender on one of them, and sync both. When the try is over, take it out:
`docker compose down`, `docker volume rm koteviq_workpack_data`, and then start with the registry of the client.

1. Stop the service, and check the backup:

   ```bash
   docker compose stop
   sha256sum -c workpacks-20270105T010000Z.tar.sha256
   ```

2. Put the objects back. When the disk is lost or damaged, put everything back:

   ```bash
   docker run --rm -i -v koteviq_workpack_data:/data docker.io/library/nginx:1.30-alpine \
     sh -c 'rm -rf /data/workpacks && tar -C /data -xf - && chown -R 65532:65532 /data' < workpacks-20270105T010000Z.tar
   ```

   When a thief deleted a Work Pack and the disk is well, put back that one and no other. The command above would take
   every newer event of the other Work Packs away, and one that only a lost PC still held is then gone for good. `$ID` is
   the ID of that Work Pack. The two commands of step 3 show it, so run both now:

   ```bash
   docker run --rm -i -v koteviq_workpack_data:/data docker.io/library/nginx:1.30-alpine sh -c \
     'tar -C /data -xf - "workpacks/$0" && chown -R 65532:65532 "/data/workpacks/$0"' \
     "${ID:?Set ID to the ID of the Work Pack first}" < workpacks-20270105T010000Z.tar
   ```

3. A deletion leaves a marker, and at its start the service takes out each Work Pack that has one. List the deletions that
   came after the backup:

   ```bash
   docker run --rm -v koteviq_workpack_data:/data:ro docker.io/library/nginx:1.30-alpine ls /data/deleted | sort > now.txt
   tar -tf workpacks-20270105T010000Z.tar | sed -n 's|^deleted/\(..*\)$|\1|p' | sort | comm -13 - now.txt
   ```

   The list is empty when the whole disk was lost. Ask the Authority about each ID on it, and leave the marker of each
   deletion that they wanted. If somebody else deleted the Work Pack, for example with a stolen PC,
   [take that PC out of `registry.json`](#when-a-tender-starts-or-a-pc-joins-or-leaves) first. The service is stopped,
   so leave out the request of that section: step 5 is the check. Then remove the marker of that Work Pack, and no other:

   ```bash
   docker run --rm -v koteviq_workpack_data:/data docker.io/library/nginx:1.30-alpine \
     rm "/data/deleted/${ID:?Set ID to one ID of the list}"
   ```

4. Put `registry.json` back if it is lost too. The copy is as old as the backup, so make each change of
   [the PCs](#when-a-tender-starts-or-a-pc-joins-or-leaves) again that the client asked for since then: the PCs that joined, those that left,
   and a new Authority's PC. Move the ID of a PC that left, and do not only add it to `former_device_ids`. The server does
   not start while an ID is in both lists. Then check that `former_device_ids` names every PC that left since the first
   event of a Work Pack. Without that, the server refuses the events of those PCs.
5. Start the service with `docker compose up -d`, and check that `/readyz` answers `200`. Then your `registry.json` is in
   force too, because the service reads it at its start and does not start with one that it refuses.
6. Ask the client to close KotevIQ on every PC, start it again and sync, the Authority's PC first. Each PC puts back what
   the backup lacks and it still holds
   (`adr_0090_after_a_restore_one_sync_brings_back_what_the_backup_lacks_also_from_a_pc_that_is_gone`). It also takes out
   the sealed keys of the tenders that were deleted since the backup. It looks for those once after each start.
7. List the tenders that have a sealed key on the server, and ask the Authority whether they still have each of them. The
   app shows the ID of a tender under **Copy the tender ID**:

   ```bash
   docker run --rm -v koteviq_workpack_data:/data:ro docker.io/library/nginx:1.30-alpine \
     sh -c 'cd /data/workpacks && find . -path "*/keys/*" -type f | cut -d/ -f2 | sort -u'
   ```

   A tender that the Authority deleted is on the list while a PC of its team has not synced yet. Until that PC does, the
   deletion is not finished.
8. Ask the Authority to join every other tender of that list that their PC does not show, under **Join a tender by its
   ID**. With the hosted service a PC knows only the tenders that it joined, and the next step checks no others.
9. Then ask the Authority to open **Operations**, **Keys and recovery**, **Change the recovery kit**, and to select
   **Check the kit in use**. If the kit was changed after the backup, the keys on the server are sealed for the old kit
   again, and only this step moves them. No PC reports it.
10. Ask the client whether a PC was lost since the backup, before it synced with another PC. What only that PC held is
   gone.

## Watch it

Ask `/readyz` from outside each minute, and call somebody when it fails five times in a row. The numbers are at `/metrics`
inside the container network only. Read them by hand like this:

```bash
TOKEN=$(sed -n 's/^KOTEV_METRICS_TOKEN=//p' .env)
docker compose exec web sh -c 'wget -qO- --header "Authorization: Bearer $0" http://workpack-api:8080/metrics' "$TOKEN"
```

A Prometheus server joins the network `koteviq_kotev_internal` and reads `workpack-api:8080` with the same token.

| Call somebody when | What it means | What to do |
|---|---|---|
| `kotev_workpack_store_free_bytes < 5e9` | The disk is nearly full. Below 512 MiB, uploads get `507` | Make the disk larger. Never delete an object by hand |
| `increase(kotev_workpack_store_errors_total[10m]) > 0` | The disk failed | Read the log and the system's disk messages. Restore if files are damaged |
| `increase(kotev_workpack_registry_reload_errors_total[10m]) > 0` | The new `registry.json` was refused. The one before is still in force, so a PC that you removed still gets in | Correct the file at once |
| The last backup is older than 26 hours | The daily copy failed | Run it by hand, then find out why |

Look at these once a week:

| Number | What a rise means |
|---|---|
| `kotev_workpack_auth_failed_total` | A PC with a wrong clock, a PC that left, or somebody trying keys |
| `kotev_workpack_concurrency_rejected_total`, `kotev_workpack_request_timeouts_total` | More PCs or slower links than the server has room for |

The log of the server has the method, the status and the time of each request. For an upload, a sealed key that is taken out
and a deletion, it also has the IDs of the Work Pack and of the PC, and the name of the object. The log of the gateway has
the path of each request, with the IDs of the Work Pack and the object. Neither has a word of a tender, but together they
tell who worked on which Work Pack, and when. So keep them as long as you agreed with the client, and let only the people
who run the service read them. Each log keeps 50 MB at most.

## Update it

1. Back up first.
2. Get the new version, build it on the newest base images, and start it. Do this each month even without a new version,
   for the fixes in the base images. The gateway restarts last, because it looks up the address of the server only when it
   starts:

   ```bash
   docker compose build --pull && docker compose up -d && docker compose restart web
   ```

3. Check `/readyz`, and ask one person to sync.

The server finishes the uploads that run before it stops, for up to 20 seconds. An upload that is cut off is sent again
at the next sync.

## If something goes wrong

- **`readyz` answers `503` and `healthz` answers `200`.** The disk is full, or it takes no writes. A restart does not help.
- **Every request answers `502` and the server runs.** The server has a new address in the container network. Restart the
  gateway with `docker compose restart web`.
- **The server does not start.** The log names the setting that is missing or the file that it cannot read.
- **Every PC says that its clock is more than 5 minutes off.** The server's clock is wrong. Set it right. A request counts
  for five minutes only.
- **One PC says that its clock is more than 5 minutes off.** Set the clock of that PC right, then sync.
- **One PC says "The last sync did not finish (denied)".** Look for its ID in `registry.json`.
- **Somebody else may have had access to the server.** They have sealed data, and no key of a tender. Tell the client all
  the same: they saw the IDs of the PCs that work on each Work Pack, and when. Replace the token and the server.
