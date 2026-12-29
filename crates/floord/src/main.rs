mod admin;
mod billing;
mod cleanup;
mod config;
mod hosts;
mod mailer;
mod sampler;
mod server;
mod settings;
mod telemetry;

use std::path::PathBuf;

use anyhow::Context;
use base64::Engine;
use clap::{Parser, Subcommand};
use floor_core::{CoreState, SecretBox};
use floor_identity::{AdminToken, IdentityState};
use sqlx::postgres::PgPoolOptions;

use crate::config::Config;

#[derive(Parser)]
#[command(name = "floord", version, about = "The Floor platform server")]
struct Cli {
    /// Config file (default: ./floord.toml if present). `FLOORD_*` env vars override it.
    #[arg(long, short, env = "FLOORD_CONFIG", global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server (default).
    Serve,
    /// Apply pending database migrations and exit.
    Migrate,
    /// Read the settings as `serve` would and say what's wrong with them, starting nothing.
    Check,
    /// Print a new random master key for `security.master_key`.
    Keygen,
    /// Set up a Paddle account for Floor's billing: the Paid product and its monthly price, the
    /// usage product, the console's client token and the webhook. What's there already is used
    /// again, so it can run any time. Prints the settings to put in floord.env. The API key
    /// comes from `PADDLE_API_KEY` (docs/billing.md lists its permissions).
    PaddleSetup {
        /// Add the settings (the API key too) to this file instead of printing them, replacing
        /// the ones there: /etc/floor/floord.env on a server.
        #[arg(long)]
        env_file: Option<PathBuf>,
        /// Floor's public URL, for the webhook (default: `server.public_url`).
        #[arg(long)]
        url: Option<String>,
        /// The products' tax category. It has to be enabled in Paddle.
        #[arg(long, default_value = "saas")]
        tax_category: String,
    },
    /// A one-time link into the admin panel, made on the server itself: for the first super
    /// user, or one who can't sign in any more.
    Superuser {
        /// Their email. They're added if they aren't a super user yet (with `--name`).
        email: String,
        /// Their name, when adding them.
        #[arg(long)]
        name: Option<String>,
        /// They lost their phone: also drop their authenticator app and passkeys, and sign them
        /// out everywhere. The link sets a new one up.
        #[arg(long)]
        forget_authenticator: bool,
        /// Add them with the password on standard input instead of printing a link (the
        /// installer). Someone who is a super user already is left as they are.
        #[arg(long, requires = "name", conflicts_with = "forget_authenticator")]
        password_stdin: bool,
    },
    /// Put the projects' files back from their copies in `data.backups.files`: those that blob
    /// storage doesn't have. `floor-backups restore` runs it on a new server.
    FilesRestore,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command.unwrap_or(Command::Serve) {
        Command::Keygen => keygen(),
        Command::Check => {
            Config::load(cli.config.as_deref())?;
            println!("the settings are fine");
            Ok(())
        }
        Command::Migrate => {
            let cfg = Config::load(cli.config.as_deref())?;
            telemetry::init_logging(&cfg.log);
            let db = connect(&cfg).await?;
            migrate(&db).await
        }
        Command::PaddleSetup {
            env_file,
            url,
            tax_category,
        } => {
            let cfg = Config::load(cli.config.as_deref())?;
            let key = std::env::var("PADDLE_API_KEY")
                .context("put a Paddle API key in PADDLE_API_KEY (docs/billing.md)")?;
            let prices = load_prices(&cfg)?;
            let url = url.unwrap_or_else(|| cfg.server.public_url.clone());
            billing::setup::run(
                key.trim(),
                &url,
                &prices,
                &tax_category,
                env_file.as_deref(),
            )
            .await
        }
        Command::FilesRestore => {
            let cfg = Config::load(cli.config.as_deref())?;
            telemetry::init_logging(&cfg.log);
            restore_files(&cfg).await
        }
        Command::Serve => {
            let cfg = Config::load(cli.config.as_deref())?;
            telemetry::init_logging(&cfg.log);
            serve(cfg).await
        }
        Command::Superuser {
            email,
            name,
            forget_authenticator,
            password_stdin,
        } => {
            let cfg = Config::load(cli.config.as_deref())?;
            if let (true, Some(name)) = (password_stdin, &name) {
                return install_superuser(&cfg, &email, name).await;
            }
            superuser(&cfg, &email, name.as_deref(), forget_authenticator).await
        }
    }
}

