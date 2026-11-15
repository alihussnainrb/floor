//! Apps: a container image CI built and pushed, run by Docker on the Floor server. A new
//! deployment starts its own container next to the old one, waits until it answers, switches the
//! route to it, then stops the old one, so a deploy never drops requests.

use std::collections::HashMap;
use std::time::Duration;

use bollard::auth::DockerCredentials;
use bollard::models::{
    ContainerCreateBody, HostConfig, PortBinding, RestartPolicy, RestartPolicyNameEnum,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, CreateImageOptionsBuilder, InspectContainerOptions,
    LogsOptionsBuilder, RemoveContainerOptionsBuilder, StartContainerOptions,
    StopContainerOptionsBuilder,
};
use floor_core::{Error, Result};
use futures_util::StreamExt;
use serde_json::Value;
use uuid::Uuid;

use crate::deployments::event;
use crate::{DeploysState, variables};

/// How long an app has to answer its health check.
const READY_WITHIN: Duration = Duration::from_secs(90);

pub struct Started {
    pub container: String,
    /// Where the gateway reaches it.
    pub upstream: String,
}

impl DeploysState {
    pub fn has_docker(&self) -> bool {
        self.docker.is_some()
    }

    fn docker(&self) -> Result<&bollard::Docker> {
        self.docker
            .as_ref()
            .ok_or_else(|| Error::conflict("apps are off: floord can't reach Docker"))
    }
}

fn registry_of(image: &str) -> &str {
    match image.split_once('/') {
        Some((first, _)) if first.contains('.') || first.contains(':') || first == "localhost" => {
            first
        }
        _ => "docker.io",
    }
}

/// Make sure the previews' network exists and floord is on it (at start).
pub(crate) async fn join_previews_network(s: &DeploysState, base: &str) -> Result<()> {
    preview_network(s, base).await.map(|_| ())
}

/// Stop app containers whose deployment no longer serves (a failure after start, a crash).
pub(crate) async fn stop_orphans(s: &DeploysState) -> Result<()> {
    let docker = s.docker()?;
    let list = docker
        .list_containers(Some(
            bollard::query_parameters::ListContainersOptionsBuilder::default()
                .all(true)
                .filters(&HashMap::from([("label", vec!["floor.deployment"])]))
                .build(),
        ))
        .await
        .map_err(|e| docker_err("listing app containers failed", e))?;
    for c in list {
        let Some(id) = c
            .labels
            .as_ref()
            .and_then(|l| l.get("floor.deployment"))
            .and_then(|d| d.parse::<Uuid>().ok())
        else {
            continue;
        };
        // Only this Floor's own: another Floor on the same machine labels its containers the
        // same way, and its deployments aren't in this database.
        let (ours, serving): (bool, bool) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM deploys.deployments WHERE id = $1),
                    EXISTS (SELECT 1 FROM deploys.active WHERE deployment_id = $1)",
        )
        .bind(id)
        .fetch_one(&s.db)
        .await?;
        if ours
            && !serving
            && let Some(name) = c.names.as_ref().and_then(|n| n.first())
        {
            let name = name.trim_start_matches('/').to_owned();
            tracing::info!(container = %name, deployment = %id, "stopping an app container nothing serves");
            stop(s, &name).await;
        }
    }
    Ok(())
}

/// The previews' network, `<network>-previews`: made on first use, and joined by floord's own
/// container (when floord runs in one) so the gateway can reach the previews in it.
async fn preview_network(s: &DeploysState, base: &str) -> Result<String> {
    let docker = s.docker()?;
    let name = format!("{base}-previews");
    if docker
        .inspect_network(
            &name,
            None::<bollard::query_parameters::InspectNetworkOptions>,
        )
        .await
        .is_err()
    {
        let made = docker
            .create_network(bollard::models::NetworkCreateRequest {
                name: name.clone(),
                driver: Some("bridge".into()),
                labels: Some(HashMap::from([(
                    "floor.purpose".to_owned(),
                    "previews".to_owned(),
                )])),
                ..Default::default()
            })
            .await;
        // Two first previews at once: the second finds it made.
        if let Err(e) = made
            && docker
                .inspect_network(
                    &name,
                    None::<bollard::query_parameters::InspectNetworkOptions>,
                )
                .await
                .is_err()
        {
            return Err(docker_err("creating the previews' network failed", e));
        }
    }
    // Inside a container, HOSTNAME is floord's container id: join, to reach previews by name.
    if crate::in_container()
        && let Ok(me) = std::env::var("HOSTNAME")
    {
        let joined = docker
            .connect_network(
                &name,
                bollard::models::NetworkConnectRequest {
                    container: me,
                    ..Default::default()
                },
            )
            .await;
        if let Err(e) = joined
            && !e.to_string().contains("already exists")
        {
            tracing::warn!(error = %e, network = %name, "floord didn't join the previews' network; previews may answer 502");
        }
    }
    Ok(name)
}

fn docker_err(what: &str, e: bollard::errors::Error) -> Error {
    Error::invalid(format!("{what}: {e}"))
}

