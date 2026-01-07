# Turnstile (macOS → Unraid) Spec v0.5

## Summary

Personal desktop app to offload files from Mac to Unraid storage over flaky LAN. Supports SMB fast-path with HTTP tus fallback, client-side encryption, and catalog-based restore.


## Nolan UI Theme Guideline
This app is personal and can be proudly Nolan-coded. The UI should keep the theme present but never reduce clarity. Prefer themed terms as labels, with plain-language as secondary text, until the user enables “Hardcore Nolan mode.”

### Core actions (recommended defaults)
- Offload / Upload: **Invert** (Tenet) or **Extract** (Inception)
- Restore / Download: **Revert** (Tenet) or **Return** (plain)
- Queue: **Turnstile Queue** (Tenet) or **The Job Board** (Inception heist vibes)
- Job: **Operation** (Tenet) or **The Job** (Inception)
- Completed: **Canonical** (Tenet) or **Planted** (Inception)
- Failed: **Temporal anomaly** (Tenet) or **Kicked** (Inception)
- Pause: **Hold**
- Resume: **Continue**
- Settings: **Protocol**
- Destination root: **The Vault**
- Health check: **Stability check**

### Optional flavor terms (sprinkle, don’t flood)
**Tenet**
- **Temporal Pincer**: a paired “Offload + Restore” view
- **Inversion**: backend swap indicator (SMB ↔ HTTP)

**Inception**
- **Totem**: trust indicator (verification + checksum status)
- **Kick**: cancel/abort transfer
- **Limbo**: staging / in-progress state
- **The Safe**: encrypted artifacts view

**Interstellar**
- **Endurance**: long-running jobs / background queue
- **Docking**: when SMB mount reconnects
- **Tesseract**: timeline view of events/logs (optional)
- **Gravity Assist**: performance mode (bigger buffers, higher concurrency)

### Copy rules
- Always show plain-language alongside themed terms on critical actions by default.
  - Example buttons: `Invert (Offload)` and `Revert (Restore)`
- Tooltips can carry extra flavor, but status messages must remain explicit.
- Note: This app is personal-use only; no onboarding or theme explainers needed.

### Visual direction
- Minimal, clean, slightly “ops console” feel.
- Subtle accent usage is allowed, but avoid heavy gimmicks.
- Use theme as naming and microcopy, not as clutter.

A personal desktop app to offload files and folders from a Mac to Unraid storage over a flaky LAN setup. The MVP supports two transfer backends:

1. **SMB Fast Path**: copy/move to a mounted SMB share when available and stable.
2. **Resumable HTTP Fallback**: upload to a small Docker service on Unraid using the **tus** resumable upload protocol, designed for unstable connections.

The app maintains a local catalog (SQLite) so you can browse what you offloaded and restore it later, regardless of which backend was used.

---

## 1. Goals
- One-way offload from macOS to Unraid storage (Copy or Move).
- Reliable on flaky Wi‑Fi: resumable uploads, retries, and safe completion semantics.
- Checksum verification always on for Move and strongly recommended for Copy.
- Preserve folder structure and filenames.
- Optional restore (download) back to the Mac.
- LAN-only MVP, no login prompts.

## 2. Non-goals
- Two-way sync, real-time mirroring.
- Multi-user sharing, collaboration, permissions management.
- Internet exposure (no WAN access in MVP).
- Photo library management, dedupe, indexing media metadata beyond file basics.

---

## 3. Operating Assumptions
- Client: macOS on Wi‑Fi.
- Network: 1Gb LAN, but client throughput limited by Wi‑Fi.
- Unraid: SSD cache pool enabled.
- Security: service is reachable only on LAN.

---

## 3.1 Key Design Decisions

These decisions were made during spec review to clarify ambiguous areas:

### Backend Fallback Behavior
- Once SMB fails and falls back to HTTP during a job, **stick with HTTP** for the remainder of that job.
- Re-evaluate backend choice only when starting a new job.
- Rationale: Predictability over optimization. Switching back mid-job adds complexity and potential race conditions.

### Device ID Generation
- **Derive from Apple ID**: Hash the user's Apple ID email to generate a consistent device ID.
- Same ID across all Macs signed into the same Apple ID.
- Portable without manual steps; survives app reinstalls and machine changes.

