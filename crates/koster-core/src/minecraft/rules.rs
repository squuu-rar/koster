use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Operating system categories used by Mojang version manifests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OsKind {
    Linux,
    Windows,
    Osx,
}

impl OsKind {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Osx
        } else {
            Self::Linux
        }
    }

    /// Canonical Mojang `os.name` value (`"linux"`, `"windows"`, `"osx"`).
    pub fn mojang_name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Osx => "osx",
        }
    }

    /// Java classpath separator (`";"` on Windows, `":"` on Unix).
    pub fn classpath_separator(self) -> &'static str {
        match self {
            Self::Windows => ";",
            Self::Linux | Self::Osx => ":",
        }
    }
}

/// CPU architecture categories used by Mojang version manifests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArchKind {
    X86,
    X86_64,
    Aarch64,
}

impl ArchKind {
    pub fn current() -> Self {
        if cfg!(target_arch = "aarch64") {
            Self::Aarch64
        } else if cfg!(target_arch = "x86") {
            Self::X86
        } else {
            Self::X86_64
        }
    }

    /// Returns whether a Mojang `os.arch` value matches this architecture.
    pub fn matches_mojang_arch(self, raw: &str) -> bool {
        match self {
            Self::X86 => matches!(raw.to_ascii_lowercase().as_str(), "x86" | "i386" | "i686"),
            Self::X86_64 => matches!(raw.to_ascii_lowercase().as_str(), "x86_64" | "amd64" | "x64"),
            Self::Aarch64 => matches!(raw.to_ascii_lowercase().as_str(), "aarch64" | "arm64"),
        }
    }

    /// Architecture bit-width string for legacy `${arch}` native classifier substitution.
    pub fn bits_str(self) -> &'static str {
        match self {
            Self::X86 => "32",
            Self::X86_64 | Self::Aarch64 => "64",
        }
    }
}

/// Target platform tuple for evaluating Mojang manifest rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub os: OsKind,
    pub arch: ArchKind,
}

impl Platform {
    pub fn current() -> Self {
        Self {
            os: OsKind::current(),
            arch: ArchKind::current(),
        }
    }
}

/// Feature flags referenced in Mojang conditional argument rules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchFeatures {
    pub is_demo_user: bool,
    pub has_custom_resolution: bool,
    pub has_quick_plays_support: bool,
    pub is_quick_play_singleplayer: bool,
    pub is_quick_play_multiplayer: bool,
    pub is_quick_play_realms: bool,
}

impl LaunchFeatures {
    pub fn get(&self, key: &str) -> bool {
        match key {
            "is_demo_user" => self.is_demo_user,
            "has_custom_resolution" => self.has_custom_resolution,
            "has_quick_plays_support" => self.has_quick_plays_support,
            "is_quick_play_singleplayer" => self.is_quick_play_singleplayer,
            "is_quick_play_multiplayer" => self.is_quick_play_multiplayer,
            "is_quick_play_realms" => self.is_quick_play_realms,
            _ => false,
        }
    }
}

/// OS predicate inside a Mojang [`Rule`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

/// A single allow/disallow rule from Mojang's version JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub action: String,
    #[serde(default)]
    pub os: Option<OsRule>,
    #[serde(default)]
    pub features: Option<HashMap<String, bool>>,
}

fn rule_matches(rule: &Rule, platform: Platform, features: &LaunchFeatures) -> bool {
    if let Some(os_rule) = &rule.os {
        if let Some(expected_name) = &os_rule.name
            && !expected_name.eq_ignore_ascii_case(platform.os.mojang_name())
        {
            return false;
        }
        if let Some(expected_arch) = &os_rule.arch
            && !platform.arch.matches_mojang_arch(expected_arch)
        {
            return false;
        }
    }

    if let Some(rule_features) = &rule.features {
        for (key, expected_val) in rule_features {
            if features.get(key) != *expected_val {
                return false;
            }
        }
    }

    true
}

/// Evaluates a Mojang rule list against the given platform and launch features.
///
/// - An empty rule slice evaluates to `true`.
/// - Otherwise starts at `false` and applies each matching rule in order.
pub fn evaluate_rules(rules: &[Rule], platform: Platform, features: &LaunchFeatures) -> bool {
    if rules.is_empty() {
        return true;
    }

    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule, platform, features) {
            allowed = rule.action == "allow";
        }
    }

    allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_rules_empty_is_allowed() {
        let linux_x64 = Platform {
            os: OsKind::Linux,
            arch: ArchKind::X86_64,
        };
        assert!(evaluate_rules(&[], linux_x64, &LaunchFeatures::default()));
    }

    #[test]
    fn evaluate_rules_os_and_arch_combinations() {
        let rules = vec![
            Rule {
                action: "allow".to_string(),
                os: None,
                features: None,
            },
            Rule {
                action: "disallow".to_string(),
                os: Some(OsRule {
                    name: Some("osx".to_string()),
                    arch: None,
                    version: None,
                }),
                features: None,
            },
            Rule {
                action: "allow".to_string(),
                os: Some(OsRule {
                    name: Some("osx".to_string()),
                    arch: Some("arm64".to_string()),
                    version: None,
                }),
                features: None,
            },
        ];

        let features = LaunchFeatures::default();
        assert!(evaluate_rules(
            &rules,
            Platform {
                os: OsKind::Linux,
                arch: ArchKind::X86_64
            },
            &features
        ));
        assert!(evaluate_rules(
            &rules,
            Platform {
                os: OsKind::Windows,
                arch: ArchKind::X86_64
            },
            &features
        ));
        assert!(!evaluate_rules(
            &rules,
            Platform {
                os: OsKind::Osx,
                arch: ArchKind::X86_64
            },
            &features
        ));
        assert!(evaluate_rules(
            &rules,
            Platform {
                os: OsKind::Osx,
                arch: ArchKind::Aarch64
            },
            &features
        ));
    }

    #[test]
    fn evaluate_rules_respects_feature_flags() {
        let mut feat_map = HashMap::new();
        feat_map.insert("has_custom_resolution".to_string(), true);

        let rules = vec![Rule {
            action: "allow".to_string(),
            os: None,
            features: Some(feat_map),
        }];

        let platform = Platform {
            os: OsKind::Linux,
            arch: ArchKind::X86_64,
        };

        assert!(!evaluate_rules(&rules, platform, &LaunchFeatures::default()));

        let custom_res = LaunchFeatures {
            has_custom_resolution: true,
            ..LaunchFeatures::default()
        };
        assert!(evaluate_rules(&rules, platform, &custom_res));
    }
}
