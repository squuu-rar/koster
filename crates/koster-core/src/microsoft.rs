use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{debug, info};
use uuid::Uuid;

use crate::accounts::{Account, AccountKind};
use crate::config::AppConfig;
use crate::error::{KosterError, Result};
use crate::minecraft::launch::LaunchCancelToken;
use crate::net::{HttpClient, percent_encode};

pub const MICROSOFT_OAUTH_BASE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
pub const XBL_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
pub const XSTS_AUTH_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
pub const MC_SERVICES_BASE_URL: &str = "https://api.minecraftservices.com";

const MICROSOFT_OAUTH_SCOPE: &str = "XboxLive.signin offline_access";
const REFRESH_SAFETY_WINDOW_SECS: u64 = 300;

/// Endpoints bundle enabling deterministic offline tests with local mock servers.
#[derive(Debug, Clone, Copy)]
pub struct MicrosoftEndpoints<'a> {
    pub oauth_base: &'a str,
    pub xbl_url: &'a str,
    pub xsts_url: &'a str,
    pub mc_services_base: &'a str,
}

impl Default for MicrosoftEndpoints<'static> {
    fn default() -> Self {
        Self {
            oauth_base: MICROSOFT_OAUTH_BASE_URL,
            xbl_url: XBL_AUTH_URL,
            xsts_url: XSTS_AUTH_URL,
            mc_services_base: MC_SERVICES_BASE_URL,
        }
    }
}

/// Resolves the Azure Application (Client) ID for official Microsoft OAuth Device Code Flow.
///
/// Priority: `config.microsoft_client_id` -> `KOSTER_MICROSOFT_CLIENT_ID` env var -> compile-time env.
pub fn resolve_microsoft_client_id(config: &AppConfig) -> Option<String> {
    if let Some(cfg_id) = config
        .microsoft_client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(cfg_id.to_string());
    }
    if let Ok(env_id) = std::env::var("KOSTER_MICROSOFT_CLIENT_ID") {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(baked) = option_env!("KOSTER_MICROSOFT_CLIENT_ID") {
        let trimmed = baked.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Device Code response returned by Microsoft's `/consumers/oauth2/v2.0/devicecode` endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicrosoftDeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub device_code: String,
    pub expires_in: u64,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default)]
    pub message: String,
}

fn default_interval() -> u64 {
    5
}

/// Completed Microsoft -> Xbox Live -> XSTS -> Minecraft Services authentication payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicrosoftAuthResult {
    pub username: String,
    pub mc_uuid: Uuid,
    pub msa_refresh_token: String,
    pub mc_access_token: String,
    pub expires_at_unix: u64,
    pub official_skin_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OAuthErrorResponse {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct XblAuthResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XblDisplayClaims,
}

#[derive(Debug, Deserialize)]
struct XblDisplayClaims {
    #[serde(default)]
    xui: Vec<XblXuiClaim>,
}

#[derive(Debug, Deserialize)]
struct XblXuiClaim {
    uhs: String,
}

