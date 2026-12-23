//! "Sign in with Microsoft": the OAuth 2.0 authorization code flow with PKCE,
//! for a public desktop client. The user signs in on Microsoft's own page in
//! the system browser; Windhover never sees the password. The redirect comes
//! back to a short-lived listener on this computer.

use crate::error::{AppError, AppResult};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const AUTHORITY: &str = "https://login.microsoftonline.com/common/oauth2/v2.0";
const SCOPES: &str = "openid email profile offline_access \
    https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// Windhover's app registration. A public client has no secret, and its ID is
/// visible in every sign-in URL. Set WINDHOVER_MS_CLIENT_ID when building to use
/// another registration.
pub const BUILT_IN_CLIENT_ID: &str = match option_env!("WINDHOVER_MS_CLIENT_ID") {
    Some(id) => id,
    None => "cfcfac0e-aaa0-4cd7-bb20-d33c82591e17",
};

/// What is kept in the operating system's credential store.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredToken {
    pub client_id: String,
    pub refresh_token: String,
}

#[derive(Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
}

pub struct SignedIn {
    pub email: String,
    pub name: String,
    pub access_token: String,
    pub token: StoredToken,
}

fn auth_error(message: impl Into<String>) -> AppError {
    AppError::Mail(message.into())
}

pub fn resolve_client_id(entered: &str) -> AppResult<String> {
    let id = match entered.trim() {
        "" => BUILT_IN_CLIENT_ID.trim(),
        other => other,
    };
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(AppError::Validation(
            "Enter the Application (client) ID of your Microsoft Entra app registration.".into(),
        ));
    }
    Ok(id.to_string())
}

/// Personal Microsoft accounts and Microsoft 365 use different SMTP hosts.
pub fn smtp_host(email: &str) -> &'static str {
    let domain = email.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let personal = ["outlook.", "hotmail.", "live.", "msn."]
        .iter()
        .any(|prefix| domain.starts_with(prefix));
    if personal {
        "smtp-mail.outlook.com"
    } else {
        "smtp.office365.com"
    }
}

fn random_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn authorize_url(client_id: &str, redirect_uri: &str, state: &str, challenge: &str) -> String {
    Url::parse_with_params(
        &format!("{AUTHORITY}/authorize"),
        &[
            ("client_id", client_id),
            ("response_type", "code"),
            ("redirect_uri", redirect_uri),
            ("response_mode", "query"),
            ("scope", SCOPES),
            ("state", state),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
            ("prompt", "select_account"),
        ],
    )
    .expect("the authority URL is valid")
    .into()
}

/// The page where an administrator approves the app for a whole organization.
/// It asks for the same permissions as a sign-in.
pub fn approval_url(client_id: &str) -> String {
    Url::parse_with_params(
        "https://login.microsoftonline.com/organizations/v2.0/adminconsent",
        &[
            ("client_id", client_id),
            ("redirect_uri", "http://localhost"),
            ("scope", SCOPES),
        ],
    )
    .expect("the approval URL is valid")
    .into()
}

/// Whether Microsoft refused because only an administrator may approve the app.
fn needs_approval(error: &str, detail: &str) -> bool {
    error == "consent_required"
        || ["AADSTS90093", "AADSTS90094", "AADSTS90095"]
            .iter()
            .any(|code| detail.contains(code))
}

/// Read one HTTP request line. `None` means it was not our redirect (a favicon
/// request, say), so the listener should keep waiting.
fn read_callback(request_line: &str, state: &str) -> Option<AppResult<String>> {
    let target = request_line.split_whitespace().nth(1)?;
    let url = Url::parse(&format!("http://localhost{target}")).ok()?;
    let get = |key: &str| {
        url.query_pairs()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    };
    let (code, error) = (get("code"), get("error"));
    if code.is_none() && error.is_none() {
        return None;
    }
    if get("state").as_deref() != Some(state) {
        return Some(Err(auth_error(
            "The sign-in reply did not match this request. Please try again.",
        )));
    }
    if let Some(error) = error {
        let detail = get("error_description").unwrap_or_else(|| error.clone());
        if needs_approval(&error, &detail) {
            return Some(Err(auth_error(
                "Your organization has to approve Windhover before you can sign in.",
            )));
        }
        let detail = detail.lines().next().unwrap_or_default();
        return Some(Err(auth_error(format!(
            "Microsoft did not sign you in: {detail}"
        ))));
    }
    code.map(Ok)
}

/// The page the browser shows once Microsoft hands back. It is self-contained,
/// and nothing from the request is ever placed in it.
fn result_page(signed_in: bool) -> String {
    let (state, icon, title, message) = if signed_in {
        (
            "success",
            "M23 37l9 9 18-20",
            "You\u{2019}re signed in",
            "Windhover is connecting your mailbox. You can close this tab and return to the app.",
        )
    } else {
        (
            "error",
            "M26 26l20 20M46 26l-20 20",
            "Sign-in didn\u{2019}t finish",
            "Your account was not added. Close this tab and return to Windhover to try again.",
        )
    };
    include_str!("signin_page.html")
        .replace("{{state}}", state)
        .replace("{{icon}}", icon)
        .replace("{{title}}", title)
        .replace("{{message}}", message)
}

