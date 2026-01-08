# Turnstile

A macOS desktop app for offloading files from Mac to Unraid storage over flaky LAN. Uses SMB as the fast path with HTTP tus protocol fallback, client-side Age encryption, and a SQLite catalog for browsing/restoring files.

## Features

- **Dual transport**: SMB for speed, HTTP tus for reliability
- **Resumable uploads**: Survives network interruptions
- **Client-side encryption**: Age encryption with macOS Keychain integration
- **File catalog**: Browse and restore offloaded files with FTS5 search
- **Atomic operations**: Temp files with verification before commit
- **Duplicate detection**: Warns on path+checksum matches

## Tech Stack

- **Framework**: Tauri v2
- **Backend**: Rust
- **Frontend**: React + TypeScript + Vite
- **Database**: SQLite (WAL mode) with FTS5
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

## Unraid Setup

Turnstile requires two services on your Unraid server:

### 1. SMB Share (Fast Path)

Create a share on Unraid for offloaded files:

1. Go to Unraid web UI → Shares → Add Share
2. Name it (e.g., `Offload`)
3. Set appropriate permissions

Mount on your Mac:
- Finder → Go → Connect to Server (⌘K)
- Enter: `smb://unraid.local/Offload`
- The share mounts to `/Volumes/Offload`

### 2. tusd Server (HTTP Fallback)

The tus server provides resumable uploads when SMB fails.

#### Docker CLI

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

#### Unraid Docker UI

1. Go to Docker → Add Container
2. Configure:
   - **Name**: `tusd`
   - **Repository**: `tusproject/tusd:latest`
   - **Port**: `1080` → `1080`
   - **Path**: `/mnt/user/Offload` → `/data`
   - **Post Arguments**: `-upload-dir=/data -behind-proxy`

#### Docker Compose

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

### Verify tusd is Running

```bash
curl http://unraid.local:1080/files/
# Should return HTTP 405 (Method Not Allowed) - this is expected
```

## App Configuration

After launching Turnstile, go to **Settings** and configure:

| Setting | Value |
|---------|-------|
| SMB Mount Path | `/Volumes/Offload` |
| HTTP Endpoint | `http://unraid.local:1080/files` |
| Default Mode | Copy (recommended) or Move |
| Concurrent Transfers | 2-4 depending on network |

## Usage

### Offloading Files ("Invert")

1. Drag files/folders onto the drop zone
2. Choose mode (Copy/Move) and encryption options
3. Click "Start Inversion"
4. Monitor progress in the queue

### Restoring Files ("Revert")

1. Go to Catalog
2. Search for files by name or path
3. Select files to restore
4. Click "Revert Selected"

## Architecture

```
src-tauri/src/
├── commands/      # Tauri commands (IPC boundary)
├── core/
│   ├── paths.rs   # Path normalization, templates
│   ├── manifest.rs# Directory walking, exclusions
│   ├── hash.rs    # SHA-256/BLAKE3 checksums
│   └── queue.rs   # Job state machine
├── transport/
│   ├── smb.rs     # SMB copy engine
│   └── tus.rs     # HTTP tus client
├── crypto/
│   └── age.rs     # Age encryption, Keychain
├── restore/       # Restore operations
├── db/            # SQLite, migrations
└── events.rs      # Frontend event emitter
```

## Nolan Theme

The UI uses Tenet/Inception/Interstellar terminology:
- **Invert** = Offload files to server
- **Revert** = Restore files from server
- **Turnstile Queue** = Job queue

Plain language is shown alongside themed terms for clarity.

## License

MIT
