# Turnstile

> Tool-agnostic project guidance. Read by any AGENTS.md-compatible agent.

## Project Overview

Turnstile is a macOS desktop app for offloading files from Mac to Unraid storage over flaky LAN. It uses SMB as the fast path with HTTP tus protocol fallback, client-side Age encryption, and a SQLite catalog for browsing/restoring files.

**Status**: Production-ready. Implementation complete, security audit passed.

## Tech Stack

- **Framework**: Tauri v2
- **Backend**: Rust (all heavy lifting: file walking, hashing, transfers, encryption)
- **Frontend**: React + Vite + TypeScript (thin UI only)
- **Database**: SQLite embedded (WAL mode), FTS5 for catalog search
- **Encryption**: Age (passphrase mode)
- **Hashing**: SHA-256 (default), BLAKE3 (optional)
- **Upload Protocol**: tus resumable uploads via tusd server on Unraid

## Architecture

### Rust Module Structure (src-tauri/src/)
```
commands/     # Tauri commands exposed to frontend
core/
  paths.rs    # Path normalization, templates, safety validation
  manifest.rs # Directory walking, exclusion globs
  hash.rs     # Streaming checksums
  queue.rs    # Job state machine, concurrency scheduler
transport/
  smb.rs      # SMB copy engine (temp file → verify → atomic rename)
  tus.rs      # HTTP tus client (resume from offset)
crypto/
  age.rs      # Age encryption/decryption, Keychain integration
restore/
  planner.rs  # Restore logic, FTS5 search
db/           # SQLite wrapper, migrations
events.rs     # Tauri event emitter to frontend
```

### Key Design Decisions

1. **Backend fallback**: Once SMB fails mid-job, stick with HTTP for remainder. Re-evaluate only on new job.
2. **Catalog is truth**: If files deleted directly on Unraid, catalog retains entries. Restore fails gracefully.
3. **Duplicate detection**: Warn on path+checksum match, offer skip/re-upload/abort.
4. **Atomic operations**: Always use temp files with `.offload_tmp` suffix, atomic rename after verification.
5. **Copy default**: Move mode requires explicit selection. Local file deleted only after checksum verified.

### Transfer Flow

**SMB**: Create temp file → buffered copy → fsync → verify checksum → atomic rename
**HTTP tus**: Create upload with metadata → PATCH streaming → persist URL+offset in SQLite → resume via HEAD

## Commands (once implemented)

```bash
# Development
cd src-tauri && cargo build
bun run tauri dev    # Tauri dev mode

# Tests
cargo test           # Rust tests
bun test             # Frontend tests

# Lint
cargo clippy
bun run lint

# Add Tauri plugins
bun tauri add <plugin-name>
```

## SQLite Schema

Core tables: `jobs`, `job_items`, `catalog_files`, `http_upload_state`, `events`, `settings`

Job item states: `pending → copying|uploading → verifying → complete|failed`

## Exclusion Patterns

Applied during file walking:
- `**/.DS_Store`, `**/._*`, `**/.Spotlight-V100/**`, `**/.Trashes/**`
- `**/node_modules/**`, `**/.git/**`

## Nolan Theme

UI uses Tenet/Inception/Interstellar terminology (personal preference):
- Offload = "Invert", Restore = "Revert", Queue = "Turnstile Queue"
- Show plain language alongside themed terms for clarity

## Key Constraints

- LAN-only (no WAN exposure in MVP)
- Server never sees plaintext for encrypted files
- Device ID derived from Apple ID hash (consistent across reinstalls)
- Checksum verification mandatory for Move operations

## Package Manager

Use **Bun** instead of npm/yarn for all frontend tooling:
- `bun install` for dependencies
- `bun run <script>` for package.json scripts
- `bun tauri <command>` for Tauri CLI commands
- `bun test` for frontend tests
