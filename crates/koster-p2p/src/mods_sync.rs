use std::collections::HashSet;

use koster_core::{
    ContentKind, HashAlgorithm, InstanceManager, ModLoader, ModSource, compute_file_hash,
    list_installed_content,
};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::protocol::{RoomManifest, SharedModSpec};

/// Collects metadata and SHA-1 digests for all active (`enabled == true`) mods in an instance.
pub fn collect_instance_shared_mods(
    mgr: &InstanceManager,
    instance_id: &str,
) -> Result<Vec<SharedModSpec>> {
    let entries = list_installed_content(mgr, instance_id, ContentKind::Mods)?;
    let mods_dir = mgr.game_dir(instance_id)?.join(ContentKind::Mods.game_subdir());

    let mut out = Vec::new();
    for entry in entries {
        if !entry.enabled {
            continue;
        }
        let path = mods_dir.join(&entry.filename);
        let sha1 = compute_file_hash(&path, HashAlgorithm::Sha1)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let (title, source, project_id, version_id) = match entry.meta {
            Some(meta) => (
                if meta.name.trim().is_empty() {
                    entry.filename.clone()
                } else {
                    meta.name
                },
                if meta.source == ModSource::Local {
                    None
                } else {
                    Some(meta.source)
                },
                meta.project_id.filter(|s| !s.trim().is_empty()),
                meta.version_id.filter(|s| !s.trim().is_empty()),
            ),
            None => (entry.filename.clone(), None, None, None),
        };

        out.push(SharedModSpec {
            filename: entry.filename,
            title,
            sha1,
            file_size: entry.file_size_bytes,
            source,
            project_id,
            version_id,
        });
    }

    out.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.filename.to_ascii_lowercase().cmp(&b.filename.to_ascii_lowercase()))
    });
    Ok(out)
}

/// Comparison result between a host room's mod manifest and a friend's chosen instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModSyncReport {
    pub mc_version_matches: bool,
    pub loader_matches: bool,
    pub matched_count: usize,
    pub missing_installable: Vec<SharedModSpec>,
    pub missing_manual: Vec<SharedModSpec>,
    pub extra_client_mods: Vec<String>,
}

fn loader_family_matches(a: &ModLoader, b: &ModLoader) -> bool {
    matches!(
        (a, b),
        (ModLoader::Vanilla, ModLoader::Vanilla)
            | (ModLoader::Fabric { .. }, ModLoader::Fabric { .. })
            | (ModLoader::Forge { .. }, ModLoader::Forge { .. })
            | (ModLoader::NeoForge { .. }, ModLoader::NeoForge { .. })
    )
}

fn norm_sha1(s: &str) -> Option<String> {
    let t = s.trim().to_ascii_lowercase();
    (!t.is_empty()).then_some(t)
}

fn norm_project_key(source: Option<ModSource>, project_id: Option<&str>) -> Option<(ModSource, String)> {
    let src = source?;
    if src == ModSource::Local {
        return None;
    }
    let pid = project_id?.trim().to_ascii_lowercase();
    (!pid.is_empty()).then_some((src, pid))
}

fn mod_matches(host_mod: &SharedModSpec, client_mod: &SharedModSpec) -> bool {
    if let (Some(hs), Some(cs)) = (norm_sha1(&host_mod.sha1), norm_sha1(&client_mod.sha1))
        && hs == cs
    {
        return true;
    }
    if let (Some(hp), Some(cp)) = (
        norm_project_key(host_mod.source, host_mod.project_id.as_deref()),
        norm_project_key(client_mod.source, client_mod.project_id.as_deref()),
    ) && hp == cp
    {
        return true;
    }
    host_mod
        .filename
        .trim()
        .eq_ignore_ascii_case(client_mod.filename.trim())
}

