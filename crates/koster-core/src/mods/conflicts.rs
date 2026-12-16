use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::mods::types::{InstalledModEntry, ModSource};

/// Severity of a detected mod conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictSeverity {
    /// Likely crash or launch failure.
    Error,
    /// Partial incompatibility or disabled features.
    Warning,
}

/// Detected conflict between two mods (either already installed or a candidate vs installed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModConflict {
    pub mod_a_name: String,
    pub mod_a_filename: String,
    pub mod_b_name: String,
    pub mod_b_filename: Option<String>,
    pub severity: ConflictSeverity,
    pub reason: String,
}

struct KnownConflictRule {
    group_a: &'static [&'static str],
    group_b: &'static [&'static str],
    severity: ConflictSeverity,
    reason: &'static str,
}

const KNOWN_CONFLICTS: &[KnownConflictRule] = &[
    KnownConflictRule {
        group_a: &["optifine", "optifabric"],
        group_b: &[
            "sodium",
            "iris",
            "lithium",
            "embeddium",
            "rubidium",
            "oculus",
            "immediatelyfast",
            "nvidium",
        ],
        severity: ConflictSeverity::Error,
        reason: "OptiFine несовместим с современными модами оптимизации и рендеринга",
    },
    KnownConflictRule {
        group_a: &["sodium"],
        group_b: &["embeddium", "rubidium", "vulkanmod"],
        severity: ConflictSeverity::Error,
        reason: "Два конкурирующих движка рендеринга",
    },
    KnownConflictRule {
        group_a: &["iris"],
        group_b: &["oculus", "vulkanmod"],
        severity: ConflictSeverity::Error,
        reason: "Конфликт шейдер-движков",
    },
    KnownConflictRule {
        group_a: &["lithium"],
        group_b: &["radium", "canary", "roadrunner"],
        severity: ConflictSeverity::Error,
        reason: "Конфликт модов оптимизации тиков",
    },
    KnownConflictRule {
        group_a: &["nvidium"],
        group_b: &["iris"],
        severity: ConflictSeverity::Warning,
        reason: "Nvidium отключается при активных шейдерах Iris",
    },
    KnownConflictRule {
        group_a: &["quilted-fabric-api", "qfapi"],
        group_b: &["fabric-api"],
        severity: ConflictSeverity::Error,
        reason: "Конфликт API-библиотек Quilt и Fabric",
    },
];

/// Analyzes all **enabled** mods in an instance for conflicts from 3 sources of truth:
/// 1. Official `incompatible_ids` recorded in `InstalledModMeta`
/// 2. Built-in Minecraft mod conflict knowledge base (matching both slug and normalized `.jar` stem)
/// 3. Duplicate active `.jar` files sharing the same `(source, project_id)`
pub fn analyze_installed_conflicts(installed: &[InstalledModEntry]) -> Vec<ModConflict> {
    let active: Vec<&InstalledModEntry> = installed.iter().filter(|e| e.enabled).collect();
    let mut conflicts = Vec::new();
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();

    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            let a = active[i];
            let b = active[j];

            if let Some(conflict) = check_pair_conflict(a, b) {
                let key = canonical_pair_key(&a.filename, &b.filename);
                if seen_pairs.insert(key) {
                    conflicts.push(conflict);
                }
            }
        }
    }

    conflicts
}

