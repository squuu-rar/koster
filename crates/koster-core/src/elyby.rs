use std::fs;
use std::path::{Path, PathBuf};

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use uuid::Uuid;

use crate::accounts::{Account, AccountKind, SkinModel};
use crate::error::{KosterError, Result};
use crate::net::{ExpectedHash, HttpClient, ProgressCallback};
use crate::paths::KosterPaths;

pub const ELYBY_AUTH_BASE_URL: &str = "https://authserver.ely.by";
pub const AUTHLIB_INJECTOR_LATEST_URL: &str =
    "https://authlib-injector.yushi.moe/artifact/latest.json";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthenticateRequest<'a> {
    username: &'a str,
    password: String,
    client_token: &'a str,
    request_user: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenRequest<'a> {
    access_token: &'a str,
    client_token: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_user: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct YggdrasilProfile {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct YggdrasilAuthResponse {
    access_token: String,
    #[serde(default)]
    client_token: Option<String>,
    #[serde(default)]
    selected_profile: Option<YggdrasilProfile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct YggdrasilErrorResponse {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AuthlibInjectorLatest {
    version: String,
    download_url: String,
    checksums: AuthlibInjectorChecksums,
}

#[derive(Debug, Deserialize)]
struct AuthlibInjectorChecksums {
    sha256: String,
}

fn parse_error_message(bytes: &[u8], status: StatusCode) -> String {
    if let Ok(parsed) = serde_json::from_slice::<YggdrasilErrorResponse>(bytes) {
        if let Some(msg) = parsed.error_message
            && !msg.trim().is_empty()
        {
            return msg;
        }
        if let Some(err) = parsed.error
            && !err.trim().is_empty()
        {
            return err;
        }
    }

    let raw = String::from_utf8_lossy(bytes).trim().to_string();
    if raw.is_empty() {
        format!("HTTP {status}")
    } else {
        raw
    }
}

fn is_two_factor_error(status: StatusCode, message: &str, raw_body: &[u8]) -> bool {
    if status != StatusCode::UNAUTHORIZED && status != StatusCode::FORBIDDEN {
        return false;
    }

    let msg_lower = message.to_ascii_lowercase();
    let body_lower = String::from_utf8_lossy(raw_body).to_ascii_lowercase();
    let needles = ["two factor", "two-factor", "totp", "2fa"];
    needles
        .iter()
        .any(|needle| msg_lower.contains(needle) || body_lower.contains(needle))
}

/// Authenticates an Ely.by account via the Yggdrasil protocol (`https://authserver.ely.by`).
pub async fn authenticate(
    http: &HttpClient,
    username_or_email: &str,
    password: &str,
    totp_code: Option<&str>,
    client_token: &str,
) -> Result<Account> {
    authenticate_with_base(
        http,
        ELYBY_AUTH_BASE_URL,
        username_or_email,
        password,
        totp_code,
        client_token,
    )
    .await
}

/// Testable variant of [`authenticate`] accepting a custom base URL.
pub async fn authenticate_with_base(
    http: &HttpClient,
    base_url: &str,
    username_or_email: &str,
    password: &str,
    totp_code: Option<&str>,
    client_token: &str,
) -> Result<Account> {
    let trimmed_user = username_or_email.trim();
    if trimmed_user.is_empty() {
        return Err(KosterError::AuthError(
            "Username or email cannot be empty".to_string(),
        ));
    }
    if password.is_empty() {
        return Err(KosterError::AuthError(
            "Password cannot be empty".to_string(),
        ));
    }

    let combined_password = match totp_code.map(str::trim).filter(|c| !c.is_empty()) {
        Some(code) => format!("{password}:{code}"),
        None => password.to_string(),
    };

    let url = format!("{}/auth/authenticate", base_url.trim_end_matches('/'));
    let request = AuthenticateRequest {
        username: trimmed_user,
        password: combined_password,
        client_token,
        request_user: false,
    };

    let (status, body) = http.post_json_status(&url, &request).await?;
    if !status.is_success() {
        let message = parse_error_message(&body, status);
        if is_two_factor_error(status, &message, &body) {
            return Err(KosterError::TwoFactorRequired);
        }
        return Err(KosterError::AuthError(message));
    }

    let parsed: YggdrasilAuthResponse = serde_json::from_slice(&body)?;
    let profile = parsed.selected_profile.ok_or_else(|| {
        KosterError::AuthError(
            "Ely.by response did not include a selectedProfile".to_string(),
        )
    })?;

    let mc_uuid = Uuid::parse_str(profile.id.trim()).map_err(|err| {
        KosterError::AuthError(format!(
            "Invalid profile UUID '{}' returned by Ely.by: {err}",
            profile.id
        ))
    })?;

    Ok(Account {
        id: Uuid::new_v4(),
        username: profile.name,
        mc_uuid,
        kind: AccountKind::ElyBy {
            access_token: Some(parsed.access_token),
            client_token: parsed
                .client_token
                .unwrap_or_else(|| client_token.to_string()),
        },
        skin_file: None,
        skin_model: SkinModel::Classic,
    })
}

/// Validates an Ely.by account's access token and refreshes it if expired.
///
/// Returns `Ok(true)` if the account was mutated (and should be saved to `AccountStore`),
/// or `Ok(false)` if the existing token was already valid.
pub async fn validate_or_refresh(http: &HttpClient, account: &mut Account) -> Result<bool> {
    validate_or_refresh_with_base(http, ELYBY_AUTH_BASE_URL, account).await
}

/// Testable variant of [`validate_or_refresh`] accepting a custom base URL.
pub async fn validate_or_refresh_with_base(
    http: &HttpClient,
    base_url: &str,
    account: &mut Account,
) -> Result<bool> {
    let (access_token, client_token) = match &account.kind {
        AccountKind::Offline | AccountKind::Microsoft { .. } => return Ok(false),
        AccountKind::ElyBy {
            access_token,
            client_token,
        } => {
            let Some(token) = access_token.clone().filter(|t| !t.trim().is_empty()) else {
                return Err(KosterError::AuthError(
                    "Ely.by account does not have an access token; please sign in again".to_string(),
                ));
            };
            (token, client_token.clone())
        }
    };

    let base = base_url.trim_end_matches('/');

    // 1. Validate existing token
    let validate_url = format!("{base}/auth/validate");
    let validate_req = TokenRequest {
        access_token: &access_token,
        client_token: &client_token,
        request_user: None,
    };
    let (status, _) = http.post_json_status(&validate_url, &validate_req).await?;
    if status == StatusCode::NO_CONTENT || status == StatusCode::OK {
        return Ok(false);
    }

    // 2. Refresh token
    info!(username = %account.username, %status, "Ely.by token invalid; attempting refresh");
    let refresh_url = format!("{base}/auth/refresh");
    let refresh_req = TokenRequest {
        access_token: &access_token,
        client_token: &client_token,
        request_user: Some(false),
    };
    let (refresh_status, refresh_body) = http.post_json_status(&refresh_url, &refresh_req).await?;
    if !refresh_status.is_success() {
        let msg = parse_error_message(&refresh_body, refresh_status);
        return Err(KosterError::AuthError(format!(
            "Failed to refresh Ely.by session: {msg}"
        )));
    }

    let refreshed: YggdrasilAuthResponse = serde_json::from_slice(&refresh_body)?;
    if let Some(profile) = refreshed.selected_profile {
        if let Ok(uuid) = Uuid::parse_str(profile.id.trim()) {
            account.mc_uuid = uuid;
        }
        if !profile.name.trim().is_empty() {
            account.username = profile.name;
        }
    }

    account.kind = AccountKind::ElyBy {
        access_token: Some(refreshed.access_token),
        client_token: refreshed.client_token.unwrap_or(client_token),
    };

    Ok(true)
}

fn find_cached_authlib_injector(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut jars: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("authlib-injector-") && n.ends_with(".jar"))
        })
        .collect();
    jars.sort();
    jars.pop()
}

