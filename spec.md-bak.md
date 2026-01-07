# Turnstile Feature Specification

- **Branch**: `main`
- **Created**: 2026-01-06
- **Status**: Draft
- **Spec Reference**: turnstile-spec-v0.5.md

## Summary

Personal macOS app to offload files from Mac to Unraid storage over flaky LAN. Supports SMB fast-path with HTTP tus fallback, client-side per-file encryption, and catalog-based restore with search.

---

## User Stories

### US1: Basic File Offload (P1 - MVP Core)

**As a** Mac user with files to archive,
**I want to** drag files/folders into Turnstile and have them copied to my Unraid server,
**So that** I can free up local storage while keeping files accessible.

**Priority Justification**: Core functionality. Everything else depends on this working reliably.

**Independently Testable**: Yes. Can validate file transfer without encryption, restore, or Finder integration.

#### Acceptance Scenarios

**Scenario: Successful offload via SMB**
```
Given the SMB share is mounted at /Volumes/Offload
And the share passes the health probe
When I drag a 500MB file into Turnstile
Then the file is copied to the destination with temp file pattern
And the checksum is verified after copy
And the file is atomically renamed to final name
And the catalog records the offload with checksum
And progress shows bytes transferred and throughput
```

**Scenario: Fallback to HTTP when SMB unavailable**
```
Given the SMB share is not mounted
When I drag a file into Turnstile
Then the app detects SMB unavailable
And uploads via HTTP tus protocol
And the catalog records backend_used as "http"
```

**Scenario: Resume after network interruption**
```
Given an HTTP upload is in progress
When the network drops mid-transfer
And the network recovers
Then the upload resumes from the last offset
And the final file is complete and verified
```

**Edge Cases**:
- Source file changes during transfer (size/mtime) → mark failed with clear error
- Destination out of space → fail with diagnostic, don't corrupt partial file
- Very long filenames → sanitize while preserving uniqueness

---

### US2: Move Mode with Safe Deletion (P1 - MVP Core)

**As a** user offloading large files,
**I want to** move files (not just copy) to free up local space,
**So that** I don't have to manually delete after verifying the transfer.

**Priority Justification**: Critical for the primary use case of freeing Mac storage.

**Independently Testable**: Yes. Extends US1 with deletion logic.

#### Acceptance Scenarios

**Scenario: Move with successful verification**
```
Given I select "Move" mode (not the default)
When I offload a file
And the remote checksum matches the local checksum
Then the local file is deleted
And the catalog shows the file as offloaded
```

**Scenario: Move with verification failure**
```
Given I select "Move" mode
When I offload a file
And the remote checksum does NOT match
Then the local file is NOT deleted
And the job item is marked as failed
And a clear error explains the checksum mismatch
```

**Scenario: Copy is the default**
```
Given I create a new job without changing settings
Then the mode defaults to "Copy"
And local files are preserved after offload
```

**Edge Cases**:
- Permission denied when deleting → fail clearly, file remains
- File locked by another process → retry or fail, never delete unverified

---

### US3: Duplicate Detection (P1 - MVP Core)

**As a** user who may accidentally offload the same files twice,
**I want to** be warned before re-uploading duplicates,
**So that** I don't waste storage or bandwidth.

**Priority Justification**: Prevents common user error, saves resources.

**Independently Testable**: Yes. Requires catalog lookup before job creation.

#### Acceptance Scenarios

**Scenario: Exact duplicate detected**
```
Given I previously offloaded /Users/me/Photos/vacation.jpg
And the catalog has its path and checksum
When I try to offload the same file again
Then a warning shows "This file was already offloaded on [date]"
And I can choose: Skip, Re-upload, or Abort
```

**Scenario: Same path, different content**
```
Given I previously offloaded /Users/me/doc.txt with checksum ABC
When I try to offload /Users/me/doc.txt with checksum XYZ
Then no duplicate warning appears
And the file uploads normally (it's a new version)
```

---

### US4: Restore Files from Catalog (P2)

**As a** user who offloaded files previously,
**I want to** browse and restore files from my catalog,
**So that** I can retrieve archived files when needed.

**Priority Justification**: Completes the archive/restore cycle.

**Independently Testable**: Yes. Requires catalog populated by US1.

#### Acceptance Scenarios

**Scenario: Browse and restore via SMB**
```
Given I have offloaded files in my catalog
And the SMB share is mounted
When I browse the catalog by folder structure
And select files to restore
And choose a local destination
Then the files are copied back to my Mac
And checksums are verified on restore
```

**Scenario: Search and restore**
```
Given my catalog contains thousands of files
When I search for "vacation"
Then files matching "vacation" in name or path appear
And I can select and restore them
```

**Scenario: Restore with missing remote file**
```
Given a file exists in catalog but was deleted from Unraid
When I attempt to restore it
Then a clear error shows "File not found on server"
And the catalog entry is marked as stale (optionally)
```

