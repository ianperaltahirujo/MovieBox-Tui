use serde::{Deserialize, Serialize};

/// A single "Continue Watching" record: how far into a specific
/// movie/episode the user got, keyed by `resource_id` since that's the
/// granular id a movie or a single TV episode's stream is fetched under.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchEntry {
    pub subject_id: String,
    pub resource_id: String,
    pub title: String,
    pub season: Option<usize>,
    pub episode: Option<usize>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub updated_at: u64,
}

impl WatchEntry {
    pub fn remaining_secs(&self) -> f64 {
        (self.duration_secs - self.position_secs).max(0.0)
    }

    pub fn fraction_watched(&self) -> f64 {
        if self.duration_secs <= 0.0 {
            0.0
        } else {
            (self.position_secs / self.duration_secs).clamp(0.0, 1.0)
        }
    }
}

const MIN_RESUME_SECS: f64 = 20.0;
const FINISHED_FRACTION: f64 = 0.95;
const MAX_ENTRIES: usize = 25;

fn store_path() -> Option<std::path::PathBuf> {
    dirs::data_local_dir().map(|d| d.join("moviebox-tui").join("watch_progress.json"))
}

pub fn load() -> Vec<WatchEntry> {
    let Some(path) = store_path() else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save(entries: &[WatchEntry]) {
    let Some(path) = store_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec_pretty(entries) {
        let _ = std::fs::write(&path, json);
    }
}

/// Applies a new position reading for `entry.resource_id`, then persists the
/// whole list. Titles that are basically finished are dropped from
/// "Continue Watching" rather than kept around at 99%.
pub fn upsert(entries: &mut Vec<WatchEntry>, mut entry: WatchEntry) {
    entries.retain(|e| e.resource_id != entry.resource_id);

    let finished = entry.duration_secs > 0.0
        && entry.position_secs / entry.duration_secs >= FINISHED_FRACTION;

    if !finished && entry.position_secs >= MIN_RESUME_SECS {
        entry.updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        entries.push(entry);
    }

    entries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    entries.truncate(MAX_ENTRIES);
    save(entries);
}
