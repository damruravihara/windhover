use crate::db::{accent_for, message_id_list, parse_contact_list, parse_partial_contacts, Thread};
use crate::error::{AppError, AppResult};
use crate::models::{Account, Attachment, Contact, IncomingMessage, OutgoingAttachment, SendInput};
use crate::text::{make_snippet, plain_to_html, strip_html_text};
use base64::Engine as _;
use chrono::Utc;
use futures_util::stream::{FuturesUnordered, StreamExt};
use lettre::message::header::ContentType;
use lettre::message::{
    Attachment as LettreAttachment, Mailbox, Message, MessageBuilder, MultiPart,
};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::transport::smtp::AsyncSmtpTransportBuilder;
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mailparse::{DispositionType, MailHeaderMap, ParsedMail};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

pub type ImapSession = async_imap::Session<ImapStream>;
pub type ImapStream = tokio_rustls::client::TlsStream<TcpStream>;
/// An attachment with its contents.
pub type MailFile = (Attachment, Vec<u8>);

pub type InlineImages = std::collections::HashMap<String, String>;
pub(crate) const IMAGE_BUDGET: usize = 5 * 1024 * 1024;

pub(crate) fn requested_cid<'a>(header: &'a str, ids: &[String]) -> Option<&'a str> {
    let id = header.trim().trim_start_matches('<').trim_end_matches('>');
    (!id.is_empty() && id.len() <= 512 && ids.iter().take(32).any(|wanted| wanted == id))
        .then_some(id)
}

pub(crate) fn collect_images(
    part: &ParsedMail<'_>,
    ids: &[String],
    images: &mut InlineImages,
    remaining: &mut usize,
) {
    let mime = part.ctype.mimetype.to_ascii_lowercase();
    if mime.starts_with("multipart/") {
        for child in &part.subparts {
            collect_images(child, ids, images, remaining);
        }
        return;
    }
    let Some(header) = part.headers.get_first_value("Content-ID") else {
        return;
    };
    let Some(id) = requested_cid(&header, ids) else {
        return;
    };
    if let Some(previous) = images.get_mut(id) {
        previous.clear();
        return;
    }
    // Reserve even unsupported parts so a duplicate ID never selects an arbitrary part.
    images.insert(id.to_owned(), String::new());
    if !mime.starts_with("image/") || *remaining == 0 || part.raw_bytes.len() > IMAGE_BUDGET * 2 {
        return;
    }
    let Ok(bytes) = part.get_body_raw() else {
        return;
    };
    if bytes.len() > *remaining {
        return;
    }
    // Never interpolate a sender-controlled MIME type into the data URL.
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return;
    };
    *remaining -= bytes.len();
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    images.insert(id.to_owned(), format!("data:{mime};base64,{data}"));
}

pub fn inline_images(raw: &[u8], ids: &[String]) -> AppResult<InlineImages> {
    let parsed =
        mailparse::parse_mail(raw).map_err(|e| mail_error("Could not read the message", e))?;
    let mut images = InlineImages::new();
    let mut remaining = IMAGE_BUDGET;
    collect_images(&parsed, ids, &mut images, &mut remaining);
    images.retain(|_, url| !url.is_empty());
    Ok(images)
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long one address may stay silent before the next is tried as well.
const NEXT_ADDRESS_DELAY: Duration = Duration::from_millis(250);
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(35);
/// Long enough for 20 MB of files on a slow line. Giving up too early would
/// invite a second copy of a message that did go out.
const SEND_TIMEOUT: Duration = Duration::from_secs(300);

// Rustls marks the ring provider as deprecated in favour of post-quantum
// capable backends. Windhover keeps ring here because it builds cleanly with the
// MSVC toolchain and is shared with lettre's rustls feature set.
#[allow(deprecated)]
fn ensure_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[allow(deprecated)]
fn tls_config() -> Arc<ClientConfig> {
    ensure_crypto_provider();
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the ring provider supports the default TLS versions");
    Arc::new(builder.with_root_certificates(roots).with_no_client_auth())
}

/// How an account proves who it is.
pub enum Credential {
    Password(String),
    /// A short-lived OAuth access token, presented with XOAUTH2.
    AccessToken(String),
}

struct XOAuth2 {
    response: Option<String>,
}

impl async_imap::Authenticator for XOAuth2 {
    type Response = String;

    // async-imap base64-encodes what is returned. A second challenge is the
    // server explaining a refusal; it expects an empty answer.
    fn process(&mut self, _challenge: &[u8]) -> String {
        self.response.take().unwrap_or_default()
    }
}

async fn authenticate_xoauth2<T>(
    mut client: async_imap::Client<T>,
    username: &str,
    token: &str,
) -> AppResult<async_imap::Session<T>>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    // Unlike LOGIN, AUTHENTICATE does not skip the greeting by itself.
    client
        .read_response()
        .await
        .map_err(|e| mail_error("The IMAP server did not greet Windhover", e))?
        .ok_or_else(|| AppError::Mail("The IMAP server closed the connection.".into()))?;
    let response = format!("user={username}\x01auth=Bearer {token}\x01\x01");
    client
        .authenticate(
            "XOAUTH2",
            XOAuth2 {
                response: Some(response),
            },
        )
        .await
        .map_err(|(e, _client)| sign_in_error(e, "Check that IMAP is turned on for this mailbox."))
}

