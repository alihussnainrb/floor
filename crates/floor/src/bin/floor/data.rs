//! `floor db` and `floor cache`: each project's Postgres database and Valkey user.

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Subcommand;
use floor::api::{
    Cache, CacheServer, Connection, CreateDatabase, Database, DatabaseServer, UpdateDatabase,
};
use reqwest::Method;
use sqlx::Connection as _;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum DbCmd {
    /// Every project database, with size and connections.
    List,
    /// The project's database: size, connections and extensions.
    Show { project: String },
    /// Create the project's database and its `<project>_app` role.
    Create {
        project: String,
        /// timescaledb, postgis, vector, pg_trgm, pgcrypto, citext, btree_gist; repeat for several.
        #[arg(long = "ext")]
        extensions: Vec<String>,
        #[arg(long)]
        connection_limit: Option<i32>,
    },
    /// Install more extensions or change the connection limit.
    Update {
        project: String,
        #[arg(long = "ext")]
        extensions: Vec<String>,
        #[arg(long)]
        connection_limit: Option<i32>,
    },
    /// Print the connection URL (password included), e.g. `psql "$(floor db url gates)"`.
    Url { project: String },
    /// Apply a directory of sqlx migrations (`<version>_<name>.sql`) to the project database.
    Migrate {
        project: String,
        #[arg(long, default_value = "migrations")]
        source: PathBuf,
    },
    /// Give the role a new password and print the new URL. Open sessions stay connected.
    RotatePassword { project: String },
    /// Drop the database and its role. Its data is gone for good.
    Delete {
        project: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum CacheCmd {
    /// Valkey and every project's user.
    List,
    /// The project's cache: its user, prefix and memory.
    Show { project: String },
    /// Create the project's Valkey user, confined to keys and channels under `<project>:`.
    Create { project: String },
    /// Print the connection URL (password included).
    Url { project: String },
    /// Give the user a new password and print the new URL.
    RotatePassword { project: String },
    /// Remove the user and every key under the project's prefix.
    Delete {
        project: String,
        #[arg(long)]
        yes: bool,
    },
}

fn size(bytes: Option<i64>) -> String {
    let Some(b) = bytes else {
        return "—".into();
    };
    let b = b as f64;
    match b {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.0} kB", b / 1e3),
    }
}

fn opt(n: Option<i64>) -> String {
    n.map_or("—".into(), |n| n.to_string())
}

fn present(p: Option<bool>) -> &'static str {
    match p {
        Some(true) => "ready",
        Some(false) => "MISSING",
        None => "unknown",
    }
}

fn show_db(d: &Database, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(d);
    }
    println!("Database     {}  (role {})", d.name, d.role);
    println!("Host         {}", d.host);
    println!("Status       {}", present(d.present));
    println!(
        "Extensions   {}",
        if d.extensions.is_empty() {
            "none".into()
        } else {
            d.extensions.join(", ")
        }
    );
    println!("Size         {}", size(d.size_bytes));
    println!(
        "Connections  {} of {}",
        opt(d.connections),
        d.connection_limit
    );
    println!("Created by   {}", d.created_by);
    Ok(())
}

fn print_connection(c: &Connection, json: bool) -> anyhow::Result<()> {
    if json {
        print_json(c)
    } else {
        println!("{}", c.url);
        Ok(())
    }
}