#[derive(Debug, Deserialize)]
struct XstsErrorResponse {
    #[serde(rename = "XErr")]
    x_err: Option<u64>,
    #[serde(rename = "Message")]
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct McLoginResponse {
    access_token: String,
    #[serde(default = "default_mc_expires_in")]
    expires_in: u64,
}

fn default_mc_expires_in() -> u64 {
    86_400
}

#[derive(Debug, Deserialize)]
struct McProfileResponse {
    id: String,
    name: String,
    #[serde(default)]
    skins: Vec<McProfileSkin>,
}

#[derive(Debug, Deserialize)]
struct McProfileSkin {
    #[serde(default)]
    state: String,
    url: String,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn wait_cancelled(rx: &mut tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

async fn sleep_cancellable(duration: Duration, cancel: Option<&LaunchCancelToken>) -> Result<()> {
    match cancel {
        Some(tok) => {
            if tok.is_cancelled() {
                return Err(KosterError::Cancelled);
            }
            let mut rx = tok.subscribe();
            tokio::select! {
                biased;
                _ = wait_cancelled(&mut rx) => Err(KosterError::Cancelled),
                _ = tokio::time::sleep(duration) => Ok(()),
            }
        }
        None => {
            tokio::time::sleep(duration).await;
            Ok(())
        }
    }
}

fn parse_oauth_error(bytes: &[u8], status: StatusCode) -> (String, String) {
    if let Ok(parsed) = serde_json::from_slice::<OAuthErrorResponse>(bytes) {
        let code = parsed.error.unwrap_or_default();
        let desc = parsed
            .error_description
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if code.is_empty() {
                    format!("HTTP {status}")
                } else {
                    code.clone()
                }
            });
        return (code, desc);
    }
    let raw = String::from_utf8_lossy(bytes).trim().to_string();
    (
        String::new(),
        if raw.is_empty() {
            format!("HTTP {status}")
        } else {
            raw
        },
    )
}

/// Starts the official Microsoft OAuth 2.0 Device Code Flow for consumer accounts.
pub async fn start_device_code_flow(
    http: &HttpClient,
    client_id: &str,
) -> Result<MicrosoftDeviceCode> {
    start_device_code_flow_with_base(http, MICROSOFT_OAUTH_BASE_URL, client_id).await
}

/// Testable variant of [`start_device_code_flow`] accepting a custom OAuth base URL.
pub async fn start_device_code_flow_with_base(
    http: &HttpClient,
    oauth_base: &str,
    client_id: &str,
) -> Result<MicrosoftDeviceCode> {
    let cid = client_id.trim();
    if cid.is_empty() {
        return Err(KosterError::AuthError(
            "Не указан Microsoft Azure Client ID. Задайте его в Настройках → Сеть и API."
                .to_string(),
        ));
    }

    let url = format!("{}/devicecode", oauth_base.trim_end_matches('/'));
    let form = format!(
        "client_id={}&scope={}",
        percent_encode(cid),
        percent_encode(MICROSOFT_OAUTH_SCOPE)
    );

    let (status, bytes) = http.post_form_status(&url, &form).await?;
    if !status.is_success() {
        let (_code, desc) = parse_oauth_error(&bytes, status);
        return Err(KosterError::AuthError(format!(
            "Не удалось запросить код входа Microsoft: {desc}"
        )));
    }

    let mut device: MicrosoftDeviceCode = serde_json::from_slice(&bytes)?;
    if device.interval == 0 {
        device.interval = 5;
    }
    if device.expires_in == 0 {
        device.expires_in = 900;
    }
    Ok(device)
}

/// Polls Microsoft's OAuth token endpoint until the user completes device-code verification,
/// then exchanges the MSA token through Xbox Live, XSTS, and Minecraft Services.
pub async fn poll_device_code_and_authenticate(
    http: &HttpClient,
    client_id: &str,
    device_code: &str,
    interval_secs: u64,
    expires_in_secs: u64,
    cancel: Option<&LaunchCancelToken>,
) -> Result<MicrosoftAuthResult> {
    poll_device_code_and_authenticate_with_bases(
        http,
        MicrosoftEndpoints::default(),
        client_id,
        device_code,
        interval_secs,
        expires_in_secs,
        cancel,
    )
    .await
}

/// Testable variant of [`poll_device_code_and_authenticate`] with custom service endpoints.
#[allow(clippy::too_many_arguments)]
pub async fn poll_device_code_and_authenticate_with_bases(
    http: &HttpClient,
    endpoints: MicrosoftEndpoints<'_>,
    client_id: &str,
    device_code: &str,
    interval_secs: u64,
    expires_in_secs: u64,
    cancel: Option<&LaunchCancelToken>,
) -> Result<MicrosoftAuthResult> {
    let cid = client_id.trim();
    if cid.is_empty() {
        return Err(KosterError::AuthError(
            "Не указан Microsoft Azure Client ID.".to_string(),
        ));
    }

    let token_url = format!("{}/token", endpoints.oauth_base.trim_end_matches('/'));
    let form = format!(
        "grant_type={}&client_id={}&device_code={}",
        percent_encode("urn:ietf:params:oauth:grant-type:device_code"),
        percent_encode(cid),
        percent_encode(device_code.trim())
    );

    let mut interval = interval_secs.clamp(1, 30);
    let deadline = Instant::now() + Duration::from_secs(expires_in_secs.clamp(5, 1800));

    let (msa_access_token, msa_refresh_token) = loop {
        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(KosterError::AuthError(
                "Время ожидания подтверждения Microsoft истекло. Попробуйте войти снова."
                    .to_string(),
            ));
        }

        let (status, bytes) = match cancel {
            Some(tok) => {
                let mut rx = tok.subscribe();
                tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut rx) => return Err(KosterError::Cancelled),
                    res = http.post_form_status(&token_url, &form) => res?,
                }
            }
            None => http.post_form_status(&token_url, &form).await?,
        };

        if status.is_success() {
            let parsed: OAuthTokenResponse = serde_json::from_slice(&bytes)?;
            let refresh = parsed.refresh_token.unwrap_or_default();
            break (parsed.access_token, refresh);
        }

        let (err_code, err_desc) = parse_oauth_error(&bytes, status);
        match err_code.as_str() {
            "authorization_pending" => {
                debug!("Microsoft device-code authorization still pending");
                sleep_cancellable(Duration::from_secs(interval), cancel).await?;
            }
            "slow_down" => {
                interval = (interval.saturating_add(5)).min(30);
                debug!(interval, "Microsoft asked device-code poller to slow down");
                sleep_cancellable(Duration::from_secs(interval), cancel).await?;
            }
            "authorization_declined" => {
                return Err(KosterError::AuthError(
                    "Вход через Microsoft был отклонён пользователем.".to_string(),
                ));
            }
            "expired_token" => {
                return Err(KosterError::AuthError(
                    "Срок действия кода подтверждения истёк. Запросите новый код.".to_string(),
                ));
            }
            "bad_verification_code" => {
                return Err(KosterError::AuthError(
                    "Неверный код устройства Microsoft. Попробуйте снова.".to_string(),
                ));
            }
            _ => {
                return Err(KosterError::AuthError(format!(
                    "Ошибка авторизации Microsoft: {err_desc}"
                )));
            }
        }
    };

    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }

    exchange_msa_for_minecraft_with_bases(http, endpoints, &msa_access_token, &msa_refresh_token)
        .await
}