/// Checks whether installing a candidate mod would conflict with any currently **enabled** mod.
pub fn check_candidate_conflicts(
    candidate_id: &str,
    candidate_slug: &str,
    candidate_title: &str,
    candidate_incompatible_ids: &[String],
    installed: &[InstalledModEntry],
) -> Vec<ModConflict> {
    let mut conflicts = Vec::new();
    let mut seen_b: HashSet<String> = HashSet::new();

    let cand_canon = canonical_mod_keys_from_parts(Some(candidate_slug), None, Some(candidate_title));
    let cand_id_low = candidate_id.trim().to_ascii_lowercase();
    let cand_slug_low = candidate_slug.trim().to_ascii_lowercase();

    for entry in installed.iter().filter(|e| e.enabled) {
        let entry_name = display_name(entry);
        let entry_id_low = entry
            .meta
            .as_ref()
            .and_then(|m| m.project_id.as_deref())
            .map(|s| s.trim().to_ascii_lowercase());
        let entry_slug_low = entry
            .meta
            .as_ref()
            .and_then(|m| m.slug.as_deref())
            .map(|s| s.trim().to_ascii_lowercase());

        // Skip self if already installed
        let is_self = (!cand_id_low.is_empty() && entry_id_low.as_deref() == Some(&cand_id_low))
            || (!cand_slug_low.is_empty() && entry_slug_low.as_deref() == Some(&cand_slug_low));
        if is_self {
            continue;
        }

        // 1. Official incompatible_ids (either candidate lists installed, or installed lists candidate)
        let cand_declares_incompat = candidate_incompatible_ids.iter().any(|inc| {
            let inc_low = inc.trim().to_ascii_lowercase();
            !inc_low.is_empty()
                && (entry_id_low.as_deref() == Some(&inc_low)
                    || entry_slug_low.as_deref() == Some(&inc_low))
        });

        let installed_declares_incompat = entry.meta.as_ref().is_some_and(|meta| {
            meta.incompatible_ids.iter().any(|inc| {
                let inc_low = inc.trim().to_ascii_lowercase();
                !inc_low.is_empty()
                    && (inc_low == cand_id_low || (!cand_slug_low.is_empty() && inc_low == cand_slug_low))
            })
        });

        if cand_declares_incompat || installed_declares_incompat {
            if seen_b.insert(entry.filename.clone()) {
                conflicts.push(ModConflict {
                    mod_a_name: candidate_title.to_string(),
                    mod_a_filename: String::new(),
                    mod_b_name: entry_name,
                    mod_b_filename: Some(entry.filename.clone()),
                    severity: ConflictSeverity::Error,
                    reason: "Официально помечен автором как несовместимый мод".to_string(),
                });
            }
            continue;
        }

        // 2. Built-in knowledge base
        let entry_canon = canonical_mod_keys_for_entry(entry);
        if let Some((severity, reason)) = match_known_conflict(&cand_canon, &entry_canon)
            && seen_b.insert(entry.filename.clone())
        {
            conflicts.push(ModConflict {
                mod_a_name: candidate_title.to_string(),
                mod_a_filename: String::new(),
                mod_b_name: entry_name,
                mod_b_filename: Some(entry.filename.clone()),
                severity,
                reason: reason.to_string(),
            });
        }
    }

    conflicts
}

fn check_pair_conflict(a: &InstalledModEntry, b: &InstalledModEntry) -> Option<ModConflict> {
    let name_a = display_name(a);
    let name_b = display_name(b);

    // Source 3: Duplicate active JAR with same (source, project_id)
    if let (Some(ma), Some(mb)) = (&a.meta, &b.meta)
        && ma.source != ModSource::Local
        && ma.source == mb.source
        && let (Some(pid_a), Some(pid_b)) = (ma.project_id.as_deref(), mb.project_id.as_deref())
        && !pid_a.trim().is_empty()
        && pid_a.eq_ignore_ascii_case(pid_b)
    {
        return Some(ModConflict {
            mod_a_name: name_a,
            mod_a_filename: a.filename.clone(),
            mod_b_name: name_b,
            mod_b_filename: Some(b.filename.clone()),
            severity: ConflictSeverity::Error,
            reason: "Дубликат одного мода — Minecraft может упасть с Duplicate mod id".to_string(),
        });
    }

    // Source 1: Official incompatible_ids
    if declares_incompatible(a, b) || declares_incompatible(b, a) {
        return Some(ModConflict {
            mod_a_name: name_a,
            mod_a_filename: a.filename.clone(),
            mod_b_name: name_b,
            mod_b_filename: Some(b.filename.clone()),
            severity: ConflictSeverity::Error,
            reason: "Официально помечены как несовместимые в метаданных".to_string(),
        });
    }

    // Source 2: Built-in Minecraft conflict knowledge base
    let keys_a = canonical_mod_keys_for_entry(a);
    let keys_b = canonical_mod_keys_for_entry(b);
    if let Some((severity, reason)) = match_known_conflict(&keys_a, &keys_b) {
        return Some(ModConflict {
            mod_a_name: name_a,
            mod_a_filename: a.filename.clone(),
            mod_b_name: name_b,
            mod_b_filename: Some(b.filename.clone()),
            severity,
            reason: reason.to_string(),
        });
    }

    None
}

