use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use serde::Serialize;
use uuid::Uuid;

use crate::error::{KosterError, Result};

#[cfg(any(target_os = "linux", test))]
const APPIMAGE_STRIP_ENV_VARS: [&str; 14] = [
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "QT_PLUGIN_PATH",
    "QML2_IMPORT_PATH",
    "GTK_PATH",
    "GTK_EXE_PREFIX",
    "GTK_DATA_PREFIX",
    "GTK_IM_MODULE_FILE",
    "GIO_MODULE_DIR",
    "GIO_EXTRA_MODULES",
    "GDK_PIXBUF_MODULEDIR",
    "GDK_PIXBUF_MODULE_FILE",
    "PYTHONHOME",
    "PYTHONPATH",
];

/// Filters out entries rooted inside `appdir` from a colon-separated `XDG_DATA_DIRS` string,
/// preserving system and Flatpak export paths (e.g. `/usr/share`, `/var/lib/flatpak/exports/share`).
pub fn filter_xdg_data_dirs_for_appdir(xdg_data_dirs: &str, appdir: &str) -> String {
    let trimmed_appdir = appdir.trim();
    if trimmed_appdir.is_empty() {
        return xdg_data_dirs.to_string();
    }
    let clean_appdir = if trimmed_appdir == "/" {
        "/"
    } else {
        trimmed_appdir.trim_end_matches('/')
    };
    let prefix = if clean_appdir == "/" {
        "/".to_string()
    } else {
        format!("{clean_appdir}/")
    };

    xdg_data_dirs
        .split(':')
        .filter(|seg| {
            let s = seg.trim();
            if s.is_empty() {
                return false;
            }
            if clean_appdir == "/" {
                return false;
            }
            let s_clean = s.trim_end_matches('/');
            s_clean != clean_appdir && !s.starts_with(&prefix)
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// Removes Linux `.AppImage` bundled-library environment overrides from a `std::process::Command`
/// so host tools (`xdg-open`, `gio`, `kioclient`, system `java`, etc.) load native host libraries.
///
/// No-op on non-Linux targets or when not running inside an AppImage.
pub fn strip_appimage_env_from_std(cmd: &mut std::process::Command) {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_none() && std::env::var_os("APPDIR").is_none() {
            return;
        }
        for var in APPIMAGE_STRIP_ENV_VARS {
            cmd.env_remove(var);
        }
        if let (Ok(xdg), Ok(appdir)) = (std::env::var("XDG_DATA_DIRS"), std::env::var("APPDIR")) {
            let cleaned = filter_xdg_data_dirs_for_appdir(&xdg, &appdir);
            if cleaned.is_empty() {
                cmd.env_remove("XDG_DATA_DIRS");
            } else {
                cmd.env("XDG_DATA_DIRS", cleaned);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cmd;
    }
}

/// Removes Linux `.AppImage` bundled-library environment overrides from a `tokio::process::Command`
/// so spawned Java / Minecraft / installer processes load native host Mesa/LWJGL/OpenAL/GLIBC libs.
///
/// No-op on non-Linux targets or when not running inside an AppImage.
pub fn strip_appimage_env_from_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_none() && std::env::var_os("APPDIR").is_none() {
            return;
        }
        for var in APPIMAGE_STRIP_ENV_VARS {
            cmd.env_remove(var);
        }
        if let (Ok(xdg), Ok(appdir)) = (std::env::var("XDG_DATA_DIRS"), std::env::var("APPDIR")) {
            let cleaned = filter_xdg_data_dirs_for_appdir(&xdg, &appdir);
            if cleaned.is_empty() {
                cmd.env_remove("XDG_DATA_DIRS");
            } else {
                cmd.env("XDG_DATA_DIRS", cleaned);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cmd;
    }
}

/// Builds a sibling temporary file path: `<target>.<suffix>.<uuid>`.
pub fn temp_path_with_suffix(target: &Path, suffix: &str) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(format!(".{suffix}.{}", Uuid::new_v4()));
    PathBuf::from(os)
}

/// Atomically replaces `dest` with `src`, handling overwrite edge cases on Windows safely.
pub fn replace_file_atomic(src: &Path, dest: &Path) -> Result<()> {
    match fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(windows)]
            {
                if dest.exists() {
                    let backup = temp_path_with_suffix(dest, "bak");
                    let _ = fs::remove_file(&backup);
                    if fs::rename(dest, &backup).is_ok() {
                        match fs::rename(src, dest) {
                            Ok(()) => {
                                let _ = fs::remove_file(&backup);
                                return Ok(());
                            }
                            Err(rename_err) => {
                                let _ = fs::rename(&backup, dest);
                                return Err(rename_err.into());
                            }
                        }
                    }
                }
            }
            Err(err.into())
        }
    }
}

