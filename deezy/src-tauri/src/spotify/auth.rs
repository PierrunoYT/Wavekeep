use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use librespot_core::authentication::Credentials;
use librespot_core::config::SessionConfig;
use librespot_core::Session;
use librespot_oauth::{OAuthClient, OAuthClientBuilder, OAuthToken};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

const KEYRING_SERVICE: &str = crate::migration::IDENTIFIER;
pub(crate) const KEYRING_USER: &str = "spotify_oauth";
pub(crate) const KEYRING_WEB_USER: &str = "spotify_oauth_web";

/// librespot's own keymaster client. Its registered redirect is the loopback
/// URI below, so no Spotify developer app is required. The AP session (track
/// metadata and audio) always uses it: Spotify rejects AP metadata requests
/// made under any other client ID with a 400.
const DEFAULT_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const REDIRECT_URI: &str = "http://127.0.0.1:5588/login";
/// The port in `REDIRECT_URI`, where librespot-oauth listens for the callback.
const CALLBACK_PORT: u16 = 5588;

/// How long a browser login may stay open before its callback listener is
/// shut down and the port released.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);
/// Access tokens live for an hour; a stored expiry further out than this is
/// corrupt or tampered with and is clamped.
const MAX_TOKEN_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// librespot-oauth's error when the callback request carries no `code`
/// (a stray favicon or prefetch request, or our own timeout request).
const AUTH_CODE_MISSING: &str = "Auth code param not found";
const LOGIN_TIMEOUT_MESSAGE: &str =
    "Spotify login timed out after 5 minutes without an answer from the browser. Click Connect to try again.";

// The empty icon stops the browser asking the (about to be reused) callback
// port for /favicon.ico, which a following login would mistake for its answer.
const LOGIN_DONE_HTML: &str = "<html><head><link rel='icon' href='data:,'></head>\
<body style='font-family:sans-serif;padding:2em'>\
<h2>Wavekeep is connected to Spotify</h2><p>You can close this tab.</p></body></html>";

const SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-library-read",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub product: String,
    pub country: Option<String>,
    pub image: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredToken {
    access_token: String,
    refresh_token: String,
    /// Unix epoch seconds; converted back to an `Instant` on load.
    expires_at_unix: u64,
    profile: Profile,
}

/// Web API credential bound to the user's own client ID. Search draws on that
/// app's quota instead of the one shared by every librespot install.
struct WebAuth {
    client_id: String,
    token: RwLock<OAuthToken>,
}

#[derive(Serialize, Deserialize)]
struct StoredWebToken {
    client_id: String,
    access_token: String,
    refresh_token: String,
    expires_at_unix: u64,
}

pub struct SpotifyClient {
    pub session: Session,
    pub http: reqwest::Client,
    token: RwLock<OAuthToken>,
    web: Option<WebAuth>,
    /// Serialises refreshes: Spotify may rotate refresh tokens, so concurrent
    /// requests must not each spend the same one.
    refresh_gate: tokio::sync::Mutex<()>,
    /// Whether refreshed tokens are still written to the keyring. Held across
    /// each write, so `stop_persisting` waits for one in flight and a client
    /// that was logged out or replaced can never bring its token back.
    persist: tokio::sync::Mutex<bool>,
    pub profile: Profile,
}

/// A refreshed credential waiting to be written to the keyring.
enum PendingSave {
    Default(StoredToken),
    Web(StoredWebToken),
}

impl PendingSave {
    async fn persist(self) {
        // Persistence is best-effort: a missing keyring must not break playback.
        let result = blocking(move || match self {
            Self::Default(token) => save_token(&token),
            Self::Web(token) => save_web_token(&token),
        })
        .await;
        if let Err(error) = result {
            crate::logging::warn("spotify", format!("Could not persist the Spotify credential: {}", error));
        }
    }
}

