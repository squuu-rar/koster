use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, RANGE};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::task::JoinSet;
use tracing::{debug, warn};

use crate::config::{MirrorConfig, ProxyConfig};
use crate::error::{KosterError, Result};
use crate::fs_util::{replace_file_atomic_async, temp_path_with_suffix};
use crate::minecraft::launch::LaunchCancelToken;

const USER_AGENT: &str = "KosterLauncher/0.1.0";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(90);
const HEAD_PROBE_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_RETRY_ATTEMPTS: u32 = 3;
const INITIAL_BACKOFF_MS: u64 = 250;
const BULK_POOL_MAX_IDLE_PER_HOST: usize = 16;
const RANGED_MIN_BYTES: u64 = 256 * 1024;
const RANGED_SMALL_CHUNK_BYTES: u64 = 256 * 1024;
const RANGED_CHUNK_SIZE: u64 = 512 * 1024;
const RANGED_MAX_WORKERS: usize = 8;
const RANGED_MAX_RETRIES: u32 = 6;

/// RFC 3986 percent-encoding for URL query parameters (UTF-8 bytes, uppercase `%XX`).
pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3 / 2);
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
    out
}

/// Supported cryptographic hash algorithms for artifact verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashAlgorithm {
    Sha1,
    Sha256,
}

/// Expected hash digest for verifying downloaded or cached files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedHash {
    pub algorithm: HashAlgorithm,
    pub hex: String,
}

impl ExpectedHash {
    pub fn sha1(hex: impl Into<String>) -> Self {
        Self {
            algorithm: HashAlgorithm::Sha1,
            hex: hex.into(),
        }
    }

    pub fn sha256(hex: impl Into<String>) -> Self {
        Self {
            algorithm: HashAlgorithm::Sha256,
            hex: hex.into(),
        }
    }
}

/// Streaming download progress notification payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Progress callback invoked as chunks arrive during [`HttpClient::download_file`].
pub type ProgressCallback = Arc<dyn Fn(DownloadProgress) + Send + Sync>;

enum IncrementalHasher {
    Sha1(Sha1),
    Sha256(Sha256),
}

impl IncrementalHasher {
    fn new(algorithm: HashAlgorithm) -> Self {
        match algorithm {
            HashAlgorithm::Sha1 => Self::Sha1(Sha1::new()),
            HashAlgorithm::Sha256 => Self::Sha256(Sha256::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(h) => h.update(bytes),
            Self::Sha256(h) => h.update(bytes),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Self::Sha1(h) => hex::encode(h.finalize()),
            Self::Sha256(h) => hex::encode(h.finalize()),
        }
    }
}

/// Computes the lowercase hex hash of a file on disk using streaming I/O.
pub fn compute_file_hash(path: &Path, algorithm: HashAlgorithm) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = IncrementalHasher::new(algorithm);
    let mut buf = [0_u8; 64 * 1024];

    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    Ok(hasher.finalize_hex())
}

/// Verifies whether `path` matches the `expected` hash (case-insensitive hex).
pub fn verify_file_hash(path: &Path, expected: &ExpectedHash) -> Result<bool> {
    let actual = compute_file_hash(path, expected.algorithm)?;
    Ok(actual == expected.hex.trim().to_ascii_lowercase())
}

/// Verifies `path` against `expected`, returning [`KosterError::HashMismatch`] if different.
pub fn assert_file_hash(path: &Path, expected: &ExpectedHash) -> Result<()> {
    let actual = compute_file_hash(path, expected.algorithm)?;
    let expected_norm = expected.hex.trim().to_ascii_lowercase();
    if actual != expected_norm {
        return Err(KosterError::HashMismatch {
            expected: expected_norm,
            actual,
        });
    }
    Ok(())
}

/// Configured HTTP client with proxy support, mirror URL rewriting, retries, and hash-verified downloads.
#[derive(Debug, Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    /// Dedicated HTTP/1.1 client opening independent TCP connections for parallel icon and ranged downloads.
    bulk_client: reqwest::Client,
    mirrors: MirrorConfig,
}

impl HttpClient {
    fn configure_builder(
        mut builder: reqwest::ClientBuilder,
        proxy: &ProxyConfig,
    ) -> Result<reqwest::ClientBuilder> {
        builder = builder
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT);

