//! Running MediaMTX only while a project has a camera. It takes about 40 MB whether anyone uses it
//! or not, and most projects have no cameras.

use std::time::Duration;

use tokio::process::Command;

use crate::MediaState;

/// How long a MediaMTX just started gets to answer; it takes well under a second.
const START_WITHIN: Duration = Duration::from_secs(5);

impl MediaState {
    /// Start or stop MediaMTX's unit as cameras come and go. Returns whether MediaMTX should be
    /// answering now.
    pub(crate) async fn run_server(&self) -> bool {
        let Some(unit) = self.config.unit.as_deref() else {
            return true;
        };
        let needed: bool = match sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM media.cameras)")
            .fetch_one(&self.db)
            .await
        {
            Ok(n) => n,
            // Leave it as it is.
            Err(e) => {
                tracing::warn!(error = %e, "looking for cameras failed");
                return self.live.read().expect("live lock").running != Some(false);
            }
        };
        let (running, reachable) = {
            let live = self.live.read().expect("live lock");
            (live.running, live.reachable)
        };
        if needed {
            // Asked again while it doesn't answer: someone may have stopped it by hand. Starting
            // a unit that runs changes nothing.
            if running != Some(true) || !reachable {
                let started = self.systemctl("start", unit).await;
                if running != Some(true) && started {
                    tracing::info!(unit, "a project has a camera: MediaMTX started");
                    self.wait_until_answering().await;
                }
                self.live.write().expect("live lock").running = started.then_some(true);
            }
        } else if running != Some(false) {
            let stopped = self.systemctl("stop", unit).await;
            if stopped {
                tracing::info!(unit, "no project has a camera: MediaMTX stopped");
            }
            let mut live = self.live.write().expect("live lock");
            live.running = stopped.then_some(false);
            // What it said last is no longer true, and it forgets what it was told to record.
            live.reachable = false;
            live.paths.clear();
            live.recording.clear();
        }
        needed
    }

    async fn wait_until_answering(&self) {
        let answering = async {
            while self.paths().await.is_err() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        if tokio::time::timeout(START_WITHIN, answering).await.is_err() {
            tracing::warn!("MediaMTX started but isn't answering yet");
        }
    }

    async fn systemctl(&self, action: &str, unit: &str) -> bool {
        let out = Command::new(&self.config.systemctl)
            .args(["--no-ask-password", action, unit])
            .output()
            .await;
        let error = match out {
            Ok(o) if o.status.success() => return true,
            Ok(o) => String::from_utf8_lossy(&o.stderr).trim().to_owned(),
            Err(e) => e.to_string(),
        };
        tracing::warn!(unit, action, %error, "systemctl failed");
        false
    }
}