/// Exchanges a Microsoft OAuth access token through Xbox Live -> XSTS -> Minecraft Services
/// and verifies ownership of Minecraft: Java Edition via `/minecraft/profile`.
pub async fn exchange_msa_for_minecraft(
    http: &HttpClient,
    msa_access_token: &str,
    msa_refresh_token: &str,
) -> Result<MicrosoftAuthResult> {
    exchange_msa_for_minecraft_with_bases(
        http,
        MicrosoftEndpoints::default(),
        msa_access_token,
        msa_refresh_token,
    )
    .await
}

/// Testable variant of [`exchange_msa_for_minecraft`] with custom endpoints.
pub async fn exchange_msa_for_minecraft_with_bases(
    http: &HttpClient,
    endpoints: MicrosoftEndpoints<'_>,
    msa_access_token: &str,
    msa_refresh_token: &str,
) -> Result<MicrosoftAuthResult> {
    let json_headers = vec![("Accept".to_string(), "application/json".to_string())];

    // 1. Xbox Live (XBL) authentication
    let xbl_body = json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={msa_access_token}")
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let (xbl_status, xbl_bytes) = http
        .post_json_status_with_headers(endpoints.xbl_url, &json_headers, &xbl_body)
        .await?;
    if !xbl_status.is_success() {
        let raw = String::from_utf8_lossy(&xbl_bytes);
        return Err(KosterError::AuthError(format!(
            "Ошибка авторизации Xbox Live (HTTP {xbl_status}): {}",
            raw.trim()
        )));
    }
    let xbl: XblAuthResponse = serde_json::from_slice(&xbl_bytes)?;
    let uhs = xbl
        .display_claims
        .xui
        .first()
        .map(|c| c.uhs.clone())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            KosterError::AuthError(
                "Ответ Xbox Live не содержит DisplayClaims.xui[0].uhs".to_string(),
            )
        })?;

    // 2. XSTS token exchange
    let xsts_body = json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl.token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let (xsts_status, xsts_bytes) = http
        .post_json_status_with_headers(endpoints.xsts_url, &json_headers, &xsts_body)
        .await?;
    if xsts_status == StatusCode::UNAUTHORIZED {
        let parsed = serde_json::from_slice::<XstsErrorResponse>(&xsts_bytes).ok();
        let xerr = parsed.as_ref().and_then(|e| e.x_err);
        let msg = match xerr {
            Some(2148916233) => {
                "У этого аккаунта Microsoft нет профиля Xbox. Создайте профиль на xbox.com и повторите вход."
                    .to_string()
            }
            Some(2148916235) => "Xbox Live недоступен в регионе этого аккаунта.".to_string(),
            Some(2148916236) | Some(2148916237) => {
                "Требуется подтверждение возраста аккаунта Xbox Live.".to_string()
            }
            Some(2148916238) => {
                "Детский аккаунт Microsoft требует добавления в семейную группу взрослым."
                    .to_string()
            }
            Some(code) => format!(
                "Ошибка авторизации Xbox XSTS (XErr {code}): {}",
                parsed
                    .and_then(|e| e.message)
                    .unwrap_or_else(|| "Доступ запрещён".to_string())
            ),
            None => "Ошибка авторизации Xbox XSTS (HTTP 401).".to_string(),
        };
        return Err(KosterError::AuthError(msg));
    }
    if !xsts_status.is_success() {
        let raw = String::from_utf8_lossy(&xsts_bytes);
        return Err(KosterError::AuthError(format!(
            "Ошибка Xbox XSTS (HTTP {xsts_status}): {}",
            raw.trim()
        )));
    }
    let xsts: XblAuthResponse = serde_json::from_slice(&xsts_bytes)?;
    let effective_uhs = xsts
        .display_claims
        .xui
        .first()
        .map(|c| c.uhs.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&uhs);

    // 3. Minecraft Services login_with_xbox
    let mc_login_url = format!(
        "{}/authentication/login_with_xbox",
        endpoints.mc_services_base.trim_end_matches('/')
    );
    let mc_login_body = json!({
        "identityToken": format!("XBL3.0 x={effective_uhs};{}", xsts.token)
    });
    let (mc_status, mc_bytes) = http
        .post_json_status_with_headers(&mc_login_url, &json_headers, &mc_login_body)
        .await?;
    if !mc_status.is_success() {
        let raw = String::from_utf8_lossy(&mc_bytes);
        return Err(KosterError::AuthError(format!(
            "Не удалось получить токен Minecraft Services (HTTP {mc_status}): {}",
            raw.trim()
        )));
    }
    let mc_login: McLoginResponse = serde_json::from_slice(&mc_bytes)?;
    let expires_at_unix = now_unix_secs().saturating_add(mc_login.expires_in);

    // 4. Minecraft profile & Java Edition ownership check
    let profile_url = format!(
        "{}/minecraft/profile",
        endpoints.mc_services_base.trim_end_matches('/')
    );
    let auth_headers = vec![
        (
            "Authorization".to_string(),
            format!("Bearer {}", mc_login.access_token),
        ),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    let (prof_status, prof_bytes) = http
        .get_status_with_headers(&profile_url, &auth_headers)
        .await?;
    if prof_status == StatusCode::NOT_FOUND {
        return Err(KosterError::AuthError(
            "На этом аккаунте Microsoft нет купленной лицензии Minecraft: Java Edition.".to_string(),
        ));
    }
    if !prof_status.is_success() {
        let raw = String::from_utf8_lossy(&prof_bytes);
        return Err(KosterError::AuthError(format!(
            "Не удалось загрузить профиль Minecraft (HTTP {prof_status}): {}",
            raw.trim()
        )));
    }

    let profile: McProfileResponse = serde_json::from_slice(&prof_bytes)?;
    let mc_uuid = Uuid::parse_str(profile.id.trim()).map_err(|err| {
        KosterError::AuthError(format!(
            "Некорректный UUID профиля Minecraft '{}': {err}",
            profile.id
        ))
    })?;
    let official_skin_url = profile
        .skins
        .iter()
        .find(|s| s.state.eq_ignore_ascii_case("ACTIVE"))
        .or_else(|| profile.skins.first())
        .map(|s| s.url.clone());

    info!(
        username = %profile.name,
        uuid = %mc_uuid,
        "Authenticated official Microsoft Minecraft: Java Edition account"
    );

    Ok(MicrosoftAuthResult {
        username: profile.name,
        mc_uuid,
        msa_refresh_token: msa_refresh_token.to_string(),
        mc_access_token: mc_login.access_token,
        expires_at_unix,
        official_skin_url,
    })
}

