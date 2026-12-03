//! Floor's own email for the identity module (sign-in links), through notify.

use floor_identity::signin::{MailFuture, Mailer};
use floor_notify::NotifyState;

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