fn sign_in_error(error: async_imap::error::Error, advice: &str) -> AppError {
    use async_imap::error::Error;
    match error {
        Error::No(_) | Error::Bad(_) => {
            AppError::SignIn(format!("The IMAP sign-in was rejected. {advice}"))
        }
        _ => AppError::Mail("The IMAP connection failed during sign-in. Try again.".into()),
    }
}

fn mail_error(context: &str, error: impl std::fmt::Display) -> AppError {
    AppError::Mail(format!("{context}: {error}"))
}

/// Alternates IPv6 and IPv4, starting with the kind the system prefers.
fn alternate_families(addresses: impl Iterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let mut addresses = addresses.peekable();
    let ipv6_first = addresses.peek().is_some_and(SocketAddr::is_ipv6);
    let (preferred, other): (Vec<_>, Vec<_>) =
        addresses.partition(|address| address.is_ipv6() == ipv6_first);
    let mut other = other.into_iter();
    let mut ordered = Vec::new();
    for address in preferred {
        ordered.push(address);
        ordered.extend(other.next());
    }
    ordered.extend(other);
    ordered
}

/// Returns the first connection to succeed. A silent address can take longer to
/// fail than the whole connection may last, so the others cannot wait for it.
async fn first_connected<T, F>(
    addresses: Vec<SocketAddr>,
    connect: impl Fn(SocketAddr) -> F,
) -> io::Result<T>
where
    F: Future<Output = io::Result<T>>,
{
    let mut waiting = addresses.into_iter();
    let mut attempts = FuturesUnordered::new();
    let mut failure = io::Error::new(io::ErrorKind::NotFound, "the server has no address");
    loop {
        if let Some(address) = waiting.next() {
            attempts.push(connect(address));
        }
        tokio::select! {
            finished = attempts.next() => match finished {
                Some(Ok(connection)) => return Ok(connection),
                Some(Err(error)) => failure = error,
                None => return Err(failure),
            },
            _ = tokio::time::sleep(NEXT_ADDRESS_DELAY), if waiting.len() > 0 => {}
        }
    }
}

async fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let addresses = tokio::net::lookup_host((host, port)).await?;
    first_connected(alternate_families(addresses), TcpStream::connect).await
}

pub async fn connect_imap(
    host: &str,
    port: u16,
    username: &str,
    credential: &Credential,
) -> AppResult<ImapSession> {
    let host = host.trim();
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err(AppError::Validation(
            "The IMAP server name is not valid.".into(),
        ));
    }

    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, connect_tcp(host, port))
        .await
        .map_err(|_| AppError::Mail(format!("Timed out connecting to {host}:{port}.")))?
        .map_err(|e| mail_error("Could not connect to the IMAP server", e))?;

    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| AppError::Validation("The IMAP server name is not valid.".into()))?;
    let tls = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TlsConnector::from(tls_config()).connect(server_name, tcp),
    )
    .await
    .map_err(|_| AppError::Mail(format!("Timed out securing the connection to {host}.")))?
    .map_err(|e| mail_error("The secure IMAP connection failed", e))?;

    let client = async_imap::Client::new(tls);
    let sign_in = async {
        match credential {
            // async-imap reads the server greeting as part of login, skipping
            // untagged responses until LOGIN is acknowledged.
            Credential::Password(password) => {
                client
                    .login(username, password)
                    .await
                    .map_err(|(e, _client)| {
                        sign_in_error(e, "Check the server, username, and app password.")
                    })
            }
            Credential::AccessToken(token) => authenticate_xoauth2(client, username, token).await,
        }
    };
    tokio::time::timeout(COMMAND_TIMEOUT, sign_in)
        .await
        .map_err(|_| AppError::Mail("Timed out waiting for the IMAP sign-in.".into()))?
}

/// Check credentials without downloading any mail. Uses implicit TLS (993).
pub async fn verify_imap(
    host: &str,
    port: u16,
    username: &str,
    credential: &Credential,
) -> AppResult<()> {
    let mut session = connect_imap(host, port, username, credential).await?;
    let selected = tokio::time::timeout(COMMAND_TIMEOUT, session.select("INBOX")).await;
    match selected {
        Ok(Ok(_mailbox)) => {}
        Ok(Err(e)) => {
            let _ = session.logout().await;
            return Err(mail_error("Signed in, but INBOX could not be opened", e));
        }
        Err(_) => {
            let _ = session.logout().await;
            return Err(AppError::Mail("Timed out opening INBOX.".into()));
        }
    }
    let _ = session.logout().await;
    Ok(())
}

