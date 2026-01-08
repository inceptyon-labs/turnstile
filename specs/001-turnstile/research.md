# Turnstile Research Notes

- **Created**: 2026-01-06
- **Spec**: [spec.md](./spec.md)
- **Plan**: [plan.md](./plan.md)

---

## Unraid tusd Container Setup

The HTTP fallback uses the [tus protocol](https://tus.io) for resumable uploads via the tusd server.

### Deployment Documentation

Full deployment instructions are in [`/server/README.md`](../../server/README.md).

### Key Configuration

| Setting | Default | Notes |
|---------|---------|-------|
| Port | 1080 | LAN-only recommended |
| Max file size | 50 GB | Configurable via docker-compose |
| Storage path | `/mnt/user/Turnstile/uploads` | On Unraid |

### Hooks

Two shell scripts handle validation and file placement:

1. **pre-create**: Validates upload metadata (destPath, deviceId, filename) and rejects path traversal attempts
2. **post-finish**: Moves completed upload from tusd temp storage to final destination

### Testing the Server

```bash
# Health check
curl http://unraid:1080/files/

# Create test upload
curl -X POST http://unraid:1080/files/ \
  -H "Tus-Resumable: 1.0.0" \
  -H "Upload-Length: 100" \
  -H "Upload-Metadata: filename dGVzdC50eHQ="
```

### Security Considerations

- Server binds to port 1080 by default (not 80/443)
- Should only be accessible on LAN
- Path traversal blocked by pre-create hook validation
- Consider firewall rules for additional protection

---

## Age Encryption

Using the [age](https://github.com/FiloSottile/age) Rust crate for client-side encryption.

### Implementation Notes

- Passphrase mode only (no identity keys in MVP)
- Streaming encryption to avoid loading large files into memory
- Atomic write pattern: encrypt to temp file, rename on success
- macOS Keychain integration for passphrase storage

### Encryption Pipeline

1. Source file encrypted to temp location
2. SHA-256 checksum computed on encrypted file
3. Encrypted file transferred (SMB or HTTP)
4. Temp encrypted file deleted after successful transfer
5. Catalog stores: `is_encrypted`, `original_filename`, encrypted checksum

### Decryption Pipeline

1. Detect encrypted file by catalog flag or `.age` extension
2. Prompt for passphrase (or retrieve from Keychain)
3. Download/copy encrypted file
4. Decrypt to temp location
5. Verify checksum of decrypted content
6. Rename to original filename

---

## Finder Extension Notes

For Phase 7 implementation.

### Finder Sync Extension

- Requires `FinderSyncExtension` target in Xcode
- Limited API: can only add context menu items and badges
- Communicates with main app via XPC or app groups

### Menu Bar Mode

- Use `NSStatusItem` for menu bar icon
- Can receive drag-drop events
- Toggle between dock and menu bar via setting

### Signing Requirements

- Both main app and extension need signing
- Notarization required for distribution
- App group required for IPC

---

## Performance Notes

### Buffer Sizes

| Operation | Buffer Size | Rationale |
|-----------|-------------|-----------|
| SMB copy | 1 MB | Balance memory vs syscall overhead |
| tus upload chunks | 1 MB | Match server expectations |
| Encryption | 256 KB | Age library recommendation |
| HTTP download | Streaming | No buffer, direct to file |

### Concurrency

- Default 2 concurrent file transfers
- Configurable via settings
- Higher values may saturate network but increase memory

### Checksum Performance

- SHA-256: ~300 MB/s on modern Mac
- BLAKE3: ~3 GB/s (optional, faster verification)

---

## SQLite Notes

### WAL Mode

Enabled on connection open for better concurrent read performance.

```sql
PRAGMA journal_mode = WAL;
```

### FTS5 for Catalog Search

Full-text search virtual table for filename and path search.

```sql
CREATE VIRTUAL TABLE catalog_fts USING fts5(
    file_id UNINDEXED,
    source_path,
    dest_path,
    original_filename,
    content='catalog_files'
);
```

### Migration Strategy

Embedded SQL files with version tracking. Run on app startup.