### Catalog Behavior
- **Catalog is source of truth**: If files are deleted directly on Unraid, the catalog retains entries.
- Restore operations fail gracefully if the remote file is missing, with clear error messaging.
- User can manually purge stale entries from the catalog.

### Duplicate Detection
- **Warn and skip**: When offloading a file that matches an existing catalog entry (same path + checksum), warn the user and ask whether to skip or re-upload.
- Prevents accidental duplicate storage while giving user control.

### Default Mode
- **Copy is default**. Move mode requires explicit user selection.
- Move mode does not require per-job confirmation but the choice is intentional.

### Progress UI
- **Aggregate view by default**: Total progress bar, file count completed/remaining, throughput.
- Expandable detail view available for users who want per-file visibility.

### Restore Search
- **Both browse and search**: Navigate folder tree structure as offloaded, plus full-text search by filename/path/date.

### App Mode
- **Both menu bar and dock modes**: User setting to choose.
- Menu bar mode for always-available drag-drop access.
- Dock mode for traditional app experience.

### Finder Integration
- **Right-click menu integration**: "Offload with Turnstile" in Finder context menu.
- Requires proper notarization and system extension.
- Core feature, not deferred post-MVP.

### Orphan Temp File Cleanup
- **Client cleans up on retry**: When client reconnects after failed SMB transfer, it identifies and removes its own orphaned `.offload_tmp` files before resuming.

---

## 4. Architecture

### 4.1 Client
- **Tauri desktop app** (macOS first; cross-platform optional).
- Frontend: React + Vite + TypeScript.
- Backend: Tauri Rust commands for file walking, hashing, copy engine, and HTTP tus client integration.
- Local embedded SQLite database:
  - Job state
  - Offload catalog (what was sent and where)
  - Restore history
- **App modes**: Menu bar (always-available) or dock app, user setting.
- **Finder extension**: Right-click "Offload with Turnstile" context menu integration.

### 4.2 Server (MVP includes it)
- A Docker container on Unraid that provides:
  - tus resumable upload endpoint
  - Post-finish hook that moves uploads into the final directory structure
  - Optional listing and download endpoints (for restore without SMB)

Implementation options:
- **Option A (recommended)**: `tusd` container plus hook scripts to place files where you want.
- **Option B**: a small custom gateway service (later), still speaking tus.

### 4.3 Storage Strategy on Unraid
- Target a share configured to write to the SSD cache pool first, then let mover handle array placement later.
- Default destination root:
  - `offload/<device-id>/<yyyy>/<mm>/<source_relpath>`

---

## 5. Transfer Backends

### 5.1 Backend A: SMB Fast Path
Used when the target share is mounted and passes a quick health check.

**Preconditions**
- A mount exists at a known path, example: `/Volumes/Offload`.

**Copy algorithm (safe)**
1. Ensure destination directory exists.
2. Copy to a temp file in the same folder: `.<name>.offload_tmp`
3. Flush/close.
4. Verify checksum.
5. Atomic rename temp → final filename.

**Move mode**
- Delete local file only after checksum verification and successful rename.

**Stability detection**
- Before starting a batch, run a short write probe:
  - create a tiny file in a hidden `.offload_health` folder
  - fsync/close
  - read back
  - delete
- If this fails, route the job to HTTP fallback.

### 5.2 Backend B: Resumable HTTP Fallback (tus)
Used when SMB is not mounted, probe fails, or user forces it.

**Requirements**
- Resumable uploads with pause/resume and retry.
- Server moves completed upload from staging into final destination based on metadata.

**Client metadata sent with upload**
- `filename`
- `source_relpath`
- `device_id`
- `mtime`
- `size_bytes`
- `sha256` (or blake3) of full file

**Completion semantics**
- Client uploads bytes via tus.
- Server hook runs on completion:
  - validates metadata
  - writes into staging and then moves to final path
  - optionally validates checksum
  - returns/records final path

---

## 6. Server Container Spec (Unraid)

