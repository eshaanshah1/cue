//! OAuth for installed apps: a browser sign-in, a loopback redirect, PKCE. The refresh token lives
//! in the Keychain (Rune's `credentials`); the access token only in memory.
//!
//! Every call here blocks (network, Keychain): run them off the UI thread.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rune::credentials::Credentials;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{GoogleError, agent, enc, form};

/// Everything Cue does, asked for in one go (the Swift app's scopes): reading and changing
/// events, coworkers from the Workspace directory, and which guests are mailing lists.
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.readonly https://www.googleapis.com/auth/directory.readonly https://www.googleapis.com/auth/cloud-identity.groups.readonly email";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// The Keychain item the Swift app used, so a sign-in carries over.
const KEYCHAIN_SERVICE: &str = "com.eshaanshah.cue.google";
/// How long the browser sign-in may take.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// The OAuth client, from `google-oauth.json` (git-ignored, copied into the app by
/// `scripts/bundle.sh`).
#[derive(Clone, Deserialize)]
pub struct Client {
    client_id: String,
    client_secret: String,
}

impl Client {
    /// From the app bundle's Resources, else the working directory.
    pub fn load() -> Option<Client> {
        #[derive(Deserialize)]
        struct File {
            installed: Client,
        }
        let exe = std::env::current_exe().ok();
        let bundled = exe.as_ref().and_then(|e| e.parent()).map(|d| d.join("../Resources/google-oauth.json"));
        let candidates: Vec<PathBuf> = bundled.into_iter().chain(std::env::current_dir().ok().map(|d| d.join("google-oauth.json"))).collect();
        candidates.iter().find_map(|p| std::fs::read(p).ok()).and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok()).map(|f| f.installed)
    }
}

/// A signed-in account: who, and the token that keeps it signed in.
#[derive(Clone)]
pub struct Account {
    pub email: String,
    refresh: String,
}

/// What sign-in or a refresh got back.
pub struct Tokens {
    pub access: String,
    pub expires_in: u64,
    /// What Google granted, space-separated. Older sign-ins only have read access.
    pub scope: Option<String>,
}

/// What a granted scope string allows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scopes(pub String);

impl Scopes {
    pub fn can_write(&self) -> bool {
        self.0.contains("auth/calendar.events") || self.0.split_whitespace().any(|s| s.ends_with("auth/calendar"))
    }

    pub fn can_see_coworkers(&self) -> bool {
        self.0.contains("auth/directory.readonly")
    }

    pub fn can_see_groups(&self) -> bool {
        self.0.contains("auth/cloud-identity.groups")
    }

