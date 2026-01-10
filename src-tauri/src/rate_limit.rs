//! MEDIUM-005: Rate limiting for Tauri commands
//!
//! Prevents brute-force attacks and abuse of sensitive commands.

use governor::{
    clock::DefaultClock,
    state::{InMemoryState, NotKeyed},
    Quota, RateLimiter as GovernorRateLimiter,
};
use std::num::NonZeroU32;
use std::sync::Arc;

/// Rate limiter configuration for different command types
pub struct RateLimitConfig {
    /// Sensitive operations (encryption, passphrase management)
    /// Limit: 10 requests per second
    pub sensitive_ops: Arc<GovernorRateLimiter<NotKeyed, InMemoryState, DefaultClock>>,

    /// Database operations (catalog search, etc.)
    /// Limit: 100 requests per second
    pub db_ops: Arc<GovernorRateLimiter<NotKeyed, InMemoryState, DefaultClock>>,

    /// Storage operations (SMB, file operations)
    /// Limit: 50 requests per second
    pub storage_ops: Arc<GovernorRateLimiter<NotKeyed, InMemoryState, DefaultClock>>,
}

impl RateLimitConfig {
    pub fn new() -> Self {
        Self {
            sensitive_ops: Arc::new(GovernorRateLimiter::direct(
                Quota::per_second(NonZeroU32::new(10).unwrap()),
            )),
            db_ops: Arc::new(GovernorRateLimiter::direct(
                Quota::per_second(NonZeroU32::new(100).unwrap()),
            )),
            storage_ops: Arc::new(GovernorRateLimiter::direct(
                Quota::per_second(NonZeroU32::new(50).unwrap()),
            )),
        }
    }

    /// Check if a sensitive operation is allowed
    pub fn check_sensitive(&self) -> Result<(), String> {
        self.sensitive_ops
            .check()
            .map_err(|_| "Rate limit exceeded for sensitive operations. Please wait.".to_string())
    }

    /// Check if a database operation is allowed
    pub fn check_db(&self) -> Result<(), String> {
        self.db_ops
            .check()
            .map_err(|_| "Rate limit exceeded for database operations. Please wait.".to_string())
    }

    /// Check if a storage operation is allowed
    pub fn check_storage(&self) -> Result<(), String> {
        self.storage_ops
            .check()
            .map_err(|_| "Rate limit exceeded for storage operations. Please wait.".to_string())
    }
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rate_limiter_creation() {
        let config = RateLimitConfig::new();
        // Should pass initial checks
        assert!(config.check_sensitive().is_ok());
        assert!(config.check_db().is_ok());
        assert!(config.check_storage().is_ok());
    }

    #[test]
    fn test_rate_limit_exceeded() {
        let config = RateLimitConfig::new();

        // Exhaust the sensitive ops limit (10 per second)
        for _ in 0..10 {
            let _ = config.check_sensitive();
        }

        // The next one should fail
        assert!(config.check_sensitive().is_err());
    }
}
