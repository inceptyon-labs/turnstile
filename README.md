# Turnstile

<p align="center">
  <img src="assets/turnstile-logo.jpeg" alt="Turnstile Logo" width="300">
</p>

> *"The Turnstile is not just an object. It's a process. What has happened is happening and will happen again."*

A macOS desktop app for **inverting** (offloading) files from your Mac to Unraid storage, including over a degraded network. When SMB fails, the transfer falls back to HTTP tus. The Catalog keeps a record of every inverted file, and client-side Age encryption means only your passphrase can restore an encrypted one.

## The mission

Your Mac's disk is finite; the Unraid array has room. Turnstile moves files across with a two-phase transport: SMB when the network is clear, HTTP tus when it isn't, resuming from the last byte instead of failing the job on a network hiccup. Every file is checksum-verified before it counts as done, and the Catalog keeps its entry.

## Features

- **Dual transport (Entropy Inversion)**: SMB first, HTTP tus as the fallback
- **Resumable uploads**: an interrupted upload resumes from the exact byte offset
- **Client-side encryption**: Age, with the passphrase stored in the macOS Keychain
- **Encrypted database**: the SQLite catalog is SQLCipher-encrypted at rest
- **Temporal Catalog**: browse inverted files, search with FTS5, restore them
- **Hash choice per job**: SHA-256 (default), BLAKE3 (fast), or xxHash64 (fastest, non-cryptographic)
- **Partial verification**: full hash, or head and tail only, which verifies a 100GB file in seconds instead of minutes
- **Filename obfuscation**: optional SHA-256 path hashing hides original filenames on the server
- **Atomic commits**: files are verified under a temp name before the final rename, so there are no partial writes
- **Duplicate detection**: warns when a path and checksum match an earlier upload

## How it works

### The temporal inversion principle

An offload (an **inversion**) runs in four steps:

1. **Forward motion (SMB)**: files go straight to the Unraid share over SMB, the fastest path when the network is clear.
2. **Temporal fallback (HTTP tus)**: if SMB fails (latency, a network partition, a firewall), the job switches to HTTP. The upload resumes from the exact byte offset where it stopped.
3. **Catalog**: every inverted file is recorded with its path, checksum, encryption state and timestamp.
4. **Restoration**: to bring files back, search the Catalog, decrypt with your passphrase, and restore.

Verification always happens before the final commit, so a failed transfer never leaves a partial file behind.

### Hash algorithm selection

| Algorithm | Speed | Security | Use Case |
|-----------|-------|----------|----------|
| **SHA-256** | ~500 MB/s | Cryptographic | Default. Secure verification for sensitive data |
| **BLAKE3** | ~2 GB/s | Cryptographic | Fast and secure. Good for large file batches |
| **xxHash64** | ~10 GB/s | Non-crypto | Integrity checks where security isn't critical |

For **Move operations** (destructive), use SHA-256 or BLAKE3. xxHash64 is fast but not collision-resistant against an adversary.

## Tech stack

- **Framework**: Tauri v2 (native macOS app with web UI)
- **Backend**: Rust (file walking, hashing, transfers, encryption)
- **Frontend**: React, TypeScript and Vite (thin UI layer)
- **Database**: SQLite (WAL mode) with FTS5 search, SQLCipher encryption
- **Encryption**: Age v0.10 (passphrase-based, client-side only)
- **Hashing**: SHA-256, BLAKE3, xxHash64 (selectable per job)
- **Transport**: SMB (Samba) and tus v1.0.0 resumable HTTP
- **Package manager**: Bun

## Development

### Prerequisites