        match proxy {
            ProxyConfig::None => {
                builder = builder.no_proxy();
            }
            ProxyConfig::System => {
                // Uses reqwest's built-in system-proxy support.
            }
            ProxyConfig::Custom { url } => {
                let reqwest_proxy = reqwest::Proxy::all(url.trim()).map_err(|err| {
                    KosterError::InvalidConfig(format!("Invalid proxy URL '{url}': {err}"))
                })?;
                builder = builder.proxy(reqwest_proxy);
            }
        }
        Ok(builder)
    }

    /// Builds a new [`HttpClient`] from proxy and mirror settings.
    pub fn new(proxy: &ProxyConfig, mirrors: &MirrorConfig) -> Result<Self> {
        proxy.validate()?;

        let client = Self::configure_builder(reqwest::Client::builder(), proxy)?.build()?;
        let bulk_client = Self::configure_builder(
            reqwest::Client::builder()
                .http1_only()
                .pool_max_idle_per_host(BULK_POOL_MAX_IDLE_PER_HOST),
            proxy,
        )?
        .build()?;

        Ok(Self {
            client,
            bulk_client,
            mirrors: mirrors.clone(),
        })
    }

    /// Creates a minimal direct [`HttpClient`] without proxy or mirrors (infallible fallback).
    pub fn direct_fallback() -> Self {
        let bulk_client = reqwest::Client::builder()
            .http1_only()
            .pool_max_idle_per_host(BULK_POOL_MAX_IDLE_PER_HOST)
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client: reqwest::Client::new(),
            bulk_client,
            mirrors: MirrorConfig::default(),
        }
    }

    /// Rewrites an upstream URL to the configured mirror base URL if a matching mirror is active.
    pub fn rewrite_url(&self, url: &str) -> String {
        let rules: [(&[&str], &Option<String>); 7] = [
            (
                &[
                    "https://launchermeta.mojang.com",
                    "https://piston-meta.mojang.com",
                    "https://piston-data.mojang.com",
                ],
                &self.mirrors.mojang_meta,
            ),
            (
                &["https://resources.download.minecraft.net"],
                &self.mirrors.mojang_assets,
            ),
            (
                &["https://libraries.minecraft.net"],
                &self.mirrors.mojang_libraries,
            ),
            (&["https://api.modrinth.com"], &self.mirrors.modrinth_api),
            (
                &["https://cdn.modrinth.com", "https://cdn-raw.modrinth.com"],
                &self.mirrors.modrinth_cdn,
            ),
            (
                &["https://api.curseforge.com"],
                &self.mirrors.curseforge_api,
            ),
            (&["https://api.adoptium.net"], &self.mirrors.adoptium_api),
        ];

        for (origins, maybe_mirror) in rules {
            let Some(mirror) = maybe_mirror.as_deref() else {
                continue;
            };
            let normalized_mirror = mirror.trim().trim_end_matches('/');
            if normalized_mirror.is_empty() {
                continue;
            }

            for origin in origins {
                if let Some(rest) = url.strip_prefix(origin)
                    && (rest.is_empty()
                        || rest.starts_with('/')
                        || rest.starts_with('?')
                        || rest.starts_with('#'))
                {
                    return format!("{normalized_mirror}{rest}");
                }
            }
        }

        url.to_string()
    }

    /// Fetches and deserializes a JSON document with exponential backoff retries on transient failures.
    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        self.get_json_with_headers(url, &[]).await
    }

    fn build_header_map(headers: &[(String, String)]) -> Result<HeaderMap> {
        let mut header_map = HeaderMap::new();
        for (name, value) in headers {
            let header_name = HeaderName::from_bytes(name.as_bytes()).map_err(|err| {
                KosterError::InvalidConfig(format!("Invalid HTTP header name '{name}': {err}"))
            })?;
            let header_value = HeaderValue::from_str(value).map_err(|err| {
                KosterError::InvalidConfig(format!("Invalid HTTP header value for '{name}': {err}"))
            })?;
            header_map.insert(header_name, header_value);
        }
        Ok(header_map)
    }

    /// Fetches and deserializes a JSON document with custom headers and retries on transient failures.
    pub async fn get_json_with_headers<T: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<T> {
        let header_map = Self::build_header_map(headers)?;

        let target_url = self.rewrite_url(url);
        let mut last_error = String::new();

        for attempt in 1..=MAX_RETRY_ATTEMPTS {
            match self
                .client
                .get(&target_url)
                .headers(header_map.clone())
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status();
                    if is_retryable_status(status) {
                        last_error = format!("HTTP {status}");
                        warn!(
                            url = %target_url,
                            attempt,
                            %status,
                            "Retryable HTTP status while fetching JSON"
                        );
                    } else if !status.is_success() {
                        return Err(response.error_for_status().err().map_or_else(
                            || {
                                KosterError::InvalidConfig(format!(
                                    "Unexpected HTTP error status {status}"
                                ))
                            },
                            KosterError::Http,
                        ));
                    } else {
                        match response.bytes().await {
                            Ok(bytes) => {
                                let parsed: T = serde_json::from_slice(&bytes)?;
                                return Ok(parsed);
                            }
                            Err(err) if is_retryable_reqwest_error(&err) => {
                                last_error = err.to_string();
                                warn!(
                                    url = %target_url,
                                    attempt,
                                    error = %err,
                                    "Transient error reading JSON response body"
                                );
                            }
                            Err(err) => return Err(KosterError::Http(err)),
                        }
                    }
                }
                Err(err) if is_retryable_reqwest_error(&err) => {
                    last_error = err.to_string();
                    warn!(
                        url = %target_url,
                        attempt,
                        error = %err,
                        "Transient network error while fetching JSON"
                    );
                }
                Err(err) => return Err(KosterError::Http(err)),
            }

            if attempt < MAX_RETRY_ATTEMPTS {
                sleep_backoff(attempt).await;
            }
        }

        Err(KosterError::NetworkRetryExhausted {
            url: target_url,
            attempts: MAX_RETRY_ATTEMPTS,
            last_error,
        })
    }

    /// Sends an HTTP POST request with a JSON body and returns the raw status code and response bytes.
    pub async fn post_json_status<B: Serialize + ?Sized>(
        &self,
        url: &str,
        body: &B,
    ) -> Result<(StatusCode, Vec<u8>)> {
        self.post_json_status_with_headers(url, &[], body).await
    }

    /// Sends an HTTP POST request with custom headers and a JSON body, returning raw status and bytes.
    pub async fn post_json_status_with_headers<B: Serialize + ?Sized>(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &B,
    ) -> Result<(StatusCode, Vec<u8>)> {
        let header_map = Self::build_header_map(headers)?;
        let target_url = self.rewrite_url(url);
        let response = self
            .client
            .post(&target_url)
            .headers(header_map)
            .json(body)
            .send()
            .await?;
        let status = response.status();
        let bytes = response.bytes().await?.to_vec();
        Ok((status, bytes))
    }

    /// Sends an HTTP POST request with `application/x-www-form-urlencoded` body, returning raw status and bytes.
    pub async fn post_form_status(
        &self,
        url: &str,
        form_body: &str,
    ) -> Result<(StatusCode, Vec<u8>)> {
        let target_url = self.rewrite_url(url);
        let response = self
            .client
            .post(&target_url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body.to_string())
            .send()
            .await?;
        let status = response.status();
        let bytes = response.bytes().await?.to_vec();
        Ok((status, bytes))
    }

    /// Sends an HTTP GET request with custom headers, returning raw status code and response bytes.
    pub async fn get_status_with_headers(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(StatusCode, Vec<u8>)> {
        let header_map = Self::build_header_map(headers)?;
        let target_url = self.rewrite_url(url);
        let response = self
            .client
            .get(&target_url)
            .headers(header_map)
            .send()
            .await?;
        let status = response.status();
        let bytes = response.bytes().await?.to_vec();
        Ok((status, bytes))
    }

    /// Sends an HTTP POST request with a JSON body and deserializes the JSON response.
    ///
    /// Fails immediately on non-2xx responses (no automatic retries on 4xx).
    pub async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        url: &str,
        body: &B,
    ) -> Result<T> {
        let target_url = self.rewrite_url(url);
        let response = self.client.post(&target_url).json(body).send().await?;
        let response = response.error_for_status()?;
        let bytes = response.bytes().await?;
        let parsed: T = serde_json::from_slice(&bytes)?;
        Ok(parsed)
    }

    /// Sends an HTTP POST request with custom headers and a JSON body, retrying transiently
    /// on network errors and 5xx/429 responses while failing immediately on 4xx responses.
    pub async fn post_json_with_headers<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &B,
    ) -> Result<T> {
        let header_map = Self::build_header_map(headers)?;
        let target_url = self.rewrite_url(url);
        let mut last_error = String::new();

        for attempt in 1..=MAX_RETRY_ATTEMPTS {
            match self
                .client
                .post(&target_url)
                .headers(header_map.clone())
                .json(body)
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status();
                    if is_retryable_status(status) {
                        last_error = format!("HTTP {status}");
                        warn!(
                            url = %target_url,
                            attempt,
                            %status,
                            "Retryable HTTP status while posting JSON"
                        );
                    } else if !status.is_success() {
                        return Err(response.error_for_status().err().map_or_else(
                            || {
                                KosterError::InvalidConfig(format!(
                                    "Unexpected HTTP error status {status}"
                                ))
                            },
                            KosterError::Http,
                        ));
                    } else {
                        match response.bytes().await {
                            Ok(bytes) => {
                                let parsed: T = serde_json::from_slice(&bytes)?;
                                return Ok(parsed);
                            }
                            Err(err) if is_retryable_reqwest_error(&err) => {
                                last_error = err.to_string();
                                warn!(
                                    url = %target_url,
                                    attempt,
                                    error = %err,
                                    "Transient error reading POST JSON response body"
                                );
                            }
                            Err(err) => return Err(KosterError::Http(err)),
                        }
                    }
                }
                Err(err) if is_retryable_reqwest_error(&err) => {
                    last_error = err.to_string();
                    warn!(
                        url = %target_url,
                        attempt,
                        error = %err,
                        "Transient network error while posting JSON"
                    );
                }
                Err(err) => return Err(KosterError::Http(err)),
            }

            if attempt < MAX_RETRY_ATTEMPTS {
                sleep_backoff(attempt).await;
            }
        }

        Err(KosterError::NetworkRetryExhausted {
            url: target_url,
            attempts: MAX_RETRY_ATTEMPTS,
            last_error,
        })
    }

    /// Fetches a UTF-8 text response with a single request and custom timeout (e.g., translation API).
    pub async fn get_text_with_timeout(&self, url: &str, timeout: Duration) -> Result<String> {
        let target_url = self.rewrite_url(url);
        let response = self
            .client
            .get(&target_url)
            .timeout(timeout)
            .send()
            .await?
            .error_for_status()?;
        let text = response.text().await?;
        Ok(text)
    }

    /// Downloads raw bytes from `url` with a strict upper bound `max_bytes`.
    pub async fn get_bytes_limited(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>> {
        self.get_bytes_limited_with_timeout(url, max_bytes, READ_TIMEOUT)
            .await
    }

    /// Downloads raw bytes from `url` with a strict upper bound `max_bytes` and total request timeout.
    ///
    /// Uses the dedicated HTTP/1.1 `bulk_client` so parallel icon and gallery fetches run over
    /// independent TCP connections instead of sharing a single throttled HTTP/2 pipe.
    pub async fn get_bytes_limited_with_timeout(
        &self,
        url: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let target_url = self.rewrite_url(url);
        let response = self
            .bulk_client
            .get(&target_url)
            .timeout(timeout)
            .send()
            .await?;
        let response = response.error_for_status()?;

        if let Some(cl) = response.content_length()
            && cl > max_bytes as u64
        {
            return Err(KosterError::InvalidConfig(format!(
                "Remote asset exceeds size limit ({cl} > {max_bytes} bytes): {target_url}"
            )));
        }

        let mut buf = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res?;
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(KosterError::InvalidConfig(format!(
                    "Remote asset exceeded size limit ({max_bytes} bytes) while streaming: {target_url}"
                )));
            }
            buf.extend_from_slice(&chunk);
        }

        Ok(buf)
    }

    /// Downloads `url` to `dest` using streaming I/O, on-the-fly hash verification, and atomic rename.
    ///
    /// If `dest` already exists and `expected_hash` matches, downloading is skipped immediately.
    pub async fn download_file(
        &self,
        url: &str,
        dest: &Path,
        expected_hash: Option<&ExpectedHash>,
        on_progress: Option<ProgressCallback>,
    ) -> Result<()> {
        self.download_file_cancellable(url, dest, expected_hash, on_progress, None)
            .await
    }

    /// Same as [`Self::download_file`], with cooperative cancellation via `cancel`.
    pub async fn download_file_cancellable(
        &self,
        url: &str,
        dest: &Path,
        expected_hash: Option<&ExpectedHash>,
        on_progress: Option<ProgressCallback>,
        cancel: Option<&LaunchCancelToken>,
    ) -> Result<()> {
        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }

        if let Some(expected) = expected_hash {
            let dest_buf = dest.to_path_buf();
            let expected_owned = expected.clone();
            let existing_size = tokio::task::spawn_blocking(move || -> Result<Option<u64>> {
                match verify_file_hash(&dest_buf, &expected_owned) {
                    Ok(true) => {
                        let size = std::fs::metadata(&dest_buf).map(|m| m.len()).unwrap_or(0);
                        Ok(Some(size))
                    }
                    Ok(false) => Ok(None),
                    Err(KosterError::Io(io_err))
                        if io_err.kind() == std::io::ErrorKind::NotFound =>
                    {
                        Ok(None)
                    }
                    Err(err) => Err(err),
                }
            })
            .await
            .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

            if let Some(size) = existing_size {
                debug!(path = %dest.display(), "File already matches expected hash; skipping download");
                if let Some(cb) = &on_progress {
                    cb(DownloadProgress {
                        downloaded_bytes: size,
                        total_bytes: Some(size),
                    });
                }
                return Ok(());
            }
        }

        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }

        let target_url = self.rewrite_url(url);

        // Probe for HTTP Range support so files >= 256 KiB download across up to 8 parallel HTTP/1.1 connections.
        if let Some((resolved_url, total_len)) =
            self.probe_range_support(&target_url, cancel).await?
        {
            match self
                .download_file_ranged(
                    &resolved_url,
                    dest,
                    total_len,
                    expected_hash,
                    on_progress.as_ref(),
                    cancel,
                )
                .await
            {
                Ok(()) => return Ok(()),
                Err(RangedDownloadOutcome::FallbackToStream) => {
                    debug!(
                        url = %target_url,
                        resolved_url = %resolved_url,
                        "Server did not honor HTTP 206 Range request; falling back to single-stream download"
                    );
                }
                Err(RangedDownloadOutcome::Fatal(err)) => return Err(err),
            }
        }

        let mut last_error = String::new();

        for attempt in 1..=MAX_RETRY_ATTEMPTS {
            if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
                return Err(KosterError::Cancelled);
            }

            let send_res = match cancel {
                Some(tok) => {
                    let mut rx = tok.subscribe();
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut rx) => return Err(KosterError::Cancelled),
                        res = self.bulk_client.get(&target_url).send() => res,
                    }
                }
                None => self.bulk_client.get(&target_url).send().await,
            };

            let response = match send_res {
                Ok(resp) => {
                    let status = resp.status();
                    if is_retryable_status(status) {
                        last_error = format!("HTTP {status}");
                        warn!(
                            url = %target_url,
                            attempt,
                            %status,
                            "Retryable HTTP status during download"
                        );
                        if attempt < MAX_RETRY_ATTEMPTS {
                            sleep_backoff_cancellable(attempt, cancel).await?;
                        }
                        continue;
                    }
                    if !status.is_success() {
                        return Err(resp.error_for_status().err().map_or_else(
                            || {
                                KosterError::InvalidConfig(format!(
                                    "Unexpected HTTP error status {status}"
                                ))
                            },
                            KosterError::Http,
                        ));
                    }
                    resp
                }
                Err(err) if is_retryable_reqwest_error(&err) => {
                    last_error = err.to_string();
                    warn!(
                        url = %target_url,
                        attempt,
                        error = %err,
                        "Transient network error starting download"
                    );
                    if attempt < MAX_RETRY_ATTEMPTS {
                        sleep_backoff_cancellable(attempt, cancel).await?;
                    }
                    continue;
                }
                Err(err) => return Err(KosterError::Http(err)),
            };

            let total_bytes = response.content_length();
            let part_path = temp_path_with_suffix(dest, "part");
            let mut hasher = expected_hash.map(|e| IncrementalHasher::new(e.algorithm));

            let stream_result = stream_response_to_file(
                response,
                &part_path,
                total_bytes,
                hasher.as_mut(),
                on_progress.as_ref(),
                cancel,
            )
            .await;

            match stream_result {
                Ok(()) => {
                    if let (Some(expected), Some(finished_hasher)) = (expected_hash, hasher) {
                        let actual = finished_hasher.finalize_hex();
                        let expected_norm = expected.hex.trim().to_ascii_lowercase();
                        if actual != expected_norm {
                            let _ = tokio::fs::remove_file(&part_path).await;
                            return Err(KosterError::HashMismatch {
                                expected: expected_norm,
                                actual,
                            });
                        }
                    }

                    if let Err(err) = replace_file_atomic_async(&part_path, dest).await {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err(err);
                    }

                    return Ok(());
                }
                Err(StreamError::Retryable(msg)) => {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    last_error = msg;
                    warn!(
                        url = %target_url,
                        attempt,
                        error = %last_error,
                        "Transient error while streaming download"
                    );
                    if attempt < MAX_RETRY_ATTEMPTS {
                        sleep_backoff_cancellable(attempt, cancel).await?;
                    }
                }
                Err(StreamError::Fatal(err)) => {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(err);
                }
            }
        }

        Err(KosterError::NetworkRetryExhausted {
            url: target_url,
            attempts: MAX_RETRY_ATTEMPTS,
            last_error,
        })
    }

    /// Probes `target_url` with a short HTTP/1.1 `HEAD` request to check if `Accept-Ranges: bytes`
    /// and `Content-Length >= 256 KiB` are advertised for parallel multi-segment downloading.
    ///
    /// Returns the final resolved URL after any HTTP redirects together with the byte length so
    /// subsequent `Range` segment requests hit the final CDN host directly.
    async fn probe_range_support(
        &self,
        target_url: &str,
        cancel: Option<&LaunchCancelToken>,
    ) -> Result<Option<(String, u64)>> {
        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }

        let head_fut = self
            .bulk_client
            .head(target_url)
            .timeout(HEAD_PROBE_TIMEOUT)
            .send();

        let resp = match cancel {
            Some(tok) => {
                let mut rx = tok.subscribe();
                tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut rx) => return Err(KosterError::Cancelled),
                    res = head_fut => res,
                }
            }
            None => head_fut.await,
        };

        let Ok(resp) = resp else {
            return Ok(None);
        };

        if resp.status() != StatusCode::OK {
            return Ok(None);
        }

        let accepts_bytes = resp
            .headers()
            .get_all(ACCEPT_RANGES)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| v.to_ascii_lowercase().contains("bytes"));
        if !accepts_bytes {
            return Ok(None);
        }

        let content_len = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .or_else(|| resp.content_length());

        let resolved_url = resp.url().to_string();
        match content_len {
            Some(len) if len >= RANGED_MIN_BYTES => Ok(Some((resolved_url, len))),
            _ => Ok(None),
        }
    }

    /// Downloads `target_url` in parallel HTTP/1.1 `Range` chunks (512 KiB work-stealing queue
    /// with mid-chunk resume) into `<dest>.part.<uuid>`, verifies the expected hash over the
    /// assembled file, and atomically replaces `dest`.
    async fn download_file_ranged(
        &self,
        target_url: &str,
        dest: &Path,
        total_len: u64,
        expected_hash: Option<&ExpectedHash>,
        on_progress: Option<&ProgressCallback>,
        cancel: Option<&LaunchCancelToken>,
    ) -> std::result::Result<(), RangedDownloadOutcome> {
        let chunks = Arc::new(build_ranged_chunks(total_len));
        let worker_count = chunks.len().clamp(2, RANGED_MAX_WORKERS);
        let next_chunk_idx = Arc::new(AtomicUsize::new(0));
        let part_path = temp_path_with_suffix(dest, "part");

        // Pre-allocate the temporary file to the exact target length.
        {
            let alloc_path = part_path.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                let f = File::create(&alloc_path)?;
                f.set_len(total_len)?;
                Ok(())
            })
            .await
            .map_err(|e| RangedDownloadOutcome::Fatal(KosterError::Io(std::io::Error::other(e.to_string()))))?
            .map_err(RangedDownloadOutcome::Fatal)?;
        }

        let total_downloaded = Arc::new(AtomicU64::new(0));
        let high_water = Arc::new(AtomicU64::new(0));
        let mut join_set: JoinSet<std::result::Result<(), RangedDownloadOutcome>> = JoinSet::new();

        for _ in 0..worker_count {
            let bulk = self.bulk_client.clone();
            let seg_url = target_url.to_string();
            let seg_path = part_path.clone();
            let seg_chunks = Arc::clone(&chunks);
            let seg_next_idx = Arc::clone(&next_chunk_idx);
            let seg_downloaded = Arc::clone(&total_downloaded);
            let seg_high_water = Arc::clone(&high_water);
            let seg_progress = on_progress.cloned();
            let seg_cancel = cancel.cloned();

            join_set.spawn(async move {
                loop {
                    let idx = seg_next_idx.fetch_add(1, Ordering::Relaxed);
                    let Some(&(start, end)) = seg_chunks.get(idx) else {
                        break;
                    };
                    download_range_chunk(
                        &bulk,
                        &seg_url,
                        &seg_path,
                        start,
                        end,
                        total_len,
                        &seg_downloaded,
                        &seg_high_water,
                        seg_progress.as_ref(),
                        seg_cancel.as_ref(),
                    )
                    .await?;
                }
                Ok(())
            });
        }

        let mut cancel_rx = cancel.map(LaunchCancelToken::subscribe);
        let mut first_outcome: Option<RangedDownloadOutcome> = None;

        loop {
            let next_res = match cancel_rx.as_mut() {
                Some(rx) => {
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(rx) => {
                            first_outcome = Some(RangedDownloadOutcome::Fatal(KosterError::Cancelled));
                            break;
                        }
                        res = join_set.join_next() => res,
                    }
                }
                None => join_set.join_next().await,
            };

            let Some(joined) = next_res else {
                break;
            };

            match joined {
                Ok(Ok(())) => {}
                Ok(Err(outcome)) => {
                    first_outcome = Some(outcome);
                    break;
                }
                Err(join_err) => {
                    first_outcome = Some(RangedDownloadOutcome::Fatal(KosterError::Io(
                        std::io::Error::other(join_err.to_string()),
                    )));
                    break;
                }
            }
        }

        if let Some(outcome) = first_outcome {
            join_set.abort_all();
            while join_set.join_next().await.is_some() {}
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(outcome);
        }

        // Flush assembled file to disk and verify full digest off the async runtime.
        let verify_path = part_path.clone();
        let expected_owned = expected_hash.cloned();
        let verify_res = tokio::task::spawn_blocking(move || -> Result<()> {
            let f = OpenOptions::new().write(true).open(&verify_path)?;
            f.sync_all()?;
            drop(f);
            if let Some(expected) = expected_owned.as_ref() {
                assert_file_hash(&verify_path, expected)?;
            }
            Ok(())
        })
        .await
        .map_err(|e| KosterError::Io(std::io::Error::other(e.to_string())));

        match verify_res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(RangedDownloadOutcome::Fatal(err));
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(RangedDownloadOutcome::Fatal(err));
            }
        }

        if let Err(err) = replace_file_atomic_async(&part_path, dest).await {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(RangedDownloadOutcome::Fatal(err));
        }

        if let Some(cb) = on_progress {
            cb(DownloadProgress {
                downloaded_bytes: total_len,
                total_bytes: Some(total_len),
            });
        }

        debug!(
            url = %target_url,
            chunks = chunks.len(),
            workers = worker_count,
            total_len,
            "Completed parallel HTTP/1.1 Range download"
        );
        Ok(())
    }
}

