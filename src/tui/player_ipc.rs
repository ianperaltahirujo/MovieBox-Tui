//! Polls the running VLC/mpv process for its current playback position so
//! it can be saved as "Continue Watching" progress.
//!
//! VLC is controlled over its built-in HTTP interface (`--extraintf=http`),
//! which returns clean JSON (`time`/`length`/`state`) and needs no
//! platform-specific transport. mpv is controlled over its JSON IPC socket
//! (`--input-ipc-server=`), which is a named pipe on Windows and a Unix
//! domain socket elsewhere.

use crate::tui::action::Action;
use crate::tui::watch_progress::WatchEntry;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::UnboundedSender;

const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
const CONNECT_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(400);
const CONNECT_MAX_ATTEMPTS: u32 = 15;

/// Identifies which title/episode a tracking session's readings belong to.
#[derive(Debug, Clone)]
pub struct ResumeTarget {
    pub subject_id: String,
    pub resource_id: String,
    pub title: String,
    pub season: Option<usize>,
    pub episode: Option<usize>,
}

/// A per-launch named pipe (Windows) / unix socket (elsewhere) path used to
/// poll mpv's `time-pos`/`duration` over its JSON IPC endpoint.
pub fn mpv_ipc_path(pid: u32) -> String {
    if cfg!(windows) {
        format!(r"\\.\pipe\moviebox-tui-mpv-{}", pid)
    } else {
        std::env::temp_dir()
            .join(format!("moviebox-tui-mpv-{}.sock", pid))
            .to_string_lossy()
            .into_owned()
    }
}

/// A per-launch loopback HTTP port + random password used to poll VLC's
/// built-in web interface.
pub fn vlc_http_endpoint(pid: u32) -> (u16, String) {
    use rand::RngExt;
    let port = 9000 + (pid % 500) as u16;
    let mut rng = rand::rng();
    let password = (0..12).map(|_| format!("{:x}", rng.random_range(0..16))).collect();
    (port, password)
}

fn build_entry(target: &ResumeTarget, position_secs: f64, duration_secs: f64) -> WatchEntry {
    WatchEntry {
        subject_id: target.subject_id.clone(),
        resource_id: target.resource_id.clone(),
        title: target.title.clone(),
        season: target.season,
        episode: target.episode,
        position_secs,
        duration_secs,
        updated_at: 0, // filled in by watch_progress::upsert
    }
}

/// Polls VLC's HTTP interface at `http://127.0.0.1:{port}/requests/status.json`
/// every few seconds until playback stops or the connection is lost.
pub async fn track_vlc(
    port: u16,
    password: String,
    target: ResumeTarget,
    sender: UnboundedSender<Action>,
) {
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{}/requests/status.json", port);

    loop {
        tokio::time::sleep(POLL_INTERVAL).await;

        let Ok(resp) = client.get(&url).basic_auth("", Some(&password)).send().await else {
            continue;
        };
        let Ok(json) = resp.json::<serde_json::Value>().await else {
            continue;
        };

        let state = json.get("state").and_then(|s| s.as_str()).unwrap_or("");
        if state == "stopped" {
            break;
        }

        let position_secs = json.get("time").and_then(|t| t.as_f64());
        let duration_secs = json.get("length").and_then(|l| l.as_f64());

        if let (Some(position_secs), Some(duration_secs)) = (position_secs, duration_secs)
            && duration_secs > 0.0
        {
            sender
                .send(Action::UpdateWatchProgress(build_entry(
                    &target,
                    position_secs,
                    duration_secs,
                )))
                .ok();
        }
    }
}

/// Connects to mpv's JSON IPC endpoint (retrying briefly while mpv starts
/// up and creates it) and polls `time-pos`/`duration` every few seconds.
pub async fn track_mpv(ipc_path: String, target: ResumeTarget, sender: UnboundedSender<Action>) {
    #[cfg(windows)]
    {
        track_mpv_windows(ipc_path, target, sender).await;
    }
    #[cfg(unix)]
    {
        track_mpv_unix(ipc_path, target, sender).await;
    }
}

#[cfg(windows)]
async fn track_mpv_windows(
    ipc_path: String,
    target: ResumeTarget,
    sender: UnboundedSender<Action>,
) {
    use tokio::net::windows::named_pipe::ClientOptions;

    let mut stream = None;
    for _ in 0..CONNECT_MAX_ATTEMPTS {
        match ClientOptions::new().open(&ipc_path) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => tokio::time::sleep(CONNECT_RETRY_DELAY).await,
        }
    }
    let Some(stream) = stream else { return };
    run_mpv_ipc_loop(stream, target, sender).await;
}

#[cfg(unix)]
async fn track_mpv_unix(ipc_path: String, target: ResumeTarget, sender: UnboundedSender<Action>) {
    use tokio::net::UnixStream;

    let mut stream = None;
    for _ in 0..CONNECT_MAX_ATTEMPTS {
        match UnixStream::connect(&ipc_path).await {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => tokio::time::sleep(CONNECT_RETRY_DELAY).await,
        }
    }
    let Some(stream) = stream else { return };
    run_mpv_ipc_loop(stream, target, sender).await;
}

async fn run_mpv_ipc_loop<S>(stream: S, target: ResumeTarget, sender: UnboundedSender<Action>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut lines = BufReader::new(read_half).lines();

    loop {
        tokio::time::sleep(POLL_INTERVAL).await;

        if write_half
            .write_all(b"{\"command\": [\"get_property\", \"time-pos\"]}\n")
            .await
            .is_err()
        {
            break;
        }
        if write_half
            .write_all(b"{\"command\": [\"get_property\", \"duration\"]}\n")
            .await
            .is_err()
        {
            break;
        }

        let mut position_secs = None;
        let mut duration_secs = None;

        // mpv interleaves unsolicited "event" notifications with command
        // replies, so read a bounded number of lines looking for our two
        // "data" responses rather than assuming the next two lines are them.
        for _ in 0..20 {
            let Ok(Some(line)) = lines.next_line().await else {
                return;
            };
            let Ok(json) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if json.get("event").is_some() {
                continue;
            }
            if let Some(data) = json.get("data").and_then(|d| d.as_f64()) {
                if position_secs.is_none() {
                    position_secs = Some(data);
                } else {
                    duration_secs = Some(data);
                    break;
                }
            }
        }

        if let (Some(position_secs), Some(duration_secs)) = (position_secs, duration_secs)
            && duration_secs > 0.0
        {
            sender
                .send(Action::UpdateWatchProgress(build_entry(
                    &target,
                    position_secs,
                    duration_secs,
                )))
                .ok();
        }
    }
}