- [Rust](https://rustup.rs/)
- [Bun](https://bun.sh/)
- Xcode Command Line Tools

### Install dependencies

```bash
bun install
```

### Run in development

```bash
bun tauri dev
```

### Build for production

```bash
bun tauri build
```

The app bundle will be in `src-tauri/target/release/bundle/macos/`

### Run tests

```bash
# Rust tests
cd src-tauri && cargo test
```

### Lint

```bash
# Rust
cd src-tauri && cargo clippy

# Frontend
bun run lint
```

## Unraid setup: the pincer movement

Turnstile needs two services on the Unraid server: an SMB share and a tusd server.

### Part one: SMB share (the forward vector)

This is the fast path.

1. Go to Unraid web UI → **Shares** → **Add Share**
2. Name it `Turnstile`
3. Set permissions to allow your Mac to write

Mount on your Mac:
- Finder → Go → Connect to Server (**⌘K**)
- Enter: `smb://unraid.local/Turnstile`
- The share mounts to `/Volumes/Turnstile`

`/Volumes/Turnstile` is the app's default SMB mount path, so a share named `Turnstile` needs no extra configuration.

### Part two: tusd server (the temporal fallback)

When SMB fails, Turnstile falls back to HTTP. tusd implements the tus protocol, so uploads survive network interruptions: if your Wi-Fi drops 8GB into a 10GB upload, tusd keeps the offset and Turnstile resumes from that byte.

Pick one way to run it.

#### Option A: Docker CLI

```bash
docker run -d \
  --name tusd \
  --restart unless-stopped \
  -p 1080:8080 \
  -v /mnt/user/Turnstile:/data \
  tusproject/tusd:latest \
  -upload-dir=/data \
  -behind-proxy
```

#### Option B: Unraid Docker UI

1. Go to Docker → **Add Container**
2. Configure:
   - **Name**: `tusd`
   - **Repository**: `tusproject/tusd:latest`
   - **Port**: `1080` → `8080` (tusd v2 listens on 8080)
   - **Path**: `/mnt/user/Turnstile` → `/data`
   - **Post Arguments**: `-upload-dir=/data -behind-proxy`
3. Click **Apply**

#### Option C: Docker Compose

`server/docker-compose.yml` runs tusd as `turnstile-tusd` with the path-validation hooks in `server/hooks/`. Copy `server/` to the Unraid box and start it (details in [server/README.md](server/README.md)):

```bash
cd server && docker-compose up -d
```

### Verify both services

```bash
# Should return HTTP 405 (Method Not Allowed) — tusd is listening
curl http://unraid.local:1080/files/

# Should list the SMB share contents
ls /Volumes/Turnstile
```

## App configuration

Open **Settings** after launch:

| Parameter | Example Value | Purpose |
|-----------|---------------|---------|
| **SMB Mount Path** | `/Volumes/Turnstile` | Where the SMB share is mounted |
| **HTTP Endpoint** | `http://unraid.local:1080/files` | tusd endpoint for the HTTP fallback |
| **Default Mode** | Copy (safe) or Move (destructive) | Copy preserves originals; Move deletes after verification |
| **Concurrent Transfers** | 2-4 | Network bandwidth allocation |
| **Encryption Passphrase** | (your choice) | The only key that decrypts encrypted files |
| **Hash Algorithm** | SHA-256 (default), BLAKE3, or xxHash64 | Checksum verification method |
| **Verification Mode** | Full or Partial (head+tail) | Partial reads only the first and last 32MB, which is fast for large files |
| **Obfuscate Filenames** | Off (default) or On | Hides original paths on server using SHA-256 |

Start with Copy mode, SHA-256 and Full verification until you trust the setup.

## Usage

### Inverting files (offload to archive)

1. Launch Turnstile.
2. Drag files or folders onto the drop zone, or pick them with the file browser.
3. Choose **Copy** (keep originals) or **Move** (delete after verification), and enter an encryption passphrase (leave it blank for no encryption).
4. Click **Start Inversion**.
5. Watch progress in the Queue. If the network fails, the transfer resumes automatically.

### Reverting files (restore from archive)

1. Launch Turnstile and open the **Catalog**.
2. Search by name, path or date, and select the files to restore.
3. Confirm the destination and the decryption passphrase.
4. Click **Revert Selected**.
5. Files come back and their checksums are verified automatically.

### The Catalog (temporal archive)

The Catalog records each inverted file's name, path, size, checksum, encryption state and inversion timestamp. You can search it with FTS5 full-text search, filter by date range and preview metadata. A file in the Catalog can be restored as long as the server still has it and your passphrase is correct.

If you invert the same file twice (same path and checksum), Turnstile warns you and asks whether to skip, re-upload or abort.

## Architecture

The Rust backend does the heavy lifting (file I/O, encryption, network); the React frontend is a thin UI.

```
src-tauri/src/
├── commands/           # Tauri IPC boundary (command handler)
│
├── core/               # The Foundation (temporal mechanics)
│   ├── paths.rs        # Path normalization, safety validation
│   ├── manifest.rs     # Directory walking, exclusion globs
│   ├── hash.rs         # SHA-256/BLAKE3/xxHash64 streaming checksums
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

### Design principles

1. **Atomicity**: no partial writes. Temp files are verified before the atomic rename.
2. **Resumability**: network operations track offsets in the Catalog, so after a network failure a transfer restarts from the last known position.
3. **Immutability**: once a file is cataloged and encrypted, only the passphrase can decrypt it.
4. **Client-side encryption**: the server never sees plaintext, so the archive stays safe even if Unraid is compromised.
5. **Encrypted metadata**: SQLCipher encrypts the local catalog, so the file index stays private.
6. **Filename obfuscation**: optional path hashing (128-bit entropy) hides what you're storing on the server.
7. **Graceful degradation**: when SMB fails, the job falls back to HTTP without user intervention.

## The Nolan theme

The UI borrows terms from *Tenet*, *Inception* and *Interstellar*:

| Action | Themed Term | Plain Language |
|--------|-------------|-----------------|
| Upload to archive | **Invert** | Offload |
| Download from archive | **Revert** | Restore |
| Active job queue | **Turnstile Queue** | Job Queue |
| Archive index | **Temporal Catalog** | File Catalog |
| Network fallback | **Entropy Inversion** | Fallback to HTTP |

The UI shows the plain term next to the themed one.

## Troubleshooting

### "Cannot connect to SMB share"
- Verify the mount path exists: `ls /Volumes/Turnstile`
- Ensure Unraid is reachable: `ping unraid.local`
- Check Unraid permissions and SMB settings

### "HTTP upload keeps failing"
- Verify tusd is running: `curl http://unraid.local:1080/files/`
- Check Unraid Docker logs: `docker logs tusd`
- Ensure `/mnt/user/Turnstile` has write permissions

### "Passphrase wrong, can't decrypt"
- Passphrases are **case-sensitive** and must be exact
- Encryption settings live in the database, and a wrong passphrase means permanent loss of access
- Test a restore on non-critical files first

### "Network dropped mid-upload"
- Turnstile records the offset, so this is handled
- When you retry, it resumes from the exact byte where it failed
- You don't need to restart the whole upload

## The philosophy

> *"Entropy. It's not just arrows in time. It's a principle. What has been inverted can be reverted. What has been encrypted can be decrypted, if you have the key."*

Your Mac's SSD will fill up eventually, and when it does, most people delete things in a hurry, often the wrong things. Turnstile changes that workflow:

1. **Invert early**: archive old files to Unraid while they're still on your Mac.
2. **Encrypt client-side**: only you hold the passphrase. If Unraid is compromised, attackers see encrypted blobs.
3. **Recover from network failure**: an interrupted upload resumes from the exact byte.
4. **Search the Catalog**: full-text search by name, path and date across thousands of files.
5. **Revert on demand**: when you need a file back, restore it through Turnstile.

## Contributing

This project is in active development. To contribute:

1. Enable the gitleaks pre-commit hook: `git config core.hooksPath .githooks`
2. Run tests: `cd src-tauri && cargo test`
3. Use Bun for all frontend tooling

## License

MIT
