//! `floor users`, `floor orgs`, `floor roles`, `floor invite`, `floor whoami`.

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use floor::api::{
    CreateInvite, CreateOrg, CreateUser, Invited, Link, Me, Org, ProjectRole, RoleDef, RoleInUse,
    SetPassword, SetRoleDefs, SetRoles, UpdateUser, User, UserStatus,
};
use reqwest::Method;
use uuid::Uuid;

use crate::client::Client;
use crate::{fmt_time, print_json, print_table, read_secret};

#[derive(Subcommand)]
pub enum UsersCmd {
    /// Everyone with an account.
    List,
    /// Show one user. Accepts an email or a user ID.
    Show { user: String },
    /// Create a user. Prefer `floor invite`, which gives them a link to choose their password.
    Create {
        #[arg(long)]
        email: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        org: Option<String>,
        /// Their role in --org's team, owner or developer: they use the console and this CLI for
        /// its projects. Without it the account only signs in to products.
        #[arg(long, requires = "org", value_parser = ["owner", "developer"])]
        team_role: Option<String>,
        /// Project role as project:role (e.g. gates:operator); repeat for several.
        #[arg(long = "role", value_parser = parse_role)]
        roles: Vec<ProjectRole>,
        /// Read a password from stdin (or prompt) and set it now.
        #[arg(long)]
        password: bool,
    },
    /// Set a user's password (prompts, or reads stdin). Signs them out everywhere.
    SetPassword { user: String },
    /// Replace a user's project roles. No --role removes all of them.
    Roles {
        user: String,
        #[arg(long = "role", value_parser = parse_role)]
        roles: Vec<ProjectRole>,
    },
    /// Disable a user and sign them out everywhere.
    Disable { user: String },
    /// Let a disabled user sign in again.
    Enable { user: String },
    /// New invite link (invited users) or password-reset link (active users).
    Link { user: String },
    /// Delete a user and their sign-ins for good.
    Delete {
        user: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum OrgsCmd {
    /// Every organization.
    List,
    /// Create an organization.
    Create {
        slug: String,
        #[arg(long)]
        name: String,
    },
    /// Delete an organization.
    Delete { slug: String },
}

#[derive(Subcommand)]
pub enum RolesCmd {
    /// List the roles a project defines.
    List { project: String },
    /// Replace a project's roles. Each as role or role=description. Leaving out a
    /// role that users hold needs --move, the role they get instead.
    Set {
        project: String,
        #[arg(required = true, value_parser = parse_role_def)]
        roles: Vec<RoleDef>,
        /// For a role this list leaves out: old=new.
        #[arg(long = "move", value_parser = parse_role_move)]
        moves: Vec<(String, String)>,
    },
}

#[derive(Args)]
pub struct InviteArgs {
    #[arg(long)]
    email: String,
    #[arg(long)]
    name: String,
    #[arg(long)]
    org: Option<String>,
    /// Their role in --org's team, owner or developer: they use the console and this CLI for
    /// its projects. Without it the account only signs in to products.
    #[arg(long, requires = "org", value_parser = ["owner", "developer"])]
    team_role: Option<String>,
    #[arg(long = "role", value_parser = parse_role)]
    roles: Vec<ProjectRole>,
}

fn parse_role(s: &str) -> Result<ProjectRole, String> {
    match s.split_once(':') {
        Some((project, role)) if !project.is_empty() && !role.is_empty() => Ok(ProjectRole {
            project: project.to_owned(),
            role: role.to_owned(),
        }),
        _ => Err(format!("expected project:role, got {s:?}")),
    }
}

fn parse_role_def(s: &str) -> Result<RoleDef, String> {
    let (role, description) = s.split_once('=').unwrap_or((s, ""));
    if role.is_empty() {
        return Err(format!("expected role or role=description, got {s:?}"));
    }
    Ok(RoleDef {
        role: role.to_owned(),
        description: description.to_owned(),
    })
}

fn parse_role_move(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((old, new)) if !old.is_empty() && !new.is_empty() => Ok((old.into(), new.into())),
        _ => Err(format!("expected old=new, got {s:?}")),
    }
}

/// Accept a user ID or an email address.
async fn resolve(client: &Client, user: &str) -> anyhow::Result<Uuid> {
    if let Ok(id) = user.parse::<Uuid>() {
        return Ok(id);
    }
    let email = user.trim().to_lowercase();
    let users: Vec<User> = client.get("/v1/admin/users").await?;
    users
        .into_iter()
        .find(|u| u.email == email)
        .map(|u| u.id)
        .with_context(|| format!("no user with email {email}"))
}

fn describe_roles(u: &User) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(role) = u.team_role.as_deref().filter(|_| u.customer) {
        parts.push(format!("console ({role})"));
    }
    parts.extend(u.roles.iter().map(|r| format!("{}:{}", r.project, r.role)));
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(", ")
    }
}