### 6.1 Container responsibilities
- Accept tus uploads on LAN.
- Store uploads in a staging directory.
- On completion, move the file into the destination root using metadata:
  - `offload/<device-id>/<yyyy>/<mm>/<source_relpath>`
- Provide download endpoint for restore (optional in MVP, but recommended).

### 6.2 Mounts
- `/data` → Unraid share path (read/write)
- `/config` → Unraid appdata path for hooks/config (read/write)

### 6.3 Networking
- Bind only to LAN:
  - Either host-only networking on Unraid LAN interface
  - Or publish port only on LAN IP
- Do not expose to WAN.

### 6.4 Hooks
- Use tusd hooks:
  - `pre-create` to validate metadata, reject unsafe paths
  - `post-finish` to move/rename into final destination and record metadata
- Path safety rules:
  - Deny any relpath containing `..`, absolute paths, or path separators that escape destination root
  - Normalize Unicode, handle reserved characters safely

### 6.5 Download support
- Provide `GET /files/<id>` or `GET /download?path=...`
- Must support HTTP Range for large restores.

---

## 7. Client Behavior

### 7.1 Job creation
User can add:
- Files and folders (recursive)
- Destination rules and exclusions
- Mode: **Copy** (default) or Move
- Backend preference: Auto, SMB only, HTTP only
- Encryption: per-folder toggle with passphrase

Duplicate detection:
- Before adding files to queue, check catalog for existing entries with same path + checksum.
- If duplicate found, warn user and ask: skip, re-upload, or abort.
- Prevents accidental duplicate storage.

### 7.2 Queue and concurrency
- Default concurrency for Wi‑Fi: 2 parallel files.
- For many small files, allow 3 to 4 but cap total open files.

### 7.3 Checksum verification (always enabled)
- Default algorithm: SHA-256
- Optional fast algorithm: BLAKE3 (if you prefer)
- Verification rules:
  - **Move**: must verify full checksum.
  - **Copy**: verify full checksum by default, optionally allow size-only for speed (but not recommended).

Verification location:
- For SMB: compute checksum on source, then compute on destination or use a streaming tee with destination hash as bytes are written.
- For HTTP: compute checksum before upload or streaming during upload; server optionally recomputes and compares.

### 7.4 Resume and retry
- SMB:
  - If interrupted, restart file copy from scratch (MVP).
  - Temp files help identify incomplete copies and cleanup safely.
- HTTP tus:
  - Resume from last uploaded offset.
  - Persist upload URLs and offsets in SQLite so app restart continues.

### 7.5 Restore
Two restore paths:
1. **SMB restore**: copy back from mounted share.
2. **HTTP restore**: download via gateway with Range support.

Restore UX:
- **Browse catalog**: Navigate folder tree structure as it was offloaded (by date, device, folder).
- **Search catalog**: Full-text search by filename, path, or date. Indexed for fast lookup.
- Select items (individual files or entire folders)
- Choose local destination
- Restore with progress, checksum verify on completion
- For encrypted files: prompt for passphrase (or retrieve from Keychain)

---

## 8. Embedded SQLite (Client)

SQLite is embedded and local. It is a single file stored in the app’s data directory. The app opens it directly. There is no database server and no network connection required.

Suggested storage location:
- macOS: `~/Library/Application Support/Turnstile/offloader.db`

---

## 9. Data Model (SQLite)

### 9.1 Tables

`settings`
- `key` TEXT PRIMARY KEY
- `value` TEXT

`jobs`
- `job_id` TEXT PRIMARY KEY
- `created_at` INTEGER
- `mode` TEXT: copy | move
- `backend_pref` TEXT: auto | smb | http
- `status` TEXT: active | paused | complete | failed | canceled
- `dest_template` TEXT
- `stats_json` TEXT

`job_items`
- `item_id` TEXT PRIMARY KEY
- `job_id` TEXT
- `source_path` TEXT
- `source_relpath` TEXT
- `dest_path` TEXT
- `size_bytes` INTEGER
- `mtime` INTEGER
- `checksum_alg` TEXT
- `checksum` TEXT
- `backend_used` TEXT: smb | http
- `status` TEXT: pending | copying | uploading | verifying | complete | failed | skipped | canceled
- `bytes_done` INTEGER
- `error` TEXT NULL
- `started_at` INTEGER NULL
- `completed_at` INTEGER NULL

