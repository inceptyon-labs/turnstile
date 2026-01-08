//! T801/T802: Event logging commands for log viewer UI.

use crate::db::queries::EventEntry;
use crate::AppState;
use serde::{Deserialize, Serialize};
use tauri::State;

/// Request for getting events with optional filters
#[derive(Debug, Deserialize)]
pub struct GetEventsRequest {
    pub level: Option<String>,
    pub category: Option<String>,
    pub limit: Option<u32>,
}

/// Response wrapper for events
#[derive(Debug, Serialize)]
pub struct EventsResponse {
    pub events: Vec<EventEntry>,
    pub total: usize,
}

/// Get recent events with optional filtering
#[tauri::command]
pub async fn get_events(
    state: State<'_, AppState>,
    request: GetEventsRequest,
) -> Result<EventsResponse, String> {
    let limit = request.limit.unwrap_or(100).min(1000);

    let events = state
        .db
        .get_events(
            request.level.as_deref(),
            request.category.as_deref(),
            limit,
        )
        .map_err(|e| e.to_string())?;

    let total = events.len();
    Ok(EventsResponse { events, total })
}

/// Log an event from the frontend
#[tauri::command]
pub async fn log_event(
    state: State<'_, AppState>,
    level: String,
    category: String,
    message: String,
    job_id: Option<String>,
    item_id: Option<String>,
) -> Result<(), String> {
    // Validate level
    let valid_levels = ["error", "warn", "info", "debug"];
    if !valid_levels.contains(&level.as_str()) {
        return Err(format!("Invalid log level: {}. Must be one of: {:?}", level, valid_levels));
    }

    // Sanitize message length
    let message = if message.len() > 4096 {
        format!("{}...[truncated]", &message[..4096])
    } else {
        message
    };

    state
        .db
        .log_event(
            &level,
            &category,
            &message,
            job_id.as_deref(),
            item_id.as_deref(),
        )
        .map_err(|e| e.to_string())
}

/// Clear old events (older than specified days)
#[tauri::command]
pub async fn clear_old_events(
    state: State<'_, AppState>,
    days_old: Option<u32>,
) -> Result<u64, String> {
    let days = days_old.unwrap_or(30);
    if days == 0 {
        return Err("days_old must be greater than 0".to_string());
    }

    state
        .db
        .clear_old_events(days)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_levels() {
        let valid = ["error", "warn", "info", "debug"];
        for level in valid {
            assert!(valid.contains(&level));
        }
    }
}