fn parse_header_contacts(parsed: &ParsedMail<'_>, name: &str) -> Vec<Contact> {
    parsed
        .headers
        .get_first_value(name)
        .map(|raw| parse_contact_list(&raw))
        .unwrap_or_default()
}

fn collect_parts<'a>(
    part: &ParsedMail<'a>,
    text_parts: &mut Vec<String>,
    html_parts: &mut Vec<String>,
    attachments: &mut Vec<MailFile>,
) {
    let mime = part.ctype.mimetype.to_ascii_lowercase();
    if mime.starts_with("multipart/") {
        for subpart in &part.subparts {
            collect_parts(subpart, text_parts, html_parts, attachments);
        }
        return;
    }

    let (filename, is_body_text) = part_role(part);
    if is_body_text {
        if let Ok(body) = part.get_body() {
            if !body.trim().is_empty() {
                if mime == "text/html" {
                    html_parts.push(body);
                } else {
                    text_parts.push(body.trim_end_matches(['\r', '\n']).to_string());
                }
            }
        }
        return;
    }

    if let Some(name) = filename {
        let bytes = part.get_body_raw().unwrap_or_default();
        let size = bytes.len() as u64;
        attachments.push((Attachment { name, size, mime }, bytes));
    }
}

pub(crate) fn part_role(part: &ParsedMail<'_>) -> (Option<String>, bool) {
    let mime = part.ctype.mimetype.to_ascii_lowercase();
    let disposition = part.get_content_disposition();
    let filename = disposition
        .params
        .get("filename")
        .cloned()
        .or_else(|| part.ctype.params.get("name").cloned())
        .filter(|name| !name.trim().is_empty());
    let explicit_attachment = disposition.disposition == DispositionType::Attachment;
    let is_body_text =
        (mime == "text/plain" || mime == "text/html") && !explicit_attachment && filename.is_none();

    (filename, is_body_text)
}

/// The files of a message, in the order `parse_rfc822` lists them, along with
/// its Message-ID so the caller can check it downloaded the right message.
pub fn extract_files(raw: &[u8]) -> AppResult<(String, Vec<MailFile>)> {
    let parsed =
        mailparse::parse_mail(raw).map_err(|e| mail_error("Could not read the message", e))?;
    let mut files = Vec::new();
    collect_parts(&parsed, &mut Vec::new(), &mut Vec::new(), &mut files);
    let message_id = parsed.headers.get_first_value("Message-ID");
    Ok((message_id.unwrap_or_default().trim().to_string(), files))
}

fn message_ids(parsed: &ParsedMail<'_>, header: &str) -> String {
    message_id_list(&parsed.headers.get_first_value(header).unwrap_or_default()).join(" ")
}

/// Parse one RFC 5322 message into the shape stored by the local index.
pub fn parse_rfc822(
    raw: &[u8],
    remote_uid: u32,
    is_read: bool,
    is_starred: bool,
) -> AppResult<IncomingMessage> {
    let parsed = mailparse::parse_mail(raw)
        .map_err(|e| AppError::Mail(format!("Could not parse an incoming message: {e}")))?;

    Ok(index_message(parsed, remote_uid, is_read, is_starred))
}

/// The index consumes leaf parts in MIME order. A header-only leaf must
/// never stand in for readable text if the server misreported its role.
pub(crate) fn index_sections(
    header: &[u8],
    leaves: &[(Vec<u8>, bool)],
    uid: u32,
    read: bool,
    starred: bool,
) -> Option<IncomingMessage> {
    let mut root = mailparse::parse_mail(header).ok()?;
    let multipart = root
        .ctype
        .mimetype
        .to_ascii_lowercase()
        .starts_with("multipart/");
    if multipart == leaves.is_empty()
        || !root.subparts.is_empty()
        || (leaves.is_empty() && part_role(&root).1)
    {
        return None;
    }
    for (raw, downloaded) in leaves {
        let leaf = mailparse::parse_mail(raw).ok()?;
        if leaf
            .ctype
            .mimetype
            .to_ascii_lowercase()
            .starts_with("multipart/")
            || (!downloaded && part_role(&leaf).1)
        {
            return None;
        }
        root.subparts.push(leaf);
    }
    Some(index_message(root, uid, read, starred))
}

