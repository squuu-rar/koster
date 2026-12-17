use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::process::Command;
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::error::{KosterError, Result};
use crate::fs_util::{extract_tar_gz_safe, extract_zip_safe};
use crate::net::{ExpectedHash, HttpClient, ProgressCallback};
use crate::paths::KosterPaths;

const JAVA_INSPECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Information about a discovered or managed Java runtime installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntime {
    pub path: PathBuf,
    pub major_version: u32,
    pub raw_version: String,
}

/// Extracts the raw version string (e.g. `"1.8.0_432"`, `"21.0.13.1"`) from `java -version` output.
pub fn extract_raw_java_version(version_output: &str) -> Option<String> {
    // Standard format: `openjdk version "21.0.13.1" 2026-10-20` or `java version "1.8.0_432"`
    for line in version_output.lines() {
        if let Some(start) = line.find('"') {
            let rest = &line[start + 1..];
            if let Some(end) = rest.find('"') {
                let candidate = rest[..end].trim();
                if candidate
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
                {
                    return Some(candidate.to_string());
                }
            }
        }
    }

    // Fallback for bare version strings like "21.0.13.1" or "1.8.0_432"
    for token in version_output.split_whitespace() {
        let trimmed = token.trim_matches('"');
        if trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
        {
            return Some(trimmed.to_string());
        }
    }

    None
}

/// Parses the major Java version number from `java -version` output or a version string.
///
/// Examples:
/// - `"1.8.0_432"` -> `Some(8)`
/// - `"17.0.13"` -> `Some(17)`
/// - `"21.0.13.1"` -> `Some(21)`
/// - `"25.0.5.1"` -> `Some(25)`
/// - `"21-ea"` -> `Some(21)`
/// - `"25"` -> `Some(25)`
pub fn parse_java_major_version(version_output: &str) -> Option<u32> {
    let raw = extract_raw_java_version(version_output)?;
    let mut parts = raw.split(['.', '-', '_', '+']);
    let first: u32 = parts.next()?.parse().ok()?;

    if first == 1 {
        let second: u32 = parts.next()?.parse().ok()?;
        Some(second)
    } else if first > 1 {
        Some(first)
    } else {
        None
    }
}

/// Runs `<path> -version` asynchronously with a timeout to identify the Java runtime.
pub async fn inspect_java_binary(path: &Path) -> Option<JavaRuntime> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if !meta.is_file() {
        return None;
    }

    let mut cmd = Command::new(path);
    crate::fs_util::strip_appimage_env_from_tokio(&mut cmd);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let output = tokio::time::timeout(JAVA_INSPECT_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;

    // `java -version` prints to stderr on standard JVMs, check stdout as fallback too
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = if stderr.trim().is_empty() {
        stdout.into_owned()
    } else {
        format!("{stderr}\n{stdout}")
    };

    let major_version = parse_java_major_version(&combined)?;
    let raw_version =
        extract_raw_java_version(&combined).unwrap_or_else(|| major_version.to_string());

    Some(JavaRuntime {
        path: path.to_path_buf(),
        major_version,
        raw_version,
    })
}

fn java_executable_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

/// Finds a `java` / `java.exe` binary inside an installation or extracted runtime directory.
pub fn find_java_binary_in_dir(root: &Path) -> Option<PathBuf> {
    let exe = java_executable_name();
    let direct_candidates = [
        root.join("bin").join(exe),
        root.join("Contents").join("Home").join("bin").join(exe),
        root.join("jre").join("bin").join(exe),
    ];

    for candidate in direct_candidates {
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // Check one level of nested top-level folder (typical for Adoptium archives)
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let nested_candidates = [
            path.join("bin").join(exe),
            path.join("Contents").join("Home").join("bin").join(exe),
            path.join("jre").join("bin").join(exe),
        ];
        for candidate in nested_candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn collect_candidate_java_binaries(paths: &KosterPaths) -> Vec<PathBuf> {
    let exe = java_executable_name();
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    let mut push_if_file = |p: PathBuf| {
        if p.is_file() {
            let key = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if seen.insert(key) {
                candidates.push(p);
            }
        }
    };

    // 1. Managed Koster runtimes (<runtimes_dir>/java-*)
    if let Ok(entries) = fs::read_dir(paths.runtimes_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && let Some(bin) = find_java_binary_in_dir(&path)
            {
                push_if_file(bin);
            }
        }
    }

    // 2. JAVA_HOME
    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        push_if_file(PathBuf::from(java_home).join("bin").join(exe));
    }

    // 3. PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            push_if_file(dir.join(exe));
        }
    }

    // 4. Platform-standard JVM directories
    #[cfg(target_os = "linux")]
    {
        for base in ["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java"] {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir()
                        && let Some(bin) = find_java_binary_in_dir(&path)
                    {
                        push_if_file(bin);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut bases = vec![PathBuf::from("/Library/Java/JavaVirtualMachines")];
        if let Some(home) = std::env::var_os("HOME") {
            bases.push(
                PathBuf::from(home)
                    .join("Library")
                    .join("Java")
                    .join("JavaVirtualMachines"),
            );
        }
        for base in bases {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir()
                        && let Some(bin) = find_java_binary_in_dir(&path)
                    {
                        push_if_file(bin);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut roots = Vec::new();
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            roots.push(PathBuf::from(pf));
        }
        if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
            roots.push(PathBuf::from(pf86));
        }
        let vendors = [
            "Java",
            "Eclipse Adoptium",
            "AdoptOpenJDK",
            "Microsoft",
            "Zulu",
            "BellSoft",
        ];
        for root in roots {
            for vendor in vendors {
                let dir = root.join(vendor);
                if let Ok(entries) = fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.is_dir()
                            && let Some(bin) = find_java_binary_in_dir(&path)
                        {
                            push_if_file(bin);
                        }
                    }
                }
            }
        }
    }

    candidates
}

