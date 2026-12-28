//! `floor domains`: a project's own domains.

use clap::Subcommand;
use floor::api::{AddDomain, DomainRecord, ProjectDomain, ProjectDomainState, ProjectDomains};
use reqwest::Method;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum DomainsCmd {
    /// The project's addresses and domains, and how far each is.
    List { project: String },
    /// Add a domain of your own, e.g. app.example.com, and see the DNS records to make: one
    /// proves it's yours, one points it at Floor. For the team's owners.
    Add { project: String, hostname: String },
    /// Look at a domain's DNS records now, and see what's missing. Ends with an error until it
    /// points at Floor.
    Check { project: String, hostname: String },
    /// Take a domain off the project. For the team's owners.
    Remove { project: String, hostname: String },
}

fn state(d: &ProjectDomain) -> &'static str {
    match d.state {
        ProjectDomainState::NeedsProof => "needs proof",
        ProjectDomainState::NeedsDns => "needs DNS",
        ProjectDomainState::Ready => "ready",
        ProjectDomainState::GettingCertificate => "getting certificate",
        ProjectDomainState::CertificateFailed => "certificate failed",
        ProjectDomainState::Live => "live",
        ProjectDomainState::Away => "points elsewhere",
        ProjectDomainState::LetGo => "let go",
    }
}

/// The project owns it and its records lead here.
fn connected(d: &ProjectDomain) -> bool {
    use ProjectDomainState::{Away, LetGo, NeedsDns, NeedsProof};
    !matches!(d.state, NeedsProof | NeedsDns | Away | LetGo)
}

fn show(d: &ProjectDomain) {
    println!("{} ({})", d.hostname, state(d));
    println!("{}", d.message);
    if let Some(e) = &d.certificate_error {
        println!("{e}");
    }
    let dns = d.dns.as_ref();
    let away = !connected(d);
    // Names are as DNS providers take them, without the zone at the end.
    let table = |title: String, records: &[&DomainRecord]| {
        if records.is_empty() {
            return;
        }
        println!("\n{title}");
        let rows: Vec<[String; 3]> = records
            .iter()
            .map(|r| [r.kind.clone(), r.name.clone(), r.value.clone()])
            .collect();
        print_table(["TYPE", "NAME", "VALUE"], &rows);
    };
    let at = match dns.and_then(|c| c.zone.as_deref()) {
        Some(zone) => format!("in {zone}'s DNS"),
        None => "in its DNS".into(),
    };
    if away {
        let remove: Vec<_> = dns.iter().flat_map(|c| &c.remove).collect();
        table(format!("Remove {at}:"), &remove);
    }
    let points = dns.filter(|c| away && c.state != floor::api::DomainState::Valid);
    let add: Vec<_> = d
        .proof
        .iter()
        .chain(points.iter().flat_map(|c| &c.records))
        .collect();
    table(format!("Add {at}:"), &add);
}

pub async fn domains(client: &Client, cmd: DomainsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        DomainsCmd::List { project } => {
            let list: ProjectDomains = client
                .get(&format!("/v1/projects/{project}/domains"))
                .await?;
            if json {
                return print_json(&list);
            }
            if list.domains.is_empty() {
                println!(
                    "No addresses yet. Add a domain with `floor domains add {project} app.example.com`."
                );
                return Ok(());
            }
            let rows: Vec<[String; 3]> = list
                .domains
                .iter()
                .map(|d| [d.hostname.clone(), state(d).into(), d.message.clone()])
                .collect();
            print_table(["DOMAIN", "STATE", ""], &rows);
        }
        DomainsCmd::Add { project, hostname } => {
            let d: ProjectDomain = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/domains"),
                    &AddDomain { hostname },
                )
                .await?;
            if json {
                return print_json(&d);
            }
            show(&d);
            if !connected(&d) {
                println!(
                    "\nThen run `floor domains check {project} {}`, or wait: Floor looks every few minutes.",
                    d.hostname
                );
            }
        }
        DomainsCmd::Check { project, hostname } => {
            let d: ProjectDomain = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/domains/{hostname}/check"),
                    &serde_json::json!({}),
                )
                .await?;
            if json {
                print_json(&d)?;
            } else {
                show(&d);
            }
            if !connected(&d) {
                std::process::exit(1);
            }
        }
        DomainsCmd::Remove { project, hostname } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/domains/{hostname}"),
                    None,
                )
                .await?;
            println!("Removed {hostname} from {project}");
        }
    }
    Ok(())
}