fn sanitize_version_segment(raw: &str) -> Result<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        return Err(KosterError::AuthError(format!(
            "Invalid authlib-injector version string: '{raw}'"
        )));
    }
    Ok(clean)
}

/// Ensures `authlib-injector` is downloaded, SHA-256 verified, and cached locally.
///
/// Falls back to an existing cached JAR with a warning if the metadata endpoint is unreachable.
pub async fn ensure_authlib_injector(
    http: &HttpClient,
    paths: &KosterPaths,
    on_progress: Option<ProgressCallback>,
) -> Result<PathBuf> {
    ensure_authlib_injector_with_url(http, paths, AUTHLIB_INJECTOR_LATEST_URL, on_progress).await
}

/// Testable variant of [`ensure_authlib_injector`] accepting a custom metadata URL.
pub async fn ensure_authlib_injector_with_url(
    http: &HttpClient,
    paths: &KosterPaths,
    latest_url: &str,
    on_progress: Option<ProgressCallback>,
) -> Result<PathBuf> {
    let cache_dir = paths.cache_dir().join("authlib-injector");
    tokio::fs::create_dir_all(&cache_dir).await?;

    match http.get_json::<AuthlibInjectorLatest>(latest_url).await {
        Ok(meta) => {
            let safe_ver = sanitize_version_segment(&meta.version)?;
            let jar_path = cache_dir.join(format!("authlib-injector-{safe_ver}.jar"));
            let expected = ExpectedHash::sha256(&meta.checksums.sha256);

            match http
                .download_file(&meta.download_url, &jar_path, Some(&expected), on_progress)
                .await
            {
                Ok(()) => Ok(jar_path),
                Err(err) => {
                    let cache_for_scan = cache_dir.clone();
                    if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
                        find_cached_authlib_injector(&cache_for_scan)
                    })
                    .await
                    {
                        warn!(
                            error = %err,
                            fallback = %cached.display(),
                            "Failed to download latest authlib-injector; falling back to cached JAR"
                        );
                        return Ok(cached);
                    }
                    Err(err)
                }
            }
        }
        Err(err) => {
            let cache_for_scan = cache_dir.clone();
            if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
                find_cached_authlib_injector(&cache_for_scan)
            })
            .await
            {
                warn!(
                    error = %err,
                    fallback = %cached.display(),
                    "authlib-injector metadata unavailable; using cached JAR"
                );
                return Ok(cached);
            }
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use crate::config::{MirrorConfig, ProxyConfig};

    fn spawn_single_response_server(status_line: &'static str, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            stream.flush().unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn authenticate_success_and_two_factor_required() {
        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();

        // 1. Successful login
        let ok_base = spawn_single_response_server(
            "200 OK",
            r#"{
                "accessToken": "tok-access-123",
                "clientToken": "tok-client-456",
                "selectedProfile": {
                    "id": "5627dd98e6be3c21b8a8e92344183641",
                    "name": "ElyPlayer"
                }
            }"#,
        );
        let account = authenticate_with_base(
            &client,
            &ok_base,
            "player@example.com",
            "secret-pass",
            Some("123456"),
            "tok-client-456",
        )
        .await
        .unwrap();

        assert_eq!(account.username, "ElyPlayer");
        assert_eq!(
            account.mc_uuid.to_string(),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        assert!(matches!(
            account.kind,
            AccountKind::ElyBy {
                access_token: Some(ref t),
                ref client_token
            } if t == "tok-access-123" && client_token == "tok-client-456"
        ));

        // 2. Two-factor required error (401)
        let totp_base = spawn_single_response_server(
            "401 Unauthorized",
            r#"{
                "error": "ForbiddenOperationException",
                "errorMessage": "Account protected with two factor auth."
            }"#,
        );
        let err = authenticate_with_base(
            &client,
            &totp_base,
            "player@example.com",
            "secret-pass",
            None,
            "tok-client-456",
        )
        .await
        .unwrap_err();
        assert!(matches!(err, KosterError::TwoFactorRequired));
    }

    #[tokio::test]
    async fn validate_or_refresh_handles_204_valid_and_403_refresh() {
        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();

        // Case 1: /auth/validate returns 204 No Content -> no refresh needed
        let valid_base = spawn_single_response_server("204 No Content", "");
        let mut account = Account {
            id: Uuid::new_v4(),
            username: "ElyPlayer".to_string(),
            mc_uuid: Uuid::parse_str("5627dd98-e6be-3c21-b8a8-e92344183641").unwrap(),
            kind: AccountKind::ElyBy {
                access_token: Some("old-token".to_string()),
                client_token: "client-1".to_string(),
            },
            skin_file: None,
            skin_model: SkinModel::Classic,
        };
        let refreshed = validate_or_refresh_with_base(&client, &valid_base, &mut account)
            .await
            .unwrap();
        assert!(!refreshed);

        // Case 2: /auth/validate returns 403 -> /auth/refresh issues new token
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // Request 1: /auth/validate -> 403
            {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0_u8; 4096];
                let _ = stream.read(&mut buf);
                let body = r#"{"error":"ForbiddenOperationException","errorMessage":"Invalid token"}"#;
                let resp = format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            // Request 2: /auth/refresh -> 200 with new accessToken
            {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0_u8; 4096];
                let _ = stream.read(&mut buf);
                let body = r#"{
                    "accessToken": "new-refreshed-token",
                    "clientToken": "client-1",
                    "selectedProfile": {
                        "id": "5627dd98e6be3c21b8a8e92344183641",
                        "name": "ElyPlayerRenamed"
                    }
                }"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
        });

        let refresh_base = format!("http://{addr}");
        let refreshed = validate_or_refresh_with_base(&client, &refresh_base, &mut account)
            .await
            .unwrap();
        assert!(refreshed);
        assert_eq!(account.username, "ElyPlayerRenamed");
        assert!(matches!(
            account.kind,
            AccountKind::ElyBy {
                access_token: Some(ref t),
                ..
            } if t == "new-refreshed-token"
        ));

        server.join().unwrap();
    }
}