/// A refresh must use the same client ID and keyring entry as the original grant.
#[derive(Clone, Copy)]
enum Grant<'a> {
    Default(&'a Profile),
    Web(&'a str),
}

impl<'a> Grant<'a> {
    fn client_id(self) -> &'a str {
        match self {
            Self::Default(_) => DEFAULT_CLIENT_ID,
            Self::Web(id) => id,
        }
    }

    fn pending_save(self, token: &OAuthToken) -> PendingSave {
        let access_token = token.access_token.clone();
        let refresh_token = token.refresh_token.clone();
        let expires_at_unix = instant_to_unix(token.expires_at);
        match self {
            Self::Default(profile) => PendingSave::Default(StoredToken {
                access_token,
                refresh_token,
                expires_at_unix,
                profile: profile.clone(),
            }),
            Self::Web(client_id) => PendingSave::Web(StoredWebToken {
                client_id: client_id.to_string(),
                access_token,
                refresh_token,
                expires_at_unix,
            }),
        }
    }

    /// Called under the command's auth lock, before there is a live client.
    /// A rotation invalidates the previous grant even if /me or the AP fails next.
    async fn refresh_saved(self, token: &mut OAuthToken) -> Result<bool, String> {
        match refresh_with_timeout(self.client_id(), &token.refresh_token).await {
            Ok(fresh) => {
                *token = fresh;
                self.pending_save(token).persist().await;
                Ok(true)
            }
            Err(RefreshError::InvalidGrant) => {
                match self {
                    Self::Default(_) => blocking(clear_token).await?,
                    Self::Web(_) => blocking(clear_web_token).await?,
                }
                Ok(false)
            }
            Err(error) => Err(format!("Spotify token refresh failed: {}", error)),
        }
    }
}

fn usable_token(token: &OAuthToken, rejected: Option<&str>) -> Option<String> {
    // A late 401 only invalidates the token that was actually sent, not a
    // replacement that another request already obtained in the meantime.
    let valid = token.expires_at > Instant::now() + Duration::from_secs(30);
    (valid && rejected != Some(token.access_token.as_str())).then(|| token.access_token.clone())
}

impl SpotifyClient {
    /// Stops this client from writing refreshed tokens to the keyring. Called
    /// before its credential is cleared (logout) or replaced (a new login).
    pub async fn stop_persisting(&self) {
        *self.persist.lock().await = false;
    }

    /// Returns a valid bearer token, refreshing it shortly before expiry.
    pub async fn access_token(&self) -> Result<String, String> {
        self.bearer_token(None).await
    }

    pub(super) async fn bearer_token(&self, rejected: Option<&str>) -> Result<String, String> {
        let (grant, lock) = match &self.web {
            Some(web) => (Grant::Web(&web.client_id), &web.token),
            None => (Grant::Default(&self.profile), &self.token),
        };
        if let Some(current) = usable_token(&*lock.read().await, rejected) {
            return Ok(current);
        }

        let gate = self.refresh_gate.lock().await;
        let refresh_token = {
            let token = lock.read().await;
            if let Some(current) = usable_token(&token, rejected) {
                return Ok(current);
            }
            token.refresh_token.clone()
        };
        let fresh = refresh_with_timeout(grant.client_id(), &refresh_token)
            .await
            .map_err(|e| format!("Spotify token refresh failed: {}", e))?;

        let access_token = fresh.access_token.clone();
        let pending = grant.pending_save(&fresh);
        *lock.write().await = fresh;

        // Requests waiting at the gate can use the new token now; the keyring
        // write (which can wait on an unlock prompt) happens outside the gate.
        // The persistence lock is taken before the gate is released, so saves
        // still land in refresh order and the newest refresh token wins.
        let persist = self.persist.lock().await;
        drop(gate);
        if *persist {
            pending.persist().await;
        }
        Ok(access_token)
    }
}

/// `web_client_id` is the user's own client ID (or the default). When it is
/// not the default, a second login is made for it and used for the Web API.
///
/// Nothing is stored and no AP session is opened until the account is known
/// to be Premium (see `profile_from_me`).
pub async fn login(device_id: &str, web_client_id: &str) -> Result<Arc<SpotifyClient>, String> {
    let token = browser_login(DEFAULT_CLIENT_ID).await.map_err(|e| match e {
        BrowserLoginError::TimedOut => e.to_string(),
        BrowserLoginError::Failed(e) => format!("Spotify login failed: {}", e),
    })?;
    // The two browser authorizations can belong to different accounts. Only
    // the token that will open the AP session can prove its Premium status.
    let http = build_http()?;
    let me = current_user(&http, &token.access_token).await.map_err(|e| e.to_string())?;
    let profile = profile_from_me(&me).map_err(|e| e.to_string())?;

    let web_token = if web_client_id == DEFAULT_CLIENT_ID {
        None
    } else {
        // Let the first tab finish loading before the port is reused.
        tokio::time::sleep(Duration::from_secs(2)).await;
        let mut attempts = 0;
        let web_token = loop {
            attempts += 1;
            match browser_login(web_client_id).await {
                Ok(token) => break token,
                // A stray browser request (favicon, prefetch) hit the callback.
                Err(BrowserLoginError::Failed(e)) if attempts < 3 && e.contains(AUTH_CODE_MISSING) => {
                    crate::logging::warn("spotify", format!(
                        "web login: stray callback request, retrying ({})",
                        e
                    ));
                }
                Err(e @ BrowserLoginError::TimedOut) => return Err(e.to_string()),
                Err(BrowserLoginError::Failed(e)) => {
                    return Err(format!("Spotify login with your Client ID failed: {}", e));
                }
            }
        };
        let web_me = current_user(&http, &web_token.access_token).await.map_err(|e| e.to_string())?;
        require_same_account(&me, &web_me)?;
        Some(web_token)
    };

    let session = open_session(device_id, &token.access_token).await?;
    Grant::Default(&profile).pending_save(&token).persist().await;
    let web = if let Some(web_token) = web_token {
        Grant::Web(web_client_id).pending_save(&web_token).persist().await;
        Some(WebAuth {
            client_id: web_client_id.to_string(),
            token: RwLock::new(web_token),
        })
    } else {
        None
    };
    Ok(finish_connect(session, http, token, web, profile))
}