fn status_label(u: &User) -> String {
    match u.status {
        UserStatus::Active => "active".into(),
        UserStatus::Disabled => "disabled".into(),
        UserStatus::Invited => match u.invite_expires_at {
            Some(t) => format!("invited (link expires {})", fmt_time(t)),
            None => "invited (link expired)".into(),
        },
    }
}

fn show_user(u: &User, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(u);
    }
    println!("{} <{}>", u.name, u.email);
    println!("  id:      {}", u.id);
    println!(
        "  org:     {}",
        u.org
            .as_ref()
            .map_or("-".to_owned(), |o| format!("{} ({})", o.name, o.slug))
    );
    println!("  access:  {}", describe_roles(u));
    println!("  status:  {}", status_label(u));
    println!(
        "  signed in: {}",
        u.last_sign_in_at.map_or("never".to_owned(), fmt_time)
    );
    Ok(())
}

pub fn print_link(endpoint: &str, link: &Link) {
    let what = match link.kind {
        floor::api::LinkKind::Invite => "Invite",
        floor::api::LinkKind::Reset => "Password-reset",
    };
    println!("{what} link (expires {}):", fmt_time(link.expires_at));
    println!("  {}{}", endpoint.trim_end_matches('/'), link.path);
    println!("Send it to them yourself; Floor emails links once Messaging ships (Phase 4).");
}

pub async fn users(
    client: &Client,
    endpoint: &str,
    cmd: UsersCmd,
    json: bool,
) -> anyhow::Result<()> {
    match cmd {
        UsersCmd::List => {
            let list: Vec<User> = client.get("/v1/admin/users").await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|u| {
                    [
                        u.email.clone(),
                        u.name.clone(),
                        u.org.as_ref().map_or("-".into(), |o| o.slug.clone()),
                        describe_roles(u),
                        status_label(u),
                    ]
                })
                .collect();
            print_table(["EMAIL", "NAME", "ORG", "ACCESS", "STATUS"], &rows);
        }
        UsersCmd::Show { user } => {
            let id = resolve(client, &user).await?;
            show_user(&client.get(&format!("/v1/admin/users/{id}")).await?, json)?;
        }
        UsersCmd::Create {
            email,
            name,
            org,
            team_role,
            roles,
            password,
        } => {
            let password = if password {
                Some(read_secret("New password: ")?)
            } else {
                None
            };
            let body = CreateUser {
                email,
                name,
                org,
                operator: false,
                team_role,
                password,
                roles,
            };
            let u: User = client.call(Method::POST, "/v1/admin/users", &body).await?;
            show_user(&u, json)?;
        }
        UsersCmd::SetPassword { user } => {
            let id = resolve(client, &user).await?;
            let password = read_secret("New password: ")?;
            client
                .no_content(
                    Method::PUT,
                    &format!("/v1/admin/users/{id}/password"),
                    Some(&SetPassword { password }),
                )
                .await?;
            println!("Password set; their existing sessions were signed out.");
        }
        UsersCmd::Roles { user, roles } => {
            let id = resolve(client, &user).await?;
            let u: User = client
                .call(
                    Method::PUT,
                    &format!("/v1/admin/users/{id}/roles"),
                    &SetRoles { roles },
                )
                .await?;
            show_user(&u, json)?;
        }
        UsersCmd::Disable { user } => set_status(client, &user, UserStatus::Disabled, json).await?,
        UsersCmd::Enable { user } => set_status(client, &user, UserStatus::Active, json).await?,
        UsersCmd::Link { user } => {
            let id = resolve(client, &user).await?;
            let link: Link = client
                .post_empty(&format!("/v1/admin/users/{id}/link"))
                .await?;
            if json {
                return print_json(&link);
            }
            print_link(endpoint, &link);
        }
        UsersCmd::Delete { user, yes } => {
            if !yes {
                bail!("deleting a user can't be undone; re-run with --yes");
            }
            let id = resolve(client, &user).await?;
            client
                .no_content::<()>(Method::DELETE, &format!("/v1/admin/users/{id}"), None)
                .await?;
            println!("Deleted {user}");
        }
    }
    Ok(())
}

