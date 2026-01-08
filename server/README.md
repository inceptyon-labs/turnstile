# Turnstile Server (tusd)

HTTP tus protocol server for Turnstile file offloading.

## Requirements

- Docker and Docker Compose
- Unraid with Docker support (or any Linux server)
- Shared storage directory for uploads

## Installation on Unraid

### 1. Create the storage directory

```bash
mkdir -p /mnt/user/Turnstile/uploads
```

### 2. Copy server files

Copy this `server/` directory to your Unraid server:

```bash
scp -r server/ root@unraid:/mnt/user/appdata/turnstile-tusd/
```

### 3. Start the server

```bash
cd /mnt/user/appdata/turnstile-tusd
docker-compose up -d
```

### 4. Verify it's running

```bash
curl http://localhost:1080/files/
```

Should return tus protocol info.

## Configuration

### Port

Default: `1080`

Change in `docker-compose.yml`:
```yaml
ports:
  - "YOUR_PORT:1080"
```

### Storage Path

Default: `/mnt/user/Turnstile/uploads`

Change in `docker-compose.yml`:
```yaml
volumes:
  - /your/path:/data/uploads
```

Also update `hooks/pre-create` `ALLOWED_BASE` if changing the path.

### Max File Size

Default: 50GB (53687091200 bytes)

Change in `docker-compose.yml` both in `environment` and `command`.

## Hooks

The server uses hooks to validate and process uploads:

- **pre-create**: Validates metadata and path safety
- **post-finish**: Moves completed upload to final destination

## LAN-Only Access

By default, the server only binds to port 1080. To restrict to a specific interface:

```yaml
ports:
  - "192.168.1.100:1080:1080"
```

Replace with your Unraid LAN IP.

## Troubleshooting

### Check logs

```bash
docker logs turnstile-tusd
```

### Health check

```bash
docker-compose ps
```

### Test upload

```bash
# Create a test upload
curl -X POST http://unraid:1080/files/ \
  -H "Tus-Resumable: 1.0.0" \
  -H "Upload-Length: 100" \
  -H "Upload-Metadata: filename dGVzdC50eHQ=,destPath L21udC91c2VyL1R1cm5zdGlsZS90ZXN0LnR4dA=="
```

## Security Notes

- The server should only be accessible on your LAN
- Path traversal attacks are blocked by the pre-create hook
- All uploads are validated before acceptance
- Consider firewall rules to restrict access to trusted clients only
