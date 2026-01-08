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

- [x] [T001] [P] Initialize Tauri v2 project with React + Vite + TypeScript
- [x] [T002] [P] Set up Rust workspace with cargo fmt, clippy, test config
- [x] [T003] [P] Configure ESLint, Prettier for frontend
- [x] [T004] [P] Create .speckit directory structure with all spec files (using .specify instead)
- [x] [T005] Add SQLite dependency (rusqlite with bundled)
- [x] [T006] Add sha2 crate for SHA-256
- [x] [T007] Add age crate for encryption
- [x] [T008] [P] Document Unraid tusd container setup in research.md

**Checkpoint**: Project builds, tests run, tusd container documented.

---

## Phase 1: Foundation (MUST complete before user stories)

### Database
- [x] [T101] Create db module with SQLite connection wrapper
- [x] [T102] Implement migration system (embed SQL files)
- [x] [T103] Create initial migration: settings, jobs, job_items tables
- [x] [T104] Create migration: catalog_files table
- [x] [T105] Create migration: http_upload_state table
- [x] [T106] Create migration: events table
- [x] [T107] Enable WAL mode on connection open
- [x] [T108] Write db query helpers (insert, update, select)

### Core Modules
- [x] [T111] [P] Implement core::paths - normalize, canonicalize
- [x] [T112] [P] Implement core::paths - template expansion
- [x] [T113] [P] Implement core::paths - safety validation (reject traversal)
- [x] [T114] [P] Implement core::manifest - directory walker
- [x] [T115] [P] Implement core::manifest - exclusion glob matching
- [x] [T116] [P] Implement core::hash - streaming SHA-256
- [x] [T117] Implement core::hash - optional BLAKE3

### Event System
- [x] [T121] Create events module with Tauri event emitter
- [x] [T122] Define event types: progress, state_change, error
- [x] [T123] Implement throughput calculator (moving average)

### Frontend Shell
- [x] [T131] [P] Create App layout with sidebar navigation
- [x] [T132] [P] Create Queue view placeholder
- [x] [T133] [P] Create Catalog view placeholder
- [x] [T134] [P] Create Settings view placeholder
- [x] [T135] Set up Tauri command bindings

**Checkpoint**: DB migrations run, core modules have unit tests, frontend renders.

---

## Phase 2: SMB Backend [US1 partial]

### Copy Engine
- [x] [T201] [US1] Implement transport::smb - mount detection
- [x] [T202] [US1] Implement health probe (write/read/delete)
- [x] [T203] [US1] Implement temp file creation with .offload_tmp suffix
- [x] [T204] [US1] Implement buffered copy with fsync
- [x] [T205] [US1] Implement checksum verification after copy
- [x] [T206] [US1] Implement atomic rename (temp → final)
- [x] [T207] [US1] Implement orphan temp file cleanup

### Queue Integration
- [x] [T211] [US1] Implement core::queue - job creation
- [x] [T212] [US1] Implement core::queue - state machine transitions
- [x] [T213] [US1] Implement core::queue - concurrency scheduler (2 slots)
- [x] [T214] [US1] Implement core::queue - pause/resume
- [x] [T215] [US1] Implement core::queue - cancel
- [x] [T216] [US1] Persist job state to SQLite on every transition

### Commands
- [x] [T221] [US1] Create Tauri command: create_job
- [x] [T222] [US1] Create Tauri command: start_job
- [x] [T223] [US1] Create Tauri command: pause_job
- [x] [T224] [US1] Create Tauri command: cancel_job
- [x] [T225] [US1] Create Tauri command: get_job_status

### Frontend
- [x] [T231] [US1] [P] Implement drag-drop zone for files
- [x] [T232] [US1] [P] Implement job creation dialog (Copy/Move, dest template)
- [x] [T233] [US1] [P] Implement queue list with progress bars
- [x] [T234] [US1] [P] Implement per-item status indicators
- [x] [T235] [US1] Subscribe to Tauri events for progress updates

**Checkpoint**: Can offload files via SMB, queue persists across restart.

---

## Phase 3: HTTP Backend [US1 complete]

### tus Client
- [x] [T301] [US1] Implement transport::tus - create upload with metadata
- [x] [T302] [US1] Implement transport::tus - PATCH streaming upload
- [x] [T303] [US1] Implement transport::tus - persist URL + offset to SQLite
- [x] [T304] [US1] Implement transport::tus - HEAD to check server offset
- [x] [T305] [US1] Implement transport::tus - resume from offset

### Backend Selection
- [x] [T311] [US1] Implement backend selector (Auto mode)
- [x] [T312] [US1] Implement fallback logic: SMB fail → HTTP
- [x] [T313] [US1] Implement "stick with HTTP" once fallen back

### Server Setup
- [x] [T321] [US1] Create Docker compose for tusd on Unraid
- [x] [T322] [US1] Implement pre-create hook (validate metadata, path safety)
- [x] [T323] [US1] Implement post-finish hook (move to final destination)
- [x] [T324] [US1] Configure LAN-only binding

### Integration Tests
- [x] [T331] [US1] Test: upload file, verify placement
- [x] [T332] [US1] Test: interrupt mid-upload, resume
- [x] [T333] [US1] Test: SMB fail, fallback to HTTP

