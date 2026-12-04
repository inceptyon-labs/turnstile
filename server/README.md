# Turnstile server (tusd)

The HTTP fallback for Turnstile: [tusd](https://github.com/tus/tusd) v2 with two hooks, built by the `docker-compose.yml` at the repo root. Setup is in the main README under "Part two: tusd server".

## How an upload lands

1. The app sends a tus upload whose `destPath` metadata is the destination relative to the share root (the same path it would write under `/Volumes/Turnstile` over SMB).
2. `hooks/pre-create` rejects the upload with a 400 unless `destPath` is relative, has no `..` segment, and doesn't point into the staging folder.
3. tusd stores the data in `<share>/.tusd-uploads/<id>`. An interrupted upload resumes from its last offset.
4. When the upload finishes, `hooks/post-finish` moves it to `<share>/<destPath>` (a rename, since both are in the share) and deletes the `.info` file.

tusd reads each hook's stdout as a JSON response, so the hooks print `{}` (or a rejection) to stdout and log to stderr. They need `bash` and `jq`, which the base image ships.

## Settings

| Variable (in `.env`) | Default | Purpose |
|---|---|---|
| `TURNSTILE_BIND` | `0.0.0.0` | Address to publish on. Set the box's LAN address: tusd has no login |
| `TURNSTILE_PORT` | `1080` | Host port; the app's HTTP endpoint is `http://<box>:<port>/files` |
| `TURNSTILE_SHARE` | `/mnt/user/Turnstile` | The share the Mac mounts over SMB |
| `TUSD_UID` / `TUSD_GID` | `99` / `100` | Owner of the files tusd writes |

The maximum upload size is 50GB (`-max-size` in `docker-compose.yml`).

## Troubleshooting

```bash
docker logs turnstile          # hook output: "turnstile post-finish: <id> -> <destPath>"
docker compose ps              # health
```

Test an upload from the Mac (`destPath` is base64 of `test/hello.txt`):

```bash
curl -i -X POST http://<box>:1080/files/ \
  -H "Tus-Resumable: 1.0.0" \
  -H "Upload-Length: 5" \
  -H "Upload-Metadata: filename aGVsbG8udHh0,destPath dGVzdC9oZWxsby50eHQ="
```

The response's `Location` header is the upload URL; a `PATCH` with the 5 bytes finishes it and the file appears at `<share>/test/hello.txt`.
