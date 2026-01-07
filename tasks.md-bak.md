# Turnstile Task List

- **Branch**: `main`
- **Created**: 2026-01-06
- **Plan**: [plan.md](./plan.md)
- **Spec**: [spec.md](./spec.md)

## Task Format

`[ID] [P?] [Story] Description`

- `[P]` = Can run in parallel (different files, no dependencies)
- `[Story]` = User story reference (US1, US2, etc.)

---

## Phase 0: Setup

- [ ] [T001] [P] Initialize Tauri v2 project with React + Vite + TypeScript
- [ ] [T002] [P] Set up Rust workspace with cargo fmt, clippy, test config
- [ ] [T003] [P] Configure ESLint, Prettier for frontend
- [ ] [T004] [P] Create .speckit directory structure with all spec files
- [ ] [T005] Add SQLite dependency (rusqlite with bundled)
- [ ] [T006] Add sha2 crate for SHA-256
- [ ] [T007] Add age crate for encryption
- [ ] [T008] [P] Document Unraid tusd container setup in research.md

**Checkpoint**: Project builds, tests run, tusd container documented.

---

## Phase 1: Foundation (MUST complete before user stories)

### Database
- [ ] [T101] Create db module with SQLite connection wrapper
- [ ] [T102] Implement migration system (embed SQL files)
- [ ] [T103] Create initial migration: settings, jobs, job_items tables
- [ ] [T104] Create migration: catalog_files table
- [ ] [T105] Create migration: http_upload_state table
- [ ] [T106] Create migration: events table
- [ ] [T107] Enable WAL mode on connection open
- [ ] [T108] Write db query helpers (insert, update, select)

### Core Modules
- [ ] [T111] [P] Implement core::paths - normalize, canonicalize
- [ ] [T112] [P] Implement core::paths - template expansion
- [ ] [T113] [P] Implement core::paths - safety validation (reject traversal)
- [ ] [T114] [P] Implement core::manifest - directory walker
- [ ] [T115] [P] Implement core::manifest - exclusion glob matching
- [ ] [T116] [P] Implement core::hash - streaming SHA-256
- [ ] [T117] Implement core::hash - optional BLAKE3

### Event System
- [ ] [T121] Create events module with Tauri event emitter
- [ ] [T122] Define event types: progress, state_change, error
- [ ] [T123] Implement throughput calculator (moving average)

### Frontend Shell
- [ ] [T131] [P] Create App layout with sidebar navigation
- [ ] [T132] [P] Create Queue view placeholder
- [ ] [T133] [P] Create Catalog view placeholder
- [ ] [T134] [P] Create Settings view placeholder
- [ ] [T135] Set up Tauri command bindings

**Checkpoint**: DB migrations run, core modules have unit tests, frontend renders.

---

## Phase 2: SMB Backend [US1 partial]

### Copy Engine
- [ ] [T201] [US1] Implement transport::smb - mount detection
- [ ] [T202] [US1] Implement health probe (write/read/delete)
- [ ] [T203] [US1] Implement temp file creation with .offload_tmp suffix
- [ ] [T204] [US1] Implement buffered copy with fsync
- [ ] [T205] [US1] Implement checksum verification after copy
- [ ] [T206] [US1] Implement atomic rename (temp → final)
- [ ] [T207] [US1] Implement orphan temp file cleanup

### Queue Integration
- [ ] [T211] [US1] Implement core::queue - job creation
- [ ] [T212] [US1] Implement core::queue - state machine transitions
- [ ] [T213] [US1] Implement core::queue - concurrency scheduler (2 slots)
- [ ] [T214] [US1] Implement core::queue - pause/resume
- [ ] [T215] [US1] Implement core::queue - cancel
- [ ] [T216] [US1] Persist job state to SQLite on every transition

### Commands
- [ ] [T221] [US1] Create Tauri command: create_job
- [ ] [T222] [US1] Create Tauri command: start_job
- [ ] [T223] [US1] Create Tauri command: pause_job
- [ ] [T224] [US1] Create Tauri command: cancel_job
- [ ] [T225] [US1] Create Tauri command: get_job_status

### Frontend
- [ ] [T231] [US1] [P] Implement drag-drop zone for files
- [ ] [T232] [US1] [P] Implement job creation dialog (Copy/Move, dest template)
- [ ] [T233] [US1] [P] Implement queue list with progress bars
- [ ] [T234] [US1] [P] Implement per-item status indicators
- [ ] [T235] [US1] Subscribe to Tauri events for progress updates

**Checkpoint**: Can offload files via SMB, queue persists across restart.

---

## Phase 3: HTTP Backend [US1 complete]

### tus Client
- [ ] [T301] [US1] Implement transport::tus - create upload with metadata
- [ ] [T302] [US1] Implement transport::tus - PATCH streaming upload
- [ ] [T303] [US1] Implement transport::tus - persist URL + offset to SQLite
- [ ] [T304] [US1] Implement transport::tus - HEAD to check server offset
- [ ] [T305] [US1] Implement transport::tus - resume from offset

### Backend Selection
- [ ] [T311] [US1] Implement backend selector (Auto mode)
- [ ] [T312] [US1] Implement fallback logic: SMB fail → HTTP
- [ ] [T313] [US1] Implement "stick with HTTP" once fallen back

### Server Setup
- [ ] [T321] [US1] Create Docker compose for tusd on Unraid
- [ ] [T322] [US1] Implement pre-create hook (validate metadata, path safety)
- [ ] [T323] [US1] Implement post-finish hook (move to final destination)
- [ ] [T324] [US1] Configure LAN-only binding

### Integration Tests
- [ ] [T331] [US1] Test: upload file, verify placement
- [ ] [T332] [US1] Test: interrupt mid-upload, resume
- [ ] [T333] [US1] Test: SMB fail, fallback to HTTP