async fn pull(s: &DeploysState, id: Uuid, image: &str) -> Result<()> {
    let docker = s.docker()?;
    let registry = registry_of(image);
    let creds = s
        .config
        .registries
        .iter()
        .find(|(server, _, _)| server == registry)
        .map(|(server, user, pass)| DockerCredentials {
            username: Some(user.clone()),
            password: Some(pass.clone()),
            serveraddress: Some(server.clone()),
            ..Default::default()
        });
    event(s, id, "info", format!("Pulling {image}")).await;
    let options = CreateImageOptionsBuilder::default()
        .from_image(image)
        .build();
    let mut stream = docker.create_image(Some(options), None, creds);
    let mut error = None;
    while let Some(item) = stream.next().await {
        if let Err(e) = item {
            error = Some(e);
            break;
        }
    }
    match error {
        None => {
            event(s, id, "info", "Pulled").await;
            Ok(())
        }
        // An image built on this machine (dev) has nothing to pull.
        Some(e) if docker.inspect_image(image).await.is_ok() => {
            event(
                s,
                id,
                "warn",
                format!("Couldn't pull ({e}); using the image already here"),
            )
            .await;
            Ok(())
        }
        Some(e) => Err(docker_err(&format!("pulling {image} failed"), e)),
    }
}

/// `floor-app-sl-api-production-1a2b3c4d`, unique per deployment.
fn container_name(project: &str, target: &str, environment: &str, pr: i32, id: Uuid) -> String {
    let env = if environment == "preview" {
        format!("pr-{pr}")
    } else {
        environment.to_owned()
    };
    let short: String = id
        .simple()
        .to_string()
        .chars()
        .rev()
        .take(8)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("floor-app-{project}-{target}-{env}-{short}")
}

#[allow(clippy::too_many_arguments)]
pub async fn start(
    s: &DeploysState,
    id: Uuid,
    project: &str,
    project_id: Uuid,
    target: &str,
    environment: &str,
    pr: i32,
    image: &str,
    settings: &Value,
) -> Result<Started> {
    let docker = s.docker()?;
    pull(s, id, image).await?;
    let port = settings["port"].as_u64().unwrap_or(3000) as u16;
    let memory = settings["memory_mb"].as_i64().unwrap_or(256);
    let health = settings["health_path"].as_str().unwrap_or("/").to_owned();
    // A path, nothing else: `@169.254.169.254/…` would turn the health check into a request
    // to any address.
    if !health.starts_with('/')
        || health.len() > 200
        || health
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '@' | '\\' | '#'))
    {
        return Err(Error::invalid(
            "health_path is a path on the app, such as /healthz",
        ));
    }

    let mut env: Vec<String> = variables::resolve(s, project_id, environment)
        .await?
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    env.push(format!("PORT={port}"));
    env.push(format!("FLOOR_PROJECT={project}"));
    // `production`, or an environment's name (`staging`): that environment is a project of
    // its own, whose deploys are all its "production".
    let named: Option<String> =
        sqlx::query_scalar("SELECT environment FROM core.projects WHERE id = $1")
            .bind(project_id)
            .fetch_optional(&s.db)
            .await?;
    let env_name = match named.as_deref() {
        Some(n) if environment == "production" => n.to_owned(),
        _ => environment.to_owned(),
    };
    env.push(format!("FLOOR_ENVIRONMENT={env_name}"));
    env.push(format!("FLOOR_DEPLOYMENT={id}"));

    let name = container_name(project, target, environment, pr, id);
    let exposed = format!("{port}/tcp");
    let mut host = HostConfig {
        memory: Some(memory * 1024 * 1024),
        restart_policy: Some(RestartPolicy {
            name: Some(RestartPolicyNameEnum::UNLESS_STOPPED),
            maximum_retry_count: None,
        }),
        // Apps get no new privileges (setuid binaries), a cap on processes (a fork bomb stays
        // inside its container) and no raw sockets.
        security_opt: Some(vec!["no-new-privileges".into()]),
        pids_limit: Some(512),
        cap_drop: Some(vec!["NET_RAW".into()]),
        ..Default::default()
    };
    // A pull request's code runs apart from production: previews get a network of their own,
    // where Postgres, floord's other daemons and production apps can't be reached by name.
    let network = match &s.config.docker_network {
        Some(net) if environment == "preview" => Some(preview_network(s, net).await?),
        other => other.clone(),
    };
    if environment == "preview" {
        host.nano_cpus = Some(1_000_000_000);
    }
    // Reached by name when floord shares the network from a container of its own; otherwise
    // (floord as a systemd service) through a port published on 127.0.0.1, the network still
    // keeping previews apart.
    let by_name = network.is_some() && crate::in_container();
    if let Some(net) = &network {
        host.network_mode = Some(net.clone());
    }
    if !by_name {
        host.port_bindings = Some(HashMap::from([(
            exposed.clone(),
            Some(vec![PortBinding {
                host_ip: Some("127.0.0.1".into()),
                host_port: Some(String::new()),
            }]),
        )]));
    }
    let body = ContainerCreateBody {
        image: Some(image.to_owned()),
        env: Some(env),
        exposed_ports: Some(vec![exposed.clone()]),
        labels: Some(HashMap::from([
            ("floor.project".to_owned(), project.to_owned()),
            ("floor.target".to_owned(), target.to_owned()),
            ("floor.environment".to_owned(), environment.to_owned()),
            ("floor.deployment".to_owned(), id.to_string()),
        ])),
        host_config: Some(host),
        ..Default::default()
    };
    docker
        .create_container(
            Some(CreateContainerOptionsBuilder::default().name(&name).build()),
            body,
        )
        .await
        .map_err(|e| docker_err("creating the container failed", e))?;
    // From here on, a failure removes the container rather than leaving it behind.
    let upstream = async {
        docker
            .start_container(&name, None::<StartContainerOptions>)
            .await
            .map_err(|e| docker_err("starting the container failed", e))?;
        event(s, id, "info", format!("Started {name}")).await;
        Ok::<_, Error>(match by_name {
            true => format!("http://{name}:{port}"),
            false => {
                let info = docker
                    .inspect_container(&name, None::<InspectContainerOptions>)
                    .await
                    .map_err(|e| docker_err("inspecting the container failed", e))?;
                let host_port = info
                    .network_settings
                    .and_then(|n| n.ports)
                    .and_then(|p| p.get(&exposed).cloned().flatten())
                    .and_then(|b| b.into_iter().find_map(|b| b.host_port))
                    .ok_or_else(|| {
                        Error::invalid("the container engine published no port for the app")
                    })?;
                format!("http://127.0.0.1:{host_port}")
            }
        })
    }
    .await;
    let upstream = match upstream {
        Ok(u) => u,
        Err(e) => {
            stop(s, &name).await;
            return Err(e);
        }
    };
    if let Err(e) = ready(s, id, &name, &upstream, &health).await {
        stop(s, &name).await;
        return Err(e);
    }
    Ok(Started {
        container: name,
        upstream,
    })
}

