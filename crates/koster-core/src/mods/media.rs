use std::path::PathBuf;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tracing::debug;

use crate::error::{KosterError, Result};
use crate::fs_util::write_bytes_atomic;
use crate::net::HttpClient;
use crate::paths::KosterPaths;

/// Default maximum size for project icons (2 MiB).
pub const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;
/// Default maximum size for gallery screenshots (8 MiB).
pub const MAX_GALLERY_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Fast timeout for icon fetches so slow CDN edges fail fast instead of stalling batches.
const ICON_NETWORK_TIMEOUT: Duration = Duration::from_secs(12);
/// Slightly higher timeout for full gallery screenshots.
const GALLERY_NETWORK_TIMEOUT: Duration = Duration::from_secs(25);

fn cache_path_for_url(paths: &KosterPaths, url: &str) -> PathBuf {
    let hash_hex = hex::encode(Sha256::digest(url.as_bytes()));
    paths
        .cache_dir()
        .join("icons")
        .join(format!("{hash_hex}.bin"))
}

/// Fast local disk cache lookup that never touches the network or waits on a network semaphore.
pub async fn read_cached_image_if_present(
    paths: &KosterPaths,
    url: &str,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }

    let cache_path = cache_path_for_url(paths, trimmed);
    let meta = tokio::fs::metadata(&cache_path).await.ok()?;
    if !meta.is_file() || meta.len() as usize > max_bytes {
        return None;
    }
    let bytes = tokio::fs::read(&cache_path).await.ok()?;
    debug!(url = trimmed, bytes = bytes.len(), "Loaded image from disk cache");
    Some(bytes)
}

/// Fetches an image from `url`, using a SHA-256 keyed disk cache in `<cache_dir>/icons/`.
///
/// - If already cached on disk and within `max_bytes`, returns cached bytes without touching the network.
/// - Otherwise downloads with a strict `max_bytes` cap and 12s icon timeout, saving atomically to cache.
pub async fn fetch_cached_image_bytes(
    http: &HttpClient,
    paths: &KosterPaths,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(KosterError::InvalidConfig(
            "Image URL cannot be empty".to_string(),
        ));
    }

    let cache_path = cache_path_for_url(paths, trimmed);

    if let Ok(meta) = tokio::fs::metadata(&cache_path).await
        && meta.is_file()
    {
        if meta.len() as usize <= max_bytes {
            let bytes = tokio::fs::read(&cache_path).await?;
            debug!(url = trimmed, bytes = bytes.len(), "Loaded image from disk cache");
            return Ok(bytes);
        }
        return Err(KosterError::InvalidConfig(format!(
            "Cached image exceeds size limit ({} > {max_bytes} bytes)",
            meta.len()
        )));
    }

    let timeout = if max_bytes <= MAX_ICON_BYTES {
        ICON_NETWORK_TIMEOUT
    } else {
        GALLERY_NETWORK_TIMEOUT
    };

    let bytes = http
        .get_bytes_limited_with_timeout(trimmed, max_bytes, timeout)
        .await?;
    let bytes_for_save = bytes.clone();
    let cache_for_save = cache_path.clone();
    let _ = tokio::task::spawn_blocking(move || write_bytes_atomic(&cache_for_save, &bytes_for_save))
        .await;

    Ok(bytes)
}

/// Forces a fresh network download of `url` and atomically overwrites the SHA-256 disk cache entry.
/// Useful when a user updates their skin on Ely.by / Mojang and wants immediate refresh.
pub async fn refresh_cached_image_bytes(
    http: &HttpClient,
    paths: &KosterPaths,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(KosterError::InvalidConfig(
            "Image URL cannot be empty".to_string(),
        ));
    }

    let cache_path = cache_path_for_url(paths, trimmed);
    let timeout = if max_bytes <= MAX_ICON_BYTES {
        ICON_NETWORK_TIMEOUT
    } else {
        GALLERY_NETWORK_TIMEOUT
    };

    let bytes = http
        .get_bytes_limited_with_timeout(trimmed, max_bytes, timeout)
        .await?;
    let bytes_for_save = bytes.clone();
    let cache_for_save = cache_path.clone();
    let _ = tokio::task::spawn_blocking(move || write_bytes_atomic(&cache_for_save, &bytes_for_save))
        .await;

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::tempdir;

    use crate::config::{MirrorConfig, ProxyConfig};

    #[tokio::test]
    async fn fetch_cached_image_bytes_caches_and_enforces_max_bytes() {
        let small_png = b"\x89PNG\r\n\x1a\nfake-icon-bytes";
        let big_payload = vec![0xAB_u8; 4096];

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);

        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0_u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let body: &[u8] = if path == "/big.png" {
                    &big_payload
                } else {
                    small_png
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
                let _ = stream.flush();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();

        let small_url = format!("http://{addr}/icon.png");
        // First fetch hits server
        let first = fetch_cached_image_bytes(&client, &paths, &small_url, 1024)
            .await
            .unwrap();
        assert_eq!(first, small_png);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second fetch reads directly from disk cache without hitting network
        let second = fetch_cached_image_bytes(&client, &paths, &small_url, 1024)
            .await
            .unwrap();
        assert_eq!(second, small_png);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Oversized asset is rejected
        let big_url = format!("http://{addr}/big.png");
        let err = fetch_cached_image_bytes(&client, &paths, &big_url, 1024)
            .await
            .unwrap_err();
        assert!(matches!(err, KosterError::InvalidConfig(_)));

        server.join().unwrap();
    }
}