fn build_ranged_chunks(total_len: u64) -> Vec<(u64, u64)> {
    if total_len == 0 {
        return Vec::new();
    }
    if total_len < 1024 * 1024 {
        let count = ((total_len / RANGED_SMALL_CHUNK_BYTES) as usize).clamp(2, 4);
        let base = total_len / (count as u64);
        let mut out = Vec::with_capacity(count);
        for idx in 0..count {
            let start = (idx as u64) * base;
            let end = if idx + 1 == count {
                total_len - 1
            } else {
                ((idx as u64) + 1) * base - 1
            };
            out.push((start, end));
        }
        return out;
    }

    let mut out = Vec::new();
    let mut start: u64 = 0;
    while start < total_len {
        let end = start.saturating_add(RANGED_CHUNK_SIZE - 1).min(total_len - 1);
        out.push((start, end));
        start = end.saturating_add(1);
    }
    out
}

enum RangedDownloadOutcome {
    FallbackToStream,
    Fatal(KosterError),
}

#[allow(clippy::too_many_arguments)]
async fn download_range_chunk(
    bulk: &reqwest::Client,
    url: &str,
    part_path: &Path,
    start: u64,
    end: u64,
    total_len: u64,
    total_downloaded: &Arc<AtomicU64>,
    high_water: &Arc<AtomicU64>,
    on_progress: Option<&ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> std::result::Result<(), RangedDownloadOutcome> {
    let mut chunk_cursor: u64 = start;
    let mut last_error = String::new();

    for attempt in 1..=RANGED_MAX_RETRIES {
        if chunk_cursor > end {
            return Ok(());
        }
        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(RangedDownloadOutcome::Fatal(KosterError::Cancelled));
        }

        let remaining_for_chunk = end - chunk_cursor + 1;
        let range_header = format!("bytes={chunk_cursor}-{end}");
        let send_fut = bulk.get(url).header(RANGE, &range_header).send();
        let send_res = match cancel {
            Some(tok) => {
                let mut rx = tok.subscribe();
                tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut rx) => {
                        return Err(RangedDownloadOutcome::Fatal(KosterError::Cancelled));
                    }
                    res = send_fut => res,
                }
            }
            None => send_fut.await,
        };

        let response = match send_res {
            Ok(resp) => {
                let status = resp.status();
                if matches!(
                    status,
                    StatusCode::OK
                        | StatusCode::BAD_REQUEST
                        | StatusCode::FORBIDDEN
                        | StatusCode::NOT_FOUND
                        | StatusCode::METHOD_NOT_ALLOWED
                        | StatusCode::RANGE_NOT_SATISFIABLE
                        | StatusCode::NOT_IMPLEMENTED
                ) {
                    return Err(RangedDownloadOutcome::FallbackToStream);
                }
                if is_retryable_status(status) {
                    last_error = format!("HTTP {status} for range {range_header}");
                    if attempt < RANGED_MAX_RETRIES {
                        sleep_backoff_cancellable(attempt, cancel)
                            .await
                            .map_err(RangedDownloadOutcome::Fatal)?;
                    }
                    continue;
                }
                if status != StatusCode::PARTIAL_CONTENT {
                    return Err(RangedDownloadOutcome::Fatal(
                        resp.error_for_status().err().map_or_else(
                            || {
                                KosterError::InvalidConfig(format!(
                                    "Unexpected HTTP status {status} for range {range_header}"
                                ))
                            },
                            KosterError::Http,
                        ),
                    ));
                }
                resp
            }
            Err(err) if is_retryable_reqwest_error(&err) => {
                last_error = err.to_string();
                if attempt < RANGED_MAX_RETRIES {
                    sleep_backoff_cancellable(attempt, cancel)
                        .await
                        .map_err(RangedDownloadOutcome::Fatal)?;
                }
                continue;
            }
            Err(err) => return Err(RangedDownloadOutcome::Fatal(KosterError::Http(err))),
        };

        let mut stream = response.bytes_stream();
        let mut cancel_rx = cancel.map(LaunchCancelToken::subscribe);
        let mut seg_buf: Vec<u8> = Vec::with_capacity(remaining_for_chunk.min(128 * 1024) as usize);
        let mut attempt_received: u64 = 0;
        let mut write_offset: u64 = chunk_cursor;
        let mut retry_reason: Option<String> = None;

        loop {
            let next_item = match cancel_rx.as_mut() {
                Some(rx) => {
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(rx) => {
                            return Err(RangedDownloadOutcome::Fatal(KosterError::Cancelled));
                        }
                        item = stream.next() => item,
                    }
                }
                None => stream.next().await,
            };

            let Some(chunk_res) = next_item else {
                break;
            };

            let chunk = match chunk_res {
                Ok(bytes) => bytes,
                Err(err) if is_retryable_stream_error(&err) => {
                    retry_reason = Some(err.to_string());
                    break;
                }
                Err(err) => return Err(RangedDownloadOutcome::Fatal(KosterError::Http(err))),
            };

            let remaining = remaining_for_chunk.saturating_sub(attempt_received);
            if (chunk.len() as u64) > remaining {
                retry_reason = Some(format!(
                    "Range {range_header} returned more bytes than requested"
                ));
                break;
            }

            seg_buf.extend_from_slice(&chunk);
            attempt_received = attempt_received.saturating_add(chunk.len() as u64);

            let current = total_downloaded.fetch_add(chunk.len() as u64, Ordering::Relaxed)
                + (chunk.len() as u64);
            let reported = high_water
                .fetch_max(current, Ordering::Relaxed)
                .max(current)
                .min(total_len);
            if let Some(cb) = on_progress {
                cb(DownloadProgress {
                    downloaded_bytes: reported,
                    total_bytes: Some(total_len),
                });
            }

            // Flush periodically in >= 128 KiB blocks to keep memory low and advance cursor early.
            if seg_buf.len() >= 128 * 1024 {
                let to_write = std::mem::take(&mut seg_buf);
                let write_len = to_write.len() as u64;
                let offset = write_offset;
                let path_clone = part_path.to_path_buf();
                tokio::task::spawn_blocking(move || {
                    write_slice_at_offset(&path_clone, offset, &to_write)
                })
                .await
                .map_err(|e| {
                    RangedDownloadOutcome::Fatal(KosterError::Io(std::io::Error::other(
                        e.to_string(),
                    )))
                })?
                .map_err(RangedDownloadOutcome::Fatal)?;
                write_offset = write_offset.saturating_add(write_len);
                chunk_cursor = write_offset;
            }
        }

        // Persist any buffered bytes received before EOF or mid-stream TCP disconnect so the
        // next retry resumes strictly from the exact byte offset already saved on disk.
        if !seg_buf.is_empty() {
            let to_write = std::mem::take(&mut seg_buf);
            let write_len = to_write.len() as u64;
            let offset = write_offset;
            let path_clone = part_path.to_path_buf();
            tokio::task::spawn_blocking(move || {
                write_slice_at_offset(&path_clone, offset, &to_write)
            })
            .await
            .map_err(|e| {
                RangedDownloadOutcome::Fatal(KosterError::Io(std::io::Error::other(
                    e.to_string(),
                )))
            })?
            .map_err(RangedDownloadOutcome::Fatal)?;
            write_offset = write_offset.saturating_add(write_len);
            chunk_cursor = write_offset;
        }

        if chunk_cursor > end && retry_reason.is_none() {
            return Ok(());
        }

        if let Some(reason) = retry_reason {
            last_error = reason;
            debug!(
                url = %url,
                attempt,
                chunk_cursor,
                end,
                error = %last_error,
                "Range chunk stream interrupted; resuming from persisted offset"
            );
        } else {
            last_error = format!(
                "Truncated range {range_header}: reached offset {chunk_cursor} of {}",
                end + 1
            );
            debug!(
                url = %url,
                attempt,
                chunk_cursor,
                end,
                "Range chunk truncated; resuming from persisted offset"
            );
        }

        if attempt < RANGED_MAX_RETRIES {
            sleep_backoff_cancellable(attempt, cancel)
                .await
                .map_err(RangedDownloadOutcome::Fatal)?;
        }
    }

    Err(RangedDownloadOutcome::Fatal(
        KosterError::NetworkRetryExhausted {
            url: url.to_string(),
            attempts: RANGED_MAX_RETRIES,
            last_error,
        },
    ))
}

