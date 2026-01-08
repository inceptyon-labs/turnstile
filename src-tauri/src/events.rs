//! Tauri event emitter for UI updates.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::Emitter;

/// Event types emitted to the frontend
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    JobItemProgress {
        job_id: String,
        item_id: String,
        source_path: String,
        dest_path: String,
        bytes_transferred: u64,
        total_bytes: u64,
        throughput_bps: f64,
    },
    JobItemStateChange {
        job_id: String,
        item_id: String,
        old_state: String,
        new_state: String,
    },
    JobStateChange {
        job_id: String,
        old_status: String,
        new_status: String,
    },
    JobError {
        job_id: String,
        item_id: Option<String>,
        error: String,
    },
    /// Emitted when entering finalizing state (SMB close flush)
    /// UI can show a reverse progress bar based on estimated_duration_ms
    JobItemFinalizing {
        job_id: String,
        item_id: String,
        /// Estimated time for close/flush operation in milliseconds
        /// Based on file size and observed SMB throughput (~30MB/s typical)
        estimated_duration_ms: u64,
        /// File size being finalized
        file_size: u64,
    },
}

/// Throughput calculator using moving average
pub struct ThroughputCalculator {
    samples: VecDeque<(Instant, u64)>,
    window_secs: f64,
}

impl ThroughputCalculator {
    pub fn new(window_secs: f64) -> Self {
        Self {
            samples: VecDeque::new(),
            window_secs,
        }
    }

    /// Add a sample and calculate current throughput
    pub fn add_sample(&mut self, bytes_transferred: u64) -> f64 {
        let now = Instant::now();
        self.samples.push_back((now, bytes_transferred));

        // Remove samples outside the window
        let cutoff = now - std::time::Duration::from_secs_f64(self.window_secs);
        while let Some((time, _)) = self.samples.front() {
            if *time < cutoff {
                self.samples.pop_front();
            } else {
                break;
            }
        }

        // Calculate throughput
        if self.samples.len() < 2 {
            return 0.0;
        }

        let (first_time, first_bytes) = self.samples.front().unwrap();
        let (last_time, last_bytes) = self.samples.back().unwrap();

        let duration = last_time.duration_since(*first_time).as_secs_f64();
        if duration > 0.0 {
            (last_bytes - first_bytes) as f64 / duration
        } else {
            0.0
        }
    }

    /// Reset the calculator
    pub fn reset(&mut self) {
        self.samples.clear();
    }
}

/// Event emitter wrapper
#[derive(Clone)]
pub struct EventEmitter {
    app_handle: Option<tauri::AppHandle>,
    throughput_calculators: Arc<Mutex<std::collections::HashMap<String, ThroughputCalculator>>>,
}

impl EventEmitter {
    pub fn new(app_handle: Option<tauri::AppHandle>) -> Self {
        Self {
            app_handle,
            throughput_calculators: Arc::new(Mutex::new(std::collections::HashMap::new())),
        }
    }

    /// Emit an event to the frontend
    pub fn emit(&self, event: AppEvent) {
        if let Some(ref handle) = self.app_handle {
            let _ = handle.emit("app_event", &event);
        }
        tracing::debug!("Event: {:?}", event);
    }

    /// Emit progress with throughput calculation
    pub fn emit_progress(
        &self,
        job_id: &str,
        item_id: &str,
        source_path: &str,
        dest_path: &str,
        bytes_transferred: u64,
        total_bytes: u64,
    ) {
        let throughput = {
            let mut calculators = self.throughput_calculators.lock().unwrap();
            let calc = calculators
                .entry(item_id.to_string())
                .or_insert_with(|| ThroughputCalculator::new(5.0));
            calc.add_sample(bytes_transferred)
        };

        self.emit(AppEvent::JobItemProgress {
            job_id: job_id.to_string(),
            item_id: item_id.to_string(),
            source_path: source_path.to_string(),
            dest_path: dest_path.to_string(),
            bytes_transferred,
            total_bytes,
            throughput_bps: throughput,
        });
    }

    /// Clear throughput calculator for an item
    pub fn clear_throughput(&self, item_id: &str) {
        let mut calculators = self.throughput_calculators.lock().unwrap();
        calculators.remove(item_id);
    }
}

/// Format bytes per second as human-readable string
pub fn format_throughput(bps: f64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    if bps >= GB {
        format!("{:.2} GB/s", bps / GB)
    } else if bps >= MB {
        format!("{:.2} MB/s", bps / MB)
    } else if bps >= KB {
        format!("{:.2} KB/s", bps / KB)
    } else {
        format!("{:.0} B/s", bps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_throughput() {
        assert_eq!(format_throughput(500.0), "500 B/s");
        assert_eq!(format_throughput(1024.0), "1.00 KB/s");
        assert_eq!(format_throughput(1024.0 * 1024.0), "1.00 MB/s");
        assert_eq!(format_throughput(50.0 * 1024.0 * 1024.0), "50.00 MB/s");
    }

    #[test]
    fn test_throughput_calculator() {
        let mut calc = ThroughputCalculator::new(5.0);

        // First sample - no throughput yet
        assert_eq!(calc.add_sample(0), 0.0);

        // More samples would be needed with actual time passing
        // to get meaningful throughput values
    }
}
