//! Checks that a container engine's Docker API does what floord's deploys need, with the same
//! calls and options `apps.rs` uses: pull, a network, create with limits and labels, start,
//! a published port on 127.0.0.1, list by label, logs, restart, stop, remove.
//!
//! ```sh
//! FLOOR_CONTAINER_API=http://127.0.0.1:18888 cargo run -p floor-deploys --example container_api_check
//! FLOOR_CONTAINER_API=unix:///run/podman/podman.sock cargo run -p floor-deploys --example container_api_check
//! ```

use std::collections::HashMap;

use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, HostConfig, PortBinding, RestartPolicy, RestartPolicyNameEnum,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, CreateImageOptionsBuilder, InspectContainerOptions,
    ListContainersOptionsBuilder, LogsOptionsBuilder, RemoveContainerOptionsBuilder,
    StartContainerOptions, StopContainerOptionsBuilder,
};
use futures_util::StreamExt;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("FLOOR_CONTAINER_API").unwrap_or_default();
    let docker = if let Some(path) = url.strip_prefix("unix://") {
        Docker::connect_with_socket(path, 120, bollard::API_DEFAULT_VERSION)?
    } else if url.starts_with("http") {
        Docker::connect_with_http(&url, 120, bollard::API_DEFAULT_VERSION)?
    } else {
        Docker::connect_with_local_defaults()?
    };
    let v = docker.version().await?;
    println!(
        "engine: {:?} {:?} (API {:?})",
        v.platform.map(|p| p.name),
        v.version,
        v.api_version
    );

    let image = "docker.io/library/busybox:1.37";
    let mut pull = docker.create_image(
        Some(
            CreateImageOptionsBuilder::default()
                .from_image(image)
                .build(),
        ),
        None,
        None,
    );
    while let Some(p) = pull.next().await {
        p?;
    }
    println!("pull: ok");

    let net = "floor-check-previews";
    if docker
        .inspect_network(
            net,
            None::<bollard::query_parameters::InspectNetworkOptions>,
        )
        .await
        .is_err()
    {
        docker
            .create_network(bollard::models::NetworkCreateRequest {
                name: net.into(),
                driver: Some("bridge".into()),
                labels: Some(HashMap::from([("floor.purpose".into(), "previews".into())])),
                ..Default::default()
            })
            .await?;
    }
    println!("network: ok");

    let name = "floor-check-app";
    let _ = docker
        .remove_container(
            name,
            Some(RemoveContainerOptionsBuilder::default().force(true).build()),
        )
        .await;
    let exposed = "8080/tcp".to_owned();
    let host = HostConfig {
        memory: Some(64 * 1024 * 1024),
        restart_policy: Some(RestartPolicy {
            name: Some(RestartPolicyNameEnum::UNLESS_STOPPED),
            maximum_retry_count: None,
        }),
        security_opt: Some(vec!["no-new-privileges".into()]),
        pids_limit: Some(512),
        cap_drop: Some(vec!["NET_RAW".into()]),
        nano_cpus: Some(1_000_000_000),
        network_mode: Some(net.into()),
        port_bindings: Some(HashMap::from([(
            exposed.clone(),
            Some(vec![PortBinding {
                host_ip: Some("0.0.0.0".into()),
                host_port: Some(String::new()),
            }]),
        )])),
        ..Default::default()
    };
    docker
        .create_container(
            Some(CreateContainerOptionsBuilder::default().name(name).build()),
            ContainerCreateBody {
                image: Some(image.into()),
                cmd: Some(vec![
                    "sh".into(),
                    "-c".into(),
                    "echo hello from the app; mkdir -p /www; echo ok > /www/healthz; httpd -f -p 8080 -h /www".into(),
                ]),
                env: Some(vec!["PORT=8080".into(), "FLOOR_PROJECT=check".into()]),
                exposed_ports: Some(vec![exposed.clone()]),
                labels: Some(HashMap::from([
                    ("floor.project".into(), "check".into()),
                    ("floor.deployment".into(), "00000000-0000-0000-0000-000000000001".into()),
                ])),
                host_config: Some(host),
                ..Default::default()
            },
        )
        .await?;
    docker
        .start_container(name, None::<StartContainerOptions>)
        .await?;
    let info = docker
        .inspect_container(name, None::<InspectContainerOptions>)
        .await?;
    let hc = info.host_config.clone().unwrap_or_default();
    println!(
        "create+start: ok (memory {:?} MB, pids {:?}, cap_drop {:?}, security {:?}, restart {:?})",
        hc.memory.map(|m| m / 1024 / 1024),
        hc.pids_limit,
        hc.cap_drop,
        hc.security_opt,
        hc.restart_policy.and_then(|r| r.name)
    );
    let host_port = info
        .network_settings
        .and_then(|n| n.ports)
        .and_then(|p| p.get(&exposed).cloned().flatten())
        .and_then(|b| b.first().and_then(|b| b.host_port.clone()));
    println!("published port: {host_port:?}");

    let listed = docker
        .list_containers(Some(
            ListContainersOptionsBuilder::default()
                .all(true)
                .filters(&HashMap::from([("label", vec!["floor.deployment"])]))
                .build(),
        ))
        .await?;
    println!(
        "list by label: {} ({:?})",
        listed.len(),
        listed
            .first()
            .and_then(|c| c.labels.as_ref())
            .and_then(|l| l.get("floor.project"))
    );

    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let mut logs = docker.logs(
        name,
        Some(
            LogsOptionsBuilder::default()
                .stdout(true)
                .stderr(true)
                .build(),
        ),
    );
    let mut text = String::new();
    while let Some(l) = logs.next().await {
        text.push_str(&l?.to_string());
    }
    println!("logs: {:?}", text.trim());

    docker
        .restart_container(
            name,
            None::<bollard::query_parameters::RestartContainerOptions>,
        )
        .await?;
    println!("restart: ok");
    docker
        .stop_container(
            name,
            Some(StopContainerOptionsBuilder::default().t(5).build()),
        )
        .await?;
    docker
        .remove_container(
            name,
            Some(RemoveContainerOptionsBuilder::default().force(true).build()),
        )
        .await?;
    let _ = docker.remove_network(net).await;
    println!("stop+remove: ok");
    Ok(())
}
