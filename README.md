# Turnstile

<p align="center">
  <img src="assets/turnstile-logo.jpeg" alt="Turnstile Logo" width="300">
</p>

> *"The Turnstile is not just an object. It's a process. What has happened is happening and will happen again."*

A macOS desktop app for **inverting** files from your local machine to persistent Unraid storage, even across degraded networks. When SMB fails, entropy inverts to HTTP. When files are lost, the Catalog preserves their secrets. Client-side Age encryption ensures only you can restore what was inverted.

## The Mission

Turnstile solves a fundamental problem: **local storage is finite, but archive storage is infinite**. Unlike naive upload tools that fail catastrophically on network hiccups, Turnstile uses a two-phase transport system—SMB when the forward vector is clear, HTTP tus fallback when inversion is required. No data is orphaned. Checksums always verify. The Catalog is eternal.

## Features

- **Dual Transport (Entropy Inversion)**: SMB for forward motion, HTTP tus for temporal fallback
- **Resumable Uploads**: Network inversions don't halt progress—resume from the exact offset
- **Client-Side Encryption**: Age encryption with macOS Keychain integration—your passphrase is the only key
- **Encrypted Database**: SQLcipher-protected SQLite catalog—metadata stays secure at rest
- **Temporal Catalog**: Browse inverted files, search with FTS5, restore what was lost
- **Flexible Hashing**: SHA-256 (default), BLAKE3 (fast), or xxHash64 (blazing non-crypto) per job
- **Smart Verification**: Full hash or partial (head+tail) mode—verify 100GB in seconds, not minutes
- **Filename Obfuscation**: Optional SHA-256-based path hashing hides original filenames on server
- **Atomic Commits**: Temp files verified before final inversion—no partial writes ever
- **Duplicate Detection**: Warns when path+checksum collide—avoid paradoxes

## How It Works

### The Temporal Inversion Principle

When you offload files, Turnstile doesn't simply copy them forward in time. It **inverts** them:

1. **Forward Motion (SMB)**: Files flow directly to the Unraid share over SMB. This is the fastest path when the network corridor is clear.
2. **Temporal Fallback (HTTP tus)**: If SMB is severed (latency, network partition, firewall), the operation **inverts** to HTTP. The upload resumes from the exact byte offset—time flows backward to where entropy broke.
3. **Catalog Conservation**: Every inverted file is recorded in the temporal Catalog. Path, checksum, encryption state, timestamp. The archive remembers what you've inverted.
4. **Restoration**: To bring files forward again, query the Catalog, decrypt with your passphrase, and restore. What was inverted can always be reverted.

No file is ever lost in the inversion. The system guarantees atomicity—verification always happens before final commit.

### Hash Algorithm Selection

| Algorithm | Speed | Security | Use Case |
|-----------|-------|----------|----------|
| **SHA-256** | ~500 MB/s | Cryptographic | Default. Secure verification for sensitive data |
| **BLAKE3** | ~2 GB/s | Cryptographic | Fast + secure. Good for large file batches |
| **xxHash64** | ~10 GB/s | Non-crypto | Integrity checks where security isn't critical |

For **Move operations** (destructive), SHA-256 or BLAKE3 is recommended. xxHash64 is fast but not collision-resistant against adversaries.

## Tech Stack

- **Framework**: Tauri v2 (native macOS app with web UI)
- **Backend**: Rust (file walking, hashing, transfers, encryption)
- **Frontend**: React + TypeScript + Vite (thin UI layer)
- **Database**: SQLite (WAL mode) with FTS5 search, SQLcipher encryption
- **Encryption**: Age v0.10 (passphrase-based, client-side only)
- **Hashing**: SHA-256, BLAKE3, xxHash64 (selectable per job)
- **Transport**: SMB (Samba) + tus v1.0.0 resumable HTTP
- **Package Manager**: Bun

## Development

### Prerequisites