/// Wait until the app answers its health path (any status below 500), or give up.
async fn ready(s: &DeploysState, id: Uuid, name: &str, upstream: &str, health: &str) -> Result<()> {
    let url = format!("{upstream}{health}");
    let started = tokio::time::Instant::now();
    loop {
        if let Ok(r) = s
            .http
            .get(&url)
            .timeout(Duration::from_secs(3))
            .send()
            .await
            && r.status().as_u16() < 500
        {
            event(
                s,
                id,
                "info",
                format!("Answers {health} with {}", r.status().as_u16()),
            )
            .await;
            return Ok(());
        }
        let running = s
            .docker()?
            .inspect_container(name, None::<InspectContainerOptions>)
            .await
            .ok()
            .and_then(|i| i.state)
            .and_then(|st| st.running)
            .unwrap_or(false);
        if !running || started.elapsed() > READY_WITHIN {
            let tail = logs(s, name).await;
            if !tail.is_empty() {
                event(s, id, "error", format!("Last lines:\n{tail}")).await;
            }
            return Err(Error::invalid(if running {
                format!(
                    "the app didn't answer {health} within {} s",
                    READY_WITHIN.as_secs()
                )
            } else {
                "the app stopped before it answered".to_owned()
            }));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn logs(s: &DeploysState, name: &str) -> String {
    let Ok(docker) = s.docker() else {
        return String::new();
    };
    let options = LogsOptionsBuilder::default()
        .stdout(true)
        .stderr(true)
        .tail("20")
        .build();
    let mut out = String::new();
    let mut stream = docker.logs(name, Some(options));
    while let Some(Ok(chunk)) = stream.next().await {
        out.push_str(&chunk.to_string());
    }
    out.trim_end().to_owned()
}

/// Stop and remove a container; a missing one is fine.
pub async fn stop(s: &DeploysState, name: &str) {
    let Ok(docker) = s.docker() else { return };
    let _ = docker
        .stop_container(
            name,
            Some(StopContainerOptionsBuilder::default().t(10).build()),
        )
        .await;
    if let Err(e) = docker
        .remove_container(
            name,
            Some(RemoveContainerOptionsBuilder::default().force(true).build()),
        )
        .await
    {
        tracing::debug!(container = %name, error = %e, "removing a container failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registries_from_images() {
        assert_eq!(registry_of("ghcr.io/inlights/sl-api:1"), "ghcr.io");
        assert_eq!(registry_of("nginx:1.27"), "docker.io");
        assert_eq!(registry_of("inlights/api"), "docker.io");
        assert_eq!(registry_of("localhost:5000/api"), "localhost:5000");
    }

    #[test]
    fn container_names_are_unique_per_deployment() {
        let id = Uuid::parse_str("01a1d3a6-5e63-731a-80ee-52a07efaef84").unwrap();
        assert_eq!(
            container_name("sl", "api", "preview", 7, id),
            "floor-app-sl-api-pr-7-7efaef84"
        );
    }
}