/// Discovers all working Java installations in Koster's managed directory, `PATH`, `JAVA_HOME`,
/// and standard OS locations.
pub async fn discover_local_javas(paths: &KosterPaths) -> Vec<JavaRuntime> {
    let paths_clone = paths.clone();
    let candidates =
        tokio::task::spawn_blocking(move || collect_candidate_java_binaries(&paths_clone))
            .await
            .unwrap_or_default();

    let mut runtimes = Vec::new();
    for candidate in candidates {
        if let Some(rt) = inspect_java_binary(&candidate).await {
            debug!(
                path = %rt.path.display(),
                major = rt.major_version,
                raw = %rt.raw_version,
                "Discovered local Java runtime"
            );
            runtimes.push(rt);
        }
    }

    runtimes
}

fn adoptium_os_arch() -> Result<(&'static str, &'static str)> {
    let os = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        return Err(KosterError::LaunchError(
            "Unsupported operating system for Adoptium Java downloads".to_string(),
        ));
    };

    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        return Err(KosterError::LaunchError(
            "Unsupported CPU architecture for Adoptium Java downloads".to_string(),
        ));
    };

    Ok((os, arch))
}

#[derive(Debug, Deserialize)]
struct AdoptiumReleaseAsset {
    binary: AdoptiumBinary,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: AdoptiumPackage,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    link: String,
    name: String,
    checksum: String,
}