- [Rust](https://rustup.rs/)
- [Bun](https://bun.sh/)
- Xcode Command Line Tools

### Install Dependencies

```bash
bun install
```

### Run in Development

```bash
bun tauri dev
```

### Build for Production

```bash
bun tauri build
```

The app bundle will be in `src-tauri/target/release/bundle/macos/`

### Run Tests

```bash
# Rust tests
cd src-tauri && cargo test

# Frontend tests
bun test
```

### Lint

```bash
# Rust
cd src-tauri && cargo clippy

# Frontend
bun run lint
```

## Unraid Setup: The Pincer Movement

Turnstile requires two services on your Unraid server, operating in tandem like a pincer movement through time.

### Part One: SMB Share (The Forward Vector)

This is the fast path. When entropy flows forward:

1. Go to Unraid web UI → **Shares** → **Add Share**
2. Name it (e.g., `Offload`) — this is your temporal archive
3. Set permissions to allow your Mac to write

Mount on your Mac:
- Finder → Go → Connect to Server (**⌘K**)
- Enter: `smb://unraid.local/Offload`
- The share mounts to `/Volumes/Offload`

Turnstile will auto-detect this mount and use it as the default inversion path.

### Part Two: tusd Server (The Temporal Fallback)

When the forward vector is severed, entropy inverts to HTTP. The tusd server (built on the tus protocol) allows resumable uploads that survive network interruptions. If you're 80% through uploading a 10GB file and your WiFi drops, tusd remembers the offset. Turnstile resumes from byte 8GB + 1.

**Choose your deployment method:**

#### Option A: Docker CLI

```bash
docker run -d \
  --name tusd \
  --restart unless-stopped \
  -p 1080:1080 \
  -v /mnt/user/Offload:/data \
  tusproject/tusd:latest \
  -upload-dir=/data \
  -behind-proxy
```

#### Option B: Unraid Docker UI

1. Go to Docker → **Add Container**
2. Configure:
   - **Name**: `tusd`
   - **Repository**: `tusproject/tusd:latest`
   - **Port**: `1080` → `1080`
   - **Path**: `/mnt/user/Offload` → `/data`
   - **Post Arguments**: `-upload-dir=/data -behind-proxy`
3. Click **Apply**

#### Option C: Docker Compose

```yaml
services:
  tusd:
    image: tusproject/tusd:latest
    container_name: tusd
    restart: unless-stopped
    ports:
      - "1080:1080"
    volumes:
      - /mnt/user/Offload:/data
    command: -upload-dir=/data -behind-proxy
```

Then run:
```bash
cd server && docker-compose up -d
```

### Verify the Pincer is Active

```bash
# Should return HTTP 405 (Method Not Allowed) — tusd is listening
curl http://unraid.local:1080/files/

# Should return HTTP 200 and your SMB share contents
curl http://unraid.local:1080/files/
```

If both services respond, you're ready to invert.

## App Configuration: The Operating Parameters

After launching Turnstile, navigate to **Settings** to configure the inversion parameters:

| Parameter | Example Value | Purpose |
|-----------|---------------|---------|
| **SMB Mount Path** | `/Volumes/Offload` | Where the forward vector connects |
| **HTTP Endpoint** | `http://unraid.local:1080/files` | Fallback when entropy inverts |
| **Default Mode** | Copy (safe) or Move (destructive) | Copy preserves originals; Move deletes after verification |
| **Concurrent Transfers** | 2-4 | Network bandwidth allocation |
| **Encryption Passphrase** | (your choice) | Only key that decrypts inverted files |
| **Hash Algorithm** | SHA-256 (default), BLAKE3, or xxHash64 | Checksum verification method |
| **Verification Mode** | Full or Partial (head+tail) | Partial reads only first/last 32MB—fast for large files |
| **Obfuscate Filenames** | Off (default) or On | Hides original paths on server using SHA-256 |

**Recommendation**: Start with **Copy mode**, **SHA-256**, and **Full verification** until you're confident in the operation.

## Usage: Executing the Temporal Operation

### Inverting Files (Offload to Archive)

The simplest operation: push files forward through the Turnstile to your persistent archive.

1. **Launch Turnstile**
2. **Select Files**: Drag files or folders onto the drop zone, or use file browser
3. **Configure**:
   - Choose **Copy** (keep originals) or **Move** (delete after verification)
   - Enter encryption passphrase (or leave blank for unencrypted)
4. **Invert**: Click **Start Inversion**
5. **Monitor**: Watch the Queue for progress. If network fails, the operation resumes automatically

### Reverting Files (Restore from Archive)

The inverse operation: bring files back from the archive through the Turnstile.

1. **Launch Turnstile**
2. **Go to Catalog**
3. **Search**: Find files by name, path, or date
4. **Select**: Choose files to restore
5. **Configure**: Confirm destination and decryption passphrase
6. **Revert**: Click **Revert Selected**
7. **Monitor**: Files flow back; verify checksums auto-match

### The Catalog (Temporal Archive)

The Catalog is your record of all inverted files. Think of it as a time capsule:
- **What's recorded**: Filename, path, size, checksum, encryption state, inversion timestamp
- **What you can do**: Search by FTS5 (full-text search), filter by date range, preview metadata
- **What's permanent**: Once indexed, files in the Catalog are theoretically restorable (provided your passphrase is correct)

Paradox prevention: If you invert the same file twice (same path, same checksum), Turnstile warns you and asks whether to skip, re-upload, or abort.

## Architecture: The Machinery

Turnstile is structured as a **two-layer system**: Rust backend handles all heavy lifting (file I/O, encryption, network), React frontend provides a thin temporal UI.

```
src-tauri/src/
├── commands/           # Tauri IPC boundary (command handler)
│
├── core/               # The Foundation (temporal mechanics)
│   ├── paths.rs        # Path normalization, safety validation
│   ├── manifest.rs     # Directory walking, exclusion globs
│   ├── hash.rs         # SHA-256/BLAKE3 streaming checksums
│   ├── queue.rs        # Job state machine (pending→copying→verifying→done)
│   └── executor.rs     # Orchestrates the full inversion flow
│
├── transport/          # The Pincer (dual-phase movement)
│   ├── smb.rs          # Forward vector: SMB copy engine
│   ├── tus.rs          # Fallback vector: HTTP tus resumable uploads
│   ├── orchestrator.rs # Intelligent failover (SMB→HTTP)
│   └── selector.rs     # Route selection logic
│
├── crypto/             # The Vault (client-side encryption)
│   └── age.rs          # Age cipher, macOS Keychain integration
│
├── restore/            # The Reversion (time flows backward)
│   ├── planner.rs      # Decide which files to restore
│   └── executor.rs     # Execute the temporal pull
│
├── db/                 # The Catalog (temporal archive)
│   ├── queries.rs      # SQLite operations (CRUD, FTS5 search)
│   └── migrations/     # Schema evolution
│
├── events.rs           # Real-time notification channel to UI
└── finder/             # macOS Finder integration (file browser)
```

### Key Design Principles

1. **Atomicity**: No partial writes. Temp files are verified before atomic rename.
2. **Resumability**: All network operations track offsets in the Catalog. Network failure = restart from last known position.
3. **Immutability**: Once a file is cataloged and encrypted, only the passphrase can decrypt it.
4. **Client-Side Encryption**: Server never sees plaintext. Archive is safe even if Unraid is compromised.
5. **Encrypted Metadata**: SQLcipher protects the local catalog—even your file index stays private.
6. **Filename Obfuscation**: Optional path hashing (128-bit entropy) hides what you're storing on the server.
7. **Graceful Degradation**: SMB fails → immediately fallback to HTTP. No user intervention needed.

## The Nolan Theme

The UI philosophy mirrors *Tenet*, *Inception*, and *Interstellar*:

| Action | Themed Term | Plain Language |
|--------|-------------|-----------------|
| Upload to archive | **Invert** | Offload |
| Download from archive | **Revert** | Restore |
| Active job queue | **Turnstile Queue** | Job Queue |
| Archive index | **Temporal Catalog** | File Catalog |
| Network fallback | **Entropy Inversion** | Fallback to HTTP |

Both terms appear in the UI for accessibility. Fans of Nolan will appreciate the flavor. Everyone else can ignore it.

---

## Troubleshooting

### "Cannot connect to SMB share"
- Verify the mount path exists: `ls /Volumes/Offload`
- Ensure Unraid is reachable: `ping unraid.local`
- Check Unraid permissions and SMB settings

### "HTTP upload keeps failing"
- Verify tusd is running: `curl http://unraid.local:1080/files/`
- Check Unraid Docker logs: `docker logs tusd`
- Ensure `/mnt/user/Offload` has write permissions

### "Passphrase wrong, can't decrypt"
- Passphrases are **case-sensitive** and must be exact
- Encryption settings live in the database. Wrong passphrase = permanent loss of access
- Always test restore on non-critical files first

### "Network dropped mid-upload"
- This is **expected and handled**. Turnstile records the offset.
- When you retry, it resumes from the exact byte where it failed
- No need to restart the whole upload

## The Philosophy

> *"Entropy. It's not just arrows in time. It's a principle. What has been inverted can be reverted. What has been encrypted can be decrypted—if you have the key."*

Turnstile isn't just a file uploader. It's a temporal insurance policy.

Your local storage is finite. Your Mac's SSD will eventually fill. When it does, most users panic and delete things—often the wrong things. Turnstile inverts that workflow:

1. **Invert proactively**: Archive old files to persistent Unraid storage while they're still on your Mac.
2. **Encrypt client-side**: Only you hold the passphrase. Even if Unraid is compromised, attackers see encrypted blobs.
3. **Recover gracefully**: Network fails mid-upload? Turnstile doesn't care. It resumes from the exact byte.
4. **Search temporally**: The Catalog remembers every file you've inverted. Search by name, path, date. Full-text search across thousands of files.
5. **Revert on demand**: When you need a file back, it flows through the Turnstile in reverse.

No file is ever orphaned. No checksum mismatch ever goes undetected. No network hiccup ever forces you to restart from zero.

## Contributing

This project is in active development. To contribute:

1. Read `CLAUDE.md` for architecture and coding standards
2. Check `specs/001-turnstile/` for the full specification
3. Run tests: `cd src-tauri && cargo test && bun test`
4. Use Bun for all frontend tooling

---

## License

MIT

---

*Built with a temporal sensibility. For everyone who's ever lost a file they needed.*
