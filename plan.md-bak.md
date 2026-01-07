# Turnstile Implementation Plan

- **Branch**: `main`
- **Created**: 2026-01-06
- **Spec**: [spec.md](./spec.md)

## Summary

Build a Tauri v2 macOS app with Rust backend for reliable file offloading to Unraid. Two transfer backends (SMB fast-path, HTTP tus fallback), SQLite catalog, client-side Age encryption, and Finder integration.

---

## Technical Context

| Aspect | Decision |
|--------|----------|
| **Language** | Rust (backend), TypeScript (frontend) |
| **Framework** | Tauri v2 |
| **Frontend** | React + Vite |
| **Database** | SQLite (embedded, WAL mode) |
| **Encryption** | Age (passphrase mode) |
| **Hashing** | SHA-256 (default), BLAKE3 (optional) |
| **HTTP Upload** | tus protocol via tusd server |
| **Platform** | macOS (primary), cross-platform optional |
| **Project Type** | Desktop application |
| **Performance** | Saturate Wi-Fi (~50-80 MB/s), 2 concurrent files |
| **Constraints** | LAN-only, no WAN exposure |

---

## Constitution Check

Verify alignment with [constitution.md](./constitution.md):
- [x] Checksum verification mandatory for Move
- [x] Catalog as source of truth
- [x] Client-side encryption (server sees ciphertext only)
- [x] LAN-only networking
- [x] Atomic operations with temp files
- [x] Rust core, thin frontend

---

## Project Structure

### Documentation
```
.speckit/
├── constitution.md      # Core principles
├── spec.md              # User stories & requirements
├── plan.md              # This file
├── tasks.md             # Task breakdown
└── research.md          # Optional: tech spike notes
```

### Source Code (Single Project Layout)
```
src-tauri/
├── Cargo.toml
├── src/
│   ├── main.rs
│   ├── lib.rs
│   ├── commands/        # Tauri commands exposed to frontend
│   │   ├── mod.rs
│   │   ├── jobs.rs
│   │   ├── catalog.rs
│   │   └── settings.rs
│   ├── core/
│   │   ├── mod.rs
│   │   ├── paths.rs     # Path normalization, templates, safety
│   │   ├── manifest.rs  # File walking, exclusions
│   │   ├── hash.rs      # Streaming checksums
│   │   └── queue.rs     # Job state machine, scheduler
│   ├── transport/
│   │   ├── mod.rs
│   │   ├── smb.rs       # SMB copy engine
│   │   └── tus.rs       # HTTP tus client
│   ├── crypto/
│   │   ├── mod.rs
│   │   └── age.rs       # Age encryption/decryption
│   ├── restore/
│   │   ├── mod.rs
│   │   └── planner.rs   # Restore logic, search
│   ├── db/
│   │   ├── mod.rs
│   │   ├── migrations/
│   │   └── queries.rs
│   └── events.rs        # UI event emitter

src/                     # Frontend (React)
├── App.tsx
├── components/
│   ├── Queue/
│   ├── Catalog/
│   ├── Settings/
│   └── Progress/
├── hooks/
├── lib/
└── styles/

tests/
├── integration/
│   ├── smb_copy_test.rs
│   ├── tus_upload_test.rs
│   └── encryption_test.rs
└── unit/
```

---

## Module Responsibilities

### `core::paths`
- Canonicalize and normalize paths
- Template expansion: `{root}/{device}/{yyyy}/{mm}/{source_relpath}`
- Path safety: reject `..`, absolute paths, traversal attempts

### `core::manifest`
- Walk directories recursively
- Apply exclusion globs (`**/.DS_Store`, `**/node_modules/**`, etc.)
- Capture metadata: size, mtime, relpath

### `core::hash`
- Streaming SHA-256 (compatibility)
- Optional BLAKE3 (speed)
- API: `hash_file(path) -> (alg, digest)`

### `core::queue`
- Persistent job state machine
- Concurrency scheduler (default 2)
- Retry policy: 3 attempts, exponential backoff
- State transitions: pending → copying/uploading → verifying → complete

### `transport::smb`
- Mount detection at known path
- Health probe: write, read, delete in `.offload_health/`
- Copy engine: temp file → fsync → verify → atomic rename
- Orphan cleanup on retry

### `transport::tus`
- Create upload with metadata headers
- PATCH streaming upload
- Persist URL + offset in SQLite
- Resume: HEAD to get offset, continue

### `crypto::age`
- Encrypt file with passphrase
- Decrypt file with passphrase
- Keychain integration for passphrase storage

### `restore`
- Planner: choose SMB or HTTP based on availability
- HTTP Range support for large files
- Decrypt pipeline for encrypted files
- FTS5 search index

### `db`
- SQLite wrapper with migrations
- WAL mode for concurrency
- Transactions per item state change

### `events`
- Emit to frontend: `job_item_progress`, `job_item_state`, `job_error`
- Throughput: moving average over 5 seconds

---

## Phased Approach

### Phase 0: Research & Spike
- Validate tusd container setup on Unraid
- Test Age encryption Rust crate
- Prototype Finder extension requirements

### Phase 1: Foundation
- SQLite schema and migrations
- Core paths, manifest, hash modules
- Basic Tauri app shell with React

### Phase 2: SMB Backend (US1 partial)
- SMB copy engine with temp files
- Health probe
- Checksum verification
- Job queue with persistence

### Phase 3: HTTP Backend (US1 complete)
- tus client implementation
- Resume from offset
- Backend fallback logic
- Progress events

### Phase 4: Move Mode & Duplicates (US2, US3)
- Safe deletion after verification
- Catalog duplicate lookup
- Warning UX

### Phase 5: Restore (US4)
- Catalog browser UI
- FTS5 search
- SMB and HTTP restore paths

### Phase 6: Encryption (US5)
- Age integration
- Per-folder opt-in
- Keychain storage
- Filename obfuscation option

### Phase 7: Finder Integration (US6)
- Finder Sync extension
- Menu bar mode
- Drag-drop to icon

---

## Testing Strategy

### Unit Tests
- Path safety validation
- Template expansion
- Exclusion glob matching
- State machine transitions
- Checksum computation

### Integration Tests
- SMB copy to local mock mount
- tus upload to local tusd container
- Encryption round-trip
- Restore with verification

### Failure Injection
- Kill transfer mid-copy → verify temp cleanup
- Drop network during tus upload → verify resume
- Corrupt temp file → verify checksum catches it
- Wrong passphrase → verify graceful failure

---

## Risk Mitigation

| Risk | Mitigation |
|------|------------|
| Finder extension complexity | Start standalone, add extension in Phase 7 |
| tusd container config | Spike in Phase 0, document setup |
| Large file memory usage | Stream everything, fixed buffer sizes |
| Apple ID hash access | Use AuthenticationServices framework |
| Flaky SMB detection | Conservative health probe, quick fallback |