fn write_slice_at_offset(path: &Path, offset: u64, data: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new().write(true).open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    f.write_all(data)?;
    Ok(())
}

enum StreamError {
    Retryable(String),
    Fatal(KosterError),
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

async fn sleep_backoff_cancellable(attempt: u32, cancel: Option<&LaunchCancelToken>) -> Result<()> {
    let shift = attempt.saturating_sub(1).min(4);
    let delay = Duration::from_millis(INITIAL_BACKOFF_MS * (1_u64 << shift));
    match cancel {
        Some(tok) => {
            let mut rx = tok.subscribe();
            tokio::select! {
                biased;
                _ = wait_cancelled(&mut rx) => Err(KosterError::Cancelled),
                _ = tokio::time::sleep(delay) => Ok(()),
            }
        }
        None => {
            tokio::time::sleep(delay).await;
            Ok(())
        }
    }
}

async fn stream_response_to_file(
    response: reqwest::Response,
    part_path: &Path,
    total_bytes: Option<u64>,
    mut hasher: Option<&mut IncrementalHasher>,
    on_progress: Option<&ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> std::result::Result<(), StreamError> {
    let mut file = tokio::fs::File::create(part_path)
        .await
        .map_err(|e| StreamError::Fatal(e.into()))?;
    let mut stream = response.bytes_stream();
    let mut downloaded_bytes: u64 = 0;

    let mut cancel_rx = cancel.map(LaunchCancelToken::subscribe);

    loop {
        let next_item = match cancel_rx.as_mut() {
            Some(rx) => {
                tokio::select! {
                    biased;
                    _ = wait_cancelled(rx) => return Err(StreamError::Fatal(KosterError::Cancelled)),
                    item = stream.next() => item,
                }
            }
            None => stream.next().await,
        };

        let Some(chunk_res) = next_item else {
            break;
        };

        let chunk = match chunk_res {
            Ok(bytes) => bytes,
            Err(err) if is_retryable_stream_error(&err) => {
                return Err(StreamError::Retryable(err.to_string()));
            }
            Err(err) => return Err(StreamError::Fatal(KosterError::Http(err))),
        };

        file.write_all(&chunk)
            .await
            .map_err(|e| StreamError::Fatal(e.into()))?;

        if let Some(h) = hasher.as_deref_mut() {
            h.update(&chunk);
        }

        downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);
        if let Some(cb) = on_progress {
            cb(DownloadProgress {
                downloaded_bytes,
                total_bytes,
            });
        }
    }

    file.flush()
        .await
        .map_err(|e| StreamError::Fatal(e.into()))?;
    file.sync_all()
        .await
        .map_err(|e| StreamError::Fatal(e.into()))?;
    Ok(())
}

fn is_retryable_status(status: StatusCode) -> bool {
    status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS
}

fn is_retryable_reqwest_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_body() || err.is_request()
}