/// Why the account check refused to let a session open.
#[derive(Debug)]
enum AccountCheckError {
    /// The account is not Premium (`product` is e.g. `free` or `open`).
    NotPremium,
    /// The Web API answered 401: the token is expired or revoked.
    Unauthorized,
    /// The account type could not be confirmed (network, 429, bad answer).
    Unavailable(String),
}

impl std::fmt::Display for AccountCheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AccountCheckError::NotPremium => f.write_str(PREMIUM_REQUIRED_MESSAGE),
            AccountCheckError::Unauthorized => {
                f.write_str("Could not verify the Spotify account: Spotify rejected the login (401)")
            }
            AccountCheckError::Unavailable(error) => {
                write!(f, "Could not verify the Spotify account, so Wavekeep did not connect: {}", error)
            }
        }
    }
}

const PREMIUM_REQUIRED_MESSAGE: &str =
    "Spotify Premium is required. Spotify Free accounts cannot be used: the Spotify library Wavekeep uses \
     closes the whole app when it connects to a Free account, so Wavekeep does not connect.";

async fn current_user(http: &reqwest::Client, access_token: &str) -> Result<serde_json::Value, AccountCheckError> {
    let mut throttled = 0;
    loop {
        let response = http
            .get(format!("{}/me", super::api::API))
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| AccountCheckError::Unavailable(format!("Spotify request failed: {}", e.without_url())))?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(1)
            .max(1);
        match status.as_u16() {
            401 => return Err(AccountCheckError::Unauthorized),
            429 => {
                crate::logging::warn(
                    "spotify",
                    format!("Account check rate limited (Retry-After {}s, attempt {})", retry_after, throttled + 1),
                );
                if throttled < 2 && retry_after <= super::api::MAX_RETRY_WAIT_SECS {
                    throttled += 1;
                    tokio::time::sleep(Duration::from_secs(retry_after)).await;
                    continue;
                }
                return Err(AccountCheckError::Unavailable(
                    "Spotify rate limited the account check (429). Try connecting again later.".to_string(),
                ));
            }
            _ if !status.is_success() => {
                return Err(AccountCheckError::Unavailable(format!("Spotify API error ({})", status.as_u16())));
            }
            _ => {
                let bytes = crate::audio::read_capped(response, super::MAX_RESPONSE_BYTES, "Spotify response")
                    .await
                    .map_err(AccountCheckError::Unavailable)?;
                return serde_json::from_slice(&bytes)
                    .map_err(|_| AccountCheckError::Unavailable("Invalid Spotify profile response".to_string()));
            }
        }
    }
}

fn user_id(body: &serde_json::Value) -> Result<&str, AccountCheckError> {
    body["id"].as_str().filter(|id| !id.trim().is_empty()).ok_or_else(|| {
        AccountCheckError::Unavailable("Spotify did not report the account ID".to_string())
    })
}

/// Development-mode apps may omit `product`. The custom grant is used only
/// for Web API requests and must identify the already-verified AP account.
fn require_same_account(ap: &serde_json::Value, other: &serde_json::Value) -> Result<(), String> {
    let ap_id = user_id(ap).map_err(|e| e.to_string())?;
    let other_id = user_id(other).map_err(|e| e.to_string())?;
    let account_ids = ap["account_id"].as_str().zip(other["account_id"].as_str());
    if ap_id != other_id || account_ids.is_some_and(|(left, right)| left != right) {
        return Err("The Spotify logins belong to different accounts. Reconnect using the same account both times.".to_string());
    }
    Ok(())
}

