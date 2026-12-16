use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::error::{KosterError, Result};
use crate::instances::{InstanceManager, ModLoader};
use crate::minecraft::launch::LaunchCancelToken;
use crate::mods::local::{
    base_filename, is_project_installed, list_installed_content, record_installed_content,
    remove_content, remove_existing_project_files, sanitize_download_filename,
};
use crate::mods::types::{
    CatalogCategory, CatalogSort, ContentKind, DependencyKind, InstallModOutcome,
    InstalledModMeta, ModDependencyInfo, ModSearchHit, ModSearchPage, ModSource,
    ModUpdateCandidate, ProjectDetails, ProjectGalleryImage, ProjectLinks, ProjectVersionItem,
    SideSupport, VersionChannel,
};
use crate::net::{
    ExpectedHash, HashAlgorithm, HttpClient, ProgressCallback, compute_file_hash, percent_encode,
};

pub const MODRINTH_API_BASE: &str = "https://api.modrinth.com";
const MAX_DEPENDENCY_DEPTH: usize = 4;

/// Maps [`ModLoader`] to Modrinth's loader category string (`None` for Vanilla).
pub fn loader_to_modrinth(loader: &ModLoader) -> Option<&'static str> {
    match loader {
        ModLoader::Vanilla => None,
        ModLoader::Fabric { .. } => Some("fabric"),
        ModLoader::Forge { .. } => Some("forge"),
        ModLoader::NeoForge { .. } => Some("neoforge"),
    }
}

#[derive(Debug, Deserialize)]
struct ModrinthSearchResponse {
    hits: Vec<ModrinthSearchHitRaw>,
    #[serde(default)]
    total_hits: u64,
}

#[derive(Debug, Deserialize)]
struct ModrinthSearchHitRaw {
    project_id: String,
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    client_side: Option<String>,
    #[serde(default)]
    server_side: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthProjectRaw {
    id: String,
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    followers: Option<u64>,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    license: Option<ModrinthLicenseRaw>,
    #[serde(default)]
    client_side: Option<String>,
    #[serde(default)]
    server_side: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    wiki_url: Option<String>,
    #[serde(default)]
    issues_url: Option<String>,
    #[serde(default)]
    discord_url: Option<String>,
    #[serde(default)]
    gallery: Vec<ModrinthGalleryRaw>,
}

#[derive(Debug, Deserialize)]
struct ModrinthLicenseRaw {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthGalleryRaw {
    url: String,
    #[serde(default)]
    raw_url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthBatchProjectSummary {
    id: String,
    #[serde(default)]
    slug: String,
    title: String,
    #[serde(default)]
    icon_url: Option<String>,
}

/// Lightweight project metadata returned by Modrinth `GET /v2/projects?ids=[...]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthProjectBrief {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub icon_url: Option<String>,
}

/// Version record returned by Modrinth `/v2/project/{id}/version` and `/v2/version/{id}`.
#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthVersion {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub files: Vec<ModrinthFile>,
    #[serde(default)]
    pub dependencies: Vec<ModrinthDependency>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthFile {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub hashes: ModrinthHashes,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModrinthHashes {
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthDependency {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub dependency_type: String,
}

#[derive(Debug, Serialize)]
struct ModrinthBatchUpdateRequest {
    hashes: Vec<String>,
    algorithm: &'static str,
    loaders: Vec<String>,
    game_versions: Vec<String>,
}

fn non_empty(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_channel(raw: &str) -> VersionChannel {
    match raw.trim().to_ascii_lowercase().as_str() {
        "beta" => VersionChannel::Beta,
        "alpha" => VersionChannel::Alpha,
        _ => VersionChannel::Release,
    }
}

fn parse_dep_kind(raw: &str) -> Option<DependencyKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "required" => Some(DependencyKind::Required),
        "optional" => Some(DependencyKind::Optional),
        "incompatible" => Some(DependencyKind::Incompatible),
        "embedded" => Some(DependencyKind::Embedded),
        _ => None,
    }
}

fn extract_incompatible_ids(deps: &[ModrinthDependency]) -> Vec<String> {
    let mut ids = Vec::new();
    for d in deps {
        if d.dependency_type.eq_ignore_ascii_case("incompatible")
            && let Some(pid) = d.project_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
            && !ids.iter().any(|existing: &String| existing.eq_ignore_ascii_case(pid))
        {
            ids.push(pid.to_string());
        }
    }
    ids
}

fn select_primary_modrinth_file(
    files: &[ModrinthFile],
    kind: ContentKind,
) -> Option<&ModrinthFile> {
    if kind == ContentKind::Modpacks {
        // Strictly prioritize `.mrpack` files and ignore sidecar signatures (e.g. `cosign-bundle.zip`)
        files
            .iter()
            .find(|f| f.primary && f.filename.to_ascii_lowercase().ends_with(".mrpack"))
            .or_else(|| {
                files
                    .iter()
                    .find(|f| f.filename.to_ascii_lowercase().ends_with(".mrpack"))
            })
            .or_else(|| files.iter().find(|f| f.primary))
            .or_else(|| files.first())
    } else {
        files.iter().find(|f| f.primary).or_else(|| files.first())
    }
}

fn modrinth_version_to_item(
    ver: &ModrinthVersion,
    title_map: &HashMap<String, String>,
    kind: ContentKind,
    compatible_with_instance: bool,
) -> Option<ProjectVersionItem> {
    let file = select_primary_modrinth_file(&ver.files, kind)?;

    let dependencies = ver
        .dependencies
        .iter()
        .filter_map(|d| {
            let kind = parse_dep_kind(&d.dependency_type)?;
            let pid = d.project_id.clone()?;
            let resolved_title = title_map.get(&pid).cloned();
            Some(ModDependencyInfo {
                kind,
                project_id: pid,
                version_id: d.version_id.clone(),
                resolved_title,
            })
        })
        .collect();

    Some(ProjectVersionItem {
        source: ModSource::Modrinth,
        project_id: ver.project_id.clone(),
        version_id: ver.id.clone(),
        name: if ver.name.trim().is_empty() {
            ver.version_number.clone()
        } else {
            ver.name.clone()
        },
        version_number: ver.version_number.clone(),
        channel: parse_channel(&ver.version_type),
        date_published: ver.date_published.clone(),
        downloads: ver.downloads,
        file_name: file.filename.clone(),
        file_size_bytes: file.size,
        download_url: Some(file.url.clone()),
        sha1: file.hashes.sha1.clone(),
        changelog_markdown: non_empty(ver.changelog.clone()),
        dependencies,
        game_versions: ver.game_versions.clone(),
        loaders: ver.loaders.clone(),
        compatible_with_instance,
    })
}

/// Batch-fetches lightweight project summaries (`id`, `slug`, `title`, `icon_url`) from Modrinth
/// via `GET /v2/projects?ids=[...]` in chunks of 100. Non-fatal on network errors.
pub async fn fetch_modrinth_projects_batch(
    http: &HttpClient,
    ids: &[String],
) -> HashMap<String, ModrinthProjectBrief> {
    fetch_modrinth_projects_batch_with_base(http, MODRINTH_API_BASE, ids).await
}

pub async fn fetch_modrinth_projects_batch_with_base(
    http: &HttpClient,
    base_url: &str,
    ids: &[String],
) -> HashMap<String, ModrinthProjectBrief> {
    let mut unique: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            unique.push(trimmed.to_string());
        }
    }
    if unique.is_empty() {
        return HashMap::new();
    }