/// For raw byte downloads (`bytes_stream`), `reqwest` with compression enabled wraps mid-stream
/// TCP disconnects (`UnexpectedEof` / `IncompleteBody`) as `Decode` errors — treat them as
/// retryable/resumable too.
fn is_retryable_stream_error(err: &reqwest::Error) -> bool {
    is_retryable_reqwest_error(err) || err.is_decode()
}

async fn sleep_backoff(attempt: u32) {
    let shift = attempt.saturating_sub(1).min(4);
    let delay = Duration::from_millis(INITIAL_BACKOFF_MS * (1_u64 << shift));
    tokio::time::sleep(delay).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn rewrite_url_applies_configured_mirrors_and_preserves_unmatched() {
        let mirrors = MirrorConfig {
            mojang_meta: Some("https://mirror.example.com/meta/".to_string()),
            mojang_assets: Some("https://mirror.example.com/assets".to_string()),
            mojang_libraries: Some("https://mirror.example.com/libs".to_string()),
            modrinth_api: Some("https://mirror.example.com/modrinth".to_string()),
            modrinth_cdn: Some("https://mirror.example.com/modrinth-cdn/".to_string()),
            curseforge_api: None,
            adoptium_api: Some("https://mirror.example.com/adoptium".to_string()),
        };

        let client = HttpClient::new(&ProxyConfig::None, &mirrors).unwrap();

        assert_eq!(
            client.rewrite_url(
                "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
            ),
            "https://mirror.example.com/meta/mc/game/version_manifest_v2.json"
        );
        assert_eq!(
            client.rewrite_url("https://resources.download.minecraft.net/ab/abcdef"),
            "https://mirror.example.com/assets/ab/abcdef"
        );
        assert_eq!(
            client.rewrite_url("https://libraries.minecraft.net/com/mojang/authlib.jar"),
            "https://mirror.example.com/libs/com/mojang/authlib.jar"
        );
        assert_eq!(
            client.rewrite_url("https://api.modrinth.com/v2/search?query=sodium"),
            "https://mirror.example.com/modrinth/v2/search?query=sodium"
        );
        assert_eq!(
            client.rewrite_url("https://cdn.modrinth.com/data/AANobbMI/icon.png"),
            "https://mirror.example.com/modrinth-cdn/data/AANobbMI/icon.png"
        );
        assert_eq!(
            client.rewrite_url("https://cdn-raw.modrinth.com/data/AANobbMI/shot.png"),
            "https://mirror.example.com/modrinth-cdn/data/AANobbMI/shot.png"
        );
        // Unconfigured mirror stays unchanged
        assert_eq!(
            client.rewrite_url("https://api.curseforge.com/v1/mods"),
            "https://api.curseforge.com/v1/mods"
        );
        // Lookalike host prefix must NOT be rewritten
        assert_eq!(
            client.rewrite_url("https://api.modrinth.com.evil.test/v2/search"),
            "https://api.modrinth.com.evil.test/v2/search"
        );
        assert_eq!(
            client.rewrite_url("https://cdn.modrinth.com.evil.test/data/x.png"),
            "https://cdn.modrinth.com.evil.test/data/x.png"
        );
    }

    #[test]
    fn verify_and_assert_file_hash_sha1_and_sha256() {
        let tmp = tempdir().unwrap();
        let file_path = tmp.path().join("sample.txt");
        let payload = b"Koster launcher test payload";
        fs::write(&file_path, payload).unwrap();

        // Expected digests for "Koster launcher test payload"
        let sha1_hex = hex::encode(Sha1::digest(payload));
        let sha256_hex = hex::encode(Sha256::digest(payload));

        let ok_sha1 = ExpectedHash::sha1(sha1_hex.to_uppercase());
        let ok_sha256 = ExpectedHash::sha256(sha256_hex.clone());
        let bad_sha1 = ExpectedHash::sha1("0000000000000000000000000000000000000000");
        let bad_sha256 = ExpectedHash::sha256(
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        );

        assert!(verify_file_hash(&file_path, &ok_sha1).unwrap());
        assert!(verify_file_hash(&file_path, &ok_sha256).unwrap());
        assert_file_hash(&file_path, &ok_sha1).unwrap();
        assert_file_hash(&file_path, &ok_sha256).unwrap();

        assert!(!verify_file_hash(&file_path, &bad_sha1).unwrap());
        assert!(!verify_file_hash(&file_path, &bad_sha256).unwrap());

        let err_sha1 = assert_file_hash(&file_path, &bad_sha1).unwrap_err();
        assert!(matches!(err_sha1, KosterError::HashMismatch { .. }));

        let err_sha256 = assert_file_hash(&file_path, &bad_sha256).unwrap_err();
        assert!(matches!(err_sha256, KosterError::HashMismatch { .. }));
    }

    #[tokio::test]
    async fn download_file_skips_when_existing_hash_matches() {
        use std::sync::atomic::{AtomicU64, Ordering};

        let tmp = tempdir().unwrap();
        let dest = tmp.path().join("cached.bin");
        let payload = b"already-downloaded-content";
        fs::write(&dest, payload).unwrap();

        let expected = ExpectedHash::sha256(hex::encode(Sha256::digest(payload)));
        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();

        let reported = Arc::new(AtomicU64::new(0));
        let reported_cb = Arc::clone(&reported);
        let cb: ProgressCallback = Arc::new(move |p| {
            reported_cb.store(p.downloaded_bytes, Ordering::SeqCst);
        });

        // Unreachable URL proves no network call is attempted on hash match
        client
            .download_file(
                "http://127.0.0.1:1/must-not-be-called",
                &dest,
                Some(&expected),
                Some(cb),
            )
            .await
            .unwrap();

        assert_eq!(reported.load(Ordering::SeqCst), payload.len() as u64);
    }

    #[tokio::test]
    async fn download_file_streams_verifies_and_cleans_up_on_mismatch() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicU64, Ordering};

        let body = b"hello-koster-stream-body";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let mut gets_served = 0usize;
            while gets_served < 2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = [0_u8; 1024];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                if req_str.starts_with("HEAD ") {
                    let resp = "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    stream.write_all(resp.as_bytes()).unwrap();
                    stream.flush().unwrap();
                    continue;
                }
                gets_served += 1;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(header.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
                stream.flush().unwrap();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let url = format!("http://{addr}/artifact.bin");

        // 1. Valid hash succeeds and invokes progress callback
        let ok_dest = tmp.path().join("ok.bin");
        let expected_ok = ExpectedHash::sha1(hex::encode(Sha1::digest(body)));
        let progress_bytes = Arc::new(AtomicU64::new(0));
        let progress_cb = Arc::clone(&progress_bytes);
        client
            .download_file(
                &url,
                &ok_dest,
                Some(&expected_ok),
                Some(Arc::new(move |p| {
                    progress_cb.store(p.downloaded_bytes, Ordering::SeqCst);
                })),
            )
            .await
            .unwrap();

        assert_eq!(fs::read(&ok_dest).unwrap(), body);
        assert_eq!(progress_bytes.load(Ordering::SeqCst), body.len() as u64);

        // 2. Wrong hash returns HashMismatch and leaves no .part or dest file
        let bad_dest = tmp.path().join("bad.bin");
        let expected_bad = ExpectedHash::sha1("0000000000000000000000000000000000000000");
        let err = client
            .download_file(&url, &bad_dest, Some(&expected_bad), None)
            .await
            .unwrap_err();
        assert!(matches!(err, KosterError::HashMismatch { .. }));
        assert!(!bad_dest.exists());

        let leftovers: Vec<_> = fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".part."))
            .collect();
        assert!(leftovers.is_empty());

        server.join().unwrap();
    }

    #[tokio::test]
    async fn get_json_retries_on_503_and_succeeds() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        #[derive(Debug, Deserialize, PartialEq, Eq)]
        struct Payload {
            status: String,
        }

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            // Attempt 1: 503 Service Unavailable
            {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = [0_u8; 1024];
                let _ = stream.read(&mut req_buf);
                let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            // Attempt 2: 200 OK JSON
            {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = [0_u8; 1024];
                let _ = stream.read(&mut req_buf);
                let json = r#"{"status":"ok"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json.len(),
                    json
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let url = format!("http://{addr}/health");
        let parsed: Payload = client.get_json(&url).await.unwrap();
        assert_eq!(
            parsed,
            Payload {
                status: "ok".to_string()
            }
        );

        server.join().unwrap();
    }

    #[tokio::test]
    async fn download_file_ranged_parallel_206_verifies_sha1() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        // 600_000 bytes (>= 256 KiB -> triggers 2+ parallel HTTP/1.1 Range segments)
        let payload: Arc<Vec<u8>> = Arc::new(
            (0..600_000_usize)
                .map(|i| ((i * 31 + 17) % 251) as u8)
                .collect(),
        );
        let expected_sha1 = ExpectedHash::sha1(hex::encode(Sha1::digest(&*payload)));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let range_requests = Arc::new(AtomicUsize::new(0));
        let stop_srv = Arc::clone(&stop);
        let range_srv = Arc::clone(&range_requests);
        let payload_srv = Arc::clone(&payload);

        let server = std::thread::spawn(move || {
            let mut worker_handles = Vec::new();
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let p = Arc::clone(&payload_srv);
                        let rc = Arc::clone(&range_srv);
                        worker_handles.push(std::thread::spawn(move || {
                            let mut buf = [0_u8; 4096];
                            let n = stream.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                return;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            if req.starts_with("HEAD ") {
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    p.len()
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                let _ = stream.flush();
                                return;
                            }

                            let range_line = req
                                .lines()
                                .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                                .and_then(|l| l.split_once(':'))
                                .map(|(_, v)| v.trim().to_string());

                            if let Some(val) = range_line
                                && let Some(spec) = val.strip_prefix("bytes=")
                                && let Some((s, e)) = spec.split_once('-')
                                && let (Ok(start), Ok(end)) =
                                    (s.trim().parse::<usize>(), e.trim().parse::<usize>())
                                && start <= end
                                && end < p.len()
                            {
                                rc.fetch_add(1, Ordering::SeqCst);
                                let slice = &p[start..=end];
                                let header = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    p.len(),
                                    slice.len()
                                );
                                let _ = stream.write_all(header.as_bytes());
                                let _ = stream.write_all(slice);
                                let _ = stream.flush();
                                return;
                            }

                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                p.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&p);
                            let _ = stream.flush();
                        }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            for h in worker_handles {
                let _ = h.join();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let dest = tmp.path().join("ranged.jar");
        let url = format!("http://{addr}/mod.jar");

        let max_seen = Arc::new(AtomicU64::new(0));
        let max_seen_cb = Arc::clone(&max_seen);
        let monotonic_ok = Arc::new(AtomicBool::new(true));
        let mono_cb = Arc::clone(&monotonic_ok);

        client
            .download_file(
                &url,
                &dest,
                Some(&expected_sha1),
                Some(Arc::new(move |p| {
                    let prev = max_seen_cb.fetch_max(p.downloaded_bytes, Ordering::SeqCst);
                    if p.downloaded_bytes < prev {
                        mono_cb.store(false, Ordering::SeqCst);
                    }
                })),
            )
            .await
            .unwrap();

        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();

        assert_eq!(fs::read(&dest).unwrap(), *payload);
        assert!(
            range_requests.load(Ordering::SeqCst) > 1,
            "Expected multiple parallel Range requests, got {}",
            range_requests.load(Ordering::SeqCst)
        );
        assert!(monotonic_ok.load(Ordering::SeqCst));
        assert_eq!(max_seen.load(Ordering::SeqCst), payload.len() as u64);
    }

    #[tokio::test]
    async fn download_file_ranged_follows_redirect_before_range_segments() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let payload: Arc<Vec<u8>> = Arc::new(
            (0..600_000_usize)
                .map(|i| ((i * 29 + 7) % 251) as u8)
                .collect(),
        );
        let expected_sha1 = ExpectedHash::sha1(hex::encode(Sha1::digest(&*payload)));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let final_range_206s = Arc::new(AtomicUsize::new(0));
        let redirect_range_404s = Arc::new(AtomicUsize::new(0));
        let stop_srv = Arc::clone(&stop);
        let final_rc = Arc::clone(&final_range_206s);
        let redir_rc = Arc::clone(&redirect_range_404s);
        let payload_srv = Arc::clone(&payload);

        let server = std::thread::spawn(move || {
            let mut worker_handles = Vec::new();
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let p = Arc::clone(&payload_srv);
                        let frc = Arc::clone(&final_rc);
                        let rrc = Arc::clone(&redir_rc);
                        worker_handles.push(std::thread::spawn(move || {
                            let mut buf = [0_u8; 4096];
                            let n = stream.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                return;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let first_line = req.lines().next().unwrap_or("");
                            let mut parts = first_line.split_whitespace();
                            let method = parts.next().unwrap_or("");
                            let path = parts.next().unwrap_or("");

                            let range_line = req
                                .lines()
                                .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                                .and_then(|l| l.split_once(':'))
                                .map(|(_, v)| v.trim().to_string());

                            if path == "/redirect" {
                                if method == "HEAD" {
                                    let resp = format!(
                                        "HTTP/1.1 302 Found\r\nLocation: http://{addr}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                    );
                                    let _ = stream.write_all(resp.as_bytes());
                                    let _ = stream.flush();
                                    return;
                                }
                                if method == "GET" && range_line.is_some() {
                                    // Mimic edge.forgecdn.net returning 404 on Range requests before redirect
                                    rrc.fetch_add(1, Ordering::SeqCst);
                                    let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                    let _ = stream.write_all(resp.as_bytes());
                                    let _ = stream.flush();
                                    return;
                                }
                            }

                            if path == "/final" {
                                if method == "HEAD" {
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        p.len()
                                    );
                                    let _ = stream.write_all(resp.as_bytes());
                                    let _ = stream.flush();
                                    return;
                                }
                                if method == "GET"
                                    && let Some(val) = range_line
                                    && let Some(spec) = val.strip_prefix("bytes=")
                                    && let Some((s, e)) = spec.split_once('-')
                                    && let (Ok(start), Ok(end)) =
                                        (s.trim().parse::<usize>(), e.trim().parse::<usize>())
                                    && start <= end
                                    && end < p.len()
                                {
                                    frc.fetch_add(1, Ordering::SeqCst);
                                    let slice = &p[start..=end];
                                    let header = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        p.len(),
                                        slice.len()
                                    );
                                    let _ = stream.write_all(header.as_bytes());
                                    let _ = stream.write_all(slice);
                                    let _ = stream.flush();
                                    return;
                                }
                            }

                            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            for h in worker_handles {
                let _ = h.join();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let dest = tmp.path().join("redirected-shader.zip");
        let url = format!("http://{addr}/redirect");

        client
            .download_file(&url, &dest, Some(&expected_sha1), None)
            .await
            .unwrap();

        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();

        assert_eq!(fs::read(&dest).unwrap(), *payload);
        assert_eq!(
            redirect_range_404s.load(Ordering::SeqCst),
            0,
            "Range requests must target /final directly, never /redirect"
        );
        assert!(
            final_range_206s.load(Ordering::SeqCst) > 1,
            "Expected multiple parallel Range requests against /final, got {}",
            final_range_206s.load(Ordering::SeqCst)
        );
    }

    #[tokio::test]
    async fn download_file_ranged_resumes_mid_chunk_after_disconnect() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        // 1_200_000 bytes (>= 1 MiB) -> 512 KiB chunks: 0-524287, 524288-1048575, 1048576-1199999
        let payload: Arc<Vec<u8>> = Arc::new(
            (0..1_200_000_usize)
                .map(|i| ((i * 37 + 11) % 251) as u8)
                .collect(),
        );
        let expected_sha1 = ExpectedHash::sha1(hex::encode(Sha1::digest(&*payload)));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let first_chunk_starts_at_zero = Arc::new(AtomicUsize::new(0));
        let resumed_from_100k = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let zero_cnt = Arc::clone(&first_chunk_starts_at_zero);
        let resumed_flag = Arc::clone(&resumed_from_100k);
        let payload_srv = Arc::clone(&payload);

        let server = std::thread::spawn(move || {
            let mut worker_handles = Vec::new();
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let p = Arc::clone(&payload_srv);
                        let zc = Arc::clone(&zero_cnt);
                        let rf = Arc::clone(&resumed_flag);
                        worker_handles.push(std::thread::spawn(move || {
                            let mut buf = [0_u8; 4096];
                            let n = stream.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                return;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            if req.starts_with("HEAD ") {
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    p.len()
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                let _ = stream.flush();
                                return;
                            }

                            let range_line = req
                                .lines()
                                .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                                .and_then(|l| l.split_once(':'))
                                .map(|(_, v)| v.trim().to_string());

                            if let Some(val) = range_line
                                && let Some(spec) = val.strip_prefix("bytes=")
                                && let Some((s, e)) = spec.split_once('-')
                                && let (Ok(start), Ok(end)) =
                                    (s.trim().parse::<usize>(), e.trim().parse::<usize>())
                                && start <= end
                                && end < p.len()
                            {
                                let slice = &p[start..=end];
                                let header = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    p.len(),
                                    slice.len()
                                );
                                let _ = stream.write_all(header.as_bytes());

                                if start == 0 && end == 524_287 {
                                    let seen = zc.fetch_add(1, Ordering::SeqCst);
                                    if seen == 0 {
                                        // Send only first 100 KiB and forcibly tear down TCP socket!
                                        let partial = 100 * 1024;
                                        let _ = stream.write_all(&slice[..partial]);
                                        let _ = stream.flush();
                                        drop(stream);
                                        return;
                                    }
                                }

                                if start == 100 * 1024 && end == 524_287 {
                                    rf.store(true, Ordering::SeqCst);
                                }

                                let _ = stream.write_all(slice);
                                let _ = stream.flush();
                            }
                        }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            for h in worker_handles {
                let _ = h.join();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let dest = tmp.path().join("resumed.jar");
        let url = format!("http://{addr}/big.jar");

        client
            .download_file(&url, &dest, Some(&expected_sha1), None)
            .await
            .unwrap();

        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();

        assert_eq!(fs::read(&dest).unwrap(), *payload);
        assert_eq!(
            first_chunk_starts_at_zero.load(Ordering::SeqCst),
            1,
            "Client must NOT restart chunk 0 from byte 0 after mid-chunk disconnect"
        );
        assert!(
            resumed_from_100k.load(Ordering::SeqCst),
            "Expected client to resume chunk 0 strictly at Range: bytes=102400-524287"
        );
    }

    #[test]
    fn percent_encode_follows_rfc3986_for_spaces_cyrillic_and_facets() {
        assert_eq!(percent_encode("abc-123_456.789~"), "abc-123_456.789~");
        assert_eq!(percent_encode("sodium mod"), "sodium%20mod");
        assert_eq!(percent_encode("Костёр"), "%D0%9A%D0%BE%D1%81%D1%82%D1%91%D1%80");
        assert_eq!(
            percent_encode(r#"[["project_type:mod"],["versions:1.21.4"]]"#),
            "%5B%5B%22project_type%3Amod%22%5D%2C%5B%22versions%3A1.21.4%22%5D%5D"
        );
    }
}