/// librespot-core calls `std::process::exit(1)` when the AP reports a
/// non-Premium account. Require explicit Premium on that exact token before
/// every `open_session`, including the retry after a refresh.
fn profile_from_me(body: &serde_json::Value) -> Result<Profile, AccountCheckError> {
    let product = match body["product"].as_str() {
        Some("premium") => "premium",
        Some("free" | "open") => {
            crate::logging::warn("spotify", "Account is not Premium; not connecting");
            return Err(AccountCheckError::NotPremium);
        }
        _ => return Err(AccountCheckError::Unavailable(
            "Spotify did not report a recognized account type".to_string(),
        )),
    };
    let id = user_id(body)?.to_string();
    let name = body["display_name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| id.clone());
    let image = Some(super::api::pick_image(&body["images"], 64)).filter(|url| !url.is_empty());
    Ok(Profile {
        id,
        name,
        product: product.to_string(),
        country: body["country"].as_str().map(str::to_string),
        image,
    })
}

#[derive(Debug)]
enum BrowserLoginError {
    /// Nothing came back from the browser within `LOGIN_TIMEOUT`.
    TimedOut,
    /// librespot-oauth's error text.
    Failed(String),
}

impl std::fmt::Display for BrowserLoginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BrowserLoginError::TimedOut => f.write_str(LOGIN_TIMEOUT_MESSAGE),
            BrowserLoginError::Failed(error) => f.write_str(error),
        }
    }
}

/// Opens the browser for `client_id` and waits for its loopback callback.
async fn browser_login(client_id: &str) -> Result<OAuthToken, BrowserLoginError> {
    let oauth = build_oauth(client_id).map_err(BrowserLoginError::Failed)?;
    let callback = SocketAddr::from(([127, 0, 0, 1], CALLBACK_PORT));
    run_oauth_flow(oauth, callback, LOGIN_TIMEOUT).await
}

/// librespot-oauth's listener uses blocking std sockets with no timeout, so
/// it runs on a blocking thread instead of a runtime worker. When `limit`
/// passes, the listener is woken with a request that carries no code, so it
/// answers, returns, and releases the port for the next attempt.
///
/// librespot-oauth discards the OAuth `state` it generates, so the callback
/// cannot be checked against it; PKCE still keeps a stolen code useless.
async fn run_oauth_flow(
    oauth: OAuthClient,
    callback: SocketAddr,
    limit: Duration,
) -> Result<OAuthToken, BrowserLoginError> {
    let mut flow = tokio::task::spawn_blocking(move || {
        oauth.get_access_token().map_err(|e| e.to_string())
    });

    match tokio::time::timeout(limit, &mut flow).await {
        Ok(joined) => joined
            .map_err(|e| BrowserLoginError::Failed(format!("login task failed: {}", e)))?
            .map_err(BrowserLoginError::Failed),
        Err(_) => {
            crate::logging::warn("spotify", "Browser login timed out; releasing the callback port");
            // A few tries, in case the listener was not yet bound at the first.
            for _ in 0..3 {
                let _ = tokio::task::spawn_blocking(move || release_callback(callback)).await;
                if tokio::time::timeout(Duration::from_secs(1), &mut flow).await.is_ok() {
                    return Err(BrowserLoginError::TimedOut);
                }
            }
            crate::logging::warn(
                "spotify",
                "The login callback listener did not stop; the port may stay busy until restart",
            );
            Err(BrowserLoginError::TimedOut)
        }
    }
}