async fn set_status(
    client: &Client,
    user: &str,
    status: UserStatus,
    json: bool,
) -> anyhow::Result<()> {
    let id = resolve(client, user).await?;
    let body = UpdateUser {
        status: Some(status),
        ..Default::default()
    };
    let u: User = client
        .call(Method::PATCH, &format!("/v1/admin/users/{id}"), &body)
        .await?;
    show_user(&u, json)
}

pub async fn orgs(client: &Client, cmd: OrgsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        OrgsCmd::List => {
            let list: Vec<Org> = client.get("/v1/admin/orgs").await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 4]> = list
                .iter()
                .map(|o| {
                    [
                        o.slug.clone(),
                        o.name.clone(),
                        o.users.to_string(),
                        o.projects.join(", "),
                    ]
                })
                .collect();
            print_table(["SLUG", "NAME", "USERS", "PROJECTS"], &rows);
        }
        OrgsCmd::Create { slug, name } => {
            let o: Org = client
                .call(Method::POST, "/v1/admin/orgs", &CreateOrg { slug, name })
                .await?;
            if json {
                return print_json(&o);
            }
            println!("Created organization {} ({})", o.name, o.slug);
        }
        OrgsCmd::Delete { slug } => {
            client
                .no_content::<()>(Method::DELETE, &format!("/v1/admin/orgs/{slug}"), None)
                .await?;
            println!("Deleted organization {slug}");
        }
    }
    Ok(())
}

pub async fn roles(client: &Client, cmd: RolesCmd, json: bool) -> anyhow::Result<()> {
    let (project, list): (String, Vec<RoleInUse>) = match cmd {
        RolesCmd::List { project } => {
            let list = client.get(&format!("/v1/projects/{project}/roles")).await?;
            (project, list)
        }
        RolesCmd::Set {
            project,
            roles,
            moves,
        } => {
            let list = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{project}/roles"),
                    &SetRoleDefs {
                        roles,
                        replace: moves.into_iter().collect(),
                    },
                )
                .await?;
            (project, list)
        }
    };
    if json {
        return print_json(&list);
    }
    if list.is_empty() {
        println!(
            "{project} defines no roles yet. Add some with `floor roles set {project} admin viewer`."
        );
        return Ok(());
    }
    let rows: Vec<[String; 3]> = list
        .iter()
        .map(|r| [r.role.clone(), r.users.to_string(), r.description.clone()])
        .collect();
    print_table(["ROLE", "USERS", "DESCRIPTION"], &rows);
    Ok(())
}

pub async fn invite(
    client: &Client,
    endpoint: &str,
    args: InviteArgs,
    json: bool,
) -> anyhow::Result<()> {
    let body = CreateInvite {
        email: args.email,
        name: args.name,
        org: args.org,
        operator: false,
        team_role: args.team_role,
        roles: args.roles,
    };
    let invited: Invited = client
        .call(Method::POST, "/v1/admin/invites", &body)
        .await?;
    if json {
        return print_json(&invited);
    }
    println!("Invited {} <{}>", invited.user.name, invited.user.email);
    print_link(endpoint, &invited.link);
    Ok(())
}

pub async fn whoami(client: &Client, json: bool) -> anyhow::Result<()> {
    let me: Me = client.get("/v1/auth/me").await?;
    if json {
        return print_json(&me);
    }
    match me {
        Me::AdminToken => println!("Signed in with the admin token."),
        Me::User { user } => {
            let what = match (&user.org, user.team_role.as_deref()) {
                _ if user.operator => "super admin".to_owned(),
                (Some(org), Some(role)) => format!("{role} in {}", org.name),
                (Some(org), None) => format!("in {}", org.name),
                (None, _) => "no team yet".to_owned(),
            };
            println!("{} <{}>, {what}", user.name, user.email);
        }
    }
    Ok(())
}