/// The data module, as the settings say.
fn data_state(
    cfg: &Config,
    db: sqlx::PgPool,
    secrets: SecretBox,
) -> anyhow::Result<floor_data::DataState> {
    floor_data::DataState::new(
        db,
        secrets,
        floor_data::DataConfig {
            postgres_url: cfg
                .data
                .postgres_url
                .as_ref()
                .unwrap_or(&cfg.database.url)
                .expose(),
            postgres_host: cfg.data.postgres_host.as_deref(),
            valkey_url: cfg.data.valkey_url.as_ref().map(|u| u.expose()),
            valkey_host: cfg.data.valkey_host.as_deref(),
            blob: cfg
                .data
                .blob
                .as_ref()
                .map(|b| floor_data::blob::BlobConfig {
                    endpoint: &b.endpoint,
                    public_endpoint: b.public_endpoint.as_deref(),
                    region: &b.region,
                    bucket: &b.bucket,
                    access_key_id: &b.access_key_id,
                    secret_access_key: b.secret_access_key.expose(),
                    path_style: b.path_style,
                    provider: &b.provider,
                }),
            backup_repository: cfg.data.backups.as_ref().map(|b| b.repository.as_str()),
            files_backup: cfg
                .data
                .backups
                .as_ref()
                .and_then(|b| b.files.as_ref())
                .map(|f| {
                    let to = floor_data::blob::BlobConfig {
                        endpoint: &f.endpoint,
                        public_endpoint: None,
                        region: &f.region,
                        bucket: &f.bucket,
                        access_key_id: &f.access_key_id,
                        secret_access_key: f.secret_access_key.expose(),
                        path_style: f.path_style,
                        provider: "S3",
                    };
                    (to, f.prefix.as_str())
                }),
        },
    )
}

/// Put the projects' files back from their copies (`floor-backups restore`).
async fn restore_files(cfg: &Config) -> anyhow::Result<()> {
    let secrets =
        SecretBox::from_base64(cfg.security.master_key.expose()).context("security.master_key")?;
    let data = data_state(cfg, connect(cfg).await?, secrets)?;
    let n = floor_data::files_backup::restore(&data, |seen| println!("{seen} files so far"))
        .await
        .map_err(|e| match e {
            floor_core::Error::Internal(e) => e,
            e => e.into(),
        })?;
    println!("files put back: {n}; the others were here already");
    Ok(())
}

fn load_prices(cfg: &Config) -> anyhow::Result<billing::prices::Prices> {
    match &cfg.billing.prices {
        Some(path) => billing::prices::Prices::parse(
            &std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?,
        )
        .with_context(|| format!("billing.prices {}", path.display())),
        None => {
            billing::prices::Prices::parse(billing::prices::BUILT_IN).context("built-in prices")
        }
    }
}

async fn install_superuser(cfg: &Config, email: &str, name: &str) -> anyhow::Result<()> {
    let password = std::io::read_to_string(std::io::stdin()).context("reading the password")?;
    let password = password.trim_end_matches(['\r', '\n']).to_owned();
    let db = connect(cfg).await?;
    let made = floor_identity::superusers::install(&db, email, name, password)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    if made {
        println!(
            "super user {email} made: sign in at {}/admin/login",
            admin_origin(cfg)
        );
    } else {
        println!("{email} is a super user already: left as they are");
    }
    Ok(())
}

/// Where the admin panel is.
fn admin_origin(cfg: &Config) -> &str {
    cfg.server
        .admin_url
        .as_deref()
        .unwrap_or(&cfg.server.public_url)
        .trim_end_matches('/')
}

