//! `floor clients`: sign-in clients (OIDC) of a project.

use anyhow::bail;
use clap::{Subcommand, ValueEnum};
use floor::api::{ClientKind, ClientSecret, CreateClient, CreatedClient, OidcClient};
use reqwest::Method;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Clone, Copy, ValueEnum)]
pub enum KindArg {
    /// Browser dashboard (code + PKCE, no secret).
    Web,
    /// Mobile or desktop app (code + PKCE, custom-scheme redirects allowed).
    Native,
    /// Product backend calling with its own identity (client credentials + secret).
    Service,
}

impl From<KindArg> for ClientKind {
    fn from(k: KindArg) -> Self {
        match k {
            KindArg::Web => ClientKind::Web,
            KindArg::Native => ClientKind::Native,
            KindArg::Service => ClientKind::Service,
        }
    }
}

#[derive(Subcommand)]
pub enum ClientsCmd {
    /// The project's sign-in clients (OIDC) and service clients.
    List { project: String },
    /// Register an app. Service clients get a secret, printed once.
    Create {
        project: String,
        /// Global client ID, e.g. gates-dashboard.
        client_id: String,
        #[arg(long)]
        name: String,
        #[arg(long, value_enum)]
        kind: KindArg,
        /// Allowed redirect URI (exact match); repeat for several.
        #[arg(long = "redirect")]
        redirect_uris: Vec<String>,
        /// Where /oauth/logout may send users back to; repeat for several.
        #[arg(long = "logout-redirect")]
        post_logout_redirect_uris: Vec<String>,
    },
    /// Replace a service client's secret. The old one stops working immediately.
    RotateSecret { project: String, client_id: String },
    /// Delete a client: the app or service can't sign anyone in, or get tokens, any more.
    Delete {
        project: String,
        client_id: String,
        #[arg(long)]
        yes: bool,
    },
}

fn kind_label(k: ClientKind) -> &'static str {
    match k {
        ClientKind::Web => "web",
        ClientKind::Native => "native",
        ClientKind::Service => "service",
    }
}

fn print_secret(secret: &str) {
    println!("Client secret (shown once; store it in the product's secrets):");
    println!("  {secret}");
}

pub async fn clients(
    client: &Client,
    endpoint: &str,
    cmd: ClientsCmd,
    json: bool,
) -> anyhow::Result<()> {
    match cmd {
        ClientsCmd::List { project } => {
            let list: Vec<OidcClient> = client
                .get(&format!("/v1/projects/{project}/clients"))
                .await?;
            if json {
                return print_json(&list);
            }
            if list.is_empty() {
                println!("{project} has no sign-in clients yet.");
                return Ok(());
            }
            let rows: Vec<[String; 4]> = list
                .iter()
                .map(|c| {
                    [
                        c.client_id.clone(),
                        kind_label(c.kind).into(),
                        c.name.clone(),
                        c.redirect_uris.join(", "),
                    ]
                })
                .collect();
            print_table(["CLIENT ID", "KIND", "NAME", "REDIRECT URIS"], &rows);
        }
        ClientsCmd::Create {
            project,
            client_id,
            name,
            kind,
            redirect_uris,
            post_logout_redirect_uris,
        } => {
            let created: CreatedClient = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/clients"),
                    &CreateClient {
                        client_id,
                        name,
                        kind: kind.into(),
                        redirect_uris,
                        post_logout_redirect_uris,
                    },
                )
                .await?;
            if json {
                return print_json(&created);
            }
            println!(
                "Created {} ({}) for {project}",
                created.client.client_id,
                kind_label(created.client.kind)
            );
            println!("Issuer: {}", endpoint.trim_end_matches('/'));
            if let Some(secret) = &created.secret {
                print_secret(secret);
            }
        }
        ClientsCmd::RotateSecret { project, client_id } => {
            let s: ClientSecret = client
                .post_empty(&format!(
                    "/v1/projects/{project}/clients/{client_id}/secret"
                ))
                .await?;
            if json {
                return print_json(&s);
            }
            print_secret(&s.secret);
        }
        ClientsCmd::Delete {
            project,
            client_id,
            yes,
        } => {
            if !yes {
                bail!("users of {client_id} won't be able to sign in; re-run with --yes");
            }
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/clients/{client_id}"),
                    None,
                )
                .await?;
            println!("Deleted {client_id}");
        }
    }
    Ok(())
}
