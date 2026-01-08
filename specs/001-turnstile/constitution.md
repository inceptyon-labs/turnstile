# Turnstile Constitution

## Core Principles

### Reliability Over Speed
Data integrity is paramount. The app must never lose or corrupt user data. A slower, verified transfer is always preferable to a fast, unverified one. Move mode never deletes local files unless the remote copy is checksum-verified.

### Graceful Degradation
Network instability is expected, not exceptional. When SMB fails, fall back to HTTP. When connections drop, resume seamlessly. The app should work well on flaky Wi-Fi, not just ideal conditions.

### User Control
Copy is the default, Move is explicit. Encryption is opt-in per folder. The user decides what to offload, where, and how. No silent decisions about their data.

### Simplicity Over Features
Build the minimum viable path first. Avoid over-engineering, premature abstractions, and speculative features. Each addition must earn its complexity.

### Personal Tool, Nolan Soul
This is a personal app, not a product. The Nolan-themed UI (Tenet, Inception, Interstellar references) is intentional and welcome. Clarity comes first, but theme adds personality.

## Technical Mandates

### Checksum Everything
SHA-256 verification is mandatory for Move operations. Copy operations verify by default. The catalog stores checksums for every offloaded file.

### Catalog as Truth
The local SQLite catalog is the source of truth for what was offloaded. If files are deleted directly on Unraid, the catalog retains entries. Restore fails gracefully with clear messaging.

### No Secrets in Transit
Client-side encryption means the server only sees ciphertext. Passphrases never leave the Mac. Age encryption provides interoperable, auditable security.

### LAN-Only (MVP)
No internet exposure. The tus server binds only to LAN. Security assumes a trusted local network.

## Development Standards

### Tauri + Rust Core
Heavy lifting (file walking, hashing, transfers, encryption) happens in Rust. The frontend stays thin: job creation, queue visualization, settings.

### Test Failure Modes
Integration tests must cover: mid-transfer disconnection, orphan cleanup, resume after app crash, wrong passphrase handling, and duplicate detection.

### Atomic Operations
Use temp files with atomic rename. Never leave partial files in final destinations. Clean up orphaned temp files on retry.

## Governance

- **Version**: 1.0
- **Created**: 2026-01-06
- **Spec Reference**: turnstile-spec-v0.5.md
