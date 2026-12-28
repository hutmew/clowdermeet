//! TLS for the receiver of `mail.rs`, with a certificate that nobody trusts by themselves.

use std::sync::Arc;

use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

use super::mail::Receiver;

/// TLS from the start. Also returns the certificate in the form that `SSL_CERT_FILE` takes. It is for the host `name`.
pub async fn secure_receiver(name: &str) -> (Receiver, String) {
    let (acceptor, certificate) = certified(name);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let receiver = Receiver::listen(listener, move |stream| {
        let accepting = acceptor.accept(stream);
        async { accepting.await.ok() }
    });
    (receiver.await, certificate)
}

/// The same with STARTTLS.
pub async fn starttls_receiver(name: &str) -> (Receiver, String) {
    let (acceptor, certificate) = certified(name);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let receiver = Receiver::listen_starttls(listener, move |stream| {
        let accepting = acceptor.accept(stream);
        async { accepting.await.ok() }
    });
    (receiver.await, certificate)
}

fn certified(name: &str) -> (TlsAcceptor, String) {
    let own = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
    let provider = Arc::new(aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.cert.der().clone()], PrivateKeyDer::Pkcs8(key))
        .unwrap();
    (TlsAcceptor::from(Arc::new(config)), own.cert.pem())
}