/// Prints the link, and nothing else, on standard output: a script can read it.
async fn superuser(
    cfg: &Config,
    email: &str,
    name: Option<&str>,
    forget_authenticator: bool,
) -> anyhow::Result<()> {
    let db = connect(cfg).await?;
    let made = floor_identity::superusers::recover(&db, email, name, forget_authenticator)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!(
        "{} Open this once, before {}, to choose a password:",
        if made.created {
            "Super user added."
        } else {
            "They are a super user already."
        },
        made.expires_at
            .truncate_to_second()
            .format(&time::format_description::well_known::Rfc3339)
            .context("formatting a time")?,
    );
    println!("{}{}", admin_origin(cfg), made.path);
    Ok(())
}

async fn serve(cfg: Config) -> anyhow::Result<()> {
    let started_at = time::OffsetDateTime::now_utc();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "floord starting");
    let metrics = telemetry::init_metrics()?;
    let secrets =
        SecretBox::from_base64(cfg.security.master_key.expose()).context("security.master_key")?;
    let db = connect(&cfg).await?;
    if cfg.database.run_migrations {
        migrate(&db).await?;
    }
    floor_identity::keys::ensure_active(&db, &secrets)
        .await
        .context("creating the token signing key")?;

    let data = data_state(&cfg, db.clone(), secrets.clone())?;
    if let (Some(store), Some(b)) = (&data.blob, &cfg.data.blob) {
        store.set_project_quota(b.project_quota_gib.saturating_mul(1024 * 1024 * 1024));
    }
    data.spawn_workers();
    let jobs = floor_jobs::JobsState::new(db.clone());
    jobs.spawn_workers();
    let identity = IdentityState::new(
        db.clone(),
        AdminToken::new(cfg.security.admin_token.expose()),
        secrets.clone(),
        &cfg.server.public_url,
    );
    settings::load_admin_token(&db, &identity)
        .await
        .context("reading whether the admin token is on")?;
    floor_identity::spawn_pruner(db.clone());
    floor_auth::spawn_pruner(db.clone());
    let webhooks = floor_webhooks::WebhooksState::new(db.clone(), secrets.clone())?;
    let webhooks = if cfg.webhooks.allow_private_endpoints {
        tracing::warn!("webhooks may reach private networks (webhooks.allow_private_endpoints)");
        webhooks.allowing_private_endpoints()?
    } else {
        webhooks
    };
    webhooks.spawn_worker();
    let notify = floor_notify::NotifyState::new(
        db.clone(),
        secrets.clone(),
        floor_notify::EmailConfig {
            smtp_url: cfg.notify.smtp_url.as_ref().map(|u| u.expose().to_owned()),
            relay: cfg.notify.relay.clone(),
            enforce_dns: cfg.notify.enforce_dns,
            spf_include: cfg.notify.spf_include.clone(),
            dmarc_rua: cfg.notify.dmarc_rua.clone(),
            builtin_monthly: cfg.notify.builtin_monthly,
        },
    )?
    .with_webhooks(webhooks.clone());
    // Projects' own SMTP servers and SMS endpoints may be on private networks only where
    // webhooks may (development).
    let notify = if cfg.webhooks.allow_private_endpoints {
        notify.allowing_private_endpoints()?
    } else {
        notify
    };
    let notify = match &cfg.notify.push {
        Some(p) => notify.with_push(floor_notify::PushConfig {
            expo_url: p.expo_url.clone(),
            access_token: p.access_token.as_ref().map(|t| t.expose().to_owned()),
            ..Default::default()
        })?,
        None => notify,
    };
    let default_wa = config::WhatsappConfig::default();
    let wa = cfg.notify.whatsapp.as_ref().unwrap_or(&default_wa);
    anyhow::ensure!(
        (1..=100 * 1024 * 1024).contains(&wa.media_max_bytes),
        "notify.whatsapp.media_max_bytes is between 1 byte and 100 MiB (files are kept in Postgres)"
    );
    anyhow::ensure!(
        (1..=365).contains(&wa.media_keep_days),
        "notify.whatsapp.media_keep_days is between 1 and 365"
    );
    let notify = notify
        .with_whatsapp(floor_notify::WhatsappConfig {
            graph_url: wa.graph_url.clone(),
            graph_version: wa.graph_version.clone(),
            public_url: cfg.server.public_url.clone(),
        })
        .with_media_limits(floor_notify::MediaLimits {
            max_bytes: wa.media_max_bytes,
            keep_days: wa.media_keep_days,
        });
    notify.spawn_workers();
    // Operators' other ways in: passkeys, links by email (sent through notify), GitHub.
    let identity = identity
        .with_sign_in(sign_in_config(&cfg))
        .hosted(cfg.server.hosted)
        .with_mailer(std::sync::Arc::new(mailer::NotifyMailer(notify.clone())));
    // Typed telemetry: devices' `telemetry` messages, read through their type.
    let telemetry = floor_devices::telemetry::Telemetry::new(db.clone());
    telemetry.spawn();
    let realtime = floor_realtime::RealtimeState::new(identity.clone())
        .with_ingest(data.clone())
        .with_telemetry(telemetry.clone())
        .with_webhooks(webhooks.clone());
    let ai = floor_ai::AiState::new(
        db.clone(),
        secrets.clone(),
        floor_ai::AiConfig {
            anthropic: floor_ai::Provider {
                api_key: cfg
                    .ai
                    .anthropic_api_key
                    .as_ref()
                    .map(|k| k.expose().to_owned()),
                base_url: cfg.ai.anthropic_base_url.clone(),
            },
            openai: floor_ai::Provider {
                api_key: cfg
                    .ai
                    .openai_api_key
                    .as_ref()
                    .map(|k| k.expose().to_owned()),
                base_url: cfg.ai.openai_base_url.clone(),
            },
            default_model: cfg.ai.default_model.clone(),
            fallbacks: cfg.ai.fallbacks,
            assistant_max_tokens: cfg.ai.assistant_max_tokens,
        },
    )?;
    let media_cfg = match &cfg.media {
        Some(m) => floor_media::MediaConfig {
            api_url: m.api_url.clone(),
            whep_base: m.whep_base.clone(),
            rtsp_url: m.rtsp_url.clone(),
            ffmpeg: m.ffmpeg.clone(),
            mtx_recordings_path: m.mtx_recordings_path.clone(),
            recordings_dir: m.recordings_dir.clone(),
            segment: m.segment.clone(),
            unit: m.unit.clone().filter(|u| !u.is_empty()),
            weak_kbps: m.weak_kbps,
            ..floor_media::MediaConfig::dev()
        },
        None => floor_media::MediaConfig::dev(),
    };
    let media = floor_media::MediaState::new(
        db.clone(),
        secrets.clone(),
        media_cfg,
        realtime.clone(),
        &cfg.server.public_url,
    )?
    .with_data(data.clone());
    if cfg.media.is_some() {
        media.spawn_workers();
    }

    // Each project's own users: its public API, its console pages and its backend's cx.grant.
    let auth = floor_auth::AuthState::new(
        db.clone(),
        secrets.clone(),
        &cfg.server.public_url,
        Some(notify.clone()),
    );
    let auth = match cfg.projects_domain()? {
        Some(domain) => auth.with_projects_domain(domain, &cfg.deploys.scheme),
        None => auth,
    };

    // Product backends: they hear the broker's messages too, so the engine comes first.
    let engine = floor_engine::EngineState::new(
        db.clone(),
        secrets.clone(),
        std::sync::Arc::new(floor_engine::FloorServices {
            db: db.clone(),
            secrets: secrets.clone(),
            realtime: realtime.clone(),
            data: Some(data.clone()),
            jobs: Some(jobs.clone()),
            notify: Some(notify.clone()),
            ai: Some(ai.clone()),
            media: Some(media.clone()),
            webhooks: Some(webhooks.clone()),
            auth: Some(auth.clone()),
            orgs: floor_engine::services::OrgNames::default(),
        }),
        floor_engine::EngineConfig::new(
            cfg.engine
                .as_ref()
                .map_or_else(String::new, |e| e.listen.clone()),
        ),
    );
    {
        let engine = engine.clone();
        realtime.set_room(std::sync::Arc::new(move |topic, n| {
            engine.has_mqtt_room(topic, n)
        }));
    }
    let gateway =
        floor_gateway::GatewayState::new(db.clone(), secrets.clone(), gateway_config(&cfg)?)?;
    gateway.set_domain_news(mailer::domain_listener(
        notify.clone(),
        db.clone(),
        cfg.server.public_url.clone(),
    ));
    gateway.spawn_workers();

    let projects_domain = cfg.projects_domain()?;
    if let Some(d) = &projects_domain
        && !cfg.deploys.trusted_projects
        && floor_gateway::domains::hostname_of(&cfg.server.public_url).is_some_and(|f| d.beside(&f))
    {
        tracing::warn!(
            "deploys.projects_domain shares a parent domain with Floor: a project's pages can set \
             cookies Floor gets too. Give projects a domain of their own, or set \
             deploys.trusted_projects if every project belongs to people you trust"
        );
    }
    if let Some(domain) = projects_domain.clone() {
        let db = db.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tick.tick().await;
                match floor_core::addresses::give(&db, &domain).await {
                    Ok(given) if given.is_empty() => {}
                    Ok(given) => {
                        tracing::info!(addresses = ?given, "projects with devices or users have an address now")
                    }
                    Err(e) => tracing::warn!(error = %e, "giving projects their address failed"),
                }
            }
        });
    }
    let deploys = floor_deploys::DeploysState::new(
        db.clone(),
        secrets.clone(),
        floor_deploys::DeploysConfig {
            preview_domain: cfg.deploys.preview_domain.clone(),
            projects_domain: projects_domain.clone(),
            scheme: cfg.deploys.scheme.clone(),
            apps_dir: cfg.deploys.apps_dir.clone(),
            releases_dir: cfg.deploys.releases_dir.clone(),
            github_audience: cfg
                .deploys
                .github_audience
                .clone()
                .unwrap_or_else(|| cfg.server.public_url.clone()),
            apps: cfg.deploys.apps,
            unsandboxed_apps: cfg.deploys.unsandboxed_apps,
            team_limits: floor_deploys::quotas::TeamLimits {
                apps: cfg.deploys.team_apps,
                memory_mb: cfg.deploys.team_memory_mb,
                cpu: cfg.deploys.team_cpu,
            },
            ..floor_deploys::DeploysConfig::default()
        },
        identity.clone(),
        data.clone(),
        gateway.clone(),
    )?;
    // Deployed backends get the engine's link and a token for their deployment.
    let deploys = match cfg.engine.as_ref() {
        Some(e) => {
            let issuer = engine.clone();
            deploys.with_link(floor_deploys::Link {
                address: e.listen.clone(),
                issue: std::sync::Arc::new(move |project, project_id, deployment| {
                    issuer.issue_token(project, project_id, Some(deployment))
                }),
            })
        }
        None => deploys,
    };
    let deploys = match &cfg.deploys.github_app {
        Some(g) => {
            let pem = match (&g.private_key, &g.private_key_file) {
                (Some(k), _) => k.expose().to_owned(),
                (None, Some(f)) => std::fs::read_to_string(f)
                    .with_context(|| format!("reading {}", f.display()))?,
                (None, None) => {
                    anyhow::bail!("deploys.github_app needs private_key or private_key_file")
                }
            };
            deploys.with_github(
                floor_deploys::github::GithubApp::new(
                    g.app_id,
                    &pem,
                    g.webhook_secret.expose(),
                    &g.api_url,
                )
                .context("deploys.github_app")?,
            )
        }
        None => deploys,
    };
    // Before the broker starts and backends link: a message for functions nobody knows yet would be
    // nobody's.
    let deploys = if cfg.functions.enabled {
        match deploys
            .clone()
            .with_functions(engine.clone(), (&cfg.functions).into())
            .await
        {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(error = %e, "functions are off");
                deploys
            }
        }
    } else {
        deploys
    };
    deploys
        .start_functions()
        .await
        .context("starting deployed functions")?;

    // The MQTT broker, in this process: devices sign in with their Floor tokens.
    let broker = floor_mqtt::Broker::new(
        floor_mqtt::Config {
            max_connections: cfg.mqtt.max_connections,
            max_packet_bytes: cfg.mqtt.max_packet_bytes,
            publish_rate: cfg.mqtt.publish_rate,
            publish_burst: cfg.mqtt.publish_rate.saturating_mul(4),
            // A PROXY header is believed only when the gateway is set to send one.
            proxy_protocol: cfg.gateway.as_ref().is_none_or(|g| g.mqtt_proxy_protocol),
            ..floor_mqtt::Config::default()
        },
        std::sync::Arc::new(floor_realtime::DeviceAuth(identity.clone())),
        engine.wrap_hooks(floor_realtime::hooks(&realtime)),
        Some(db.clone()),
    );
    // Ingest rules first: devices reconnecting after a restart resend at once, and a message
    // that arrives before the rules are known would not be written.
    floor_data::ingest::load(&data)
        .await
        .context("loading the telemetry ingest rules")?;
    let ingest = data.clone();
    broker.start().await.context("starting the MQTT broker")?;
    if let Some(addr) = cfg.mqtt.listen {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("MQTT can't listen on {addr}"))?;
        tracing::info!(%addr, "MQTT listening");
        let b = broker.clone();
        tokio::spawn(async move { b.serve(listener).await });
    }
    {
        let b = broker.clone();
        floor_devices::registry::on_removed(move |username| {
            let n = b.disconnect_username(username);
            if n > 0 {
                tracing::info!(%username, "disconnected a revoked device");
            }
        });
    }
    realtime.spawn_bridge(broker.clone());
    floor_realtime::access::spawn_device_orgs(realtime.clone());

    let releases = floor_releases::ReleasesState::new(
        db.clone(),
        secrets.clone(),
        Some(data.clone()),
        realtime.clone(),
    )?
    .with_listener(mailer::rollout_listener(
        webhooks.clone(),
        notify.clone(),
        db.clone(),
        cfg.server.public_url.clone(),
    ));
    releases.spawn_workers();

    if cfg.engine.is_some() {
        let e = engine.clone();
        tokio::spawn(async move {
            if let Err(err) = floor_engine::serve(e).await {
                tracing::error!(error = %err, "the engine stopped taking backends");
            }
        });
    }

    // Idle apps: the gateway and the engine tell deploys of each request and trigger.
    gateway.set_activity(std::sync::Arc::new(floor_deploys::idle::upstream_activity(
        &deploys,
    )));
    gateway.set_port_check(floor_deploys::apps::port_check(&deploys));
    engine.set_activity(std::sync::Arc::new(floor_deploys::idle::project_activity(
        &deploys,
    )));
    deploys.start().await.context("loading deployed sites")?;
    let functions = deploys.clone();
    cleanup::Cleaner {
        db: db.clone(),
        deploys: deploys.clone(),
        engine: engine.clone(),
        broker: broker.clone(),
        data: data.clone(),
    }
    .spawn();

    let ops = floor_ops::OpsState::new(
        db.clone(),
        floor_ops::OpsConfig {
            metrics_days: cfg.observability.metrics_days,
            alerts: floor_ops::AlertsConfig {
                project: cfg.alerts.project.clone(),
                sms_to: cfg.alerts.sms_to.clone(),
                email_to: cfg.alerts.email_to.clone(),
                email_critical_only: cfg.alerts.email_critical_only,
                every: cfg.alerts.every,
            },
        },
    )?
    .with_notify(notify.clone())
    .with_webhooks(webhooks.clone())
    .with_telemetry(telemetry.clone());
    ops.spawn_workers();
    sampler::spawn(sampler::Sources {
        ops: ops.clone(),
        metrics,
        db: db.clone(),
        notify: notify.clone(),
        media: cfg.media.is_some().then(|| media.clone()),
        data: data.clone(),
    });
    let settings = settings::SettingsState {
        db: db.clone(),
        identity: identity.clone(),
        started_at,
        public_url: cfg.server.public_url.clone(),
        admin_url: cfg.server.admin_url.clone(),
        blob: cfg
            .data
            .blob
            .as_ref()
            .map(|b| format!("{} · {} · {}", b.provider, b.bucket, b.endpoint)),
        email: cfg
            .notify
            .smtp_url
            .as_ref()
            .map(|_| cfg.notify.relay.clone()),
        blob_addr: cfg
            .data
            .blob
            .as_ref()
            .and_then(|b| settings::listen_addr(&b.endpoint)),
        email_addr: cfg
            .notify
            .smtp_url
            .as_ref()
            .and_then(|u| settings::listen_addr(u.expose())),
        projects_domain: projects_domain.as_ref().map(|d| d.as_str().to_owned()),
        metrics_days: cfg.observability.metrics_days,
        media: cfg.media.is_some().then(|| media.clone()),
        ai: ai.clone(),
        data: data.clone(),
    };

    // What teams use and pay: counted always, billed on Floor's hosted service.
    let prices = load_prices(&cfg)?;
    let billing = billing::BillingState {
        db: db.clone(),
        prices: std::sync::Arc::new(prices),
        paddle: cfg
            .billing
            .paddle
            .as_ref()
            .map(billing::paddle::Paddle::new),
        data: data.clone(),
        mailer: Some(std::sync::Arc::new(mailer::NotifyMailer(notify.clone()))),
        public_url: cfg.server.public_url.clone(),
        hosted: cfg.server.hosted,
    };
    billing::spawn_workers(billing.clone());

    // The MCP tools' docs search reads the pages from Floor's site, not from floord.
    floor_docs::refresh_in_background();
    let app = server::app(
        server::AppParts {
            packages: floor_packages::PackagesState {
                db: db.clone(),
                identity: identity.clone(),
                public_url: cfg.server.public_url.clone(),
                // Trusted publishers sign in with GitHub's OIDC token, checked as deploys check it.
                github: Some(floor_packages::GithubOidc {
                    issuer: deploys.config.github_issuer.clone(),
                    verify: {
                        let deploys = deploys.clone();
                        std::sync::Arc::new(move |token: String| {
                            let deploys = deploys.clone();
                            Box::pin(
                                async move { floor_deploys::oidc::verify(&deploys, &token).await },
                            )
                        })
                    },
                }),
                trusted: cfg.packages.trusted_publishers.clone(),
            },
            ops,
            deploys,
            settings,
            billing,
            gateway: gateway.clone(),
            engine,
            media,
            releases,
            ai,
            data,
            jobs,
            telemetry,
            realtime,
            webhooks,
            auth,
            notify,
            identity,
            core: CoreState { db, secrets },
            projects_domain,
            console_dir: cfg.server.console_dir.clone(),
            cors_origins: cfg.server.cors_origins.clone(),
        },
        cfg.server.request_timeout,
    );
    // Once the listeners stop: devices are told to go, retained changes still queued reach
    // Postgres, and (nothing more arriving) functions finish what they have and the telemetry
    // rows waiting in memory are written.
    let stopping = async move {
        broker.shutdown(std::time::Duration::from_secs(5)).await;
        functions.stop_functions().await;
        floor_data::ingest::shutdown(&ingest).await;
    };
    server::serve(&cfg.server, app, gateway, stopping).await
}

