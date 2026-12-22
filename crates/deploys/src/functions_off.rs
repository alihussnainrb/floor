//! What stands in for `functions` where they can't run: instances serve on Unix sockets, which
//! Windows (development only) doesn't do for them.

use std::sync::Arc;

use floor_core::{Error, Result};
use floor_engine::EngineState;
use floor_engine::functions::Version;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::{DeploysState, FunctionsConfig};

/// There are none.
pub enum Functions {}

pub(crate) struct Place<'a> {
    pub deployment: Uuid,
    pub project: &'a str,
    pub project_id: Uuid,
    pub target: Uuid,
    pub environment: &'a str,
    pub pr: i32,
    pub hostname: Option<&'a str>,
    pub settings: &'a Value,
}

impl DeploysState {
    pub async fn with_functions(self, _: EngineState, _: FunctionsConfig) -> anyhow::Result<Self> {
        anyhow::bail!("functions need Linux or macOS")
    }

    pub(crate) fn functions(&self) -> Result<&Arc<Functions>> {
        self.functions
            .as_ref()
            .ok_or_else(|| Error::conflict("functions need Linux or macOS"))
    }

    pub async fn start_functions(&self) -> Result<()> {
        Ok(())
    }

    pub async fn stop_functions(&self) {}
}

impl Functions {
    pub(crate) fn serve(&self, _: Uuid, _: &Arc<Version>) {
        match *self {}
    }

    pub(crate) fn went_live(&self, _: &Place<'_>, _: Option<Uuid>, _: Arc<Version>) {
        match *self {}
    }
}

pub(crate) fn is(settings: &Value) -> bool {
    settings["functions"] == true
}

pub(crate) fn gone(_: &DeploysState, _: Uuid) {}

pub(crate) fn changed(_: &DeploysState, _: &str) {}

pub(crate) async fn forget(_: &DeploysState, _: &str, _: &[Uuid]) -> Result<()> {
    Ok(())
}

pub(crate) async fn prepare(s: &DeploysState, p: &Place<'_>) -> Result<Arc<Version>> {
    let _ = (p.deployment, p.project, p.project_id, p.target);
    let _ = (p.environment, p.pr, p.hostname, p.settings);
    match **s.functions()? {}
}

pub(crate) async fn manifest(
    s: &DeploysState,
    _: Uuid,
    _: &str,
    _: &Value,
) -> Result<floor_engine::functions::manifest::Manifest> {
    match **s.functions()? {}
}

#[derive(Serialize)]
pub struct Status {}

pub async fn status(_: &DeploysState, _: &str) -> Result<Status> {
    Ok(Status {})
}