fn declares_incompatible(source_entry: &InstalledModEntry, target_entry: &InstalledModEntry) -> bool {
    let Some(src_meta) = &source_entry.meta else {
        return false;
    };
    if src_meta.incompatible_ids.is_empty() {
        return false;
    }

    let tgt_pid = target_entry
        .meta
        .as_ref()
        .and_then(|m| m.project_id.as_deref())
        .map(|s| s.trim().to_ascii_lowercase());
    let tgt_slug = target_entry
        .meta
        .as_ref()
        .and_then(|m| m.slug.as_deref())
        .map(|s| s.trim().to_ascii_lowercase());

    src_meta.incompatible_ids.iter().any(|inc| {
        let inc_low = inc.trim().to_ascii_lowercase();
        !inc_low.is_empty()
            && (tgt_pid.as_deref() == Some(&inc_low) || tgt_slug.as_deref() == Some(&inc_low))
    })
}

fn match_known_conflict(
    keys_a: &HashSet<String>,
    keys_b: &HashSet<String>,
) -> Option<(ConflictSeverity, &'static str)> {
    for rule in KNOWN_CONFLICTS {
        let a_in_1 = rule.group_a.iter().any(|k| keys_a.contains(*k));
        let b_in_2 = rule.group_b.iter().any(|k| keys_b.contains(*k));
        if a_in_1 && b_in_2 {
            return Some((rule.severity, rule.reason));
        }

        let b_in_1 = rule.group_a.iter().any(|k| keys_b.contains(*k));
        let a_in_2 = rule.group_b.iter().any(|k| keys_a.contains(*k));
        if b_in_1 && a_in_2 {
            return Some((rule.severity, rule.reason));
        }
    }
    None
}

pub fn canonical_mod_keys_for_entry(entry: &InstalledModEntry) -> HashSet<String> {
    let slug = entry.meta.as_ref().and_then(|m| m.slug.as_deref());
    let name = entry.meta.as_ref().map(|m| m.name.as_str());
    canonical_mod_keys_from_parts(slug, Some(&entry.filename), name)
}

pub fn canonical_mod_keys_from_parts(
    slug: Option<&str>,
    filename: Option<&str>,
    title: Option<&str>,
) -> HashSet<String> {
    let mut keys = HashSet::new();

    if let Some(s) = slug {
        insert_normalized_key(&mut keys, s);
    }
    if let Some(fname) = filename {
        let stem = extract_jar_mod_stem(fname);
        insert_normalized_key(&mut keys, &stem);
    }
    if let Some(t) = title {
        insert_normalized_key(&mut keys, t);
    }

    keys
}