    let mut out: HashMap<String, ModrinthProjectBrief> = HashMap::new();
    for chunk in unique.chunks(100) {
        let Ok(ids_json) = serde_json::to_string(chunk) else {
            continue;
        };
        let url = format!(
            "{}/v2/projects?ids={}",
            base_url.trim_end_matches('/'),
            percent_encode(&ids_json)
        );
        match http.get_json::<Vec<ModrinthBatchProjectSummary>>(&url).await {
            Ok(items) => {
                for p in items {
                    out.insert(
                        p.id.clone(),
                        ModrinthProjectBrief {
                            id: p.id,
                            slug: p.slug,
                            title: p.title,
                            icon_url: non_empty(p.icon_url),
                        },
                    );
                }
            }
            Err(err) => {
                warn!(error = %err, "Failed batch project metadata lookup on Modrinth");
            }
        }
    }
    out
}

async fn batch_fetch_project_summaries(
    http: &HttpClient,
    base_url: &str,
    ids: &[String],
) -> HashMap<String, (String, Option<String>)> {
    fetch_modrinth_projects_batch_with_base(http, base_url, ids)
        .await
        .into_iter()
        .map(|(id, brief)| (id, (brief.title, brief.icon_url)))
        .collect()
}

/// Searches Modrinth API v2 for mods, resource packs, or shaders with sorting and category filtering.
#[allow(clippy::too_many_arguments)]
pub async fn search_modrinth(
    http: &HttpClient,
    query: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    sort: CatalogSort,
    category: CatalogCategory,
    limit: u32,
    offset: u32,
) -> Result<ModSearchPage> {
    search_modrinth_with_base(
        http,
        MODRINTH_API_BASE,
        query,
        mc_version,
        loader,
        kind,
        sort,
        category,
        limit,
        offset,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn search_modrinth_with_base(
    http: &HttpClient,
    base_url: &str,
    query: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    sort: CatalogSort,
    category: CatalogCategory,
    limit: u32,
    offset: u32,
) -> Result<ModSearchPage> {
    let mut facets: Vec<Vec<String>> = vec![vec![format!(
        "project_type:{}",
        kind.modrinth_project_type()
    )]];

    let mc_trimmed = mc_version.trim();
    if !mc_trimmed.is_empty() {
        facets.push(vec![format!("versions:{mc_trimmed}")]);
    }

    if kind.requires_loader() {
        let Some(loader_slug) = loader_to_modrinth(loader) else {
            return Err(KosterError::ModNotCompatible(
                "Для поиска модов требуется загрузчик Fabric, Forge или NeoForge".to_string(),
            ));
        };
        facets.push(vec![format!("categories:{loader_slug}")]);

        if let Some(cat_slug) = category.modrinth_slug() {
            facets.push(vec![format!("categories:{cat_slug}")]);
        }
    } else if kind == ContentKind::Modpacks {
        if let Some(loader_slug) = loader_to_modrinth(loader) {
            facets.push(vec![format!("categories:{loader_slug}")]);
        }
        if let Some(cat_slug) = category.modrinth_slug() {
            facets.push(vec![format!("categories:{cat_slug}")]);
        }
    }

    let facets_json = serde_json::to_string(&facets)?;
    let trimmed_query = query.trim();
    let index = sort.modrinth_index(!trimmed_query.is_empty());

    let url = format!(
        "{}/v2/search?query={}&facets={}&limit={}&offset={}&index={}",
        base_url.trim_end_matches('/'),
        percent_encode(trimmed_query),
        percent_encode(&facets_json),
        limit.clamp(1, 100),
        offset,
        index
    );

    let resp: ModrinthSearchResponse = http.get_json(&url).await?;
    let project_path = kind.modrinth_project_type();

    let hits = resp
        .hits
        .into_iter()
        .map(|h| ModSearchHit {
            source: ModSource::Modrinth,
            kind,
            id: h.project_id,
            website_url: format!("https://modrinth.com/{project_path}/{}", h.slug),
            slug: h.slug,
            title: h.title,
            description: h.description,
            author: h.author,
            downloads: h.downloads,
            icon_url: non_empty(h.icon_url),
            categories: h.categories,
            client_side: h.client_side.as_deref().map(SideSupport::from_modrinth_str),
            server_side: h.server_side.as_deref().map(SideSupport::from_modrinth_str),
        })
        .collect();

    Ok(ModSearchPage {
        hits,
        total_hits: resp.total_hits,
    })
}

/// Fetches complete project details (`body`, `gallery`, `links`, `client_side`/`server_side`) from Modrinth.
pub async fn fetch_modrinth_project_details(
    http: &HttpClient,
    project_id_or_slug: &str,
    author_hint: Option<&str>,
    kind: ContentKind,
) -> Result<ProjectDetails> {
    fetch_modrinth_project_details_with_base(
        http,
        MODRINTH_API_BASE,
        project_id_or_slug,
        author_hint,
        kind,
    )
    .await
}

pub async fn fetch_modrinth_project_details_with_base(
    http: &HttpClient,
    base_url: &str,
    project_id_or_slug: &str,
    author_hint: Option<&str>,
    kind: ContentKind,
) -> Result<ProjectDetails> {
    let encoded = percent_encode(project_id_or_slug.trim());
    let url = format!("{}/v2/project/{encoded}", base_url.trim_end_matches('/'));
    let raw: ModrinthProjectRaw = http.get_json(&url).await?;

    let license = raw.license.and_then(|l| {
        non_empty(l.name).or_else(|| {
            let id = l.id.trim();
            if id.is_empty() {
                None
            } else {
                Some(id.to_string())
            }
        })
    });

    let gallery = raw
        .gallery
        .into_iter()
        .map(|g| ProjectGalleryImage {
            url: g.url,
            raw_url: non_empty(g.raw_url),
            title: non_empty(g.title),
            description: non_empty(g.description),
        })
        .collect();

    let project_path = kind.modrinth_project_type();
    Ok(ProjectDetails {
        source: ModSource::Modrinth,
        kind,
        id: raw.id,
        links: ProjectLinks {
            website_url: format!("https://modrinth.com/{project_path}/{}", raw.slug),
            source_url: non_empty(raw.source_url),
            wiki_url: non_empty(raw.wiki_url),
            issues_url: non_empty(raw.issues_url),
            discord_url: non_empty(raw.discord_url),
        },
        slug: raw.slug,
        title: raw.title,
        summary: raw.description,
        body_markdown: raw.body,
        author: author_hint.unwrap_or("").trim().to_string(),
        downloads: raw.downloads,
        followers: raw.followers,
        icon_url: non_empty(raw.icon_url),
        categories: raw.categories,
        license,
        client_side: raw
            .client_side
            .as_deref()
            .map(SideSupport::from_modrinth_str)
            .unwrap_or(SideSupport::Unknown),
        server_side: raw
            .server_side
            .as_deref()
            .map(SideSupport::from_modrinth_str)
            .unwrap_or(SideSupport::Unknown),
        gallery,
    })
}

/// Fetches versions of a Modrinth project and batch-resolves dependency project titles.
///
/// When `include_all_mc_versions` is `false`, filters strictly to `(mc_version, loader)`.
/// When `true`, fetches the full version history and marks each version's `compatible_with_instance`.
pub async fn fetch_modrinth_project_versions(
    http: &HttpClient,
    project_id_or_slug: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    include_all_mc_versions: bool,
) -> Result<Vec<ProjectVersionItem>> {
    fetch_modrinth_project_versions_with_base(
        http,
        MODRINTH_API_BASE,
        project_id_or_slug,
        mc_version,
        loader,
        kind,
        include_all_mc_versions,
    )
    .await
}

pub async fn fetch_modrinth_project_versions_with_base(
    http: &HttpClient,
    base_url: &str,
    project_id_or_slug: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    include_all_mc_versions: bool,
) -> Result<Vec<ProjectVersionItem>> {
    let encoded_id = percent_encode(project_id_or_slug.trim());
    let mut query_parts: Vec<String> = Vec::new();
    let mc_trimmed = mc_version.trim();
    let expected_loader = loader_to_modrinth(loader);

    if !include_all_mc_versions {
        if kind.requires_loader() {
            let Some(loader_slug) = expected_loader else {
                return Err(KosterError::ModNotCompatible(
                    "Для просмотра версий модов требуется загрузчик Fabric, Forge или NeoForge"
                        .to_string(),
                ));
            };
            let loaders_json = serde_json::to_string(&[loader_slug])?;
            query_parts.push(format!("loaders={}", percent_encode(&loaders_json)));
        } else if kind == ContentKind::Modpacks
            && let Some(loader_slug) = expected_loader
        {
            let loaders_json = serde_json::to_string(&[loader_slug])?;
            query_parts.push(format!("loaders={}", percent_encode(&loaders_json)));
        }

        if !mc_trimmed.is_empty() {
            let versions_json = serde_json::to_string(&[mc_trimmed])?;
            query_parts.push(format!("game_versions={}", percent_encode(&versions_json)));
        }
    }

    let url = if query_parts.is_empty() {
        format!(
            "{}/v2/project/{encoded_id}/version",
            base_url.trim_end_matches('/')
        )
    } else {
        format!(
            "{}/v2/project/{encoded_id}/version?{}",
            base_url.trim_end_matches('/'),
            query_parts.join("&")
        )
    };

    let versions: Vec<ModrinthVersion> = match http.get_json(&url).await {
        Ok(list) => list,
        Err(KosterError::Http(err)) if err.status() == Some(reqwest::StatusCode::NOT_FOUND) => {
            return Ok(Vec::new());
        }
        Err(err) => return Err(err),
    };

    // Batch-resolve unique dependency project titles in one HTTP call
    let mut dep_ids: Vec<String> = Vec::new();
    let mut seen_deps: HashSet<String> = HashSet::new();
    for v in &versions {
        for dep in &v.dependencies {
            if let Some(pid) = &dep.project_id
                && seen_deps.insert(pid.clone())
            {
                dep_ids.push(pid.clone());
            }
        }
    }

    let summaries = batch_fetch_project_summaries(http, base_url, &dep_ids).await;
    let title_map: HashMap<String, String> = summaries
        .into_iter()
        .map(|(id, (title, _))| (id, title))
        .collect();

    Ok(versions
        .iter()
        .filter_map(|v| {
            let compatible = if !include_all_mc_versions {
                true
            } else {
                let mc_ok = mc_trimmed.is_empty()
                    || v.game_versions
                        .iter()
                        .any(|g| g.eq_ignore_ascii_case(mc_trimmed));
                let loader_ok = if kind.requires_loader() {
                    expected_loader.is_some_and(|want| {
                        v.loaders.iter().any(|l| l.eq_ignore_ascii_case(want))
                    })
                } else if kind == ContentKind::Modpacks {
                    expected_loader.is_none_or(|want| {
                        v.loaders.iter().any(|l| l.eq_ignore_ascii_case(want))
                    })
                } else {
                    true
                };
                mc_ok && loader_ok
            };
            modrinth_version_to_item(v, &title_map, kind, compatible)
        })
        .collect())
}

/// Fetches the best compatible version of a Modrinth project for `(mc_version, loader, kind)`.
pub async fn fetch_modrinth_compatible_version(
    http: &HttpClient,
    project_id_or_slug: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
) -> Result<Option<ModrinthVersion>> {
    fetch_modrinth_compatible_version_with_base(
        http,
        MODRINTH_API_BASE,
        project_id_or_slug,
        mc_version,
        loader,
        kind,
    )
    .await
}

pub async fn fetch_modrinth_compatible_version_with_base(
    http: &HttpClient,
    base_url: &str,
    project_id_or_slug: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
) -> Result<Option<ModrinthVersion>> {
    let encoded_id = percent_encode(project_id_or_slug.trim());
    let mut query_parts: Vec<String> = Vec::new();

    if kind.requires_loader() {
        let Some(loader_slug) = loader_to_modrinth(loader) else {
            return Err(KosterError::ModNotCompatible(
                "Для установки модов требуется загрузчик Fabric, Forge или NeoForge".to_string(),
            ));
        };
        let loaders_json = serde_json::to_string(&[loader_slug])?;
        query_parts.push(format!("loaders={}", percent_encode(&loaders_json)));
    }

    let mc_trimmed = mc_version.trim();
    if !mc_trimmed.is_empty() {
        let versions_json = serde_json::to_string(&[mc_trimmed])?;
        query_parts.push(format!("game_versions={}", percent_encode(&versions_json)));
    }

    let url = if query_parts.is_empty() {
        format!(
            "{}/v2/project/{encoded_id}/version",
            base_url.trim_end_matches('/')
        )
    } else {
        format!(
            "{}/v2/project/{encoded_id}/version?{}",
            base_url.trim_end_matches('/'),
            query_parts.join("&")
        )
    };

    let versions: Vec<ModrinthVersion> = match http.get_json(&url).await {
        Ok(list) => list,
        Err(KosterError::Http(err)) if err.status() == Some(reqwest::StatusCode::NOT_FOUND) => {
            return Ok(None);
        }
        Err(err) => return Err(err),
    };

    let selected = versions
        .iter()
        .find(|v| v.version_type.eq_ignore_ascii_case("release"))
        .or_else(|| versions.first())
        .cloned();

    Ok(selected)
}

/// Installs a specific Modrinth version by `version_id`, safely replacing any previous JAR
/// of the same project (preventing `Duplicate mod id`) and recursively installing required deps.
#[allow(clippy::too_many_arguments)]
pub async fn install_modrinth_specific_version(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    version_id: &str,
    title_hint: Option<&str>,
    slug_hint: Option<&str>,
    icon_url_hint: Option<&str>,
    replace_filename: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    installed_by_optimizer: bool,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_modrinth_specific_version_with_base(
        http,
        MODRINTH_API_BASE,
        mgr,
        instance_id,
        version_id,
        title_hint,
        slug_hint,
        icon_url_hint,
        replace_filename,
        mc_version,
        loader,
        kind,
        installed_by_optimizer,
        on_progress,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_modrinth_specific_version_with_base(
    http: &HttpClient,
    base_url: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    version_id: &str,
    title_hint: Option<&str>,
    slug_hint: Option<&str>,
    icon_url_hint: Option<&str>,
    replace_filename: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    installed_by_optimizer: bool,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }

    let encoded_ver = percent_encode(version_id.trim());
    let url = format!("{}/v2/version/{encoded_ver}", base_url.trim_end_matches('/'));
    let version: ModrinthVersion = http.get_json(&url).await?;

    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| version.files.first())
        .ok_or_else(|| {
            KosterError::ModNotCompatible(format!(
                "Версия '{}' не содержит файлов",
                version.version_number
            ))
        })?;

    let safe_filename = sanitize_download_filename(&file.filename)?;
    let target_dir = mgr.game_dir(instance_id)?.join(kind.game_subdir());
    tokio::fs::create_dir_all(&target_dir).await?;
    let dest_path = target_dir.join(&safe_filename);

    // Download new file FIRST (atomic rename) so a failed download never deletes the working old JAR
    let expected = file.hashes.sha1.as_deref().map(ExpectedHash::sha1);
    http.download_file_cancellable(&file.url, &dest_path, expected.as_ref(), on_progress, cancel)
        .await?;

    // Remove previous JAR(s) of the same project (and explicit `replace_filename` for manual JAR updates)
    let mgr_clean = mgr.clone();
    let inst_clean = instance_id.to_string();
    let pid_clean = version.project_id.clone();
    let slug_clean = slug_hint.map(str::to_string);
    let keep_fname = safe_filename.clone();
    let replace_fname_owned = replace_filename.map(str::to_string);

    tokio::task::spawn_blocking(move || -> Result<()> {
        let _ = remove_existing_project_files(
            &mgr_clean,
            &inst_clean,
            kind,
            ModSource::Modrinth,
            Some(&pid_clean),
            slug_clean.as_deref(),
            Some(&keep_fname),
        )?;
        if let Some(old_fname) = replace_fname_owned
            && !base_filename(&old_fname).eq_ignore_ascii_case(&keep_fname)
        {
            let _ = remove_content(&mgr_clean, &inst_clean, kind, &old_fname);
        }
        Ok(())
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let display_name = title_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let n = version.name.trim();
            if n.is_empty() {
                None
            } else {
                Some(n.to_string())
            }
        })
        .unwrap_or_else(|| version.project_id.clone());

    let meta = InstalledModMeta {
        filename: safe_filename.clone(),
        name: display_name,
        source: ModSource::Modrinth,
        project_id: Some(version.project_id.clone()),
        slug: slug_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        version_id: Some(version.id.clone()),
        version_number: Some(version.version_number.clone()),
        installed_by_optimizer,
        icon_url: icon_url_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        incompatible_ids: extract_incompatible_ids(&version.dependencies),
    };

    let mgr_rec = mgr.clone();
    let inst_rec = instance_id.to_string();
    tokio::task::spawn_blocking(move || record_installed_content(&mgr_rec, &inst_rec, kind, meta))
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let mut outcome = InstallModOutcome {
        installed_files: vec![safe_filename],
        skipped_already_installed: Vec::new(),
        installed_dependencies: Vec::new(),
    };

    // Recursively install missing required dependencies
    if kind == ContentKind::Mods {
        let mut visited = HashSet::new();
        visited.insert(version.project_id.to_ascii_lowercase());
        if let Some(s) = slug_hint {
            visited.insert(s.trim().to_ascii_lowercase());
        }

        for dep in &version.dependencies {
            if !dep.dependency_type.eq_ignore_ascii_case("required") {
                continue;
            }
            if let Some(dep_pid) = dep.project_id.as_deref() {
                install_modrinth_recursive(
                    http,
                    base_url,
                    mgr,
                    instance_id,
                    dep_pid,
                    None,
                    None,
                    mc_version,
                    loader,
                    kind,
                    installed_by_optimizer,
                    None,
                    cancel,
                    1,
                    &mut visited,
                    &mut outcome,
                )
                .await?;
            }
        }
    }

    info!(
        project = %version.project_id,
        version = %version.version_number,
        "Installed specific Modrinth version"
    );
    Ok(outcome)
}

/// Installs the latest compatible version of a Modrinth project and its required dependencies.
#[allow(clippy::too_many_arguments)]
pub async fn install_modrinth_project(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    project_id_or_slug: &str,
    title_hint: Option<&str>,
    icon_url_hint: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    installed_by_optimizer: bool,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_modrinth_project_with_base(
        http,
        MODRINTH_API_BASE,
        mgr,
        instance_id,
        project_id_or_slug,
        title_hint,
        icon_url_hint,
        mc_version,
        loader,
        kind,
        installed_by_optimizer,
        on_progress,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_modrinth_project_with_base(
    http: &HttpClient,
    base_url: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    project_id_or_slug: &str,
    title_hint: Option<&str>,
    icon_url_hint: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    installed_by_optimizer: bool,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    let mut visited = HashSet::new();
    let mut outcome = InstallModOutcome::default();

    install_modrinth_recursive(
        http,
        base_url,
        mgr,
        instance_id,
        project_id_or_slug,
        title_hint,
        icon_url_hint,
        mc_version,
        loader,
        kind,
        installed_by_optimizer,
        on_progress,
        cancel,
        0,
        &mut visited,
        &mut outcome,
    )
    .await?;

    Ok(outcome)
}

#[allow(clippy::too_many_arguments)]
fn install_modrinth_recursive<'a>(
    http: &'a HttpClient,
    base_url: &'a str,
    mgr: &'a InstanceManager,
    instance_id: &'a str,
    project_id_or_slug: &'a str,
    title_hint: Option<&'a str>,
    icon_url_hint: Option<&'a str>,
    mc_version: &'a str,
    loader: &'a ModLoader,
    kind: ContentKind,
    installed_by_optimizer: bool,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&'a LaunchCancelToken>,
    depth: usize,
    visited: &'a mut HashSet<String>,
    outcome: &'a mut InstallModOutcome,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }
        let norm_key = project_id_or_slug.trim().to_ascii_lowercase();
        if norm_key.is_empty() || !visited.insert(norm_key.clone()) {
            return Ok(());
        }

        let mgr_c = mgr.clone();
        let inst_c = instance_id.to_string();
        let key_c = project_id_or_slug.trim().to_string();
        let already = tokio::task::spawn_blocking(move || {
            is_project_installed(
                &mgr_c,
                &inst_c,
                kind,
                ModSource::Modrinth,
                Some(&key_c),
                Some(&key_c),
            )
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

        if already {
            debug!(project = project_id_or_slug, "Modrinth project already installed; skipping");
            outcome
                .skipped_already_installed
                .push(project_id_or_slug.to_string());
            return Ok(());
        }

        let Some(version) = fetch_modrinth_compatible_version_with_base(
            http,
            base_url,
            project_id_or_slug,
            mc_version,
            loader,
            kind,
        )
        .await?
        else {
            return Err(KosterError::ModNotCompatible(format!(
                "Нет совместимой версии '{project_id_or_slug}' на Modrinth для MC {mc_version} ({loader})"
            )));
        };

        visited.insert(version.project_id.to_ascii_lowercase());

        let mgr_c2 = mgr.clone();
        let inst_c2 = instance_id.to_string();
        let pid_c = version.project_id.clone();
        let already_by_id = tokio::task::spawn_blocking(move || {
            is_project_installed(
                &mgr_c2,
                &inst_c2,
                kind,
                ModSource::Modrinth,
                Some(&pid_c),
                None,
            )
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

        if already_by_id {
            outcome
                .skipped_already_installed
                .push(project_id_or_slug.to_string());
            return Ok(());
        }

        let file = version
            .files
            .iter()
            .find(|f| f.primary)
            .or_else(|| version.files.first())
            .ok_or_else(|| {
                KosterError::ModNotCompatible(format!(
                    "Версия '{}' проекта '{project_id_or_slug}' не содержит файлов",
                    version.version_number
                ))
            })?;

        let safe_filename = sanitize_download_filename(&file.filename)?;
        let target_dir = mgr.game_dir(instance_id)?.join(kind.game_subdir());
        tokio::fs::create_dir_all(&target_dir).await?;
        let dest_path = target_dir.join(&safe_filename);
        let disabled_path = target_dir.join(format!("{safe_filename}.disabled"));

        let already_on_disk = tokio::fs::try_exists(&dest_path).await.unwrap_or(false)
            || tokio::fs::try_exists(&disabled_path).await.unwrap_or(false);

        let display_name = title_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                let n = version.name.trim();
                if n.is_empty() {
                    None
                } else {
                    Some(n.to_string())
                }
            })
            .unwrap_or_else(|| project_id_or_slug.to_string());

        let slug_val = if project_id_or_slug.eq_ignore_ascii_case(&version.project_id) {
            None
        } else {
            Some(project_id_or_slug.trim().to_string())
        };

        let meta = InstalledModMeta {
            filename: safe_filename.clone(),
            name: display_name,
            source: ModSource::Modrinth,
            project_id: Some(version.project_id.clone()),
            slug: slug_val,
            version_id: Some(version.id.clone()),
            version_number: Some(version.version_number.clone()),
            installed_by_optimizer,
            icon_url: icon_url_hint
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            incompatible_ids: extract_incompatible_ids(&version.dependencies),
        };

        if already_on_disk {
            let mgr_rec = mgr.clone();
            let inst_rec = instance_id.to_string();
            tokio::task::spawn_blocking(move || {
                record_installed_content(&mgr_rec, &inst_rec, kind, meta)
            })
            .await
            .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;
            outcome.skipped_already_installed.push(safe_filename);
        } else {
            let expected = file.hashes.sha1.as_deref().map(ExpectedHash::sha1);
            http.download_file_cancellable(
                &file.url,
                &dest_path,
                expected.as_ref(),
                if depth == 0 { on_progress } else { None },
                cancel,
            )
            .await?;

            let mgr_rec = mgr.clone();
            let inst_rec = instance_id.to_string();
            tokio::task::spawn_blocking(move || {
                record_installed_content(&mgr_rec, &inst_rec, kind, meta)
            })
            .await
            .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

            info!(
                file = %safe_filename,
                project = %version.project_id,
                depth,
                "Installed Modrinth content"
            );
            outcome.installed_files.push(safe_filename.clone());
            if depth > 0 {
                outcome.installed_dependencies.push(safe_filename);
            }
        }

        if kind == ContentKind::Mods && depth < MAX_DEPENDENCY_DEPTH {
            for dep in &version.dependencies {
                if !dep.dependency_type.eq_ignore_ascii_case("required") {
                    continue;
                }
                if let Some(dep_pid) = dep.project_id.as_deref() {
                    install_modrinth_recursive(
                        http,
                        base_url,
                        mgr,
                        instance_id,
                        dep_pid,
                        None,
                        None,
                        mc_version,
                        loader,
                        kind,
                        installed_by_optimizer,
                        None,
                        cancel,
                        depth + 1,
                        visited,
                        outcome,
                    )
                    .await?;
                }
            }
        }

        Ok(())
    })
}

/// Checks for Modrinth updates in one batch request (`POST /v2/version_files/update`) using
/// local SHA-1 hashes, detecting updates even for manually dropped JARs without `mods_meta.json`.
pub async fn check_modrinth_updates(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
) -> Result<Vec<ModUpdateCandidate>> {
    check_modrinth_updates_with_base(
        http,
        MODRINTH_API_BASE,
        mgr,
        instance_id,
        mc_version,
        loader,
        kind,
    )
    .await
}

pub async fn check_modrinth_updates_with_base(
    http: &HttpClient,
    base_url: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
) -> Result<Vec<ModUpdateCandidate>> {
    let mgr_scan = mgr.clone();
    let inst_scan = instance_id.to_string();

    // Compute SHA-1 for all installed files off the async runtime
    let hashed_entries: Vec<(String, String, Option<InstalledModMeta>)> =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let installed = list_installed_content(&mgr_scan, &inst_scan, kind)?;
            let dir = mgr_scan.game_dir(&inst_scan)?.join(kind.game_subdir());
            let mut out = Vec::with_capacity(installed.len());
            for entry in installed {
                let path = dir.join(&entry.filename);
                if let Ok(sha1) = compute_file_hash(&path, HashAlgorithm::Sha1) {
                    out.push((sha1.to_ascii_lowercase(), entry.filename, entry.meta));
                }
            }
            Ok(out)
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    if hashed_entries.is_empty() {
        return Ok(Vec::new());
    }

    let loaders = if kind.requires_loader() {
        match loader_to_modrinth(loader) {
            Some(l) => vec![l.to_string()],
            None => return Ok(Vec::new()),
        }
    } else {
        Vec::new()
    };

    let hashes: Vec<String> = hashed_entries.iter().map(|(h, _, _)| h.clone()).collect();
    let req = ModrinthBatchUpdateRequest {
        hashes,
        algorithm: "sha1",
        loaders,
        game_versions: vec![mc_version.trim().to_string()],
    };

    let url = format!("{}/v2/version_files/update", base_url.trim_end_matches('/'));
    let response_map: HashMap<String, ModrinthVersion> = http.post_json(&url, &req).await?;

    // Batch-resolve human titles for projects missing local metadata
    let mut missing_title_ids: Vec<String> = Vec::new();
    for (local_sha, _, meta) in &hashed_entries {
        if let Some(latest) = response_map.get(local_sha)
            && meta.is_none()
            && !missing_title_ids.contains(&latest.project_id)
        {
            missing_title_ids.push(latest.project_id.clone());
        }
    }
    let summaries = batch_fetch_project_summaries(http, base_url, &missing_title_ids).await;
    let empty_titles = HashMap::new();

    let mut candidates = Vec::new();
    for (local_sha, filename, meta) in hashed_entries {
        let Some(latest_raw) = response_map.get(&local_sha) else {
            continue;
        };
        let Some(latest_item) = modrinth_version_to_item(latest_raw, &empty_titles, kind, true)
        else {
            continue;
        };

        let remote_sha = latest_item
            .sha1
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase());

        // If SHA-1 already matches the latest version, no update needed
        if remote_sha.as_deref() == Some(local_sha.as_str()) {
            continue;
        }

        let mod_name = meta
            .as_ref()
            .map(|m| m.name.clone())
            .filter(|n| !n.trim().is_empty())
            .or_else(|| summaries.get(&latest_raw.project_id).map(|(t, _)| t.clone()))
            .unwrap_or_else(|| filename.clone());

        let current_version = meta.and_then(|m| m.version_number);

        candidates.push(ModUpdateCandidate {
            installed_filename: filename,
            mod_name,
            source: ModSource::Modrinth,
            project_id: latest_raw.project_id.clone(),
            current_version,
            latest_version: latest_item,
        });
    }

    Ok(candidates)
}

/// Exact file match returned by Modrinth's `POST /v2/version_files` SHA-1 lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthHashMatch {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub filename: String,
    pub download_url: String,
    pub sha1: String,
}

#[derive(Debug, Serialize)]
struct ModrinthHashLookupRequest<'a> {
    hashes: &'a [String],
    algorithm: &'static str,
}

/// Looks up exact files on Modrinth by SHA-1 hash via `POST /v2/version_files` in chunks of 100.
///
/// Used as a 100% legal fallback for CurseForge files whose authors disabled third-party downloads.
pub async fn lookup_modrinth_files_by_sha1(
    http: &HttpClient,
    hashes: &[String],
) -> Result<HashMap<String, ModrinthHashMatch>> {
    lookup_modrinth_files_by_sha1_with_base(http, MODRINTH_API_BASE, hashes).await
}

pub async fn lookup_modrinth_files_by_sha1_with_base(
    http: &HttpClient,
    base_url: &str,
    hashes: &[String],
) -> Result<HashMap<String, ModrinthHashMatch>> {
    let mut unique: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in hashes {
        let low = raw.trim().to_ascii_lowercase();
        if !low.is_empty() && seen.insert(low.clone()) {
            unique.push(low);
        }
    }

    if unique.is_empty() {
        return Ok(HashMap::new());
    }

    let url = format!("{}/v2/version_files", base_url.trim_end_matches('/'));
    let mut matches: HashMap<String, ModrinthHashMatch> = HashMap::new();

    for chunk in unique.chunks(100) {
        let req = ModrinthHashLookupRequest {
            hashes: chunk,
            algorithm: "sha1",
        };
        let resp: HashMap<String, ModrinthVersion> =
            http.post_json_with_headers(&url, &[], &req).await?;

        for (hash_key, ver) in resp {
            let norm_key = hash_key.trim().to_ascii_lowercase();
            let chosen_file = ver
                .files
                .iter()
                .find(|f| {
                    f.hashes
                        .sha1
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(&norm_key))
                })
                .or_else(|| ver.files.iter().find(|f| f.primary))
                .or_else(|| ver.files.first());

            if let Some(file) = chosen_file {
                let sha1 = file
                    .hashes
                    .sha1
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| norm_key.clone())
                    .to_ascii_lowercase();
                matches.insert(
                    norm_key,
                    ModrinthHashMatch {
                        project_id: ver.project_id,
                        version_id: ver.id,
                        version_number: ver.version_number,
                        filename: file.filename.clone(),
                        download_url: file.url.clone(),
                        sha1,
                    },
                );
            }
        }
    }

    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use sha1::{Digest, Sha1};
    use tempfile::tempdir;

    use crate::config::{MirrorConfig, ProxyConfig};
    use crate::mods::local::list_installed_mods;
    use crate::paths::KosterPaths;

    #[tokio::test]
    async fn modrinth_search_and_install_handles_required_and_cyclic_dependencies() {
        let jar_a = b"mod-a-jar-bytes";
        let jar_b = b"mod-b-dep-jar-bytes";
        let sha1_a = hex::encode(Sha1::digest(jar_a));
        let sha1_b = hex::encode(Sha1::digest(jar_b));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let base_for_server = base.clone();

        let server = std::thread::spawn(move || {
            let mut served = 0usize;
            while served < 5 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("HEAD ") {
                    let _ = stream.write_all(
                        b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    let _ = stream.flush();
                    continue;
                }
                served += 1;
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (ctype, body): (&str, Vec<u8>) = if path.starts_with("/v2/search") {
                    (
                        "application/json",
                        r#"{"hits":[{"project_id":"MOD_A","slug":"mod-a","title":"Mod A","description":"Main mod","author":"Dev","downloads":42000,"icon_url":"https://cdn.example/a.png","categories":["optimization"],"client_side":"required","server_side":"unsupported"}],"total_hits":1}"#.as_bytes().to_vec(),
                    )
                } else if path.starts_with("/v2/project/mod-a/version")
                    || path.starts_with("/v2/project/MOD_A/version")
                {
                    let json = format!(
                        r#"[{{"id":"vA1","project_id":"MOD_A","name":"Mod A 1.0","version_number":"1.0","version_type":"release","files":[{{"url":"{base_for_server}/files/mod-a.jar","filename":"mod-a.jar","primary":true,"hashes":{{"sha1":"{sha1_a}"}}}}],"dependencies":[{{"project_id":"MOD_B","dependency_type":"required"}}]}}]"#
                    );
                    ("application/json", json.into_bytes())
                } else if path.starts_with("/v2/project/MOD_B/version") {
                    let json = format!(
                        r#"[{{"id":"vB1","project_id":"MOD_B","name":"Mod B 1.0","version_number":"1.0","version_type":"release","files":[{{"url":"{base_for_server}/files/mod-b.jar","filename":"mod-b.jar","primary":true,"hashes":{{"sha1":"{sha1_b}"}}}}],"dependencies":[{{"project_id":"MOD_A","dependency_type":"required"}}]}}]"#
                    );
                    ("application/json", json.into_bytes())
                } else if path == "/files/mod-a.jar" {
                    ("application/octet-stream", jar_a.to_vec())
                } else if path == "/files/mod-b.jar" {
                    ("application/octet-stream", jar_b.to_vec())
                } else {
                    ("text/plain", b"not found".to_vec())
                };

                let resp_head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(resp_head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);
        let loader = ModLoader::Fabric {
            version: "0.16.10".to_string(),
        };
        let inst = mgr
            .create("ModrinthTest", "1.21.4", loader.clone(), None)
            .unwrap();

        let page = search_modrinth_with_base(
            &client,
            &base,
            "",
            "1.21.4",
            &loader,
            ContentKind::Mods,
            CatalogSort::Downloads,
            CatalogCategory::Optimization,
            20,
            0,
        )
        .await
        .unwrap();
        assert_eq!(page.total_hits, 1);
        assert_eq!(page.hits[0].slug, "mod-a");
        assert_eq!(
            page.hits[0].icon_url.as_deref(),
            Some("https://cdn.example/a.png")
        );
        assert_eq!(page.hits[0].client_side, Some(SideSupport::Required));
        assert_eq!(page.hits[0].server_side, Some(SideSupport::Unsupported));

        let outcome = install_modrinth_project_with_base(
            &client,
            &base,
            &mgr,
            &inst.id,
            "mod-a",
            Some("Mod A"),
            Some("https://cdn.example/a.png"),
            "1.21.4",
            &loader,
            ContentKind::Mods,
            false,
            None,
            None,
        )
        .await
        .unwrap();

        assert_eq!(outcome.installed_files, vec!["mod-a.jar", "mod-b.jar"]);
        assert_eq!(outcome.installed_dependencies, vec!["mod-b.jar"]);

        let installed = list_installed_mods(&mgr, &inst.id).unwrap();
        assert_eq!(installed.len(), 2);

        server.join().unwrap();
    }

    #[tokio::test]
    async fn modrinth_details_versions_batch_deps_switch_version_and_batch_updates() {
        let jar_v1 = b"mod-a-version-1-bytes";
        let jar_v2 = b"mod-a-version-2-bytes";
        let jar_manual_old = b"manual-old-jar-bytes";
        let jar_manual_new = b"manual-new-jar-bytes";
        let sha_v1 = hex::encode(Sha1::digest(jar_v1));
        let sha_v2 = hex::encode(Sha1::digest(jar_v2));
        let sha_manual_old = hex::encode(Sha1::digest(jar_manual_old));
        let sha_manual_new = hex::encode(Sha1::digest(jar_manual_new));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let base_srv = base.clone();
        let sha_v1_s = sha_v1.clone();
        let sha_v2_s = sha_v2.clone();
        let sha_mo_s = sha_manual_old.clone();
        let sha_mn_s = sha_manual_new.clone();

        let server = std::thread::spawn(move || {
            let mut served = 0usize;
            while served < 9 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0_u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("HEAD ") {
                    let _ = stream.write_all(
                        b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    let _ = stream.flush();
                    continue;
                }
                served += 1;
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                let (ctype, body): (&str, Vec<u8>) = if path == "/v2/project/sodium" {
                    (
                        "application/json",
                        r###"{
                            "id":"AANobbMI",
                            "slug":"sodium",
                            "title":"Sodium",
                            "description":"Fast renderer",
                            "body":"## Features\nFast chunks!",
                            "downloads":5000000,
                            "followers":120000,
                            "icon_url":"https://cdn.modrinth.com/sodium.png",
                            "categories":["optimization"],
                            "license":{"id":"LGPL-3.0","name":"GNU LGPLv3"},
                            "client_side":"required",
                            "server_side":"unsupported",
                            "source_url":"https://github.com/CaffeineMC/sodium",
                            "gallery":[{"url":"https://cdn.modrinth.com/shot1.png","title":"In-game"}]
                        }"###
                        .as_bytes()
                        .to_vec(),
                    )
                } else if path.starts_with("/v2/project/sodium/version") {
                    let json = format!(
                        r#"[
                            {{
                                "id":"ver2",
                                "project_id":"AANobbMI",
                                "name":"Sodium 2.0",
                                "version_number":"2.0",
                                "version_type":"release",
                                "date_published":"2026-06-01T00:00:00Z",
                                "downloads":1000,
                                "changelog":"Fixed bugs",
                                "files":[{{"url":"{base_srv}/dl/mod-a-2.0.jar","filename":"mod-a-2.0.jar","primary":true,"size":21,"hashes":{{"sha1":"{sha_v2_s}"}}}}],
                                "dependencies":[
                                    {{"project_id":"P7dR8mSH","dependency_type":"required"}},
                                    {{"project_id":"OPT123","dependency_type":"optional"}},
                                    {{"project_id":"BAD999","dependency_type":"incompatible"}}
                                ]
                            }},
                            {{
                                "id":"ver1",
                                "project_id":"AANobbMI",
                                "name":"Sodium 1.0",
                                "version_number":"1.0",
                                "version_type":"beta",
                                "date_published":"2026-05-01T00:00:00Z",
                                "downloads":500,
                                "files":[{{"url":"{base_srv}/dl/mod-a-1.0.jar","filename":"mod-a-1.0.jar","primary":true,"size":21,"hashes":{{"sha1":"{sha_v1_s}"}}}}],
                                "dependencies":[]
                            }}
                        ]"#
                    );
                    ("application/json", json.into_bytes())
                } else if path.starts_with("/v2/projects?ids=") {
                    (
                        "application/json",
                        r#"[
                            {"id":"P7dR8mSH","title":"Fabric API"},
                            {"id":"OPT123","title":"Iris Shaders"},
                            {"id":"BAD999","title":"OptiFabric"},
                            {"id":"MANUAL_MOD","title":"Manually Dropped Mod"}
                        ]"#
                        .as_bytes()
                        .to_vec(),
                    )
                } else if path == "/v2/version/ver1" {
                    let json = format!(
                        r#"{{"id":"ver1","project_id":"AANobbMI","name":"Sodium 1.0","version_number":"1.0","version_type":"beta","files":[{{"url":"{base_srv}/dl/mod-a-1.0.jar","filename":"mod-a-1.0.jar","primary":true,"hashes":{{"sha1":"{sha_v1_s}"}}}}],"dependencies":[]}}"#
                    );
                    ("application/json", json.into_bytes())
                } else if path == "/v2/version/ver2" {
                    let json = format!(
                        r#"{{"id":"ver2","project_id":"AANobbMI","name":"Sodium 2.0","version_number":"2.0","version_type":"release","files":[{{"url":"{base_srv}/dl/mod-a-2.0.jar","filename":"mod-a-2.0.jar","primary":true,"hashes":{{"sha1":"{sha_v2_s}"}}}}],"dependencies":[]}}"#
                    );
                    ("application/json", json.into_bytes())
                } else if path == "/dl/mod-a-1.0.jar" {
                    ("application/octet-stream", jar_v1.to_vec())
                } else if path == "/dl/mod-a-2.0.jar" {
                    ("application/octet-stream", jar_v2.to_vec())
                } else if path == "/v2/version_files/update" {
                    // Return up-to-date SHA for mod-a-2.0.jar, and a NEWER SHA for manual-old.jar!
                    let json = format!(
                        r#"{{
                            "{sha_v2_s}": {{"id":"ver2","project_id":"AANobbMI","name":"Sodium 2.0","version_number":"2.0","version_type":"release","files":[{{"url":"{base_srv}/dl/mod-a-2.0.jar","filename":"mod-a-2.0.jar","primary":true,"hashes":{{"sha1":"{sha_v2_s}"}}}}],"dependencies":[]}},
                            "{sha_mo_s}": {{"id":"man_v2","project_id":"MANUAL_MOD","name":"Manual 2.0","version_number":"2.0","version_type":"release","files":[{{"url":"{base_srv}/dl/manual-2.0.jar","filename":"manual-2.0.jar","primary":true,"hashes":{{"sha1":"{sha_mn_s}"}}}}],"dependencies":[]}}
                        }}"#
                    );
                    ("application/json", json.into_bytes())
                } else {
                    ("text/plain", b"not found".to_vec())
                };

                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);
        let loader = ModLoader::Fabric {
            version: "0.16.10".to_string(),
        };
        let inst = mgr.create("SwitchTest", "1.21.4", loader.clone(), None).unwrap();

        // 1. Project details
        let details = fetch_modrinth_project_details_with_base(
            &client,
            &base,
            "sodium",
            Some("jellysquid3"),
            ContentKind::Mods,
        )
        .await
        .unwrap();
        assert_eq!(details.title, "Sodium");
        assert_eq!(details.client_side, SideSupport::Required);
        assert_eq!(details.gallery.len(), 1);
        assert!(details.body_markdown.contains("## Features"));

        // 2. Project versions + batch dependency title resolution
        let versions = fetch_modrinth_project_versions_with_base(
            &client,
            &base,
            "sodium",
            "1.21.4",
            &loader,
            ContentKind::Mods,
            false,
        )
        .await
        .unwrap();
        assert_eq!(versions.len(), 2);
        assert!(versions[0].compatible_with_instance);
        assert_eq!(versions[0].dependencies.len(), 3);
        assert_eq!(
            versions[0].dependencies[0].resolved_title.as_deref(),
            Some("Fabric API")
        );
        assert_eq!(versions[0].dependencies[1].kind, DependencyKind::Optional);
        assert_eq!(versions[0].dependencies[2].kind, DependencyKind::Incompatible);

        // 3. Install v1, then switch to v2 -> ONLY mod-a-2.0.jar remains on disk (no duplicate!)
        install_modrinth_specific_version_with_base(
            &client,
            &base,
            &mgr,
            &inst.id,
            "ver1",
            Some("Sodium"),
            Some("sodium"),
            Some("https://cdn.modrinth.com/sodium.png"),
            None,
            "1.21.4",
            &loader,
            ContentKind::Mods,
            false,
            None,
            None,
        )
        .await
        .unwrap();

        let mods_dir = mgr.game_dir(&inst.id).unwrap().join("mods");
        assert!(mods_dir.join("mod-a-1.0.jar").is_file());

        install_modrinth_specific_version_with_base(
            &client,
            &base,
            &mgr,
            &inst.id,
            "ver2",
            Some("Sodium"),
            Some("sodium"),
            Some("https://cdn.modrinth.com/sodium.png"),
            None,
            "1.21.4",
            &loader,
            ContentKind::Mods,
            false,
            None,
            None,
        )
        .await
        .unwrap();

        assert!(
            !mods_dir.join("mod-a-1.0.jar").exists(),
            "Old JAR must be removed on version switch"
        );
        assert!(mods_dir.join("mod-a-2.0.jar").is_file());
        let listed = list_installed_mods(&mgr, &inst.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].meta.as_ref().unwrap().version_number.as_deref(),
            Some("2.0")
        );

        // 4. Drop a manual outdated JAR without mods_meta.json and run batch update check
        fs::write(mods_dir.join("manual-1.0.jar"), jar_manual_old).unwrap();

        let updates = check_modrinth_updates_with_base(
            &client,
            &base,
            &mgr,
            &inst.id,
            "1.21.4",
            &loader,
            ContentKind::Mods,
        )
        .await
        .unwrap();

        // Only manual-1.0.jar needs updating; mod-a-2.0.jar already matches latest SHA-1!
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].installed_filename, "manual-1.0.jar");
        assert_eq!(updates[0].mod_name, "Manually Dropped Mod");
        assert_eq!(updates[0].latest_version.version_number, "2.0");

        server.join().unwrap();
    }

    #[tokio::test]
    async fn fetch_modrinth_versions_all_vs_filtered_marks_compatibility() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let body = if path.contains("game_versions=") {
                    r#"[
                        {
                            "id": "v_compat",
                            "project_id": "AANobbMI",
                            "name": "Sodium 1.21.4 Fabric",
                            "version_number": "0.6.13",
                            "version_type": "release",
                            "date_published": "2026-01-10T00:00:00Z",
                            "game_versions": ["1.21.4"],
                            "loaders": ["fabric"],
                            "files": [{"url": "https://cdn.modrinth.com/a.jar", "filename": "sodium-0.6.13.jar", "primary": true}],
                            "dependencies": []
                        }
                    ]"#
                } else {
                    r#"[
                        {
                            "id": "v_compat",
                            "project_id": "AANobbMI",
                            "name": "Sodium 1.21.4 Fabric",
                            "version_number": "0.6.13",
                            "version_type": "release",
                            "date_published": "2026-01-10T00:00:00Z",
                            "game_versions": ["1.21.4"],
                            "loaders": ["fabric"],
                            "files": [{"url": "https://cdn.modrinth.com/a.jar", "filename": "sodium-0.6.13.jar", "primary": true}],
                            "dependencies": []
                        },
                        {
                            "id": "v_wrong_loader",
                            "project_id": "AANobbMI",
                            "name": "Sodium 1.21.4 NeoForge",
                            "version_number": "0.6.13-nf",
                            "version_type": "release",
                            "date_published": "2026-01-09T00:00:00Z",
                            "game_versions": ["1.21.4"],
                            "loaders": ["neoforge"],
                            "files": [{"url": "https://cdn.modrinth.com/b.jar", "filename": "sodium-nf.jar", "primary": true}],
                            "dependencies": []
                        },
                        {
                            "id": "v_old_mc",
                            "project_id": "AANobbMI",
                            "name": "Sodium 1.20.1 Fabric",
                            "version_number": "0.5.11",
                            "version_type": "release",
                            "date_published": "2024-06-01T00:00:00Z",
                            "game_versions": ["1.20.1"],
                            "loaders": ["fabric"],
                            "files": [{"url": "https://cdn.modrinth.com/c.jar", "filename": "sodium-0.5.11.jar", "primary": true}],
                            "dependencies": []
                        }
                    ]"#
                };

                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = stream.flush();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let loader = ModLoader::Fabric {
            version: String::new(),
        };

        // Filtered mode (include_all_mc_versions = false)
        let filtered = fetch_modrinth_project_versions_with_base(
            &client,
            &base,
            "sodium",
            "1.21.4",
            &loader,
            ContentKind::Mods,
            false,
        )
        .await
        .unwrap();
        assert_eq!(filtered.len(), 1);
        assert!(filtered[0].compatible_with_instance);

        // Full history mode (include_all_mc_versions = true)
        let all = fetch_modrinth_project_versions_with_base(
            &client,
            &base,
            "sodium",
            "1.21.4",
            &loader,
            ContentKind::Mods,
            true,
        )
        .await
        .unwrap();
        assert_eq!(all.len(), 3);
        assert!(all[0].compatible_with_instance);
        assert!(!all[1].compatible_with_instance);
        assert!(!all[2].compatible_with_instance);
        assert_eq!(all[2].game_versions, vec!["1.20.1"]);
        assert_eq!(all[1].loaders, vec!["neoforge"]);

        server.join().unwrap();
    }

    #[tokio::test]
    async fn lookup_modrinth_files_by_sha1_returns_exact_hash_matches() {
        let target_sha = "0123456789abcdef0123456789abcdef01234567";
        let missing_sha = "ffffffffffffffffffffffffffffffffffffffff";

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    req.starts_with("POST /v2/version_files "),
                    "Expected POST /v2/version_files, got: {req}"
                );
                assert!(req.contains("\"algorithm\":\"sha1\""));
                assert!(req.contains(target_sha));

                let body = serde_json::json!({
                    target_sha: {
                        "id": "ver_sha_1",
                        "project_id": "AANobbMI",
                        "name": "Sodium 0.6.13",
                        "version_number": "0.6.13",
                        "version_type": "release",
                        "date_published": "2026-01-10T00:00:00Z",
                        "files": [{
                            "url": "https://cdn.modrinth.com/data/AANobbMI/versions/ver_sha_1/sodium-0.6.13.jar",
                            "filename": "sodium-0.6.13.jar",
                            "primary": true,
                            "hashes": { "sha1": target_sha }
                        }],
                        "dependencies": []
                    }
                })
                .to_string();

                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = stream.flush();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let found = lookup_modrinth_files_by_sha1_with_base(
            &client,
            &base,
            &[target_sha.to_uppercase(), missing_sha.to_string()],
        )
        .await
        .unwrap();

        assert_eq!(found.len(), 1);
        let m = found.get(target_sha).unwrap();
        assert_eq!(m.project_id, "AANobbMI");
        assert_eq!(m.version_id, "ver_sha_1");
        assert_eq!(m.filename, "sodium-0.6.13.jar");
        assert_eq!(m.sha1, target_sha);
        assert!(m.download_url.contains("cdn.modrinth.com"));

        server.join().unwrap();
    }
}