**Checkpoint**: Full US1 complete. Files offload via either backend.

---

## Phase 4: Move Mode & Duplicates [US2, US3]

### Move Mode
- [x] [T401] [US2] Add mode field to job creation
- [x] [T402] [US2] Implement safe delete after verification
- [x] [T403] [US2] Handle permission denied on delete
- [x] [T404] [US2] Ensure Copy is default in UI

### Duplicate Detection
- [x] [T411] [US3] Implement catalog lookup by path + checksum
- [x] [T412] [US3] Add duplicate check before job start
- [x] [T413] [US3] [P] Implement warning dialog: Skip / Re-upload / Abort
- [x] [T414] [US3] Handle "same path, different content" (no warning)

### Tests
- [x] [T421] [US2] Test: Move deletes only after checksum match
- [x] [T422] [US2] Test: Move fails safely on checksum mismatch
- [x] [T423] [US3] Test: Duplicate detected and skipped
- [x] [T424] [US3] Test: Different content not flagged as duplicate

**Checkpoint**: US2, US3 complete. Move is safe, duplicates warned.

---

## Phase 5: Restore [US4]

### Catalog Search
- [x] [T501] [US4] Create FTS5 virtual table for catalog
- [x] [T502] [US4] Implement search query (filename, path)
- [x] [T503] [US4] [P] Implement catalog browser UI (tree view)
- [x] [T504] [US4] [P] Implement search input with results

### Restore Engine
- [x] [T511] [US4] Implement restore::planner - SMB restore path
- [x] [T512] [US4] Implement restore::planner - HTTP restore with Range
- [x] [T513] [US4] Implement checksum verification on restore
- [x] [T514] [US4] Handle missing remote file gracefully

### Commands & UI
- [x] [T521] [US4] Create Tauri command: search_catalog
- [x] [T522] [US4] Create Tauri command: restore_files
- [x] [T523] [US4] [P] Implement restore destination picker
- [x] [T524] [US4] [P] Implement restore progress UI

**Checkpoint**: US4 complete. Can browse, search, and restore files.

---

## Phase 6: Encryption [US5]

### Age Integration
- [x] [T601] [US5] Implement crypto::age - encrypt file with passphrase
- [x] [T602] [US5] Implement crypto::age - decrypt file with passphrase
- [x] [T603] [US5] Implement Keychain storage for passphrases
- [x] [T604] [US5] Implement Keychain retrieval

### Pipeline Integration
- [x] [T611] [US5] Add encryption toggle to job creation
- [x] [T612] [US5] Encrypt before SMB copy
- [x] [T613] [US5] Encrypt before HTTP upload
- [x] [T614] [US5] Compute checksum of encrypted file
- [x] [T615] [US5] Update catalog with encryption metadata

### Filename Obfuscation
- [x] [T621] [US5] Add obfuscation setting
- [x] [T622] [US5] Generate hash-based filename when enabled
- [x] [T623] [US5] Store original filename in catalog

### Restore Decryption
- [x] [T631] [US5] Detect encrypted files in restore
- [x] [T632] [US5] Prompt for passphrase (or retrieve from Keychain)
- [x] [T633] [US5] Decrypt after download
- [x] [T634] [US5] Restore original filename if obfuscated
- [x] [T635] [US5] Handle wrong passphrase gracefully

### UI
- [x] [T641] [US5] [P] Add encryption toggle to job dialog
- [x] [T642] [US5] [P] Add passphrase input modal
- [x] [T643] [US5] [P] Add lock icon to encrypted items in catalog
- [x] [T644] [US5] [P] Settings: manage saved passphrases

**Checkpoint**: US5 complete. Encryption works end-to-end.

---

## Phase 7: Finder Integration [US6]

### Menu Bar Mode
- [x] [T701] [US6] Implement menu bar icon (NSStatusItem)
- [ ] [T702] [US6] Handle drag-drop to menu bar icon *(Blocked: Tauri v2 doesn't expose NSStatusItem drag-drop delegate. Would require native Swift plugin.)*
- [x] [T703] [US6] Add setting to toggle menu bar vs dock mode
- [x] [T704] [US6] Persist mode preference

### Finder Extension
- [ ] [T711] [US6] Create Finder Sync extension target
- [ ] [T712] [US6] Implement context menu: "Offload with Turnstile"
- [ ] [T713] [US6] Pass selected files to main app
- [ ] [T714] [US6] Handle extension-to-app IPC
- [ ] [T715] [US6] Sign and notarize extension

**Checkpoint**: US6 complete. Full Finder integration.

---

## Phase 8: Polish

- [x] [T801] [P] Add error logging to events table
- [x] [T802] [P] Implement log viewer in UI
- [x] [T803] [P] Add "About" dialog with version
- [x] [T804] [P] Implement settings export/import
- [x] [T805] Performance: tune buffer sizes
- [x] [T806] Performance: optimize FTS5 queries
- [x] [T807] Add keyboard shortcuts
- [x] [T808] Accessibility audit
- [x] [T809] Final Nolan theme polish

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