pub async fn db(client: &Client, cmd: DbCmd, json: bool) -> anyhow::Result<()> {
    let base = |p: &str| format!("/v1/projects/{p}/database");
    match cmd {
        DbCmd::List => {
            let s = match client.wide("/v1/admin/databases").await? {
                Some(s) => s,
                // A team sees its own projects' databases, not the server's load.
                None => {
                    let mut each = client
                        .each_project::<DatabaseServer>("databases")
                        .await?
                        .into_iter();
                    let Some(mut s) = each.next() else {
                        bail!("you have no projects yet: floor projects create <slug>");
                    };
                    s.databases.extend(each.flat_map(|o| o.databases));
                    s
                }
            };
            if json {
                return print_json(&s);
            }
            match (&s.version, &s.error) {
                (Some(v), _) if s.connections.is_none() => {
                    println!("Postgres {v} at {}\n", s.host);
                }
                (Some(v), _) => println!(
                    "Postgres {v} at {} · {} of {} connections\n",
                    s.host,
                    opt(s.connections),
                    opt(s.max_connections)
                ),
                (None, Some(e)) => println!("Postgres at {} is unreachable: {e}\n", s.host),
                _ => {}
            }
            let rows: Vec<[String; 6]> = s
                .databases
                .iter()
                .map(|d| {
                    [
                        d.name.clone(),
                        d.role.clone(),
                        d.extensions.join(", "),
                        size(d.size_bytes),
                        format!("{} / {}", opt(d.connections), d.connection_limit),
                        present(d.present).into(),
                    ]
                })
                .collect();
            print_table(
                [
                    "DATABASE",
                    "ROLE",
                    "EXTENSIONS",
                    "SIZE",
                    "CONNECTIONS",
                    "STATUS",
                ],
                &rows,
            );
        }
        DbCmd::Show { project } => {
            let d: Database = client.get(&base(&project)).await?;
            show_db(&d, json)?;
        }
        DbCmd::Create {
            project,
            extensions,
            connection_limit,
        } => {
            let d: Database = client
                .call(
                    Method::POST,
                    &base(&project),
                    &CreateDatabase {
                        extensions,
                        connection_limit,
                    },
                )
                .await?;
            show_db(&d, json)?;
            if !json {
                println!("\nConnection URL: floor db url {project}");
            }
        }
        DbCmd::Update {
            project,
            extensions,
            connection_limit,
        } => {
            let d: Database = client
                .call(
                    Method::PATCH,
                    &base(&project),
                    &UpdateDatabase {
                        add_extensions: (!extensions.is_empty()).then_some(extensions),
                        connection_limit,
                    },
                )
                .await?;
            show_db(&d, json)?;
        }
        DbCmd::Url { project } => {
            let c: Connection = client
                .get(&format!("{}/connection", base(&project)))
                .await?;
            print_connection(&c, json)?;
        }
        DbCmd::Migrate { project, source } => {
            let c: Connection = client
                .get(&format!("{}/connection", base(&project)))
                .await?;
            let migrator = sqlx::migrate::Migrator::new(source.as_path())
                .await
                .with_context(|| format!("reading migrations from {}", source.display()))?;
            let mut conn = sqlx::PgConnection::connect(&c.url)
                .await
                .with_context(|| format!("connecting to {} at {}", c.namespace, c.host))?;
            migrator.run(&mut conn).await?;
            conn.close().await?;
            println!(
                "{} is up to date ({} migrations in {})",
                c.namespace,
                migrator.iter().count(),
                source.display()
            );
        }
        DbCmd::RotatePassword { project } => {
            let c: Connection = client
                .post_empty(&format!("{}/rotate-password", base(&project)))
                .await?;
            print_connection(&c, json)?;
        }
        DbCmd::Delete { project, yes } => {
            if !yes {
                bail!("this drops {project}'s database and all its data; re-run with --yes");
            }
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("{}?confirm={project}", base(&project)),
                    None,
                )
                .await?;
            println!("Dropped {project}'s database");
        }
    }
    Ok(())
}

fn show_cache(c: &Cache, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(c);
    }
    println!("User         {}", c.username);
    println!("Key prefix   {}", c.key_prefix);
    println!("Host         {}", c.host);
    println!("Status       {}", present(c.present));
    println!("Clients      {}", opt(c.clients));
    println!("Created by   {}", c.created_by);
    Ok(())
}

pub async fn cache(client: &Client, cmd: CacheCmd, json: bool) -> anyhow::Result<()> {
    let base = |p: &str| format!("/v1/projects/{p}/cache");
    match cmd {
        CacheCmd::List => {
            let s = match client.wide("/v1/admin/caches").await? {
                Some(s) => s,
                None => {
                    let mut each = client
                        .each_project::<CacheServer>("caches")
                        .await?
                        .into_iter();
                    let Some(mut s) = each.next() else {
                        bail!("you have no projects yet: floor projects create <slug>");
                    };
                    s.caches.extend(each.flat_map(|o| o.caches));
                    s
                }
            };
            if json {
                return print_json(&s);
            }
            if !s.configured {
                println!("Project caches are off: floord has no data.valkey_url");
                return Ok(());
            }
            match (&s.version, &s.error) {
                (Some(v), _) if s.used_memory_bytes.is_none() => {
                    println!("Valkey {v} at {}\n", s.host);
                }
                (Some(v), _) => println!(
                    "Valkey {v} at {} · {} used of {}\n",
                    s.host,
                    size(s.used_memory_bytes),
                    match s.max_memory_bytes {
                        Some(0) | None => "no limit".into(),
                        m => size(m),
                    }
                ),
                (None, Some(e)) => println!("Valkey at {} is unreachable: {e}\n", s.host),
                _ => {}
            }
            let rows: Vec<[String; 4]> = s
                .caches
                .iter()
                .map(|c| {
                    [
                        c.username.clone(),
                        format!("{}*", c.key_prefix),
                        opt(c.clients),
                        present(c.present).into(),
                    ]
                })
                .collect();
            print_table(["USER", "KEYS", "CLIENTS", "STATUS"], &rows);
        }
        CacheCmd::Show { project } => {
            let c: Cache = client.get(&base(&project)).await?;
            show_cache(&c, json)?;
        }
        CacheCmd::Create { project } => {
            let c: Cache = client.post_empty(&base(&project)).await?;
            show_cache(&c, json)?;
            if !json {
                println!("\nConnection URL: floor cache url {project}");
            }
        }
        CacheCmd::Url { project } => {
            let c: Connection = client
                .get(&format!("{}/connection", base(&project)))
                .await?;
            print_connection(&c, json)?;
        }
        CacheCmd::RotatePassword { project } => {
            let c: Connection = client
                .post_empty(&format!("{}/rotate-password", base(&project)))
                .await?;
            print_connection(&c, json)?;
        }
        CacheCmd::Delete { project, yes } => {
            if !yes {
                bail!(
                    "this deletes {project}'s cache user and every key under {project}:; re-run with --yes"
                );
            }
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("{}?confirm={project}", base(&project)),
                    None,
                )
                .await?;
            println!("Deleted {project}'s cache");
        }
    }
    Ok(())
}