/// Ensures a Java runtime matching `required_major` is available locally, downloading a JRE
/// from Eclipse Adoptium if necessary.
pub async fn ensure_java_runtime(
    http: &HttpClient,
    paths: &KosterPaths,
    required_major: u32,
    custom_java: Option<&Path>,
    on_progress: Option<ProgressCallback>,
) -> Result<JavaRuntime> {
    // 1. Custom Java binary override configured on the instance
    if let Some(custom_path) = custom_java {
        let exists = tokio::fs::try_exists(custom_path).await.unwrap_or(false);
        if !exists {
            return Err(KosterError::LaunchError(format!(
                "Custom Java binary does not exist: {}",
                custom_path.display()
            )));
        }

        if let Some(rt) = inspect_java_binary(custom_path).await {
            if rt.major_version != required_major {
                warn!(
                    path = %custom_path.display(),
                    found = rt.major_version,
                    required = required_major,
                    "Custom Java version differs from recommended version"
                );
            }
            return Ok(rt);
        }

        warn!(
            path = %custom_path.display(),
            "Could not parse version from custom Java binary; proceeding anyway"
        );
        return Ok(JavaRuntime {
            path: custom_path.to_path_buf(),
            major_version: required_major,
            raw_version: "custom".to_string(),
        });
    }

    // 2. Fast path: managed Koster runtime `<runtimes_dir>/java-{major}/`
    let managed_dir = paths.runtimes_dir().join(format!("java-{required_major}"));
    let managed_dir_check = managed_dir.clone();
    if let Ok(Some(managed_bin)) =
        tokio::task::spawn_blocking(move || find_java_binary_in_dir(&managed_dir_check)).await
        && let Some(rt) = inspect_java_binary(&managed_bin).await
        && rt.major_version == required_major
    {
        info!(
            path = %rt.path.display(),
            major = rt.major_version,
            "Using managed Koster Java runtime"
        );
        return Ok(rt);
    }

    // 3. Any discovered local Java matching `required_major`
    let discovered = discover_local_javas(paths).await;
    if let Some(matching) = discovered
        .into_iter()
        .find(|rt| rt.major_version == required_major)
    {
        info!(
            path = %matching.path.display(),
            major = matching.major_version,
            "Using local Java runtime"
        );
        return Ok(matching);
    }

    // 4. Download managed JRE from Eclipse Adoptium
    let (os, arch) = adoptium_os_arch()?;
    let api_url = format!(
        "https://api.adoptium.net/v3/assets/latest/{required_major}/hotspot?architecture={arch}&image_type=jre&os={os}"
    );
    info!(
        major = required_major,
        os,
        arch,
        url = %api_url,
        "No matching local Java found; querying Eclipse Adoptium API"
    );

    let assets: Vec<AdoptiumReleaseAsset> = http.get_json(&api_url).await?;
    let pkg = assets
        .into_iter()
        .next()
        .map(|a| a.binary.package)
        .ok_or_else(|| {
            KosterError::LaunchError(format!(
                "Eclipse Adoptium returned no JRE assets for Java {required_major} ({os}/{arch})"
            ))
        })?;

    let archive_name = Path::new(&pkg.name)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            KosterError::ArchiveError(format!("Invalid Adoptium archive filename: {}", pkg.name))
        })?
        .to_string();

    let archive_path = paths.cache_dir().join("runtimes").join(&archive_name);
    let expected_hash = ExpectedHash::sha256(&pkg.checksum);
    http.download_file(&pkg.link, &archive_path, Some(&expected_hash), on_progress)
        .await?;

    let runtimes_dir = paths.runtimes_dir();
    tokio::fs::create_dir_all(&runtimes_dir).await?;
    let staging_dir = runtimes_dir.join(format!(".java-{required_major}.tmp.{}", Uuid::new_v4()));

    let archive_for_extract = archive_path.clone();
    let staging_for_extract = staging_dir.clone();
    let final_dir_for_move = managed_dir.clone();
    let is_zip = archive_name.to_ascii_lowercase().ends_with(".zip");

    let extract_result = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        let res = (|| -> Result<PathBuf> {
            if is_zip {
                extract_zip_safe(&archive_for_extract, &staging_for_extract, &[])?;
            } else {
                extract_tar_gz_safe(&archive_for_extract, &staging_for_extract)?;
            }

            let staged_java = find_java_binary_in_dir(&staging_for_extract).ok_or_else(|| {
                KosterError::ArchiveError(
                    "Extracted Java runtime archive does not contain bin/java".to_string(),
                )
            })?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&staged_java, fs::Permissions::from_mode(0o755))?;
            }
            #[cfg(not(unix))]
            let _ = &staged_java;

            if final_dir_for_move.exists() {
                fs::remove_dir_all(&final_dir_for_move)?;
            }
            fs::rename(&staging_for_extract, &final_dir_for_move)?;

            find_java_binary_in_dir(&final_dir_for_move).ok_or_else(|| {
                KosterError::ArchiveError(
                    "Could not locate bin/java after moving extracted runtime".to_string(),
                )
            })
        })();

        if res.is_err() {
            let _ = fs::remove_dir_all(&staging_for_extract);
        }

        res
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let runtime = inspect_java_binary(&extract_result)
        .await
        .unwrap_or_else(|| JavaRuntime {
            path: extract_result,
            major_version: required_major,
            raw_version: format!("{required_major}"),
        });

    info!(
        path = %runtime.path.display(),
        major = runtime.major_version,
        raw = %runtime.raw_version,
        "Installed Adoptium Java runtime"
    );
    Ok(runtime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_java_major_version_handles_all_formats() {
        assert_eq!(
            parse_java_major_version(
                "java version \"1.8.0_432\"\nJava(TM) SE Runtime Environment (build 1.8.0_432-b06)"
            ),
            Some(8)
        );
        assert_eq!(parse_java_major_version("1.8.0_432"), Some(8));
        assert_eq!(
            parse_java_major_version("openjdk version \"17.0.13\" 2024-10-15"),
            Some(17)
        );
        assert_eq!(parse_java_major_version("17.0.13"), Some(17));
        assert_eq!(
            parse_java_major_version("openjdk version \"21.0.13.1\" 2026-10-20 LTS"),
            Some(21)
        );
        assert_eq!(parse_java_major_version("21.0.13.1"), Some(21));
        assert_eq!(
            parse_java_major_version("openjdk version \"25.0.5.1\" 2026-10-20"),
            Some(25)
        );
        assert_eq!(parse_java_major_version("25.0.5.1"), Some(25));
        assert_eq!(parse_java_major_version("openjdk version \"21-ea\""), Some(21));
        assert_eq!(parse_java_major_version("21-ea"), Some(21));
        assert_eq!(parse_java_major_version("25"), Some(25));
        assert_eq!(parse_java_major_version("not a java output"), None);
    }
}