/// Sends the waiting callback listener a request without a code and waits
/// briefly for its answer, so it returns and closes the port.
fn release_callback(callback: SocketAddr) {
    let Ok(mut stream) = TcpStream::connect_timeout(&callback, Duration::from_secs(1)) else {
        return;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.write_all(
        b"GET /login?error=wavekeep_timeout HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    let mut answer = [0u8; 256];
    let _ = stream.read(&mut answer);
}

/// Recreates the client from the stored refresh token, if there is one.
pub async fn restore(
    device_id: &str,
    web_client_id: &str,
) -> Result<Option<Arc<SpotifyClient>>, String> {
    let Some(stored) = blocking(load_token).await? else {
        return Ok(None);
    };

    let http = build_http()?;
    let grant = Grant::Default(&stored.profile);
    let mut token = oauth_token(stored.access_token, stored.refresh_token, unix_to_instant(stored.expires_at_unix));
    let Some(me) = restore_user(&http, grant, &mut token).await? else {
        return Ok(None);
    };
    let mut profile = restored_profile(&me).await?;
    let web = restore_web(&http, web_client_id, &me).await?;

    // An older build may have saved an access token the AP won't accept.
    let session = match open_session(device_id, &token.access_token).await {
        Ok(session) => session,
        Err(_) => {
            crate::logging::warn("spotify", "AP connection failed; retrying once with a refreshed token");
            if !grant.refresh_saved(&mut token).await? {
                return Ok(None);
            }
            let fresh_me = current_user(&http, &token.access_token).await.map_err(|e| e.to_string())?;
            profile = restored_profile(&fresh_me).await?;
            require_same_account(&me, &fresh_me)?;
            open_session(device_id, &token.access_token).await?
        }
    };
    Ok(Some(finish_connect(session, http, token, web, profile)))
}

async fn restored_profile(me: &serde_json::Value) -> Result<Profile, String> {
    match profile_from_me(me) {
        Ok(profile) => Ok(profile),
        Err(AccountCheckError::NotPremium) => {
            // A confirmed Free account must not be retried on every start.
            logout().await.map_err(|e| format!("{} {}", PREMIUM_REQUIRED_MESSAGE, e))?;
            Err(PREMIUM_REQUIRED_MESSAGE.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Refresh the grant that actually failed, once. Only a definitive rejection
/// of the refresh grant removes a stored credential; a failed /me never does.
async fn restore_user(
    http: &reqwest::Client,
    grant: Grant<'_>,
    token: &mut OAuthToken,
) -> Result<Option<serde_json::Value>, String> {
    let expiring = token.expires_at <= Instant::now() + Duration::from_secs(60);
    if expiring && !grant.refresh_saved(token).await? {
        return Ok(None);
    }
    let response = match current_user(http, &token.access_token).await {
        Err(AccountCheckError::Unauthorized) if !expiring => {
            if !grant.refresh_saved(token).await? {
                return Ok(None);
            }
            current_user(http, &token.access_token).await
        }
        other => other,
    };
    response.map(Some).map_err(|e| e.to_string())
}

/// Missing custom credentials fall back to the default Web API quota. Never
/// attach an unverified custom credential to an existing AP session.
async fn restore_web(
    http: &reqwest::Client,
    web_client_id: &str,
    me: &serde_json::Value,
) -> Result<Option<WebAuth>, String> {
    if web_client_id == DEFAULT_CLIENT_ID {
        return Ok(None);
    }
    let Some(stored) = blocking(load_web_token).await? else {
        crate::logging::warn("spotify", "no stored credential for the custom Client ID; reconnect to use it");
        return Ok(None);
    };
    if stored.client_id != web_client_id {
        crate::logging::warn("spotify", "stored credential belongs to another Client ID; reconnect to use the new one");
        return Ok(None);
    }

    let mut token = oauth_token(stored.access_token, stored.refresh_token, unix_to_instant(stored.expires_at_unix));
    let Some(web_me) = restore_user(http, Grant::Web(web_client_id), &mut token).await? else {
        return Ok(None);
    };
    require_same_account(me, &web_me)?;
    Ok(Some(WebAuth {
        client_id: stored.client_id,
        token: RwLock::new(token),
    }))
}

/// Attempt both removals even if the first fails. A partial logout is an error.
pub async fn logout() -> Result<(), String> {
    blocking(|| clear_results(clear_web_token(), clear_token())).await
}

fn clear_results(web: Result<(), String>, default: Result<(), String>) -> Result<(), String> {
    match (web, default) {
        (Err(web), Err(default)) => Err(format!("{}; {}", web, default)),
        (Err(error), _) | (_, Err(error)) => Err(error),
        (Ok(()), Ok(())) => Ok(()),
    }
}

pub fn is_default_client_id(client_id: &str) -> bool {
    client_id == DEFAULT_CLIENT_ID
}

/// Resolves the client ID to use: an explicit setting, the environment
/// override, or librespot's shared keymaster ID.
pub fn configured_client_id(settings_value: &str) -> String {
    let settings_value = settings_value.trim();
    if !settings_value.is_empty() {
        return settings_value.to_string();
    }
    crate::settings::app_env("SPOTIFY_CLIENT_ID")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_CLIENT_ID.to_string())
}

fn build_oauth(client_id: &str) -> Result<OAuthClient, String> {
    OAuthClientBuilder::new(client_id, REDIRECT_URI, SCOPES.to_vec())
        .open_in_browser()
        .with_custom_message(LOGIN_DONE_HTML)
        .build()
        .map_err(|e| format!("Spotify OAuth setup failed: {}", e))
}

/// The AP session always uses the default client ID; a custom ID is only valid
/// for the Web API (see `WebAuth`).
async fn open_session(device_id: &str, access_token: &str) -> Result<Session, String> {
    let config = SessionConfig {
        device_id: device_id.to_string(),
        client_id: DEFAULT_CLIENT_ID.to_string(),
        ..SessionConfig::default()
    };

    let session = Session::new(config, None);
    session
        .connect(Credentials::with_access_token(access_token.to_string()), false)
        .await
        .map_err(|e| format!("Spotify session failed: {}", e))?;
    Ok(session)
}

/// Client for the Web API, Pathfinder and cover art. Audio never goes through
/// it (that is the AP session), so an overall timeout is safe.
fn build_http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("Wavekeep/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))
}

fn finish_connect(
    session: Session,
    http: reqwest::Client,
    token: OAuthToken,
    web: Option<WebAuth>,
    profile: Profile,
) -> Arc<SpotifyClient> {
    Arc::new(SpotifyClient {
        session,
        http,
        token: RwLock::new(token),
        web,
        refresh_gate: tokio::sync::Mutex::new(()),
        persist: tokio::sync::Mutex::new(true),
        profile,
    })
}

fn oauth_token(access_token: String, refresh_token: String, expires_at: Instant) -> OAuthToken {
    OAuthToken {
        access_token,
        refresh_token,
        expires_at,
        token_type: "Bearer".to_string(),
        scopes: SCOPES.iter().map(|scope| scope.to_string()).collect(),
    }
}

#[derive(Debug)]
enum RefreshError {
    InvalidGrant,
    Failed(String),
}

impl std::fmt::Display for RefreshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGrant => f.write_str("Spotify rejected the saved login. Please reconnect."),
            Self::Failed(error) => f.write_str(error),
        }
    }
}

/// librespot-oauth flattens HTTP failures into strings, losing the status
/// needed to distinguish a revoked grant from a transient server failure.
async fn refresh_with_timeout(client_id: &str, refresh_token: &str) -> Result<OAuthToken, RefreshError> {
    let http = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REFRESH_TIMEOUT)
        .build()
        .map_err(|e| RefreshError::Failed(e.without_url().to_string()))?;
    let response = http
        .post("https://accounts.spotify.com/api/token")
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
        ])
        .send()
        .await
        .map_err(|e| RefreshError::Failed(e.without_url().to_string()))?;
    let status = response.status().as_u16();
    let bytes = crate::audio::read_capped(response, super::MAX_RESPONSE_BYTES, "Spotify token response")
        .await
        .map_err(RefreshError::Failed)?;
    parse_refresh_response(status, &bytes, refresh_token)
}