`http_upload_state`
- `item_id` TEXT PRIMARY KEY
- `tus_url` TEXT
- `upload_offset` INTEGER
- `expires_at` INTEGER NULL

`catalog_files`
- `file_id` TEXT PRIMARY KEY
- `source_path` TEXT
- `dest_path` TEXT
- `size_bytes` INTEGER
- `mtime` INTEGER
- `checksum_alg` TEXT
- `checksum` TEXT
- `job_id` TEXT
- `offloaded_at` INTEGER
- `device_id` TEXT
- `backend_used` TEXT
- `is_encrypted` BOOLEAN DEFAULT FALSE
- `encryption_scheme` TEXT NULL (e.g., 'age-passphrase')
- `filename_obfuscated` BOOLEAN DEFAULT FALSE
- `original_filename` TEXT NULL (populated if obfuscated)

`events`
- `event_id` TEXT PRIMARY KEY
- `ts` INTEGER
- `level` TEXT
- `message` TEXT
- `context_json` TEXT

---

## 10. Destination Templates

Supported tokens:
- `{root}` destination root, e.g. `/Volumes/Offload` or `offload`
- `{device}` device id
- `{yyyy}`, `{mm}`, `{dd}`
- `{source_relpath}`
- `{source_basename}`

Default:
- `{root}/{device}/{yyyy}/{mm}/{source_relpath}`

---

## 11. Exclusions
Glob patterns:
- `**/.DS_Store`
- `**/._*`
- `**/.Spotlight-V100/**`
- `**/.Trashes/**`
- `**/node_modules/**`
- `**/.git/**`

---

## 12. Error Handling

Common cases:
- SMB not mounted
- SMB mounted but flaky mid-copy
- HTTP gateway unreachable
- Destination out of space
- Permission denied
- Filename conflicts
- Source changed during transfer

Behavior:
- Retry transient failures (3 attempts, exponential backoff).
- Mark item failed and continue others.
- Always leave clear diagnostics in the events table and UI.

---

## 13. MVP Milestones

1. **SMB backend**
   - Mounted share detection
   - Copy with temp file + atomic rename
   - Full SHA-256 verification
   - Move mode safe delete
   - Orphan temp file cleanup on retry

2. **HTTP tus backend**
   - Upload a file and resume after interrupt
   - Metadata + post-finish hook places file in destination structure
   - Client persists upload state in SQLite

3. **Unified queue**
   - Auto backend selection with fallback (stick with HTTP once fallen back)
   - Pause/resume, app restart resume
   - Duplicate detection (warn and skip)
   - Copy default, Move explicit

4. **Restore**
   - Restore via SMB
   - Restore via HTTP Range
   - Browse and search catalog (FTS5)

5. **Encryption**
   - Per-file client-side encryption (Age)
   - Passphrase per folder, stored in Keychain
   - Filename privacy option (preserve or obfuscate)

6. **Finder Integration**
   - Right-click context menu: "Offload with Turnstile"
   - Menu bar and dock app modes

---

## 14. Acceptance Criteria
- Offload and verify:
  - One 20GB file
  - A folder with 10,000 small files
- SMB can fail mid-job and the app transparently switches remaining items to HTTP (and stays on HTTP).
- Restart the app mid-job and it resumes:
  - SMB items restart safely (orphan temp files cleaned up)
  - HTTP tus items resume from offset
- Move mode never deletes local data unless checksum verified.
- Duplicate detection warns on re-offload of identical file.
- Encrypted folder uploads with per-file encryption, restores and decrypts correctly.
- Catalog search finds files by name and path.
- Device ID consistent across app reinstalls (derived from Apple ID).

---

## 15. Recommended Default Settings (your environment)
- Backend preference: Auto
- SMB health probe: enabled
- HTTP fallback: enabled
- Concurrency: 2
- Checksum: SHA-256
- Temp files: enabled
- Destination: share that writes to SSD cache pool first


---

# Appendix A: Implementation Notes (MVP)

This appendix is opinionated and optimized for a long-lived, low-maintenance build.