/// Checks if a Microsoft account's Minecraft access token is nearing expiration and refreshes it
/// using the stored `msa_refresh_token`.
///
/// Returns `Ok(None)` if the token is still fresh (`expires_at_unix > now + 300s`).
pub async fn refresh_microsoft_account(
    http: &HttpClient,
    client_id: &str,
    account: &Account,
) -> Result<Option<MicrosoftAuthResult>> {
    refresh_microsoft_account_with_bases(http, MicrosoftEndpoints::default(), client_id, account)
        .await
}

/// Testable variant of [`refresh_microsoft_account`] with custom endpoints.
pub async fn refresh_microsoft_account_with_bases(
    http: &HttpClient,
    endpoints: MicrosoftEndpoints<'_>,
    client_id: &str,
    account: &Account,
) -> Result<Option<MicrosoftAuthResult>> {
    let AccountKind::Microsoft {
        msa_refresh_token,
        expires_at_unix,
        ..
    } = &account.kind
    else {
        return Ok(None);
    };

    if *expires_at_unix > now_unix_secs().saturating_add(REFRESH_SAFETY_WINDOW_SECS) {
        return Ok(None);
    }

    let cid = client_id.trim();
    if cid.is_empty() {
        return Err(KosterError::AuthError(
            "Для обновления сессии Microsoft требуется Microsoft Azure Client ID.".to_string(),
        ));
    }
    if msa_refresh_token.trim().is_empty() {
        return Err(KosterError::AuthError(
            "Токен обновления Microsoft отсутствует. Войдите в аккаунт Microsoft повторно."
                .to_string(),
        ));
    }

    let token_url = format!("{}/token", endpoints.oauth_base.trim_end_matches('/'));
    let form = format!(
        "client_id={}&grant_type=refresh_token&refresh_token={}&scope={}",
        percent_encode(cid),
        percent_encode(msa_refresh_token.trim()),
        percent_encode(MICROSOFT_OAUTH_SCOPE)
    );
    let (status, bytes) = http.post_form_status(&token_url, &form).await?;
    if !status.is_success() {
        let (_code, desc) = parse_oauth_error(&bytes, status);
        return Err(KosterError::AuthError(format!(
            "Сессия Microsoft истекла, войдите повторно: {desc}"
        )));
    }

    let parsed: OAuthTokenResponse = serde_json::from_slice(&bytes)?;
    let next_refresh = parsed
        .refresh_token
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| msa_refresh_token.clone());

    let result = exchange_msa_for_minecraft_with_bases(
        http,
        endpoints,
        &parsed.access_token,
        &next_refresh,
    )
    .await?;
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use crate::accounts::SkinModel;
    use crate::config::{MirrorConfig, ProxyConfig};

    fn spawn_mock_ms_server<F>(handler: F) -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>)
    where
        F: Fn(&str, &str) -> (&'static str, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let handler = Arc::new(handler);

        let handle = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0_u8; 8192];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first = req.lines().next().unwrap_or("");
                        let path = first.split_whitespace().nth(1).unwrap_or("/");
                        let (status_line, body) = handler(path, &req);
                        let resp = format!(
                            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        (format!("http://{addr}"), stop, handle)
    }

    #[tokio::test]
    async fn full_device_code_xbl_xsts_mc_profile_and_refresh_chain() {
        let token_polls = Arc::new(AtomicUsize::new(0));
        let polls_srv = Arc::clone(&token_polls);

        let (base, stop, handle) = spawn_mock_ms_server(move |path, req| match path {
            "/oauth/devicecode" => (
                "200 OK",
                r#"{"user_code":"ABCD-EFGH","verification_uri":"https://www.microsoft.com/link","device_code":"dev-code-123","expires_in":900,"interval":1,"message":"Open microsoft.com/link"}"#.to_string(),
            ),
            "/oauth/token" => {
                if req.contains("grant_type=refresh_token") {
                    (
                        "200 OK",
                        r#"{"access_token":"msa-refreshed-tok","refresh_token":"msa-refresh-2"}"#
                            .to_string(),
                    )
                } else {
                    let count = polls_srv.fetch_add(1, Ordering::SeqCst);
                    if count == 0 {
                        (
                            "400 Bad Request",
                            r#"{"error":"authorization_pending","error_description":"Waiting for user"}"#.to_string(),
                        )
                    } else {
                        (
                            "200 OK",
                            r#"{"access_token":"msa-access-1","refresh_token":"msa-refresh-1"}"#
                                .to_string(),
                        )
                    }
                }
            }
            "/xbl" => (
                "200 OK",
                r#"{"Token":"xbl-jwt-tok","DisplayClaims":{"xui":[{"uhs":"userhash123"}]}}"#
                    .to_string(),
            ),
            "/xsts" => (
                "200 OK",
                r#"{"Token":"xsts-jwt-tok","DisplayClaims":{"xui":[{"uhs":"userhash123"}]}}"#
                    .to_string(),
            ),
            "/mc/authentication/login_with_xbox" => (
                "200 OK",
                r#"{"access_token":"mc-jwt-secret","expires_in":86400}"#.to_string(),
            ),
            "/mc/minecraft/profile" => (
                "200 OK",
                r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch","skins":[{"state":"INACTIVE","url":"https://textures.minecraft.net/old.png"},{"state":"ACTIVE","url":"https://textures.minecraft.net/active.png"}]}"#.to_string(),
            ),
            _ => ("404 Not Found", r#"{"error":"not found"}"#.to_string()),
        });

        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let oauth_base = format!("{base}/oauth");
        let xbl_url = format!("{base}/xbl");
        let xsts_url = format!("{base}/xsts");
        let mc_base = format!("{base}/mc");
        let endpoints = MicrosoftEndpoints {
            oauth_base: &oauth_base,
            xbl_url: &xbl_url,
            xsts_url: &xsts_url,
            mc_services_base: &mc_base,
        };

        // 1. Start Device Code Flow
        let dc = start_device_code_flow_with_base(&http, &oauth_base, "test-client-id")
            .await
            .unwrap();
        assert_eq!(dc.user_code, "ABCD-EFGH");
        assert_eq!(dc.verification_uri, "https://www.microsoft.com/link");

        // 2. Poll (1 pending -> 2nd succeeds) + XBL + XSTS + MC Login + Profile
        let auth = poll_device_code_and_authenticate_with_bases(
            &http,
            endpoints,
            "test-client-id",
            &dc.device_code,
            1,
            30,
            None,
        )
        .await
        .unwrap();
        assert_eq!(auth.username, "Notch");
        assert_eq!(
            auth.mc_uuid.to_string(),
            "069a79f4-44e9-4726-a5be-fca90e38aaf5"
        );
        assert_eq!(auth.mc_access_token, "mc-jwt-secret");
        assert_eq!(auth.msa_refresh_token, "msa-refresh-1");
        assert_eq!(
            auth.official_skin_url.as_deref(),
            Some("https://textures.minecraft.net/active.png")
        );
        assert_eq!(token_polls.load(Ordering::SeqCst), 2);

        // 3. Fresh token skips refresh
        let fresh_acc = Account {
            id: Uuid::new_v4(),
            username: auth.username.clone(),
            mc_uuid: auth.mc_uuid,
            kind: AccountKind::Microsoft {
                msa_refresh_token: auth.msa_refresh_token.clone(),
                mc_access_token: auth.mc_access_token.clone(),
                expires_at_unix: now_unix_secs() + 3600,
                official_skin_url: auth.official_skin_url.clone(),
            },
            skin_file: None,
            skin_model: SkinModel::Classic,
        };
        assert!(
            refresh_microsoft_account_with_bases(&http, endpoints, "test-client-id", &fresh_acc)
                .await
                .unwrap()
                .is_none()
        );

        // 4. Expired token performs refresh
        let expired_acc = Account {
            kind: AccountKind::Microsoft {
                msa_refresh_token: "msa-refresh-1".to_string(),
                mc_access_token: "stale".to_string(),
                expires_at_unix: now_unix_secs().saturating_sub(10),
                official_skin_url: None,
            },
            ..fresh_acc
        };
        let refreshed =
            refresh_microsoft_account_with_bases(&http, endpoints, "test-client-id", &expired_acc)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(refreshed.msa_refresh_token, "msa-refresh-2");
        assert_eq!(refreshed.mc_access_token, "mc-jwt-secret");

        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[tokio::test]
    async fn handles_no_java_license_404_and_xsts_no_xbox_profile_2148916233() {
        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();

        // Case 1: 404 on /minecraft/profile -> clear Russian no-license error
        {
            let (base, stop, handle) = spawn_mock_ms_server(|path, _| match path {
                "/xbl" => (
                    "200 OK",
                    r#"{"Token":"xbl","DisplayClaims":{"xui":[{"uhs":"uhs1"}]}}"#.to_string(),
                ),
                "/xsts" => (
                    "200 OK",
                    r#"{"Token":"xsts","DisplayClaims":{"xui":[{"uhs":"uhs1"}]}}"#.to_string(),
                ),
                "/mc/authentication/login_with_xbox" => (
                    "200 OK",
                    r#"{"access_token":"mc-tok","expires_in":3600}"#.to_string(),
                ),
                "/mc/minecraft/profile" => ("404 Not Found", r#"{"error":"NOT_FOUND"}"#.to_string()),
                _ => ("404 Not Found", "{}".to_string()),
            });

            let xbl_url = format!("{base}/xbl");
            let xsts_url = format!("{base}/xsts");
            let mc_base = format!("{base}/mc");
            let endpoints = MicrosoftEndpoints {
                oauth_base: &base,
                xbl_url: &xbl_url,
                xsts_url: &xsts_url,
                mc_services_base: &mc_base,
            };

            let err = exchange_msa_for_minecraft_with_bases(&http, endpoints, "msa", "ref")
                .await
                .unwrap_err();
            match err {
                KosterError::AuthError(msg) => {
                    assert!(msg.contains("нет купленной лицензии"), "Unexpected: {msg}");
                }
                other => panic!("Expected AuthError, got {other:?}"),
            }

            stop.store(true, Ordering::Relaxed);
            handle.join().unwrap();
        }

        // Case 2: 401 XErr 2148916233 on XSTS -> clear Russian no-Xbox-profile error
        {
            let (base, stop, handle) = spawn_mock_ms_server(|path, _| match path {
                "/xbl" => (
                    "200 OK",
                    r#"{"Token":"xbl","DisplayClaims":{"xui":[{"uhs":"uhs1"}]}}"#.to_string(),
                ),
                "/xsts" => (
                    "401 Unauthorized",
                    r#"{"Identity":"0","XErr":2148916233,"Message":"No Xbox account"}"#.to_string(),
                ),
                _ => ("404 Not Found", "{}".to_string()),
            });

            let xbl_url = format!("{base}/xbl");
            let xsts_url = format!("{base}/xsts");
            let mc_base = format!("{base}/mc");
            let endpoints = MicrosoftEndpoints {
                oauth_base: &base,
                xbl_url: &xbl_url,
                xsts_url: &xsts_url,
                mc_services_base: &mc_base,
            };

            let err = exchange_msa_for_minecraft_with_bases(&http, endpoints, "msa", "ref")
                .await
                .unwrap_err();
            match err {
                KosterError::AuthError(msg) => {
                    assert!(msg.contains("нет профиля Xbox"), "Unexpected: {msg}");
                }
                other => panic!("Expected AuthError, got {other:?}"),
            }

            stop.store(true, Ordering::Relaxed);
            handle.join().unwrap();
        }
    }
}