fn parse_refresh_response(status: u16, bytes: &[u8], previous: &str) -> Result<OAuthToken, RefreshError> {
    #[derive(Deserialize)]
    struct Failure<'a> {
        error: &'a str,
    }
    #[derive(Deserialize)]
    struct Success {
        access_token: String,
        refresh_token: Option<String>,
        expires_in: u64,
    }

    if status == 400 && matches!(serde_json::from_slice(bytes), Ok(Failure { error: "invalid_grant" })) {
        return Err(RefreshError::InvalidGrant);
    }
    if status != 200 {
        return Err(RefreshError::Failed(format!("Spotify authorization server returned HTTP {}", status)));
    }
    // Never include a token response or its fields in an error message.
    let invalid = || RefreshError::Failed("Invalid Spotify token response".to_string());
    let fresh: Success = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if fresh.access_token.is_empty() || fresh.expires_in == 0 {
        return Err(invalid());
    }
    let refresh = fresh.refresh_token.filter(|value| !value.is_empty()).unwrap_or_else(|| previous.to_string());
    let lifetime = Duration::from_secs(fresh.expires_in).min(MAX_TOKEN_LIFETIME);
    Ok(oauth_token(fresh.access_token, refresh, Instant::now() + lifetime))
}

/// Runs keyring access on a blocking thread: the OS credential store can wait
/// on D-Bus or an unlock prompt, which must not stall a runtime worker.
async fn blocking<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|e| format!("Spotify credential task failed: {}", e))?
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn instant_to_unix(instant: Instant) -> u64 {
    unix_now().saturating_add(instant.saturating_duration_since(Instant::now()).as_secs())
}

/// The stored expiry comes from the keyring, so a corrupt or tampered value
/// (e.g. `u64::MAX`) is clamped instead of overflowing `Instant`. At worst the
/// token is then used until the Web API answers 401 and it is refreshed.
fn unix_to_instant(unix: u64) -> Instant {
    let remaining = Duration::from_secs(unix.saturating_sub(unix_now())).min(MAX_TOKEN_LIFETIME);
    let now = Instant::now();
    now.checked_add(remaining).unwrap_or(now)
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("Keyring error: {}", e))
}

fn web_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_WEB_USER)
        .map_err(|e| format!("Keyring error: {}", e))
}

fn save_web_token(token: &StoredWebToken) -> Result<(), String> {
    let json = serde_json::to_string(token).map_err(|e| e.to_string())?;
    web_entry()?
        .set_password(&json)
        .map_err(|e| format!("Failed to save Spotify credential: {}", e))
}

