//! The encrypted connection (QUIC, over UDP) between a game's players and
//! its server, without accounts, domains or certificates to look after.
//!
//! The server makes itself a new certificate at every start, and players
//! take any: the certificate proves nothing. The join key does. Both ends
//! prove they know it with a code made from the key and a secret only the
//! two ends of this very connection share, so the key itself is never
//! sent, and somebody sitting in between (who would have a different
//! secret with each end) can pass on neither code.

use std::sync::Arc;
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use quinn::rustls;
use quinn::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use quinn::rustls::crypto::{CryptoProvider, verify_tls13_signature};
use quinn::rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use quinn::rustls::{DigitallySignedStruct, SignatureScheme};
use quinn::{Connection, RecvStream};

/// What both ends say they speak, so that nothing else answers.
const PROTOCOL: &[u8] = b"cubiq-game";
/// A connection that says nothing for this long is lost.
const IDLE: Duration = Duration::from_secs(15);

type Error = Box<dyn std::error::Error + Send + Sync>;

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn transport() -> Result<Arc<quinn::TransportConfig>, Error> {
    let mut t = quinn::TransportConfig::default();
    t.max_idle_timeout(Some(IDLE.try_into()?))
        .keep_alive_interval(Some(Duration::from_secs(2)))
        .max_concurrent_bidi_streams(1u8.into())
        .max_concurrent_uni_streams(0u8.into())
        // Old places are worthless: when the line is full, drop them
        // rather than let them queue.
        .datagram_send_buffer_size(16 << 10);
    Ok(Arc::new(t))
}

pub fn server_config() -> Result<quinn::ServerConfig, Error> {
    let cert = rcgen::generate_simple_self_signed(vec!["cubiq".to_string()])?;
    let key = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key.into())?;
    tls.alpn_protocols = vec![PROTOCOL.to_vec()];
    let mut c = quinn::ServerConfig::with_crypto(Arc::new(quinn::crypto::rustls::QuicServerConfig::try_from(tls)?));
    c.transport_config(transport()?);
    Ok(c)
}

pub fn client_config() -> Result<quinn::ClientConfig, Error> {
    let mut tls = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider())))
        .with_no_client_auth();
    tls.alpn_protocols = vec![PROTOCOL.to_vec()];
    let mut c = quinn::ClientConfig::new(Arc::new(quinn::crypto::rustls::QuicClientConfig::try_from(tls)?));
    c.transport_config(transport()?);
    Ok(c)
}

/// Takes any certificate, as the join key is what counts (see [`proof`]);
/// but the server must own the one it shows.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not used".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Which end proves that it knows the join key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Player,
    Server,
}

fn code(conn: &Connection, key: &str, end: End) -> Result<Hmac<sha2::Sha256>, String> {
    let mut secret = [0u8; 32];
    conn.export_keying_material(&mut secret, b"EXPORTER-cubiq-join", b"")
        .map_err(|_| "no shared secret on this connection")?;
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).map_err(|e| e.to_string())?;
    mac.update(match end {
        End::Player => b"player",
        End::Server => b"server",
    });
    mac.update(&secret);
    Ok(mac)
}

/// The proof that `end` knows `key`, good for this connection only.
pub fn proof(conn: &Connection, key: &str, end: End) -> Result<String, String> {
    let b = code(conn, key, end)?.finalize().into_bytes();
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Is `proof` the one `end` would give for `key`?
pub fn proves(conn: &Connection, key: &str, end: End, proof: &str) -> bool {
    let bytes: Option<Vec<u8>> = (proof.len() == 64 && proof.is_ascii())
        .then(|| (0..32).map(|i| u8::from_str_radix(&proof[2 * i..2 * i + 2], 16).ok()).collect())
        .flatten();
    let (Some(b), Ok(mac)) = (bytes, code(conn, key, end)) else {
        return false;
    };
    // Takes the same time however wrong it is.
    mac.verify_slice(&b).is_ok()
}

/// Read one frame (see [`crate::wire`]) with at most these sizes.
pub async fn read_frame(r: &mut RecvStream, max_header: u32, max_blob: u32) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let mut parts = [Vec::new(), Vec::new()];
    for (part, max) in parts.iter_mut().zip([max_header, max_blob]) {
        let mut n = [0u8; 4];
        r.read_exact(&mut n).await?;
        let n = u32::from_le_bytes(n);
        if n > max {
            return Err("message too large".into());
        }
        // Grows as it arrives: a size alone reserves nothing.
        while part.len() < n as usize {
            let at = part.len();
            part.resize((at + (1 << 20)).min(n as usize), 0);
            r.read_exact(&mut part[at..]).await?;
        }
    }
    let [h, b] = parts;
    Ok((h, b))
}