fn insert_normalized_key(keys: &mut HashSet<String>, raw: &str) {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return;
    }

    let hyphenated: String = trimmed
        .chars()
        .map(|c| if c == '_' || c == ' ' { '-' } else { c })
        .collect();
    let collapsed = collapse_hyphens(&hyphenated);
    let compact: String = collapsed.chars().filter(|c| c.is_ascii_alphanumeric()).collect();

    if !collapsed.is_empty() {
        keys.insert(collapsed.clone());
    }

    // Map known aliases & exact mod names without false positives on addons (e.g. sodium-extra)
    match collapsed.as_str() {
        "iris-shaders" | "irisshaders" => {
            keys.insert("iris".to_string());
        }
        "immediately-fast" | "immediatelyfast" => {
            keys.insert("immediatelyfast".to_string());
            keys.insert("immediately-fast".to_string());
        }
        "ferrite-core" | "ferritecore" => {
            keys.insert("ferrite-core".to_string());
            keys.insert("ferritecore".to_string());
        }
        "entity-culling" | "entityculling" => {
            keys.insert("entityculling".to_string());
            keys.insert("entity-culling".to_string());
        }
        "dynamic-fps" | "dynamicfps" => {
            keys.insert("dynamic-fps".to_string());
            keys.insert("dynamicfps".to_string());
        }
        "more-culling" | "moreculling" => {
            keys.insert("moreculling".to_string());
            keys.insert("more-culling".to_string());
        }
        "modern-fix" | "modernfix" => {
            keys.insert("modernfix".to_string());
            keys.insert("modern-fix".to_string());
        }
        "vulkan-mod" | "vulkanmod" => {
            keys.insert("vulkanmod".to_string());
        }
        "qfapi" | "quilted-fabric-api" | "qsl" => {
            keys.insert("quilted-fabric-api".to_string());
            keys.insert("qfapi".to_string());
        }
        "fabric-api" | "fabricapi" => {
            keys.insert("fabric-api".to_string());
        }
        _ => {}
    }

    // OptiFine / OptiFabric filenames often include "preview_OptiFine_1.20.1_HD_U_I6.jar"
    if compact.contains("optifine") {
        keys.insert("optifine".to_string());
    }
    if compact.contains("optifabric") {
        keys.insert("optifabric".to_string());
    }
}

/// Extracts the normalized mod identifier stem from a JAR filename, stripping loader/version suffixes.
///
/// Examples:
/// - `"sodium-fabric-0.6.13+mc1.21.4.jar"` -> `"sodium"`
/// - `"sodium-extra-fabric-0.6.0.jar"` -> `"sodium-extra"`
/// - `"OptiFine_1.20.1_HD_U_I6.jar"` -> `"optifine"`
/// - `"fabric-api-0.115.0+1.21.4.jar"` -> `"fabric-api"`
fn extract_jar_mod_stem(filename: &str) -> String {
    let without_disabled = filename.strip_suffix(".disabled").unwrap_or(filename);
    let stem = without_disabled
        .strip_suffix(".jar")
        .or_else(|| without_disabled.strip_suffix(".zip"))
        .unwrap_or(without_disabled);

    let normalized: String = stem
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '_' || c == ' ' { '-' } else { c })
        .collect();

    let mut kept: Vec<&str> = Vec::new();
    for seg in normalized.split('-') {
        if seg.is_empty() {
            continue;
        }
        // Stop when hitting version segments (`0.6.13`, `1.21.4`, `mc1.21.4`, `v2.0`)
        let starts_with_digit = seg.chars().next().is_some_and(|c| c.is_ascii_digit());
        let is_mc_ver = seg.starts_with("mc")
            && seg.len() > 2
            && seg.as_bytes()[2].is_ascii_digit();
        let is_v_ver =
            seg.starts_with('v') && seg.len() > 1 && seg.as_bytes()[1].is_ascii_digit();

        if starts_with_digit || is_mc_ver || is_v_ver {
            break;
        }

        // Stop on trailing loader tags (only after we already have at least one name segment!)
        if !kept.is_empty()
            && matches!(seg, "fabric" | "forge" | "neoforge" | "quilt")
            && !(kept.len() == 1 && kept[0] == "quilted")
        {
            break;
        }

        kept.push(seg);
    }

    kept.join("-")
}