**Edge Cases**:
- HTTP restore when SMB unavailable → use Range requests
- Large file restore with interruption → restart from beginning (MVP)

---

### US5: Per-File Encryption (P2)

**As a** user with sensitive files,
**I want to** encrypt specific folders before upload,
**So that** my data is protected even if someone accesses my Unraid server.

**Priority Justification**: Security for sensitive data. Server never sees plaintext.

**Independently Testable**: Yes. Encryption can be tested independently of transfer backend.

#### Acceptance Scenarios

**Scenario: Encrypt folder with passphrase**
```
Given I create a job with a folder
When I toggle "Encrypt this folder"
And enter a passphrase
Then each file is encrypted with Age before upload
And the encrypted file is uploaded (not plaintext)
And the catalog marks is_encrypted = true
```

**Scenario: Restore encrypted file**
```
Given I have encrypted files in my catalog
When I select them for restore
Then the app prompts for passphrase (or retrieves from Keychain)
And downloads the encrypted file
And decrypts locally
And places the plaintext file at destination
```

**Scenario: Wrong passphrase**
```
Given I attempt to restore an encrypted file
When I enter the wrong passphrase
Then decryption fails with "Incorrect passphrase" error
And no partial/corrupted file is written
```

**Scenario: Filename obfuscation (optional)**
```
Given I enable "Obfuscate filenames" in settings
When I encrypt and offload a file
Then the remote filename is a hash/UUID
And the original filename is stored in catalog only
```

---

### US6: Finder Integration (P3)

**As a** Mac user,
**I want to** right-click files in Finder and choose "Offload with Turnstile",
**So that** I don't have to switch apps to offload.

**Priority Justification**: Improved UX for power users.

**Independently Testable**: Yes. Finder extension launches app with selected files.

#### Acceptance Scenarios

**Scenario: Right-click offload**
```
Given Turnstile is installed with Finder extension enabled
When I right-click a file or folder in Finder
Then I see "Offload with Turnstile" in the context menu
When I click it
Then Turnstile opens with those files queued for offload
```

**Scenario: Menu bar mode**
```
Given I enable "Menu bar mode" in settings
Then Turnstile appears in the menu bar
And I can drag files to the menu bar icon to offload
And the full window is accessible via menu
```

---

## Functional Requirements

### FR-001: Transfer Engine
- SMB copy with temp file + atomic rename
- HTTP tus upload with resume from offset
- SHA-256 checksum verification (mandatory for Move, default for Copy)
- Automatic backend selection with health probe
- Stick with HTTP once fallen back (per job)

### FR-002: Job Queue
- Persistent job state in SQLite
- Concurrency: 2 parallel files (configurable)
- Pause/resume/cancel support
- Survives app restart

### FR-003: Catalog
- SQLite database with FTS5 for search
- Stores: path, checksum, size, mtime, offload date, backend used
- Device ID derived from Apple ID hash
- Encryption metadata when applicable

### FR-004: Encryption
- Age encryption with passphrase mode
- Per-folder opt-in
- Passphrase stored in macOS Keychain
- Filename obfuscation optional

### FR-005: Server (tus endpoint)
- Docker container on Unraid
- tusd with hooks for file placement
- Path safety validation
- LAN-only binding

---

## Entity Data Model

### jobs
| Field | Type | Description |
|-------|------|-------------|
| job_id | TEXT PK | UUID |
| created_at | INTEGER | Unix timestamp |
| mode | TEXT | copy \| move |
| backend_pref | TEXT | auto \| smb \| http |
| status | TEXT | active \| paused \| complete \| failed \| canceled |
| dest_template | TEXT | Destination path template |
| stats_json | TEXT | Aggregate stats |

### job_items
| Field | Type | Description |
|-------|------|-------------|
| item_id | TEXT PK | UUID |
| job_id | TEXT FK | Parent job |
| source_path | TEXT | Original path |
| dest_path | TEXT | Remote path |
| size_bytes | INTEGER | File size |
| checksum | TEXT | SHA-256 hash |
| status | TEXT | pending \| copying \| uploading \| verifying \| complete \| failed |
| is_encrypted | BOOLEAN | Encrypted flag |

### catalog_files
| Field | Type | Description |
|-------|------|-------------|
| file_id | TEXT PK | UUID |
| source_path | TEXT | Original path |
| dest_path | TEXT | Remote path |
| checksum | TEXT | SHA-256 hash |
| offloaded_at | INTEGER | Unix timestamp |
| is_encrypted | BOOLEAN | Encrypted flag |
| original_filename | TEXT | If obfuscated |

---

## Success Criteria

- **Reliability**: Zero data loss in Move mode. Checksums verified before deletion.
- **Resumability**: HTTP uploads survive network drops. SMB restarts cleanly.
- **Performance**: Saturate Wi-Fi bandwidth (~50-80 MB/s typical) for large files.
- **Usability**: Aggregate progress visible. Errors clear and actionable.
- **Security**: Server never sees plaintext for encrypted files.