fn index_message(
    parsed: ParsedMail<'_>,
    remote_uid: u32,
    is_read: bool,
    is_starred: bool,
) -> IncomingMessage {
    let mut subject = parsed
        .headers
        .get_first_value("Subject")
        .unwrap_or_default()
        .trim()
        .to_string();
    if subject.is_empty() {
        subject = "(No subject)".into();
    }

    let from = parse_header_contacts(&parsed, "From");
    let (from_name, from_email) = match from.into_iter().next() {
        Some(contact) => (contact.name, contact.email),
        None => (
            "Unknown sender".to_string(),
            "unknown@unknown.invalid".to_string(),
        ),
    };
    let to = parse_header_contacts(&parsed, "To");
    let cc = parse_header_contacts(&parsed, "Cc");
    let bcc = parse_header_contacts(&parsed, "Bcc");

    let now = Utc::now().timestamp_millis();
    let timestamp = parsed
        .headers
        .get_first_value("Date")
        .and_then(|raw_date| mailparse::dateparse(&raw_date).ok())
        .map(|seconds| seconds * 1000)
        .filter(|millis| *millis > 315_532_800_000 && *millis < now + 86_400_000)
        .unwrap_or(now);

    let mut text_parts = Vec::new();
    let mut html_parts = Vec::new();
    let mut attachments = Vec::new();
    collect_parts(&parsed, &mut text_parts, &mut html_parts, &mut attachments);
    let attachments = attachments.into_iter().map(|(file, _)| file).collect();

    let text_from_parts = text_parts.join("\n\n");
    let html = if html_parts.is_empty() {
        plain_to_html(&text_from_parts)
    } else {
        html_parts.join("\n")
    };
    let mut body_text = text_from_parts.trim().to_string();
    if body_text.is_empty() {
        body_text = strip_html_text(&html);
    }
    if body_text.is_empty() {
        body_text = subject.clone();
    }

    let message_id = parsed
        .headers
        .get_first_value("Message-ID")
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| format!("synth:{timestamp}:{from_email}:{subject}"));

    IncomingMessage {
        folder: "inbox".into(),
        remote_uid,
        message_id,
        from_name,
        from_email: from_email.clone(),
        to,
        cc,
        bcc,
        subject,
        snippet: make_snippet(&body_text),
        body_html: html,
        body_text,
        timestamp,
        is_read,
        is_starred,
        accent: accent_for(&from_email),
        attachments,
        in_reply_to: message_ids(&parsed, "In-Reply-To"),
        references: message_ids(&parsed, "References"),
        reply_to: parse_header_contacts(&parsed, "Reply-To"),
    }
}

fn add_thread(builder: MessageBuilder, thread: Option<&Thread>) -> MessageBuilder {
    match thread {
        Some(thread) => builder
            .in_reply_to(thread.parent.clone())
            .references(thread.references.clone()),
        None => builder,
    }
}

fn build_outgoing(
    account: &Account,
    input: &SendInput,
    message_id: &str,
    thread: Option<&Thread>,
) -> AppResult<Message> {
    let to = parse_contact_list(&input.to);
    if to.is_empty() {
        return Err(AppError::Validation(
            "Add at least one valid recipient before sending.".into(),
        ));
    }

    let from_address = account
        .email
        .parse::<lettre::Address>()
        .map_err(|e| AppError::Validation(format!("The account email address is invalid: {e}")))?;
    let mut builder = Message::builder()
        .from(Mailbox::new(Some(account.owner_name.clone()), from_address))
        .subject(input.subject.trim().to_string())
        .message_id(Some(message_id.to_string()));
    for contact in &to {
        let address = contact
            .email
            .parse::<lettre::Address>()
            .map_err(|e| AppError::Validation(format!("Invalid recipient address: {e}")))?;
        builder = builder.to(Mailbox::new(Some(contact.name.clone()), address));
    }
    for contact in parse_contact_list(&input.cc) {
        let address = contact
            .email
            .parse::<lettre::Address>()
            .map_err(|e| AppError::Validation(format!("Invalid Cc address: {e}")))?;
        builder = builder.cc(Mailbox::new(Some(contact.name), address));
    }
    for contact in parse_contact_list(&input.bcc) {
        let address = contact
            .email
            .parse::<lettre::Address>()
            .map_err(|e| AppError::Validation(format!("Invalid Bcc address: {e}")))?;
        builder = builder.bcc(Mailbox::new(Some(contact.name), address));
    }

    add_body(add_thread(builder, thread), &input.body, &input.attachments)
}

/// An unfinished message for the server's Drafts folder. Recipients still being
/// typed are left out of it; Windhover's own copy keeps the exact text.
pub fn build_draft(
    account: &Account,
    input: &SendInput,
    message_id: &str,
    thread: Option<&Thread>,
) -> AppResult<Vec<u8>> {
    let from = account
        .email
        .parse::<lettre::Address>()
        .map_err(|e| AppError::Validation(format!("The account email address is invalid: {e}")))?;
    let recipients = |raw: &str| {
        parse_partial_contacts(raw)
            .into_iter()
            .filter_map(|contact| {
                Some(Mailbox::new(
                    Some(contact.name),
                    contact.email.parse().ok()?,
                ))
            })
            .collect::<Vec<_>>()
    };
    // Only SMTP uses the envelope, but one is required even without recipients.
    let envelope = lettre::address::Envelope::new(Some(from.clone()), vec![from.clone()])
        .map_err(|e| mail_error("Could not assemble the draft", e))?;
    let mut builder = Message::builder()
        .from(Mailbox::new(Some(account.owner_name.clone()), from))
        .subject(input.subject.trim().to_string())
        .message_id(Some(message_id.to_string()))
        .envelope(envelope)
        .keep_bcc();
    for mailbox in recipients(&input.to) {
        builder = builder.to(mailbox);
    }
    for mailbox in recipients(&input.cc) {
        builder = builder.cc(mailbox);
    }
    for mailbox in recipients(&input.bcc) {
        builder = builder.bcc(mailbox);
    }
    add_body(add_thread(builder, thread), &input.body, &input.attachments)
        .map(|message| message.formatted())
}