/// Async variant of [`replace_file_atomic`] for use in async download pipelines.
pub async fn replace_file_atomic_async(src: &Path, dest: &Path) -> Result<()> {
    match tokio::fs::rename(src, dest).await {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(windows)]
            {
                if tokio::fs::try_exists(dest).await.unwrap_or(false) {
                    let backup = temp_path_with_suffix(dest, "bak");
                    let _ = tokio::fs::remove_file(&backup).await;
                    if tokio::fs::rename(dest, &backup).await.is_ok() {
                        match tokio::fs::rename(src, dest).await {
                            Ok(()) => {
                                let _ = tokio::fs::remove_file(&backup).await;
                                return Ok(());
                            }
                            Err(rename_err) => {
                                let _ = tokio::fs::rename(&backup, dest).await;
                                return Err(rename_err.into());
                            }
                        }
                    }
                }
            }
            Err(err.into())
        }
    }
}

fn write_bytes_atomic_inner(path: &Path, data: &[u8], private_mode: bool) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_path_with_suffix(path, "tmp");

    let write_res = (|| -> Result<()> {
        let mut file = create_temp_file(&tmp_path, private_mode)?;
        file.write_all(data)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = replace_file_atomic(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

fn create_temp_file(tmp_path: &Path, private_mode: bool) -> Result<File> {
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(tmp_path)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        return Ok(file);
    }

    let _ = private_mode;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp_path)?;
    Ok(file)
}

/// Atomically writes raw bytes to `path` via `<path>.tmp.<uuid>`, flush, `sync_all`, and rename.
pub fn write_bytes_atomic(path: &Path, data: &[u8]) -> Result<()> {
    write_bytes_atomic_inner(path, data, false)
}

/// Atomically writes raw bytes with owner-only permissions (`0o600` on Unix) set before writing data.
pub fn write_bytes_atomic_private(path: &Path, data: &[u8]) -> Result<()> {
    write_bytes_atomic_inner(path, data, true)
}

/// Serializes `value` as pretty-printed JSON and writes it atomically to `path`.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_bytes_atomic(path, &bytes)
}

/// Serializes `value` as pretty-printed JSON and writes it atomically with `0o600` permissions on Unix.
pub fn write_json_atomic_private<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_bytes_atomic_private(path, &bytes)
}

/// Recursively copies a directory tree from `src` to `dst`.
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;

    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());

        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }

    Ok(())
}

/// Validates and normalizes an archive member path, preventing Zip Slip / Tar Slip attacks.
///
/// Rejects absolute paths, `..` traversal segments, null bytes, and Windows drive prefixes.
pub fn sanitize_archive_entry_path(raw_name: &str) -> Result<PathBuf> {
    if raw_name.starts_with('/') || raw_name.starts_with('\\') || raw_name.contains('\0') {
        return Err(KosterError::ArchiveError(format!(
            "Archive entry has forbidden absolute or null path: {raw_name}"
        )));
    }

    let normalized = raw_name.replace('\\', "/");
    let mut clean = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(KosterError::ArchiveError(format!(
                "Archive entry attempts path traversal: {raw_name}"
            )));
        }
        let bytes = segment.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Err(KosterError::ArchiveError(format!(
                "Archive entry has forbidden drive prefix: {raw_name}"
            )));
        }
        clean.push(segment);
    }

    Ok(clean)
}

