//! Speaks with the mail server.

use anyhow::Context;
use futures_util::future::BoxFuture;
use lettre::message::header::{ContentTransferEncoding, ContentType, HeaderName, HeaderValue};
use lettre::message::{Body, Mailbox, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use url::{Host, Url};

use super::{Mail, MailSecurity, MailSettings, Mailer, SendFailure};
use crate::store::new_id;

/// Each mail has a connection of its own.
pub struct Smtp {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    /// The host of the pages. With it the server introduces itself, and the names of the mails end with it.
    host: ClientId,
}

impl Smtp {
    /// Reads the certificates to trust, once. If there are none it does not fail, but no mail server is trusted then.
    pub fn new(settings: &MailSettings, web_origin: &str) -> anyhow::Result<Self> {
        let pages = Url::parse(web_origin).context("WEB_ORIGIN does not work")?;
        let host = match pages.host().context("WEB_ORIGIN has no host")? {
            Host::Domain(name) => ClientId::Domain(name.to_owned()),
            Host::Ipv4(address) => ClientId::Ipv4(address),
            Host::Ipv6(address) => ClientId::Ipv6(address),
        };
        let parameters = || {
            TlsParameters::new(settings.host.clone())
                .context("cannot prepare TLS for the mail server")
        };
        let tls = match settings.security {
            MailSecurity::StartTls => Tls::Required(parameters()?),
            MailSecurity::Tls => Tls::Wrapper(parameters()?),
            MailSecurity::None => Tls::None,
        };
        let from: Address =
            (settings.from.parse()).context("MAIL_FROM has to be a mail address")?;
        let mut transport =
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(settings.host.as_str())
                .port(settings.port)
                .tls(tls)
                .hello_name(host.clone());
        if let Some(login) = &settings.login {
            let login = Credentials::new(login.user.clone(), login.password.clone());
            transport = transport.credentials(login);
        }
        Ok(Self {
            transport: transport.build(),
            from: Mailbox::new(Some(settings.from_name.clone()), from),
            host,
        })
    }

    fn message(&self, mail: &Mail) -> Result<Message, SendFailure> {
        let refused = |error: &dyn std::fmt::Display| SendFailure::Refused(error.to_string());
        let to: Address = mail.to.parse().map_err(|error| refused(&error))?;
        let text = Body::new_with_encoding(mail.text.clone(), ContentTransferEncoding::Base64);
        let text = text.map_err(|_| SendFailure::Refused("the text cannot be written".into()))?;
        let header = |name, value: &str| {
            HeaderValue::new(HeaderName::new_from_ascii_str(name), value.to_owned())
        };
        Message::builder()
            .from(self.from.clone())
            .to(Mailbox::new(None, to))
            .subject(mail.subject.clone())
            .message_id(Some(format!("<{}@{}>", new_id(), self.host)))
            // So that nobody's note about being on holiday answers.
            .raw_header(header("Auto-Submitted", "auto-generated"))
            .raw_header(header("Content-Language", "ja"))
            .singlepart(
                SinglePart::builder()
                    .header(ContentType::TEXT_PLAIN)
                    .body(text),
            )
            .map_err(|error| refused(&error))
    }
}

impl Mailer for Smtp {
    fn send(&self, mail: &Mail) -> BoxFuture<'_, Result<String, SendFailure>> {
        let message = self.message(mail);
        Box::pin(async move {
            let error = match self.transport.send(message?).await {
                Ok(answer) => return Ok(answer.message().collect::<Vec<_>>().join(" ")),
                Err(error) => error,
            };
            let said = error.to_string();
            if error.is_transient() {
                return Err(SendFailure::Later(said));
            }
            // The crate calls a wrong login permanent too, like an unknown recipient. Only the first of the two is the
            // same for every mail.
            if error.is_permanent() && self.check().await.is_ok() {
                return Err(SendFailure::Refused(said));
            }
            Err(SendFailure::Server(said))
        })
    }

    fn check(&self) -> BoxFuture<'_, Result<(), SendFailure>> {
        Box::pin(async {
            match self.transport.test_connection().await {
                Ok(true) => Ok(()),
                Ok(false) => Err(SendFailure::Server("the connection does not work".into())),
                Err(error) => Err(SendFailure::Server(error.to_string())),
            }
        })
    }
}
