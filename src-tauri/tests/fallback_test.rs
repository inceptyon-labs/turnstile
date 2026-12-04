//! Integration tests for backend fallback logic, against the real `BackendSelector`.
//!
//! - SMB is used when its mount passes the health probe
//! - An unavailable mount makes the copy fall back to HTTP
//! - Fallback is sticky for the rest of the job, and a new job resets it
//! - Turning SMB preference off selects HTTP

use std::fs;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use turnstile_lib::core::hash::{hash_file, HashAlgorithm};
use turnstile_lib::transport::selector::{BackendConfig, BackendSelector, CopyResult};
use turnstile_lib::transport::{Backend, TransferHooks, TransportError};

fn selector(mount: &str, prefer_smb: bool) -> BackendSelector {
    BackendSelector::new(BackendConfig {
        smb_mount_path: mount.to_string(),
        tus_endpoint: "http://localhost:1080/files/".to_string(),
        prefer_smb,
    })
}

/// Hooks with no progress or finalize callbacks
type NoCallbacks = TransferHooks<fn(u64), fn(u64, u64)>;

fn no_hooks() -> NoCallbacks {
    TransferHooks { on_progress: None, on_finalize: None, cancel: None }
}

#[tokio::test]
async fn test_available_mount_selects_smb() {
    let mount = TempDir::new().unwrap();
    let selector = selector(mount.path().to_str().unwrap(), true);
    assert_eq!(selector.select().await, Backend::Smb);
}

#[tokio::test]
async fn test_missing_mount_selects_http() {
    let selector = selector("/nonexistent/turnstile-mount", true);
    assert_eq!(selector.select().await, Backend::Http);
}

#[tokio::test]
async fn test_smb_not_preferred_selects_http() {
    let mount = TempDir::new().unwrap();
    let selector = selector(mount.path().to_str().unwrap(), false);
    assert_eq!(selector.select().await, Backend::Http);
}

#[tokio::test]
async fn test_copy_to_unavailable_mount_falls_back_and_sticks() {
    let src = TempDir::new().unwrap();
    let source = src.path().join("photo.jpg");
    fs::write(&source, b"photo bytes").unwrap();

    let selector = selector("/nonexistent/turnstile-mount", true);
    let result = selector
        .try_smb_copy(&source, "/nonexistent/turnstile-mount/photo.jpg", "unused", HashAlgorithm::Sha256, no_hooks())
        .await
        .unwrap();

    assert!(matches!(result, CopyResult::NeedsFallback));
    assert!(selector.is_smb_failed());
}

#[tokio::test]
async fn test_fallback_persists_until_new_job() {
    let mount = TempDir::new().unwrap();
    let src = TempDir::new().unwrap();
    let source = src.path().join("notes.txt");
    fs::write(&source, b"notes").unwrap();
    let checksum = hash_file(&source, HashAlgorithm::Sha256).unwrap().digest;
    let dest = mount.path().join("notes.txt");

    let selector = selector(mount.path().to_str().unwrap(), true);
    selector.mark_smb_failed();

    // The mount is healthy, but the job already failed over: stay on HTTP
    assert_eq!(selector.select().await, Backend::Http);
    let result = selector
        .try_smb_copy(&source, &dest, &checksum, HashAlgorithm::Sha256, no_hooks())
        .await
        .unwrap();
    assert!(matches!(result, CopyResult::NeedsFallback));
    assert!(!dest.exists());

    // A new job tries SMB again
    selector.reset_failure_state();
    assert_eq!(selector.select().await, Backend::Smb);
    let result = selector
        .try_smb_copy(&source, &dest, &checksum, HashAlgorithm::Sha256, no_hooks())
        .await
        .unwrap();
    assert!(matches!(result, CopyResult::Success(Backend::Smb, _)));
    assert_eq!(fs::read(&dest).unwrap(), b"notes");
}

#[tokio::test]
async fn test_canceled_copy_errors_without_falling_back() {
    let mount = TempDir::new().unwrap();
    let selector = selector(mount.path().to_str().unwrap(), true);
    let token = CancellationToken::new();
    token.cancel();

    let hooks: NoCallbacks = TransferHooks { on_progress: None, on_finalize: None, cancel: Some(token) };
    let result = selector
        .try_smb_copy("/tmp/whatever", mount.path().join("x"), "unused", HashAlgorithm::Sha256, hooks)
        .await;

    assert!(matches!(result, Err(TransportError::Canceled)));
    assert!(!selector.is_smb_failed());
}
