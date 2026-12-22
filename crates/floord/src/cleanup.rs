//! What a deleted project leaves outside Postgres: apps that run and their files, its releases,
//! files in blob storage, uploads that were never finished, retained MQTT messages, open
//! connections. Its rows go with it at once; the rest goes here, moments later. Until then its
//! name can't be used again. A pass that fails, or that a restart cuts off, is done again.
//!
//! An hour later (or when the last upload link it had runs out) it's done once more: a deploy or
//! an upload that was under way may have left something after the first time.

use std::time::Duration;

use floor_core::{Result, projects};

const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Between tries when one failed: blob storage that's away stays away a while.
const TRY_AGAIN: Duration = Duration::from_secs(60);

pub struct Cleaner {
    pub db: sqlx::PgPool,
    pub deploys: floor_deploys::DeploysState,
    pub engine: floor_engine::EngineState,
    pub broker: floor_mqtt::Broker,
    pub data: floor_data::DataState,
}

impl Cleaner {
    /// Clears what's left of one deleted project; what it did, for the log.
    async fn clear(&self, d: &projects::Deleted) -> Result<String> {
        let slug = &d.slug;
        self.engine.forget_project(slug);
        let apps = self.deploys.forget_project(slug, &d.leftovers.apps).await?;
        self.broker.forget_project(slug).await?;
        let files =
            floor_data::blob::forget_project(&self.data, slug, &d.leftovers.uploads).await?;
        projects::cleaned(&self.db, d).await?;
        Ok(format!(
            "{slug}: apps stopped: {apps}, files deleted: {files}"
        ))
    }

    /// One look at what there is to clear. True when some of it didn't work.
    async fn pass(&self) -> Result<bool> {
        let due = projects::leftovers(&self.db).await?;
        if due.is_empty() {
            return Ok(false);
        }
        let mut failed = false;
        floor_jobs::platform::run(
            &self.db,
            "projects.leftovers",
            "after a project is deleted",
            async {
                let mut done = Vec::new();
                let mut wrong = None;
                // One that can't be cleared doesn't hold up the others.
                for d in &due {
                    match self.clear(d).await {
                        Ok(what) => {
                            tracing::info!(project = %d.slug, again = d.again, "cleared a deleted project: {what}");
                            done.push(what);
                        }
                        Err(e) => {
                            tracing::warn!(project = %d.slug, error = %e, "clearing a deleted project failed; it's tried again");
                            wrong = Some(e);
                        }
                    }
                }
                failed = wrong.is_some();
                wrong.map_or_else(|| Ok(Some(done.join("; "))), Err)
            },
        )
        .await;
        Ok(failed)
    }

    pub fn spawn(self) {
        tokio::spawn(async move {
            loop {
                let failed = self.pass().await.unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "looking for deleted projects failed");
                    true
                });
                tokio::time::sleep(if failed { TRY_AGAIN } else { LOOK_EVERY }).await;
            }
        });
    }
}