fn add_body(
    builder: MessageBuilder,
    body: &str,
    attachments: &[OutgoingAttachment],
) -> AppResult<Message> {
    if attachments.is_empty() {
        return builder
            .header(ContentType::TEXT_PLAIN)
            .body(body.to_string())
            .map_err(|e| mail_error("Could not assemble the email", e));
    }

    let mut multipart = MultiPart::mixed().multipart(MultiPart::alternative_plain_html(
        body.to_string(),
        plain_to_html(body),
    ));
    for attachment in attachments {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&attachment.data_base64)
            .map_err(|_| AppError::Validation("An attachment could not be decoded.".into()))?;
        let content_type = ContentType::parse(&attachment.mime).unwrap_or(ContentType::TEXT_PLAIN);
        multipart = multipart
            .singlepart(LettreAttachment::new(attachment.name.clone()).body(bytes, content_type));
    }
    builder
        .multipart(multipart)
        .map_err(|e| mail_error("Could not assemble the email", e))
}

/// The library would try the server's addresses one at a time, so it is given one
/// that answers. The certificate must still match the server's name.
fn smtp_builder(
    address: IpAddr,
    port: u16,
    server: TlsParameters,
    implicit_tls: bool,
) -> AsyncSmtpTransportBuilder {
    let tls = if implicit_tls {
        Tls::Wrapper(server)
    } else {
        Tls::Required(server)
    };
    AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(address.to_string())
        .port(port)
        .tls(tls)
}