## A1. Preferred Tech Decisions
- **Tauri v2 + Rust commands** for all heavy lifting (file walk, hashing, SMB copy, tus upload, restore).
- Frontend stays thin: job creation, queue visualization, logs, settings.
- Avoid a Node sidecar for MVP. It is faster to prototype for some teams, but it increases packaging complexity and runtime surface area. Rust commands are the better long-term foundation.

## A2. Recommended Client Module Breakdown

### `core::paths`
- Canonicalize and normalize paths.
- Template expansion for destination paths.
- Path safety helpers (reject traversal in relpaths, normalize separators).

### `core::manifest`
- Walk selected roots and build a manifest list.
- Apply exclusion globs.
- Capture metadata: size, mtime, relpath, original root.

### `core::hash`
- Streaming checksum calculator.
- Default SHA-256 (compatibility), optional BLAKE3 (speed).
- Expose APIs:
  - `hash_file(path) -> (alg, digest)`
  - `hash_stream(reader) -> digest`

### `core::queue`
- Persistent job state machine.
- Concurrency scheduler with backpressure.
- Retry policy, pause/resume, cancel.

### `transport::smb`
- Destination mount detection.
- Health probe (write, read, delete).
- Copy engine with:
  - temp file write
  - fsync optional
  - checksum verify
  - atomic rename
- Existing-file policy (skip, overwrite, version).

### `transport::tus_http`
- tus create and PATCH upload flow.
- Persist tus URL and last known offset in SQLite.
- Resume logic:
  - HEAD to get server offset
  - continue from offset
- Metadata encoding as tus headers.

### `restore`
- Restore planner (SMB or HTTP).
- Download with HTTP Range support.
- Decrypt pipeline for encrypted files.
- Search index for catalog (SQLite FTS5 or similar).

### `db`
- SQLite wrapper: migrations, queries, and transactions.
- Strict separation: job state vs catalog.

### `ui_events`
- Event bus between Rust and React.
- Emits progress and state transitions:
  - bytes_done, throughput, status, error.

## A3. State Machine for `job_items.status`
Allowed transitions (simplified):
- `pending -> copying | uploading`
- `copying -> verifying -> complete`
- `uploading -> verifying -> complete`
- `copying | uploading -> failed`
- `pending | copying | uploading | verifying -> paused`
- `paused -> copying | uploading`
- any non-terminal -> `canceled`

Notes:
- SMB uses `copying`, HTTP uses `uploading`.
- Verification always runs after transfer, unless item was skipped due to existing file exact match and policy allows skipping verification.

## A4. SQLite Practical Notes
SQLite is embedded and local. Treat it as a file, not a service.
- Location: app data directory
- Use migrations on startup
- Use WAL mode for better concurrency
- Write updates in transactions per item state change to survive crashes cleanly

## A5. Copy Engine Details (SMB)
- Use a fixed-size buffer per task (example: 8 MiB).
- Write to temp file in same directory so rename is atomic.
- Always close file handles before rename.
- For Move mode:
  - delete local only after destination checksum verified

Edge cases:
- Source file changes during copy:
  - detect via size/mtime change at end of read
  - mark failed with clear error
- Very long paths:
  - sanitize and optionally shorten, but preserve uniqueness

## A6. tus HTTP Details
Client responsibilities:
- Create upload with metadata and expected size.
- Stream bytes using PATCH.
- Persist upload URL and offsets.
- Resume:
  - on reconnect, HEAD the tus URL to get current offset
  - continue

Server responsibilities (via tusd hooks):
- Validate metadata (device_id, relpath, checksum headers)
- Enforce path safety
- Place completed files into final destination root
- Optional server checksum verification:
  - if enabled, compare server-computed digest to client-provided digest

## A7. Server Container Composition (Unraid)
Minimum viable setup:
- `tusd` for tus protocol handling
- Hook scripts mounted from `/config/hooks`
- A small helper binary or script to:
  - map metadata to destination paths
  - create directories
  - atomic move from staging to final

Recommended filesystem layout:
- `/data/offload/...` final
- `/data/.staging/<upload_id>.part` staging
- `/data/.offload_health/` health probes
- `/config/` tusd config, hooks, optional logs