/// Extracts a `.zip` / `.jar` archive into `dest_dir` with Zip Slip protection and optional prefix exclusions.
pub fn extract_zip_safe(archive_path: &Path, dest_dir: &Path, exclude_prefixes: &[String]) -> Result<()> {
    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| KosterError::ArchiveError(format!("Failed to open ZIP archive: {err}")))?;

    fs::create_dir_all(dest_dir)?;

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).map_err(|err| {
            KosterError::ArchiveError(format!("Failed to read ZIP entry #{idx}: {err}"))
        })?;
        let raw_name = entry
            .name()
            .map_err(|err| {
                KosterError::ArchiveError(format!("Failed to read ZIP entry #{idx} name: {err}"))
            })?
            .into_owned();
        let normalized_name = raw_name.replace('\\', "/");

        if exclude_prefixes
            .iter()
            .any(|prefix| normalized_name.starts_with(prefix.as_str()))
        {
            continue;
        }

        let rel_path = sanitize_archive_entry_path(&raw_name)?;
        if rel_path.as_os_str().is_empty() {
            continue;
        }

        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() || raw_name.ends_with('/') {
            fs::create_dir_all(&out_path)?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut out_file = File::create(&out_path)?;
        io::copy(&mut entry, &mut out_file)?;

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            // Preserve executable bits safely without setuid/setgid
            let safe_mode = mode & 0o755;
            if safe_mode != 0 {
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(safe_mode));
            }
        }
    }

    Ok(())
}

/// Extracts a `.tar.gz` archive into `dest_dir` with Tar Slip protection.
pub fn extract_tar_gz_safe(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    fs::create_dir_all(dest_dir)?;

    let entries = archive.entries().map_err(|err| {
        KosterError::ArchiveError(format!("Failed to read tar.gz entries: {err}"))
    })?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|err| {
            KosterError::ArchiveError(format!("Failed to read tar entry: {err}"))
        })?;

        let raw_path = entry.path().map_err(|err| {
            KosterError::ArchiveError(format!("Invalid tar entry path: {err}"))
        })?;
        let raw_str = raw_path.to_string_lossy().into_owned();
        let rel_path = sanitize_archive_entry_path(&raw_str)?;
        if rel_path.as_os_str().is_empty() {
            continue;
        }

        let out_path = dest_dir.join(&rel_path);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else if entry_type.is_file() {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out_file = File::create(&out_path)?;
            io::copy(&mut entry, &mut out_file)?;

            #[cfg(unix)]
            if let Ok(mode) = entry.header().mode() {
                use std::os::unix::fs::PermissionsExt;
                let safe_mode = mode & 0o755;
                if safe_mode != 0 {
                    let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(safe_mode));
                }
            }
        } else if entry_type.is_symlink() {
            let Some(link_target) = entry
                .link_name()
                .map_err(|err| {
                    KosterError::ArchiveError(format!("Invalid tar symlink target: {err}"))
                })?
                .map(|c| c.into_owned())
            else {
                continue;
            };

            validate_relative_link_within_root(&rel_path, &link_target)?;

            #[cfg(unix)]
            {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                if out_path.exists() || out_path.symlink_metadata().is_ok() {
                    let _ = fs::remove_file(&out_path);
                }
                std::os::unix::fs::symlink(&link_target, &out_path)?;
            }
        }
    }

    Ok(())
}