/// Send through SMTP. Port 465 uses implicit TLS; every other port requires
/// STARTTLS, so Windhover never sends credentials or mail over a plain link.
pub async fn send_smtp(
    account: &Account,
    credential: &Credential,
    input: &SendInput,
    message_id: &str,
    thread: Option<&Thread>,
) -> AppResult<Vec<u8>> {
    ensure_crypto_provider();
    let email = build_outgoing(account, input, message_id, thread)?;
    let raw = email.formatted();
    let (host, port) = (account.smtp_host.as_str(), account.smtp_port);
    let server = TlsParameters::new(host.into())
        .map_err(|e| mail_error("The SMTP server name is not valid", e))?;
    let address = tokio::time::timeout(CONNECT_TIMEOUT, connect_tcp(host, port))
        .await
        .map_err(|_| AppError::Mail(format!("Timed out connecting to {host}:{port}.")))?
        .and_then(|connection| connection.peer_addr())
        .map_err(|e| mail_error("Could not connect to the SMTP server", e))?
        .ip();

    let builder = smtp_builder(address, port, server, port == 465);
    let transport = match credential {
        Credential::Password(password) => {
            builder.credentials(Credentials::new(account.username.clone(), password.clone()))
        }
        Credential::AccessToken(token) => builder
            .credentials(Credentials::new(account.username.clone(), token.clone()))
            .authentication(vec![Mechanism::Xoauth2]),
    }
    .build();

    tokio::time::timeout(SEND_TIMEOUT, transport.send(email))
        .await
        .map_err(|_| AppError::Mail("Timed out sending through SMTP.".into()))?
        .map_err(|e| mail_error("SMTP send failed", e))?;
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_images_require_requested_unique_ids_and_raster_bytes() {
        let mut raw = String::from("Content-Type: multipart/related; boundary=x\r\n\r\n");
        for (id, data) in [
            ("logo@test.example", "R0lGODlh"),
            ("duplicate", "R0lGODlh"),
            ("duplicate", "R0lGODlh"),
            ("unreferenced", "R0lGODlh"),
            ("fake", "PHN2Zy8+"),
        ] {
            raw.push_str(&format!("--x\r\nContent-Type: image/png\r\nContent-ID: <{id}>\r\nContent-Transfer-Encoding: base64\r\n\r\n{data}\r\n"));
        }
        raw.push_str("--x--\r\n");
        let ids = [
            "logo@test.example".into(),
            "duplicate".into(),
            "fake".into(),
        ];
        let images = inline_images(raw.as_bytes(), &ids).unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(
            images["logo@test.example"],
            "data:image/gif;base64,R0lGODlh"
        );
        assert!(extract_files(raw.as_bytes()).unwrap().1.is_empty());
        let mut budget = 5;
        let mut limited = InlineImages::new();
        collect_images(
            &mailparse::parse_mail(raw.as_bytes()).unwrap(),
            &ids,
            &mut limited,
            &mut budget,
        );
        assert!(limited.values().all(String::is_empty));
    }

    #[test]
    fn rejected_credentials_pause_sync_but_a_lost_connection_does_not() {
        use crate::error::SyncFailure;
        use async_imap::error::Error;
        let failure = |error| {
            serde_json::to_value(SyncFailure::from(sign_in_error(error, "Try again."))).unwrap()
        };
        let rejected = failure(Error::No("untrusted server reply".into()));
        assert_eq!(rejected["needsSignIn"], true);
        assert!(!rejected.to_string().contains("untrusted server reply"));
        assert_eq!(failure(Error::ConnectionLost)["needsSignIn"], false);
    }

    fn multipart_fixture() -> Vec<u8> {
        let raw = concat!(
            "From: Mira Patel <mira@halcyonfield.example>\r\n",
            "To: Avery Lane <avery@windhover.example>\r\n",
            "Cc: Jonah Reyes <jonah@halcyonfield.example>\r\n",
            "Subject: A multipart test message\r\n",
            "Date: Tue, 17 Mar 2026 10:30:00 +0000\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"outer-boundary\"\r\n",
            "\r\n",
            "--outer-boundary\r\n",
            "Content-Type: multipart/alternative; boundary=\"inner-boundary\"\r\n",
            "\r\n",
            "--inner-boundary\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "Hello Avery,\r\nThis is the plain-text version.\r\n",
            "--inner-boundary\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<p>Hello Avery,</p><p>This is the <strong>rich</strong> version.</p>\r\n",
            "--inner-boundary--\r\n",
            "--outer-boundary\r\n",
            "Content-Type: text/plain; name=\"note.txt\"\r\n",
            "Content-Disposition: attachment; filename=\"note.txt\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "SGVsbG8gZnJvbSB0aGUgYXR0YWNobWVudC4=\r\n",
            "--outer-boundary--\r\n",
        );
        raw.as_bytes().to_vec()
    }

    /// Plays the server side of XOAUTH2 over an in-memory connection.
    async fn run_xoauth2(accept: bool) -> (bool, String) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (client_side, server_side) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut server = BufReader::new(server_side);
            server.write_all(b"* OK ready\r\n").await.unwrap();
            let mut command = String::new();
            server.read_line(&mut command).await.unwrap();
            let tag = command.split(' ').next().unwrap().to_string();
            assert!(command.ends_with("AUTHENTICATE XOAUTH2\r\n"));
            server.write_all(b"+ \r\n").await.unwrap();
            let mut response = String::new();
            server.read_line(&mut response).await.unwrap();
            if accept {
                let done = format!("{tag} OK done\r\n");
                server.write_all(done.as_bytes()).await.unwrap();
            } else {
                server
                    .write_all(b"+ eyJzdGF0dXMiOiI0MDAifQ==\r\n")
                    .await
                    .unwrap();
                let mut empty = String::new();
                server.read_line(&mut empty).await.unwrap();
                assert_eq!(empty, "\r\n");
                let done = format!("{tag} NO refused\r\n");
                server.write_all(done.as_bytes()).await.unwrap();
            }
            response.trim_end().to_string()
        });
        let client = async_imap::Client::new(client_side);
        let signed_in = tokio::time::timeout(
            Duration::from_secs(5),
            authenticate_xoauth2(client, "a@outlook.com", "tok"),
        )
        .await
        .expect("the handshake finishes")
        .is_ok();
        (signed_in, server.await.unwrap())
    }

    fn addresses(list: &[&str]) -> Vec<SocketAddr> {
        list.iter()
            .map(|address| address.parse().unwrap())
            .collect()
    }

    #[test]
    fn server_addresses_alternate_between_ipv6_and_ipv4() {
        let ordered = |list: &[&str]| alternate_families(addresses(list).into_iter());
        assert_eq!(
            ordered(&["[::1]:1", "[::2]:1", "[::3]:1", "1.1.1.1:1", "2.2.2.2:1"]),
            addresses(&["[::1]:1", "1.1.1.1:1", "[::2]:1", "2.2.2.2:1", "[::3]:1"])
        );
        assert_eq!(
            ordered(&["1.1.1.1:1", "[::1]:1", "[::2]:1"]),
            addresses(&["1.1.1.1:1", "[::1]:1", "[::2]:1"])
        );
        let single = ["1.1.1.1:1", "2.2.2.2:1"];
        assert_eq!(ordered(&single), addresses(&single));
        assert!(ordered(&[]).is_empty());
    }

    #[tokio::test]
    async fn a_silent_server_address_does_not_block_the_next_one() {
        let connect = |address: SocketAddr| async move {
            if address.is_ipv6() {
                std::future::pending::<()>().await;
            }
            Ok(address)
        };
        let race = first_connected(addresses(&["[::1]:1", "1.1.1.1:1"]), connect);
        let connected = tokio::time::timeout(Duration::from_secs(10), race).await;
        assert_eq!(connected.unwrap().unwrap(), addresses(&["1.1.1.1:1"])[0]);
    }

    #[tokio::test]
    async fn refused_server_addresses_are_skipped_and_reported() {
        let refuse = |address: SocketAddr| async move {
            if address.port() == 1 {
                return Err(io::Error::from(io::ErrorKind::ConnectionRefused));
            }
            Ok(address)
        };
        // Forty waits of a quarter second would take ten seconds.
        let mut list = vec!["1.1.1.1:1"; 40];
        list.push("2.2.2.2:2");
        let race = first_connected(addresses(&list), refuse);
        let connected = tokio::time::timeout(Duration::from_secs(5), race).await;
        assert_eq!(connected.unwrap().unwrap().port(), 2);

        let refused = first_connected(addresses(&["1.1.1.1:1", "[::1]:1"]), refuse).await;
        assert_eq!(
            refused.unwrap_err().kind(),
            io::ErrorKind::ConnectionRefused
        );
        assert!(first_connected(Vec::new(), refuse).await.is_err());
    }

    /// Tries to send through a local server and returns what the server was sent.
    async fn sent_to_smtp(implicit_tls: bool, offer: &'static str) -> Vec<u8> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        ensure_crypto_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut chunk = [0u8; 4096];
            if !implicit_tls {
                stream.write_all(b"220 ready\r\n").await.unwrap();
            }
            while let Ok(length @ 1..) = stream.read(&mut chunk).await {
                received.extend_from_slice(&chunk[..length]);
                if chunk[0] == 0x16 {
                    break; // The start of a TLS handshake is enough.
                }
                let reply = if chunk.starts_with(b"EHLO") {
                    offer
                } else {
                    "220 go ahead\r\n"
                };
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
            received
        });
        let name = TlsParameters::new("mail.example.test".into()).unwrap();
        let transport = smtp_builder(address.ip(), address.port(), name, implicit_tls)
            .credentials(Credentials::new("avery".into(), "secret".into()))
            .build();
        let envelope = lettre::address::Envelope::new(
            Some("avery@mail.example".parse().unwrap()),
            vec!["mira@mail.example".parse().unwrap()],
        )
        .unwrap();
        let sending = transport.send_raw(&envelope, b"Hello");
        let result = tokio::time::timeout(Duration::from_secs(10), sending).await;
        assert!(result.unwrap().is_err());
        server.await.unwrap()
    }

    fn contains(bytes: &[u8], text: &str) -> bool {
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    }

    #[tokio::test]
    async fn smtp_asks_for_the_server_by_name_when_given_an_address() {
        let implicit = sent_to_smtp(true, "").await;
        assert_eq!(implicit[0], 0x16, "TLS starts at once");
        assert!(contains(&implicit, "mail.example.test"));

        let upgraded = sent_to_smtp(false, "250-hi\r\n250-STARTTLS\r\n250 AUTH PLAIN\r\n").await;
        assert!(contains(&upgraded, "STARTTLS\r\n\x16"));
        assert!(contains(&upgraded, "mail.example.test"));
        assert!(!contains(&upgraded, "AUTH"));
    }

    #[tokio::test]
    async fn smtp_sends_nothing_private_without_tls() {
        let received = sent_to_smtp(false, "250-hi\r\n250 AUTH PLAIN LOGIN\r\n").await;
        assert!(received.starts_with(b"EHLO"));
        for private in ["AUTH", "MAIL", "RCPT", "DATA", "Hello"] {
            assert!(!contains(&received, private), "{private} was sent");
        }
    }

    #[tokio::test]
    async fn xoauth2_sends_the_token_once_encoded() {
        let (signed_in, sent) = run_xoauth2(true).await;
        assert!(signed_in);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(sent)
            .unwrap();
        assert_eq!(decoded, b"user=a@outlook.com\x01auth=Bearer tok\x01\x01");
    }

    #[tokio::test]
    async fn xoauth2_refusal_is_an_error_not_a_hang() {
        assert!(!run_xoauth2(false).await.0);
    }

    #[test]
    fn parses_headers_bodies_and_attachment_metadata() {
        let message = parse_rfc822(&multipart_fixture(), 42, false, true).unwrap();
        assert_eq!(message.remote_uid, 42);
        assert_eq!(message.folder, "inbox");
        assert_eq!(message.from_name, "Mira Patel");
        assert_eq!(message.from_email, "mira@halcyonfield.example");
        assert_eq!(message.to[0].email, "avery@windhover.example");
        assert_eq!(message.cc[0].email, "jonah@halcyonfield.example");
        assert_eq!(message.subject, "A multipart test message");
        assert!(message.body_html.contains("<strong>rich</strong>"));
        assert!(message.body_text.contains("plain-text version"));
        assert_eq!(message.attachments.len(), 1);
        assert_eq!(message.attachments[0].name, "note.txt");
        assert!(message.attachments[0].size > 0);
        assert!(!message.is_read);
        assert!(message.is_starred);
        assert!(!message.snippet.is_empty());
        assert!(message.timestamp > 0);
    }

    #[test]
    fn parses_plain_text_mail_and_falls_back_for_missing_subject() {
        let raw =
            b"From: Sam <sam@example.test>\r\nTo: me@example.test\r\n\r\nShort and sweet.\r\n";
        let message = parse_rfc822(raw, 7, true, false).unwrap();
        assert_eq!(message.subject, "(No subject)");
        assert_eq!(message.body_text, "Short and sweet.");
        assert_eq!(message.body_html, "<p>Short and sweet.</p>");
        assert!(message.to[0].name.eq("me"));
    }

    #[test]
    fn outgoing_builder_includes_attachments() {
        let account = Account {
            id: "test".into(),
            label: "Test".into(),
            owner_name: "Avery Lane".into(),
            email: "avery@windhover.example".into(),
            username: "avery@windhover.example".into(),
            imap_host: "imap.example.test".into(),
            imap_port: 993,
            smtp_host: "smtp.example.test".into(),
            smtp_port: 465,
            auth: "password".into(),
            created_at: 0,
        };
        let input = SendInput {
            account_id: "test".into(),
            to: "Mira <mira@example.test>".into(),
            cc: "Jonah <jonah@example.test>".into(),
            bcc: "Idris <idris@example.test>".into(),
            subject: "Attachment test".into(),
            body: "Hello there.".into(),
            attachments: vec![crate::models::OutgoingAttachment {
                name: "note.txt".into(),
                mime: "text/plain".into(),
                size: 5,
                data_base64: "SGVsbG8=".into(),
            }],
            reply_to_id: None,
            draft_id: None,
        };
        let thread = Thread {
            parent: "<b@x.test>".into(),
            references: "<a@x.test> <b@x.test>".into(),
        };
        let message = build_outgoing(&account, &input, "<id@example.test>", Some(&thread)).unwrap();
        let formatted = String::from_utf8_lossy(&message.formatted()).to_string();
        assert!(formatted.contains("To: Mira <mira@example.test>"));
        assert!(formatted.contains("Cc: Jonah <jonah@example.test>"));
        // Bcc recipients belong in the SMTP envelope, never in the visible
        // message headers.
        assert!(!formatted.contains("Bcc:"));
        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(envelope_recipients.contains(&"mira@example.test".to_string()));
        assert!(envelope_recipients.contains(&"jonah@example.test".to_string()));
        assert!(envelope_recipients.contains(&"idris@example.test".to_string()));
        assert!(formatted.contains("filename=\"note.txt\""));
        assert!(formatted.contains("In-Reply-To: <b@x.test>\r\n"));
        assert!(formatted.contains("References: <a@x.test> <b@x.test>\r\n"));

        // Read back as received mail: the same file, byte for byte.
        let (message_id, files) = extract_files(&message.formatted()).unwrap();
        assert_eq!(message_id, "<id@example.test>");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0.name, "note.txt");
        assert_eq!(files[0].1, b"Hello");
        let received = parse_rfc822(&message.formatted(), 1, false, false).unwrap();
        assert_eq!(received.attachments, [files[0].0.clone()]);
        assert_eq!(received.references, "<a@x.test> <b@x.test>");

        // An unfinished draft is stored as it stands, Bcc included.
        let draft = SendInput {
            to: "mira@example.test, half-typ".into(),
            subject: String::new(),
            attachments: Vec::new(),
            ..input
        };
        let raw = build_draft(&account, &draft, "<d@example.test>", None).unwrap();
        let raw = String::from_utf8(raw).unwrap();
        assert!(raw.contains("mira@example.test"));
        assert!(raw.contains("Bcc: Idris <idris@example.test>"));
        let empty = SendInput {
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            body: String::new(),
            ..draft
        };
        build_draft(&account, &empty, "<e@example.test>", None).unwrap();
    }

    #[test]
    fn reply_to_and_unnamed_header_junk_are_read_safely() {
        let raw = b"From: Shop <noreply@shop.test>\r\nReply-To: Help <help@shop.test>\r\n\
            In-Reply-To: <a@x> (mail from me)\r\nSubject: Hi\r\n\r\nBody\r\n";
        let message = parse_rfc822(raw, 1, false, false).unwrap();
        assert_eq!(message.reply_to[0].email, "help@shop.test");
        assert_eq!(message.in_reply_to, "<a@x>");
    }
}