fn load_web_token() -> Result<Option<StoredWebToken>, String> {
    match web_entry()?.get_password() {
        Ok(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| format!("Stored Spotify credential is unreadable: {}", e)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Failed to read Spotify credential: {}", e)),
    }
}

fn clear_web_token() -> Result<(), String> {
    match web_entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to clear Spotify credential: {}", e)),
    }
}

fn save_token(token: &StoredToken) -> Result<(), String> {
    let json = serde_json::to_string(token).map_err(|e| e.to_string())?;
    entry()?
        .set_password(&json)
        .map_err(|e| format!("Failed to save Spotify credential: {}", e))
}

fn load_token() -> Result<Option<StoredToken>, String> {
    match entry()?.get_password() {
        Ok(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| format!("Stored Spotify credential is unreadable: {}", e)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Failed to read Spotify credential: {}", e)),
    }
}

fn clear_token() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to remove Spotify credential: {}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_wins_and_is_trimmed() {
        assert_eq!(configured_client_id("  my-client  "), "my-client");
    }

    // One test owns the environment variable so parallel tests never race on it.
    #[test]
    fn env_override_then_default_when_setting_is_blank() {
        std::env::set_var("WAVEKEEP_SPOTIFY_CLIENT_ID", " env-client ");
        assert_eq!(configured_client_id(""), "env-client");
        assert_eq!(configured_client_id("   "), "env-client");
        assert_eq!(configured_client_id("setting"), "setting");

        std::env::set_var("WAVEKEEP_SPOTIFY_CLIENT_ID", "  ");
        assert_eq!(configured_client_id(""), DEFAULT_CLIENT_ID);

        // The pre-rename variable still works when the new one is unset.
        std::env::remove_var("WAVEKEEP_SPOTIFY_CLIENT_ID");
        std::env::set_var("DEEZY_SPOTIFY_CLIENT_ID", "old-client");
        assert_eq!(configured_client_id(""), "old-client");

        std::env::remove_var("DEEZY_SPOTIFY_CLIENT_ID");
        assert_eq!(configured_client_id(""), DEFAULT_CLIENT_ID);
    }

    #[test]
    fn callback_port_matches_the_redirect_uri() {
        let url = url::Url::parse(REDIRECT_URI).unwrap();
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert_eq!(url.port(), Some(CALLBACK_PORT));
    }

    #[test]
    fn only_premium_accounts_may_open_a_session() {
        let premium = serde_json::json!({
            "id": "user1",
            "display_name": "",
            "product": "premium",
            "country": "FR",
            "images": [{ "url": "https://i.scdn.co/image/a", "width": 64 }]
        });
        let profile = profile_from_me(&premium).unwrap();
        assert_eq!(profile.product, "premium");
        assert_eq!(profile.name, "user1");
        assert_eq!(profile.country.as_deref(), Some("FR"));
        assert_eq!(profile.image.as_deref(), Some("https://i.scdn.co/image/a"));

        for product in ["free", "open"] {
            let body = serde_json::json!({ "id": "user1", "product": product });
            assert!(matches!(profile_from_me(&body), Err(AccountCheckError::NotPremium)));
        }
        // Without `product` the type is unknown, which must not connect either.
        let unknown = serde_json::json!({ "id": "user1" });
        assert!(matches!(profile_from_me(&unknown), Err(AccountCheckError::Unavailable(_))));
    }

    #[test]
    fn custom_profile_must_match_but_does_not_need_product() {
        let ap = serde_json::json!({"id": "a", "account_id": "stable", "product": "premium"});
        let custom = serde_json::json!({"id": "a"});
        assert!(require_same_account(&ap, &custom).is_ok());
        for other in [
            serde_json::json!({"id": "b", "product": "premium"}),
            serde_json::json!({"id": "a", "account_id": "other"}),
            serde_json::json!({"id": ""}),
            serde_json::json!({}),
        ] {
            assert!(require_same_account(&ap, &other).is_err());
        }
        assert!(profile_from_me(&serde_json::json!({"product": "premium"})).is_err());
        assert!(matches!(profile_from_me(&serde_json::json!({"id": "a", "product": "unknown"})),
            Err(AccountCheckError::Unavailable(_))));
    }

    #[test]
    fn only_a_rejected_refresh_grant_invalidates_saved_login() {
        let rejected = br#"{"error":"invalid_grant"}"#;
        assert!(matches!(parse_refresh_response(400, rejected, "old"), Err(RefreshError::InvalidGrant)));
        for (status, body) in [
            (500, &rejected[..]),
            (429, &rejected[..]),
            (400, br#"{"error":"invalid_client","error_description":"invalid_grant"}"#),
            (400, b"invalid_grant"),
            (200, br#"{"access_token":"secret"}"#),
        ] {
            let error = parse_refresh_response(status, body, "old").unwrap_err();
            assert!(matches!(error, RefreshError::Failed(_)));
            assert!(!error.to_string().contains("secret"));
        }
    }

    #[test]
    fn rotation_updates_the_correct_keyring_record_and_obsolete_401s_reuse_it() {
        let profile = Profile::default();
        let rotated = parse_refresh_response(200,
            br#"{"access_token":"new","refresh_token":"rotated","expires_in":3600}"#, "old").unwrap();
        assert_eq!(usable_token(&rotated, Some("expired")).as_deref(), Some("new"));
        assert!(usable_token(&rotated, Some("new")).is_none());
        let PendingSave::Web(web) = Grant::Web("client").pending_save(&rotated) else { panic!() };
        assert_eq!(web.client_id, "client");
        assert_eq!(web.refresh_token, "rotated");
        let PendingSave::Default(ap) = Grant::Default(&profile).pending_save(&rotated) else { panic!() };
        assert_eq!(ap.refresh_token, "rotated");
        let reused = parse_refresh_response(200, br#"{"access_token":"next","expires_in":3600}"#, "old").unwrap();
        assert_eq!(reused.refresh_token, "old");
    }

    #[test]
    fn a_partial_logout_never_reports_success() {
        assert!(clear_results(Err("web".into()), Ok(())).is_err());
        assert!(clear_results(Ok(()), Err("default".into())).is_err());
        let both = clear_results(Err("web".into()), Err("default".into())).unwrap_err();
        assert!(both.contains("web") && both.contains("default"));
    }

    #[test]
    fn tampered_expiry_is_clamped_instead_of_overflowing() {
        let far = unix_to_instant(u64::MAX);
        let limit = Instant::now() + MAX_TOKEN_LIFETIME;
        assert!(far <= limit);
        assert!(far > Instant::now() + MAX_TOKEN_LIFETIME - Duration::from_secs(60));

        // An expiry in the past means "expired now".
        assert!(unix_to_instant(0) <= Instant::now());

        // A normal hour-long token survives the round trip.
        let hour = unix_now() + 3600;
        let restored = unix_to_instant(hour);
        let remaining = restored.saturating_duration_since(Instant::now()).as_secs();
        assert!((3590..=3600).contains(&remaining), "remaining {remaining}");
        assert!(instant_to_unix(restored).abs_diff(hour) <= 1);
    }

    /// A free loopback port; nothing outside the machine is contacted.
    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// The real librespot-oauth flow on a test port, without opening a
    /// browser. Only the authorize URL is printed; no request leaves the host.
    fn test_oauth(port: u16) -> OAuthClient {
        OAuthClientBuilder::new(
            "test-client",
            &format!("http://127.0.0.1:{}/login", port),
            vec!["streaming"],
        )
        .build()
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn abandoned_login_times_out_and_releases_the_port() {
        let port = free_port();
        let callback = SocketAddr::from(([127, 0, 0, 1], port));

        let result = run_oauth_flow(test_oauth(port), callback, Duration::from_millis(1500)).await;
        assert!(matches!(result, Err(BrowserLoginError::TimedOut)), "{result:?}");
        assert!(LOGIN_TIMEOUT_MESSAGE.contains("timed out"));

        // The listener has returned, so the next login can bind the port.
        std::net::TcpListener::bind(callback).expect("callback port is free again");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stray_callback_request_reports_the_missing_code() {
        let port = free_port();
        let callback = SocketAddr::from(([127, 0, 0, 1], port));
        let flow = tokio::spawn(run_oauth_flow(test_oauth(port), callback, Duration::from_secs(20)));

        // Like a favicon request: the listener answers it and gives up, which
        // `login` retries on.
        let stray = tokio::task::spawn_blocking(move || {
            for _ in 0..50 {
                if let Ok(mut stream) = TcpStream::connect(callback) {
                    stream.write_all(b"GET /favicon.ico HTTP/1.1\r\n\r\n").unwrap();
                    let mut answer = String::new();
                    let _ = stream.read_to_string(&mut answer);
                    return answer;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            String::new()
        });

        let answer = stray.await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer:?}");
        match flow.await.unwrap() {
            Err(BrowserLoginError::Failed(error)) => assert!(error.contains(AUTH_CODE_MISSING), "{error}"),
            other => panic!("unexpected result: {other:?}"),
        }
    }
}