/// Compares `host`'s mod manifest against a friend's instance version, loader family, and active mods.
pub fn compare_room_mods(
    host: &RoomManifest,
    client_mc_version: &str,
    client_loader: &ModLoader,
    client_mods: &[SharedModSpec],
) -> ModSyncReport {
    let mc_version_matches = host.mc_version.trim() == client_mc_version.trim();
    let loader_matches = loader_family_matches(&host.loader, client_loader);

    let mut matched_count = 0usize;
    let mut matched_client_indices: HashSet<usize> = HashSet::new();
    let mut missing_installable = Vec::new();
    let mut missing_manual = Vec::new();

    for host_mod in &host.mods {
        let matched_idx = client_mods
            .iter()
            .enumerate()
            .find(|(_, cm)| mod_matches(host_mod, cm))
            .map(|(i, _)| i);

        if let Some(idx) = matched_idx {
            matched_count += 1;
            matched_client_indices.insert(idx);
        } else {
            let has_source_id =
                norm_project_key(host_mod.source, host_mod.project_id.as_deref()).is_some();
            let has_sha1 = norm_sha1(&host_mod.sha1).is_some();
            if has_source_id || has_sha1 {
                missing_installable.push(host_mod.clone());
            } else {
                missing_manual.push(host_mod.clone());
            }
        }
    }

    let mut extra_client_mods: Vec<String> = client_mods
        .iter()
        .enumerate()
        .filter(|(idx, _)| !matched_client_indices.contains(idx))
        .map(|(_, cm)| {
            if cm.title.trim().is_empty() {
                cm.filename.clone()
            } else {
                cm.title.clone()
            }
        })
        .collect();
    extra_client_mods.sort_by_key(|s| s.to_ascii_lowercase());

    ModSyncReport {
        mc_version_matches,
        loader_matches,
        matched_count,
        missing_installable,
        missing_manual,
        extra_client_mods,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(
        filename: &str,
        title: &str,
        sha1: &str,
        source: Option<ModSource>,
        project_id: Option<&str>,
    ) -> SharedModSpec {
        SharedModSpec {
            filename: filename.to_string(),
            title: title.to_string(),
            sha1: sha1.to_string(),
            file_size: 1024,
            source,
            project_id: project_id.map(ToString::to_string),
            version_id: None,
        }
    }

    #[test]
    fn compare_room_mods_classifies_matched_missing_and_extra() {
        let manifest = RoomManifest {
            host_name: "HostPlayer".to_string(),
            room_name: "Survival".to_string(),
            mc_version: "1.21.4".to_string(),
            loader: ModLoader::Fabric {
                version: "0.16.10".to_string(),
            },
            lan_port_ready: true,
            mods: vec![
                // Matched by SHA-1 even if filename differs
                spec("sodium-host.jar", "Sodium", "aaaa1111", Some(ModSource::Modrinth), Some("AANobbMI")),
                // Matched by (source, project_id) even if different version/hash
                spec("lithium-1.2.jar", "Lithium", "bbbb2222", Some(ModSource::Modrinth), Some("gvQqBUqZ")),
                // Matched by filename fallback
                spec("custom-helper.jar", "Custom Helper", "", None, None),
                // Missing & installable via Modrinth / SHA-1
                spec("iris-1.8.jar", "Iris Shaders", "cccc3333", Some(ModSource::Modrinth), Some("YL57xq9U")),
                // Missing & installable by SHA-1 only (no meta)
                spec("unknown-hash-mod.jar", "Unknown Hash Mod", "dddd4444", None, None),
                // Missing & manual only (no source, no sha1)
                spec("private-mod.jar", "Private Mod", "", None, None),
            ],
        };

        let client_mods = vec![
            spec("sodium-client-renamed.jar", "Sodium", "AAAA1111", None, None),
            spec("lithium-1.1.jar", "Lithium", "ffff9999", Some(ModSource::Modrinth), Some("gvQqBUqZ")),
            spec("CUSTOM-HELPER.JAR", "Custom Helper", "", None, None),
            spec("minimap.jar", "Xaero's Minimap", "eeee5555", Some(ModSource::Modrinth), Some("1bokaNcj")),
        ];

        // Different Fabric minor loader version still matches Fabric loader family
        let report = compare_room_mods(
            &manifest,
            "1.21.4",
            &ModLoader::Fabric {
                version: "0.16.9".to_string(),
            },
            &client_mods,
        );

        assert!(report.mc_version_matches);
        assert!(report.loader_matches);
        assert_eq!(report.matched_count, 3);
        assert_eq!(report.missing_installable.len(), 2);
        assert_eq!(report.missing_installable[0].title, "Iris Shaders");
        assert_eq!(report.missing_installable[1].title, "Unknown Hash Mod");
        assert_eq!(report.missing_manual.len(), 1);
        assert_eq!(report.missing_manual[0].title, "Private Mod");
        assert_eq!(report.extra_client_mods, vec!["Xaero's Minimap"]);

        // Different loader family fails loader_matches
        let mismatch = compare_room_mods(&manifest, "1.20.1", &ModLoader::Vanilla, &[]);
        assert!(!mismatch.mc_version_matches);
        assert!(!mismatch.loader_matches);
    }
}