## A8. Progress, Telemetry, and UI
Emit these from Rust to UI:
- `job_item_progress`: bytes_done, bytes_total, current_rate
- `job_item_state`: status transitions
- `job_error`: error string and context
- `backend_selected`: smb or http plus reason

Compute throughput:
- moving average over 3 to 10 seconds
- per item and global

## A9. Testing Strategy
- Unit tests:
  - template expansion
  - exclusion filtering
  - path safety
  - state machine transitions
- Integration tests:
  - SMB copy to local folder that simulates mount
  - tus upload to a local container in CI
- Failure injection:
  - kill transfer mid-copy
  - drop network during tus upload
  - corrupt temp file and ensure verification catches it


---

# Appendix B: Folder Encryption Feature

## B1. Design: Client-Side Per-File Encryption

When user enables encryption for a folder:
- The client encrypts **each file individually** before upload.
- Files are uploaded via the normal transfer pipeline (SMB or HTTP tus).
- The server only ever sees ciphertext.
- Partial restores are possible (download individual files).

This approach was chosen over single-archive encryption because:
- Partial restores work naturally
- Resumability is maintained per-file
- No temp archive disk space required on Mac

### Encryption algorithm
Use **Age** with passphrase mode:
- Clean, interoperable file format
- Well-audited, modern authenticated encryption
- Simple CLI for manual recovery if needed

### Filename privacy
User setting with two modes:
- **Preserve names** (default): Files keep original name with `.age` extension (e.g., `photo.jpg.age`). Easy to identify but reveals what's backed up.
- **Obfuscate names**: Files named by content hash or UUID. Fully private but only browsable through the app catalog.

## B2. Key Management

**Passphrase per folder**:
- User chooses which folders to encrypt when creating a job.
- User provides passphrase for encrypted folders.
- Passphrase stored in macOS Keychain, associated with the folder path pattern.
- Different folders can have different passphrases.

Keychain storage:
- Service: `com.turnstile.encryption`
- Account: folder path pattern or explicit label
- Password: the passphrase

## B3. Catalog and Restore Behavior

Additional catalog fields for encrypted items:
- `is_encrypted` BOOLEAN
- `encryption_scheme` TEXT (e.g., `age-passphrase`)
- `filename_obfuscated` BOOLEAN
- `original_filename` TEXT (only populated if obfuscated)

Restore flow:
1. User selects files/folders to restore.
2. If encrypted, prompt for passphrase (or retrieve from Keychain).
3. Download file (SMB or HTTP with Range support).
4. Verify encrypted file checksum.
5. Decrypt locally.
6. If filename was obfuscated, rename to original.
7. Place in chosen local destination.

## B4. Encryption Integration Points

### Job creation
- Toggle per folder: "Encrypt this folder"
- When enabled, prompt for passphrase (or use saved)
- Show indicator in queue for encrypted items

### Transfer pipeline
- Before SMB copy or HTTP upload, run file through Age encrypt
- Compute checksum of encrypted output (for verification)
- Upload the encrypted bytes
- Store encrypted checksum in catalog

### Move mode safety
- For encrypted Move, delete local only after:
  - Encrypted file uploaded and checksum verified
  - Decrypt test of downloaded file succeeds (optional extra safety)

## B5. UI Additions
- Per-folder encryption toggle in job creation
- Settings:
  - Manage saved passphrases in Keychain
  - Default filename mode (preserve vs obfuscate)
- Visual indicators:
  - Lock icon on encrypted items in catalog
  - "Encrypted" badge in job queue

## B6. Acceptance Criteria for Encryption
- Encrypt a folder with 50,000 files, each file encrypted individually.
- Upload via tus, resume after network drop.
- Restore individual files from encrypted folder.
- Obfuscated filename mode works and restores correctly.
- Move mode deletes originals only after encrypted file verified.
- Wrong passphrase fails gracefully with clear error.

## B7. Future Consideration: Archive Mode
For extremely large numbers of tiny files where per-file overhead is significant:
- Optionally allow archive-then-encrypt mode
- Creates single encrypted tar, uploads as one file
- Tradeoff: no partial restore, but faster for small-file-heavy folders
- Not in initial implementation.