async fn answer(stream: &mut TcpStream, body: &str) {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn wait_for_code(listener: TcpListener, state: &str) -> AppResult<String> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|e| auth_error(format!("The sign-in reply could not be received: {e}")))?;
        let mut buffer = vec![0u8; 16 * 1024];
        let mut length = 0;
        // Read until the request line is complete.
        while length < buffer.len() && !buffer[..length].contains(&b'\n') {
            match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer[length..]))
                .await
            {
                Ok(Ok(read)) if read > 0 => length += read,
                _ => break,
            }
        }
        let request = String::from_utf8_lossy(&buffer[..length]);
        match read_callback(request.lines().next().unwrap_or(""), state) {
            Some(Ok(code)) => {
                answer(&mut stream, &result_page(true)).await;
                return Ok(code);
            }
            Some(Err(error)) => {
                answer(&mut stream, &result_page(false)).await;
                return Err(error);
            }
            None => answer(&mut stream, "Waiting for sign-in.").await,
        }
    }
}

async fn request_token(form: &[(&str, &str)]) -> AppResult<TokenResponse> {
    #[derive(Deserialize)]
    struct Failure {
        error: String,
        #[serde(default)]
        error_description: String,
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| auth_error(format!("Could not prepare the sign-in request: {e}")))?;
    let response = client
        .post(format!("{AUTHORITY}/token"))
        .form(form)
        .send()
        .await
        .map_err(|e| auth_error(format!("Could not reach Microsoft sign-in: {e}")))?;
    if response.status().is_success() {
        return response
            .json()
            .await
            .map_err(|_| auth_error("Microsoft sent a reply Windhover could not read."));
    }
    let detail = match response.json::<Failure>().await {
        Ok(failure) if failure.error == "invalid_grant" => {
            return Err(AppError::SignIn(
                "Your Microsoft sign-in has expired. Sign in again.".into(),
            ));
        }
        Ok(failure) => failure
            .error_description
            .lines()
            .next()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .unwrap_or(failure.error),
        Err(_) => "Microsoft rejected the sign-in request.".to_string(),
    };
    Err(auth_error(detail))
}

/// The signed-in address and name from the ID token. The token arrives straight
/// from Microsoft over TLS, so its signature is not re-checked here.
fn identity(id_token: &str) -> AppResult<(String, String)> {
    #[derive(Deserialize)]
    struct Claims {
        #[serde(default)]
        email: Option<String>,
        #[serde(default)]
        preferred_username: Option<String>,
        #[serde(default)]
        name: Option<String>,
    }
    let claims: Claims = id_token
        .split('.')
        .nth(1)
        .and_then(|part| URL_SAFE_NO_PAD.decode(part).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| auth_error("Microsoft did not say which account signed in."))?;
    // preferred_username is the sign-in name, which is what Exchange expects.
    let email = [claims.preferred_username, claims.email]
        .into_iter()
        .flatten()
        .find(|value| value.contains('@'))
        .ok_or_else(|| auth_error("Microsoft did not return an email address for this account."))?;
    let name = claims
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| email.clone());
    Ok((email, name))
}

/// Run the whole browser sign-in. `open_browser` is given Microsoft's URL.
pub async fn sign_in(
    client_id: &str,
    open_browser: impl FnOnce(&str) -> std::io::Result<()>,
) -> AppResult<SignedIn> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| auth_error(format!("Could not start the sign-in listener: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| auth_error(format!("Could not start the sign-in listener: {e}")))?
        .port();
    let redirect_uri = format!("http://localhost:{port}");
    let state = random_token();
    let verifier = random_token();

    open_browser(&authorize_url(
        client_id,
        &redirect_uri,
        &state,
        &pkce_challenge(&verifier),
    ))
    .map_err(|e| auth_error(format!("Your browser could not be opened: {e}")))?;

    let code = tokio::time::timeout(SIGN_IN_TIMEOUT, wait_for_code(listener, &state))
        .await
        .map_err(|_| auth_error("Sign-in timed out. Please try again."))??;

    let response = request_token(&[
        ("client_id", client_id),
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect_uri),
        ("code_verifier", &verifier),
    ])
    .await?;
    let (email, name) = identity(response.id_token.as_deref().unwrap_or(""))?;
    let refresh_token = response.refresh_token.ok_or_else(|| {
        auth_error("Microsoft did not grant offline access, so Windhover cannot stay signed in.")
    })?;
    Ok(SignedIn {
        email,
        name,
        access_token: response.access_token,
        token: StoredToken {
            client_id: client_id.to_string(),
            refresh_token,
        },
    })
}

