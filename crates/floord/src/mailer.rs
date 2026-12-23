//! Floor's own email, through notify: sign-in links for the identity module, and what a rollout
//! did while nobody was looking.

use std::sync::Arc;

use floor_identity::signin::{MailFuture, Mailer};
use floor_notify::NotifyState;
use floor_releases::{Listener, RolloutNews};
use floor_webhooks::WebhooksState;

pub struct NotifyMailer(pub NotifyState);

impl Mailer for NotifyMailer {
    fn ready(&self) -> MailFuture<'_> {
        Box::pin(floor_notify::messages::platform_email_ready(&self.0))
    }

    fn send<'a>(
        &'a self,
        to: &'a str,
        subject: &'a str,
        text: &'a str,
        kept_text: &'a str,
    ) -> MailFuture<'a> {
        Box::pin(floor_notify::messages::send_platform_email(
            &self.0, to, subject, text, kept_text, "sign-in",
        ))
    }
}

/// Tells a project when a rollout pauses itself or completes. Its webhooks hear both. One that
/// paused leaves devices waiting until someone looks, so it's also emailed to whoever started
/// it, or to the team's owners when that was a backend, CI or someone who has left.
pub fn rollout_listener(
    webhooks: WebhooksState,
    notify: NotifyState,
    db: sqlx::PgPool,
    public_url: String,
) -> Listener {
    Arc::new(move |news| {
        let (webhooks, notify) = (webhooks.clone(), notify.clone());
        let (db, url) = (db.clone(), public_url.clone());
        Box::pin(async move {
            webhooks
                .emit(&news.project, news.kind, news.data.clone())
                .await;
            if news.kind != "release.paused" {
                return;
            }
            let people = match floor_identity::orgs::emails_to_tell(
                &db,
                &news.project,
                &news.started_by,
            )
            .await
            {
                Ok(people) => people,
                Err(e) => {
                    tracing::warn!(project = %news.project, error = %e, "couldn't look up who to tell about a paused rollout");
                    return;
                }
            };
            let (subject, text) = paused_email(&news, &url);
            for to in people {
                if let Err(e) = floor_notify::messages::send_platform_email(
                    &notify, &to, &subject, &text, &text, "releases",
                )
                .await
                {
                    tracing::warn!(project = %news.project, error = %e, "couldn't email about a paused rollout");
                }
            }
        })
    })
}

fn paused_email(news: &RolloutNews, url: &str) -> (String, String) {
    let d = &news.data;
    let text = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
    let release = format!("{} {}", text("target"), text("version"));
    let subject = format!("{release} stopped rolling out");
    let body = format!(
        "The rollout of {release} in {project} paused itself: {reason}.\n\n\
         {installed} of {total} devices have it, and {failed} failed. The others keep the \
         version they have, and nothing more goes out until you resume or abort it:\n\n\
         {url}/p/{project}/fleet/releases/{id}\n\n\
         Each failure's reason is there, or run:\n\n\
         floor releases show {project} {target}@{version}",
        project = news.project,
        reason = text("reason"),
        installed = d["installed"],
        total = d["total"],
        failed = d["failed"],
        url = url.trim_end_matches('/'),
        id = text("release"),
        target = text("target"),
        version = text("version"),
    );
    (subject, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_paused_email_says_what_happened_and_where_to_look() {
        let news = RolloutNews {
            project: "cold".into(),
            kind: "release.paused",
            started_by: "maya@example.com".into(),
            data: json!({ "release": "01a2", "target": "gateway", "kind": "firmware",
                          "version": "1.2.0", "installed": 21, "failed": 29, "total": 1000,
                          "reason": "29 of 50 attempted devices failed (58% ≥ 10%)" }),
        };
        let (subject, text) = paused_email(&news, "https://floor.test/");
        assert_eq!(subject, "gateway 1.2.0 stopped rolling out");
        for part in [
            "https://floor.test/p/cold/fleet/releases/01a2",
            "21 of 1000 devices have it, and 29 failed",
            "floor releases show cold gateway@1.2.0",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
}