fn collapse_hyphens(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_hyphen = false;
    for ch in s.chars() {
        if ch == '-' {
            if !prev_hyphen && !out.is_empty() {
                out.push('-');
            }
            prev_hyphen = true;
        } else {
            out.push(ch);
            prev_hyphen = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn display_name(entry: &InstalledModEntry) -> String {
    entry
        .meta
        .as_ref()
        .map(|m| m.name.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&entry.filename)
        .to_string()
}

fn canonical_pair_key(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::types::InstalledModMeta;

    fn make_entry(
        filename: &str,
        enabled: bool,
        source: ModSource,
        project_id: Option<&str>,
        slug: Option<&str>,
        name: &str,
        incompatible_ids: Vec<&str>,
    ) -> InstalledModEntry {
        InstalledModEntry {
            filename: filename.to_string(),
            enabled,
            file_size_bytes: 1024,
            meta: Some(InstalledModMeta {
                filename: filename.to_string(),
                name: name.to_string(),
                source,
                project_id: project_id.map(str::to_string),
                slug: slug.map(str::to_string),
                version_id: None,
                version_number: None,
                installed_by_optimizer: false,
                icon_url: None,
                incompatible_ids: incompatible_ids.into_iter().map(str::to_string).collect(),
            }),
        }
    }

    #[test]
    fn analyze_installed_conflicts_detects_all_three_sources_and_ignores_disabled() {
        let installed = vec![
            // 1. Official incompatible_ids (Mod X declares incompatibility with Mod Y)
            make_entry(
                "mod-x-1.0.jar",
                true,
                ModSource::Modrinth,
                Some("PID_X"),
                Some("mod-x"),
                "Mod X",
                vec!["PID_Y"],
            ),
            make_entry(
                "mod-y-1.0.jar",
                true,
                ModSource::Modrinth,
                Some("PID_Y"),
                Some("mod-y"),
                "Mod Y",
                vec![],
            ),
            // 2. Knowledge base: OptiFine (manual JAR without meta) + Sodium -> Error
            InstalledModEntry {
                filename: "OptiFine_1.20.1_HD_U_I6.jar".to_string(),
                enabled: true,
                file_size_bytes: 2048,
                meta: None,
            },
            make_entry(
                "sodium-fabric-0.6.13.jar",
                true,
                ModSource::Modrinth,
                Some("AANobbMI"),
                Some("sodium"),
                "Sodium",
                vec![],
            ),
            // Knowledge base: Sodium + Embeddium -> Error
            make_entry(
                "embeddium-0.3.31.jar",
                true,
                ModSource::Modrinth,
                Some("sk9rgfiA"),
                Some("embeddium"),
                "Embeddium",
                vec![],
            ),
            // Knowledge base: Nvidium + Iris -> Warning
            make_entry(
                "nvidium-0.2.9.jar",
                true,
                ModSource::Modrinth,
                Some("NVID1"),
                Some("nvidium"),
                "Nvidium",
                vec![],
            ),
            make_entry(
                "iris-fabric-1.8.0.jar",
                true,
                ModSource::Modrinth,
                Some("YL57xq9U"),
                Some("iris"),
                "Iris Shaders",
                vec![],
            ),
            // 3. Duplicate active project_id
            make_entry(
                "lithium-0.14.0.jar",
                true,
                ModSource::Modrinth,
                Some("gvQqBUqZ"),
                Some("lithium"),
                "Lithium",
                vec![],
            ),
            make_entry(
                "lithium-0.14.1.jar",
                true,
                ModSource::Modrinth,
                Some("gvQqBUqZ"),
                Some("lithium"),
                "Lithium",
                vec![],
            ),
            // Disabled OptiFabric must be IGNORED
            InstalledModEntry {
                filename: "optifabric-1.14.jar.disabled".to_string(),
                enabled: false,
                file_size_bytes: 512,
                meta: None,
            },
            // Sodium Extra must NOT trigger false Sodium vs Embeddium conflict
            make_entry(
                "sodium-extra-fabric-0.6.0.jar",
                true,
                ModSource::Modrinth,
                Some("PtjYWJkn"),
                Some("sodium-extra"),
                "Sodium Extra",
                vec![],
            ),
        ];

        let conflicts = analyze_installed_conflicts(&installed);

        // Must ignore disabled optifabric
        assert!(
            !conflicts.iter().any(|c| {
                c.mod_a_filename.contains("optifabric")
                    || c.mod_b_filename
                        .as_deref()
                        .is_some_and(|f| f.contains("optifabric"))
            }),
            "Disabled mods must not generate conflicts"
        );

        // Must NOT trigger false conflict for sodium-extra
        assert!(
            !conflicts.iter().any(|c| {
                c.mod_a_filename.contains("sodium-extra")
                    || c.mod_b_filename
                        .as_deref()
                        .is_some_and(|f| f.contains("sodium-extra"))
            }),
            "Addon sodium-extra must not falsely conflict as sodium"
        );

        // Official incompatible_ids
        assert!(conflicts.iter().any(|c| {
            c.severity == ConflictSeverity::Error
                && ((c.mod_a_name == "Mod X" && c.mod_b_name == "Mod Y")
                    || (c.mod_a_name == "Mod Y" && c.mod_b_name == "Mod X"))
        }));

        // OptiFine + Sodium
        assert!(conflicts.iter().any(|c| {
            c.severity == ConflictSeverity::Error
                && ((c.mod_a_filename.contains("OptiFine") && c.mod_b_name == "Sodium")
                    || (c.mod_a_name == "Sodium"
                        && c.mod_b_filename
                            .as_deref()
                            .is_some_and(|f| f.contains("OptiFine"))))
        }));

        // Sodium + Embeddium
        assert!(conflicts.iter().any(|c| {
            c.severity == ConflictSeverity::Error
                && ((c.mod_a_name == "Sodium" && c.mod_b_name == "Embeddium")
                    || (c.mod_a_name == "Embeddium" && c.mod_b_name == "Sodium"))
        }));

        // Nvidium + Iris -> Warning
        assert!(conflicts.iter().any(|c| {
            c.severity == ConflictSeverity::Warning
                && ((c.mod_a_name == "Nvidium" && c.mod_b_name == "Iris Shaders")
                    || (c.mod_a_name == "Iris Shaders" && c.mod_b_name == "Nvidium"))
        }));

        // Duplicate project_id
        assert!(conflicts.iter().any(|c| {
            c.severity == ConflictSeverity::Error && c.reason.contains("Дубликат")
        }));
    }

    #[test]
    fn check_candidate_conflicts_warns_before_install() {
        let installed = vec![
            make_entry(
                "sodium-fabric-0.6.13.jar",
                true,
                ModSource::Modrinth,
                Some("AANobbMI"),
                Some("sodium"),
                "Sodium",
                vec![],
            ),
            make_entry(
                "iris-fabric-1.8.0.jar",
                true,
                ModSource::Modrinth,
                Some("YL57xq9U"),
                Some("iris"),
                "Iris Shaders",
                vec![],
            ),
        ];

        // Candidate VulkanMod conflicts with both Sodium and Iris
        let vulkan_conflicts = check_candidate_conflicts(
            "VULK1",
            "vulkanmod",
            "VulkanMod",
            &[],
            &installed,
        );
        assert_eq!(vulkan_conflicts.len(), 2);
        assert!(vulkan_conflicts.iter().all(|c| c.severity == ConflictSeverity::Error));

        // Candidate Nvidium warns about Iris
        let nvidium_conflicts = check_candidate_conflicts(
            "NVID1",
            "nvidium",
            "Nvidium",
            &[],
            &installed,
        );
        assert_eq!(nvidium_conflicts.len(), 1);
        assert_eq!(nvidium_conflicts[0].severity, ConflictSeverity::Warning);

        // Candidate declaring official incompatibility with Sodium's project_id
        let official_conflicts = check_candidate_conflicts(
            "CUSTOM1",
            "custom-renderer",
            "Custom Renderer",
            &["AANobbMI".to_string()],
            &installed,
        );
        assert_eq!(official_conflicts.len(), 1);
        assert_eq!(official_conflicts[0].severity, ConflictSeverity::Error);
    }
}