fn gateway_config(cfg: &Config) -> anyhow::Result<floor_gateway::GatewayConfig> {
    let listen = cfg.server.listen;
    let local_api = if listen.ip().is_unspecified() {
        format!("http://127.0.0.1:{}", listen.port())
    } else {
        format!("http://{listen}")
    };
    let Some(g) = &cfg.gateway else {
        return Ok(floor_gateway::GatewayConfig::off(local_api));
    };
    Ok(floor_gateway::GatewayConfig {
        http: g.http,
        https: g.https,
        mqtts: g.mqtts,
        floor_upstream: g.floor_upstream.clone().unwrap_or(local_api),
        media_upstream: g.media_upstream.clone(),
        mqtt_upstream: g.mqtt_upstream.clone(),
        mqtt_proxy_protocol: g.mqtt_proxy_protocol,
        redirect_http: g.redirect_http,
        trusted_proxies: floor_gateway::parse_trusted(&g.trusted_proxies)
            .context("gateway.trusted_proxies")?,
        upstream_timeout: g.upstream_timeout,
        acme: g.acme.as_ref().map(|a| floor_gateway::AcmeConfig {
            directory: a
                .directory
                .clone()
                .unwrap_or_else(|| floor_gateway::LETS_ENCRYPT.to_owned()),
            contact: a.contact.clone(),
            ca_pem: a.ca_pem.clone(),
            dns: a.dns.as_ref().map(|d| match d {
                config::DnsSection::Cloudflare { api_token, api_url } => {
                    floor_gateway::dns::DnsProvider::Cloudflare {
                        api_token: api_token.expose().to_owned(),
                        api_url: api_url
                            .clone()
                            .unwrap_or_else(|| floor_gateway::dns::CLOUDFLARE_API.to_owned()),
                    }
                }
                config::DnsSection::Challtestsrv { url } => {
                    floor_gateway::dns::DnsProvider::Challtestsrv { url: url.clone() }
                }
            }),
            check_dns: a.check_dns,
        }),
        // Every preview, and every project's own address, is one label under its domain: one
        // certificate each.
        wildcards: cfg
            .deploys
            .preview_domain
            .iter()
            .map(|d| format!("*.{}", d.trim_start_matches("*.")))
            .chain(cfg.projects_domain()?.and_then(|d| d.wildcard()))
            .collect(),
        projects_domain: cfg.projects_domain()?,
        server_hostname: floor_gateway::domains::hostname_of(&cfg.server.public_url),
        public_ips: g.public_ips.clone(),
        domains_host: g.domains_host.as_ref().map(|h| h.to_ascii_lowercase()),
        kept_names: cfg.own_hostnames(),
    })
}