**Checkpoint**: Full US1 complete. Files offload via either backend.

---

## Phase 4: Move Mode & Duplicates [US2, US3]

### Move Mode
- [ ] [T401] [US2] Add mode field to job creation
- [ ] [T402] [US2] Implement safe delete after verification
- [ ] [T403] [US2] Handle permission denied on delete
- [ ] [T404] [US2] Ensure Copy is default in UI

### Duplicate Detection
- [ ] [T411] [US3] Implement catalog lookup by path + checksum
- [ ] [T412] [US3] Add duplicate check before job start
- [ ] [T413] [US3] [P] Implement warning dialog: Skip / Re-upload / Abort
- [ ] [T414] [US3] Handle "same path, different content" (no warning)

### Tests
- [ ] [T421] [US2] Test: Move deletes only after checksum match
- [ ] [T422] [US2] Test: Move fails safely on checksum mismatch
- [ ] [T423] [US3] Test: Duplicate detected and skipped
- [ ] [T424] [US3] Test: Different content not flagged as duplicate

**Checkpoint**: US2, US3 complete. Move is safe, duplicates warned.

---

## Phase 5: Restore [US4]

### Catalog Search
- [ ] [T501] [US4] Create FTS5 virtual table for catalog
- [ ] [T502] [US4] Implement search query (filename, path)
- [ ] [T503] [US4] [P] Implement catalog browser UI (tree view)
- [ ] [T504] [US4] [P] Implement search input with results

### Restore Engine
- [ ] [T511] [US4] Implement restore::planner - SMB restore path
- [ ] [T512] [US4] Implement restore::planner - HTTP restore with Range
- [ ] [T513] [US4] Implement checksum verification on restore
- [ ] [T514] [US4] Handle missing remote file gracefully

### Commands & UI
- [ ] [T521] [US4] Create Tauri command: search_catalog
- [ ] [T522] [US4] Create Tauri command: restore_files
- [ ] [T523] [US4] [P] Implement restore destination picker
- [ ] [T524] [US4] [P] Implement restore progress UI

**Checkpoint**: US4 complete. Can browse, search, and restore files.

---

## Phase 6: Encryption [US5]

### Age Integration
- [ ] [T601] [US5] Implement crypto::age - encrypt file with passphrase
- [ ] [T602] [US5] Implement crypto::age - decrypt file with passphrase
- [ ] [T603] [US5] Implement Keychain storage for passphrases
- [ ] [T604] [US5] Implement Keychain retrieval

### Pipeline Integration
- [ ] [T611] [US5] Add encryption toggle to job creation
- [ ] [T612] [US5] Encrypt before SMB copy
- [ ] [T613] [US5] Encrypt before HTTP upload
- [ ] [T614] [US5] Compute checksum of encrypted file
- [ ] [T615] [US5] Update catalog with encryption metadata

### Filename Obfuscation
- [ ] [T621] [US5] Add obfuscation setting
- [ ] [T622] [US5] Generate hash-based filename when enabled
- [ ] [T623] [US5] Store original filename in catalog

### Restore Decryption
- [ ] [T631] [US5] Detect encrypted files in restore
- [ ] [T632] [US5] Prompt for passphrase (or retrieve from Keychain)
- [ ] [T633] [US5] Decrypt after download
- [ ] [T634] [US5] Restore original filename if obfuscated
- [ ] [T635] [US5] Handle wrong passphrase gracefully

### UI
- [ ] [T641] [US5] [P] Add encryption toggle to job dialog
- [ ] [T642] [US5] [P] Add passphrase input modal
- [ ] [T643] [US5] [P] Add lock icon to encrypted items in catalog
- [ ] [T644] [US5] [P] Settings: manage saved passphrases

**Checkpoint**: US5 complete. Encryption works end-to-end.

---

## Phase 7: Finder Integration [US6]

### Menu Bar Mode
- [ ] [T701] [US6] Implement menu bar icon (NSStatusItem)
- [ ] [T702] [US6] Handle drag-drop to menu bar icon
- [ ] [T703] [US6] Add setting to toggle menu bar vs dock mode
- [ ] [T704] [US6] Persist mode preference

### Finder Extension
- [ ] [T711] [US6] Create Finder Sync extension target
- [ ] [T712] [US6] Implement context menu: "Offload with Turnstile"
- [ ] [T713] [US6] Pass selected files to main app
- [ ] [T714] [US6] Handle extension-to-app IPC
- [ ] [T715] [US6] Sign and notarize extension

**Checkpoint**: US6 complete. Full Finder integration.

---

## Phase 8: Polish

- [ ] [T801] [P] Add error logging to events table
- [ ] [T802] [P] Implement log viewer in UI
- [ ] [T803] [P] Add "About" dialog with version
- [ ] [T804] [P] Implement settings export/import
- [ ] [T805] Performance: tune buffer sizes
- [ ] [T806] Performance: optimize FTS5 queries
- [ ] [T807] Add keyboard shortcuts
- [ ] [T808] Accessibility audit
- [ ] [T809] Final Nolan theme polish

---

## Implementation Strategy

**MVP (Phases 0-4)**: Basic offload with SMB + HTTP, Move mode, duplicate detection.

**Full Feature (Phases 5-7)**: Restore, encryption, Finder integration.

**Parallel Opportunities**:
- T001-T004 (setup) can all run in parallel
- T111-T116 (core modules) can all run in parallel
- T131-T134 (frontend views) can all run in parallel
- Most UI tasks marked [P] can parallel with backend work

---

## Verification

After each phase:
1. Run full test suite
2. Manual smoke test of affected features
3. Update task statuses
4. Review against spec acceptance criteria