/// A fresh access token and how long to use it, plus the credential to store. Microsoft
/// replaces refresh tokens as they are used.
pub async fn refresh(token: &StoredToken) -> AppResult<(String, Duration, StoredToken)> {
    let response = request_token(&[
        ("client_id", &token.client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", &token.refresh_token),
        ("scope", SCOPES),
    ])
    .await?;
    let next = StoredToken {
        client_id: token.client_id.clone(),
        refresh_token: response
            .refresh_token
            .unwrap_or_else(|| token.refresh_token.clone()),
    };
    // Stop using it a minute early so it cannot expire mid-command.
    let lifetime = Duration::from_secs(response.expires_in.unwrap_or(0).saturating_sub(60));
    Ok((response.access_token, lifetime, next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_client_id_is_used_unless_one_is_entered() {
        assert_eq!(resolve_client_id("").unwrap(), BUILT_IN_CLIENT_ID);
        assert!(resolve_client_id("not-an-id").is_err());
    }

    #[test]
    fn pkce_matches_the_rfc_7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_carries_pkce_state_and_mail_scopes() {
        let url = Url::parse(&authorize_url("id", "http://localhost:5000", "st", "ch")).unwrap();
        let get = |key: &str| {
            url.query_pairs()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.into_owned())
                .unwrap()
        };
        assert_eq!(get("redirect_uri"), "http://localhost:5000");
        assert_eq!(get("state"), "st");
        assert_eq!(get("code_challenge_method"), "S256");
        assert!(get("scope").contains("IMAP.AccessAsUser.All"));
        assert!(get("scope").contains("SMTP.Send"));
        assert!(get("scope").contains("offline_access"));
    }

    #[test]
    fn approval_url_asks_for_what_a_sign_in_needs() {
        let url = Url::parse(&approval_url("id")).unwrap();
        assert_eq!(url.path(), "/organizations/v2.0/adminconsent");
        let has = |name: &str, value: &str| url.query_pairs().any(|(k, v)| k == name && v == value);
        assert!(has("client_id", "id"));
        assert!(has("redirect_uri", "http://localhost"));
        assert!(has("scope", SCOPES));
    }

    #[test]
    fn a_blocked_organization_is_explained() {
        let answer = |query: &str| {
            read_callback(&format!("GET /?{query}&state=s1 HTTP/1.1"), "s1")
                .unwrap()
                .unwrap_err()
                .to_string()
        };
        let blocked = "error=access_denied&error_description=AADSTS90094%3A+Admin+consent";
        assert!(answer(blocked).contains("has to approve Windhover"));
        assert!(answer("error=consent_required").contains("has to approve Windhover"));
        let declined = "error=access_denied&error_description=AADSTS65004%3A+User+declined";
        assert!(answer(declined).contains("User declined"));
    }

    #[test]
    fn callback_accepts_only_a_matching_state() {
        let ok = read_callback("GET /?code=abc&state=s1 HTTP/1.1", "s1");
        assert_eq!(ok.unwrap().unwrap(), "abc");
        assert!(read_callback("GET /?code=abc&state=other HTTP/1.1", "s1")
            .unwrap()
            .is_err());
        assert!(read_callback("GET /?code=abc HTTP/1.1", "s1")
            .unwrap()
            .is_err());
        let denied = read_callback(
            "GET /?error=access_denied&error_description=Nope&state=s1 HTTP/1.1",
            "s1",
        );
        assert!(denied.unwrap().unwrap_err().to_string().contains("Nope"));
        assert!(read_callback("GET /favicon.ico HTTP/1.1", "s1").is_none());
    }

    #[test]
    fn identity_is_read_from_the_id_token() {
        let claims =
            URL_SAFE_NO_PAD.encode(r#"{"preferred_username":"a@outlook.com","name":"A B"}"#);
        let (email, name) = identity(&format!("x.{claims}.y")).unwrap();
        assert_eq!((email.as_str(), name.as_str()), ("a@outlook.com", "A B"));
        assert!(identity("garbage").is_err());
    }

    #[test]
    fn smtp_host_depends_on_the_kind_of_account() {
        assert_eq!(smtp_host("a@hotmail.co.uk"), "smtp-mail.outlook.com");
        assert_eq!(smtp_host("a@contoso.com"), "smtp.office365.com");
    }

    #[test]
    fn result_pages_are_complete_and_distinct() {
        let (success, failure) = (result_page(true), result_page(false));
        assert!(success.contains("re signed in</h1>"));
        assert!(failure.contains("t finish</h1>"));
        for page in [success, failure] {
            assert!(!page.contains("{{"));
        }
    }

    /// Talks to a real listener, as the browser redirect would.
    #[tokio::test]
    async fn listener_ignores_noise_then_returns_the_code() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let waiting = tokio::spawn(async move { wait_for_code(listener, "s1").await });
        for request in [
            "GET /favicon.ico HTTP/1.1\r\n\r\n",
            "GET /?code=xyz&state=s1 HTTP/1.1\r\n\r\n",
        ] {
            let mut stream = TcpStream::connect(address).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).await.unwrap();
            assert!(reply.starts_with("HTTP/1.1 200"));
        }
        assert_eq!(waiting.await.unwrap().unwrap(), "xyz");
    }
}