fn validate_relative_link_within_root(entry_rel: &Path, link_target: &Path) -> Result<()> {
    if link_target.is_absolute() {
        return Err(KosterError::ArchiveError(format!(
            "Tar symlink has forbidden absolute target: {}",
            link_target.display()
        )));
    }

    // Track logical depth starting from the entry's parent directory inside dest_dir
    let mut depth: isize = entry_rel
        .parent()
        .map(|p| p.components().count() as isize)
        .unwrap_or(0);

    for comp in link_target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(KosterError::ArchiveError(format!(
                        "Tar symlink escapes extraction root: {} -> {}",
                        entry_rel.display(),
                        link_target.display()
                    )));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(KosterError::ArchiveError(format!(
                    "Tar symlink has forbidden path component: {}",
                    link_target.display()
                )));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn write_bytes_atomic_creates_and_overwrites_cleanly() {
        let tmp = tempdir().unwrap();
        let target = tmp.path().join("nested").join("data.bin");

        write_bytes_atomic(&target, b"first payload").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"first payload");

        write_bytes_atomic(&target, b"second payload").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"second payload");

        let entries: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn extract_zip_safe_rejects_zip_slip() {
        use zip::write::SimpleFileOptions;

        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("malicious.zip");
        let extract_dir = tmp.path().join("out");

        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("../evil.so", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"pwned").unwrap();
            writer.finish().unwrap();
        }

        let err = extract_zip_safe(&zip_path, &extract_dir, &[]).unwrap_err();
        assert!(matches!(err, KosterError::ArchiveError(_)));
        assert!(!tmp.path().join("evil.so").exists());
    }

    #[test]
    fn extract_zip_safe_extracts_valid_entries_and_respects_excludes() {
        use zip::write::SimpleFileOptions;

        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("natives.jar");
        let extract_dir = tmp.path().join("natives");

        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("META-INF/MANIFEST.MF", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"Manifest-Version: 1.0\n").unwrap();
            writer
                .start_file("liblwjgl.so", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"elf-binary").unwrap();
            writer.finish().unwrap();
        }

        extract_zip_safe(&zip_path, &extract_dir, &["META-INF/".to_string()]).unwrap();
        assert!(!extract_dir.join("META-INF").exists());
        assert_eq!(fs::read(extract_dir.join("liblwjgl.so")).unwrap(), b"elf-binary");
    }

    #[cfg(unix)]
    #[test]
    fn write_json_atomic_private_sets_0600_mode() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempdir().unwrap();
        let secret_file = tmp.path().join("secret.json");
        write_json_atomic_private(&secret_file, &serde_json::json!({"token": "abc"})).unwrap();

        let mode = fs::metadata(&secret_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn extract_tar_gz_safe_rejects_escaping_symlink_and_traversal() {
        use flate2::Compression;
        use flate2::write::GzEncoder;

        // Direct path-traversal check on archive names (both Unix & Windows separators)
        assert!(sanitize_archive_entry_path("../evil.so").is_err());
        assert!(sanitize_archive_entry_path("a/../../evil.so").is_err());
        assert!(sanitize_archive_entry_path("..\\evil.dll").is_err());
        assert!(sanitize_archive_entry_path("/etc/passwd").is_err());
        assert!(sanitize_archive_entry_path("C:/Windows/win.ini").is_err());

        // Tar.gz containing a symlink escaping the extraction root
        let tmp = tempdir().unwrap();
        let tar_gz_path = tmp.path().join("bad.tar.gz");
        let extract_dir = tmp.path().join("out");

        {
            let file = File::create(&tar_gz_path).unwrap();
            let enc = GzEncoder::new(file, Compression::default());
            let mut builder = tar::Builder::new(enc);

            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            builder
                .append_link(&mut header, "sub/escape_link", "../../outside.txt")
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }

        let err = extract_tar_gz_safe(&tar_gz_path, &extract_dir).unwrap_err();
        assert!(matches!(err, KosterError::ArchiveError(_)));
    }

    #[test]
    fn filter_xdg_data_dirs_removes_appdir_prefix_and_keeps_system_and_flatpak_dirs() {
        let appdir = "/tmp/.mount_KosterAbCdEf";
        let raw = "/tmp/.mount_KosterAbCdEf/usr/share:/tmp/.mount_KosterAbCdEf:/home/user/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share";
        let cleaned = filter_xdg_data_dirs_for_appdir(raw, appdir);
        assert_eq!(
            cleaned,
            "/home/user/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share"
        );

        // Trailing slash in APPDIR should work identically, and unrelated prefixes with same start stay intact
        let raw_similar = "/tmp/.mount_KosterAbCdEf/usr/share:/tmp/.mount_KosterAbCdEf2/share:/usr/share";
        assert_eq!(
            filter_xdg_data_dirs_for_appdir(raw_similar, "/tmp/.mount_KosterAbCdEf/"),
            "/tmp/.mount_KosterAbCdEf2/share:/usr/share"
        );
    }
}