/// Idle connections to floord's database kept open, ready for the next request.
const SPARE_CONNECTIONS: usize = 2;

async fn connect(cfg: &Config) -> anyhow::Result<sqlx::PgPool> {
    let db = PgPoolOptions::new()
        .max_connections(cfg.database.max_connections)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(cfg.database.url.expose())
        .await
        .context("connecting to postgres (database.url)")?;
    floor_core::pool::spawn_trim(db.clone(), SPARE_CONNECTIONS, floor_core::pool::LOOK_EVERY);
    Ok(db)
}

async fn migrate(db: &sqlx::PgPool) -> anyhow::Result<()> {
    floor_core::migrate(db)
        .await
        .context("running migrations")?;
    tracing::info!("migrations up to date");
    Ok(())
}

fn keygen() -> anyhow::Result<()> {
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    println!("{}", base64::engine::general_purpose::STANDARD.encode(key));
    Ok(())
}

/// Passkeys on the console's hostname, emailed links and GitHub back to the console.
fn sign_in_config(cfg: &Config) -> floor_identity::signin::SignInConfig {
    let mut c = floor_identity::signin::SignInConfig::for_issuer(&cfg.server.public_url);
    // The admin panel is the same console on another host: links from its pages must come back
    // there, so its origin is allowed too. The app's stays first (GitHub's fallback origin).
    for o in cfg
        .sign_in
        .console_origins
        .iter()
        .chain(cfg.server.admin_url.iter())
    {
        let o = floor_identity::signin::origin_of(o);
        if !c.origins.contains(&o) {
            c.origins.push(o);
        }
    }
    c.passkeys = cfg.sign_in.passkeys;
    if let Some(rp) = &cfg.sign_in.passkey_rp_id {
        c.rp_id = rp.clone();
    }
    c.github = cfg
        .sign_in
        .github
        .as_ref()
        .map(|g| floor_identity::signin::GithubSignIn {
            client_id: g.client_id.clone(),
            client_secret: g.client_secret.expose().to_owned(),
            web_url: g.web_url.clone(),
            api_url: g.api_url.clone(),
        });
    c
}