    /// Everything Cue asks for.
    pub fn complete(&self) -> bool {
        self.can_write() && self.can_see_coworkers() && self.can_see_groups()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    id_token: Option<String>,
    scope: Option<String>,
}

/// The saved sign-in, if any.
pub fn saved_account() -> Option<Account> {
    let found = Credentials::system().read(KEYCHAIN_SERVICE).ok()??;
    Some(Account { email: found.account().to_owned(), refresh: String::from_utf8(found.secret().to_vec()).ok()? })
}

fn forget() {
    let _ = Credentials::system().delete(KEYCHAIN_SERVICE);
}

/// A fresh access token for `account`. [`GoogleError::Expired`] means the sign-in is gone (and
/// has been forgotten).
pub fn refresh(client: &Client, account: &Account) -> Result<Tokens, GoogleError> {
    match token_request(client, &[("refresh_token", account.refresh.as_str()), ("grant_type", "refresh_token")]) {
        Ok(t) => Ok(Tokens { access: t.access_token, expires_in: t.expires_in, scope: t.scope }),
        Err(GoogleError::Expired) => {
            forget();
            Err(GoogleError::Expired)
        }
        Err(e) => Err(e),
    }
}

/// Signs out: forgets the token here and asks Google to revoke it.
pub fn sign_out(account: &Account) {
    forget();
    let _ = agent().post("https://oauth2.googleapis.com/revoke").header("Content-Type", "application/x-www-form-urlencoded").send(form(&[("token", account.refresh.as_str())]));
}

/// The browser sign-in: opens Google's consent page with `open`, waits for the redirect on a
/// loopback port, and trades the code for tokens. `cancel` ends the wait.
pub fn sign_in(client: &Client, cancel: Arc<AtomicBool>, open: impl FnOnce(String)) -> Result<(Account, Tokens), GoogleError> {
    let verifier = random(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random(16);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| GoogleError::Network(e.to_string()))?;
    let port = listener.local_addr().map_err(|e| GoogleError::Network(e.to_string()))?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let params = [
        ("client_id", client.client_id.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", state.as_str()),
        ("access_type", "offline"),
        ("prompt", "consent"),
        ("include_granted_scopes", "true"),
    ];
    let query = params.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&");
    open(format!("https://accounts.google.com/o/oauth2/v2/auth?{query}"));

    let answer = wait_for_redirect(&listener, &cancel)?;
    let get = |k: &str| answer.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    if get("state").as_deref() != Some(state.as_str()) {
        return Err(GoogleError::StateMismatch);
    }
    if let Some(e) = get("error") {
        return Err(GoogleError::Denied(e));
    }
    let code = get("code").ok_or(GoogleError::Cancelled)?;
    let t = token_request(client, &[("code", code.as_str()), ("code_verifier", verifier.as_str()), ("grant_type", "authorization_code"), ("redirect_uri", redirect.as_str())])?;
    if !t.scope.as_deref().unwrap_or("").contains("calendar") {
        return Err(GoogleError::NoCalendarAccess);
    }
    let refresh = t.refresh_token.clone().ok_or(GoogleError::NoRefreshToken)?;
    let email = t.id_token.as_deref().and_then(email_from_id_token).unwrap_or_else(|| "Google account".to_owned());
    Credentials::system().write(KEYCHAIN_SERVICE, &email, refresh.as_bytes()).map_err(|e| GoogleError::Keychain(e.to_string()))?;
    Ok((Account { email, refresh }, Tokens { access: t.access_token, expires_in: t.expires_in, scope: t.scope }))
}

fn token_request(client: &Client, params: &[(&str, &str)]) -> Result<TokenResponse, GoogleError> {
    let mut all: Vec<(&str, &str)> = params.to_vec();
    all.push(("client_id", &client.client_id));
    all.push(("client_secret", &client.client_secret));
    let mut res = agent().post(TOKEN_URL).header("Content-Type", "application/x-www-form-urlencoded").send(form(&all)).map_err(|e| GoogleError::Network(e.to_string()))?;
    let status = res.status().as_u16();
    let body = res.body_mut().read_to_string().unwrap_or_default();
    if (status == 400 || status == 401) && body.contains("invalid_grant") {
        return Err(GoogleError::Expired);
    }
    if status != 200 {
        return Err(GoogleError::Http(status));
    }
    serde_json::from_str(&body).map_err(|e| GoogleError::Network(e.to_string()))
}

/// Accepts connections until one carries `code` or `error`, answering each.
fn wait_for_redirect(listener: &TcpListener, cancel: &AtomicBool) -> Result<Vec<(String, String)>, GoogleError> {
    listener.set_nonblocking(true).map_err(|e| GoogleError::Network(e.to_string()))?;
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(GoogleError::Cancelled);
        }
        if started.elapsed() > SIGN_IN_TIMEOUT {
            return Err(GoogleError::TimedOut);
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(q) = answer(stream) {
                    return Ok(q);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(GoogleError::Network(e.to_string())),
        }
    }
}

/// Reads one request; answers it, and returns its query when it's the redirect.
fn answer(mut stream: TcpStream) -> Option<Vec<(String, String)>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = vec![0u8; 16384];
    let n = stream.read(&mut buf).ok()?;
    let request = String::from_utf8_lossy(&buf[..n]);
    let target = request.lines().next()?.split(' ').nth(1).unwrap_or("/");
    let query = parse_query(target.split_once('?').map_or("", |(_, q)| q));
    let has = |k: &str| query.iter().any(|(n, _)| n == k);
    if !has("code") && !has("error") {
        respond(&mut stream, "404 Not Found", "");
        return None;
    }
    respond(&mut stream, "200 OK", &page(has("code")));
    Some(query)
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn page(success: bool) -> String {
    let (title, body) = if success {
        ("You’re signed in to Cue", "You can close this tab. Your meetings will appear in the menu bar.")
    } else {
        ("Cue didn’t get access", "Close this tab and try again from Cue’s menu bar.")
    };
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Cue</title><style>:root{{color-scheme:light dark}}body{{margin:0;height:100vh;display:grid;place-items:center;font:15px -apple-system,system-ui;background:Canvas;color:CanvasText}}div{{text-align:center;max-width:420px;padding:24px}}h1{{font:600 24px -apple-system,system-ui;letter-spacing:-.3px;margin:0 0 8px}}p{{margin:0;opacity:.6;line-height:1.45}}</style><div><h1>{title}</h1><p>{body}</p></div>"
    )
}

fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|kv| !kv.is_empty()).map(|kv| kv.split_once('=').unwrap_or((kv, ""))).map(|(k, v)| (decode(k), decode(v))).collect()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn random(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the system's random source");
    URL_SAFE_NO_PAD.encode(buf)
}

/// The id_token came straight from Google over TLS, so reading its payload without verifying is fine.
fn email_from_id_token(token: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let json: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?).ok()?;
    json.get("email")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_queries_decode() {
        let q = parse_query("state=a%2Bb&code=4%2F0Ab&scope=email+openid");
        assert_eq!(q[0], ("state".into(), "a+b".into()));
        assert_eq!(q[1], ("code".into(), "4/0Ab".into()));
        assert_eq!(q[2], ("scope".into(), "email openid".into()));
    }

    #[test]
    fn scopes_say_what_cue_may_do() {
        let old = Scopes("https://www.googleapis.com/auth/calendar.readonly email".into());
        assert!(!old.can_write() && !old.complete());
        let all = Scopes(SCOPE.into());
        assert!(all.can_write() && all.can_see_coworkers() && all.can_see_groups() && all.complete());
        assert!(Scopes("https://www.googleapis.com/auth/calendar".into()).can_write());
    }

    #[test]
    fn id_tokens_name_the_account() {
        let payload = URL_SAFE_NO_PAD.encode(br#"{"email":"me@example.com"}"#);
        assert_eq!(email_from_id_token(&format!("h.{payload}.s")).as_deref(), Some("me@example.com"));
        assert_eq!(email_from_id_token("nonsense"), None);
    }
}
