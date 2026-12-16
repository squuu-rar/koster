use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::config::AppConfig;
use crate::error::{KosterError, Result};
use crate::instances::{InstanceManager, ModLoader};
use crate::minecraft::launch::LaunchCancelToken;
use crate::mods::html_to_md::html_to_markdown;
use crate::mods::local::{
    base_filename, is_project_installed, list_installed_content, record_installed_content,
    remove_content, remove_existing_project_files, sanitize_download_filename,
};
use crate::mods::modrinth::{
    MODRINTH_API_BASE, install_modrinth_project_with_base, lookup_modrinth_files_by_sha1_with_base,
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

pub const CURSEFORGE_API_BASE: &str = "https://api.curseforge.com";
const MINECRAFT_GAME_ID: u32 = 432;
const CF_HASH_ALGO_SHA1: u32 = 1;
const CF_DEP_EMBEDDED: u32 = 1;
const CF_DEP_OPTIONAL: u32 = 2;
const CF_DEP_REQUIRED: u32 = 3;
const CF_DEP_INCOMPATIBLE: u32 = 5;
const MAX_DEPENDENCY_DEPTH: usize = 4;

/// Resolves CurseForge API key with priority: `config` -> runtime env -> compile-time env.
pub fn resolve_curseforge_api_key(config: &AppConfig) -> Option<String> {
    if let Some(key) = config
        .curseforge_api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(key.to_string());
    }

    if let Ok(env_key) = std::env::var("KOSTER_CURSEFORGE_API_KEY") {
        let trimmed = env_key.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    option_env!("KOSTER_CURSEFORGE_API_KEY")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Maps [`ModLoader`] to CurseForge's `modLoaderType` numeric enum (`Forge=1, Fabric=4, NeoForge=6`).
pub fn loader_to_curseforge_type(loader: &ModLoader) -> Option<u32> {
    match loader {
        ModLoader::Vanilla => None,
        ModLoader::Forge { .. } => Some(1),
        ModLoader::Fabric { .. } => Some(4),
        ModLoader::NeoForge { .. } => Some(6),
    }
}

#[derive(Debug, Deserialize)]
struct CfSearchResponse {
    #[serde(default)]
    data: Vec<CfModRaw>,
    #[serde(default)]
    pagination: CfPagination,
}

#[derive(Debug, Deserialize)]
struct CfSingleModResponse {
    data: CfModRaw,
}

#[derive(Debug, Deserialize)]
struct CfStringDataResponse {
    #[serde(default)]
    data: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfPagination {
    #[serde(default)]
    total_count: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfModRaw {
    id: u64,
    #[serde(default)]
    class_id: u32,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    download_count: u64,
    #[serde(default)]
    authors: Vec<CfAuthor>,
    #[serde(default)]
    links: CfLinks,
    #[serde(default)]
    logo: Option<CfLogo>,
    #[serde(default)]
    categories: Vec<CfCategoryRaw>,
    #[serde(default)]
    screenshots: Vec<CfScreenshotRaw>,
}

#[derive(Debug, Deserialize)]
struct CfAuthor {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfLinks {
    #[serde(default)]
    website_url: Option<String>,
    #[serde(default)]
    wiki_url: Option<String>,
    #[serde(default)]
    issues_url: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfLogo {
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfCategoryRaw {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfScreenshotRaw {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfFilesResponse {
    #[serde(default)]
    data: Vec<CfFileRaw>,
}

#[derive(Debug, Deserialize)]
struct CfSingleFileResponse {
    data: CfFileRaw,
}

fn default_true() -> bool {
    true
}

fn default_cf_file_status() -> u32 {
    4
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFileRaw {
    id: u64,
    #[serde(default)]
    mod_id: u64,
    #[serde(default)]
    display_name: String,
    file_name: String,
    #[serde(default)]
    release_type: u32,
    #[serde(default)]
    file_date: String,
    #[serde(default)]
    file_length: Option<u64>,
    #[serde(default)]
    download_count: u64,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default = "default_true")]
    is_available: bool,
    #[serde(default = "default_cf_file_status")]
    file_status: u32,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    hashes: Vec<CfHash>,
    #[serde(default)]
    dependencies: Vec<CfDependency>,
}

#[derive(Debug, Clone, Deserialize)]
struct CfHash {
    value: String,
    algo: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfDependency {
    mod_id: u64,
    relation_type: u32,
}

/// Compact CurseForge file metadata returned by [`fetch_curseforge_files_batch`].
#[derive(Debug, Clone)]
pub struct CfFileInfo {
    pub id: u64,
    pub mod_id: u64,
    pub display_name: String,
    pub file_name: String,
    pub download_url: Option<String>,
    pub sha1: Option<String>,
    pub file_length: Option<u64>,
    pub is_available: bool,
    pub file_status: u32,
}

impl CfFileInfo {
    /// Returns `true` when CurseForge marks this file as archived (`fileStatus == 8`) or unavailable.
    pub fn is_archived(&self) -> bool {
        !self.is_available || self.file_status == 8
    }
}

/// Compact CurseForge project summary returned by [`fetch_curseforge_mods_batch`].
#[derive(Debug, Clone)]
pub struct CfModSummary {
    pub id: u64,
    pub name: String,
    pub slug: String,
    pub class_id: u32,
    pub website_url: String,
    pub icon_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CfBatchFileIdsRequest<'a> {
    file_ids: &'a [u64],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CfBatchModIdsRequest<'a> {
    mod_ids: &'a [u64],
}

#[derive(Debug, Deserialize)]
struct CfModsBatchResponse {
    #[serde(default)]
    data: Vec<CfModRaw>,
}

/// Builds a direct CurseForge file page URL (`{website_url}/files/{file_id}`).
pub fn curseforge_file_page_url(website_url: &str, mod_id: u64, file_id: u64) -> String {
    let base = if website_url.trim().is_empty() {
        format!("https://www.curseforge.com/projects/{mod_id}")
    } else {
        website_url.trim().trim_end_matches('/').to_string()
    };
    if base.contains("/files/") {
        base
    } else {
        format!("{base}/files/{file_id}")
    }
}

/// Builds the CurseForge project "All Files" page URL (`{website_url}/files/all`), used
/// when a specific file ID was archived/deleted by the author and `/files/{file_id}` returns 404.
pub fn curseforge_files_list_url(website_url: &str, mod_id: u64) -> String {
    let base = if website_url.trim().is_empty() {
        format!("https://www.curseforge.com/projects/{mod_id}")
    } else {
        let trimmed = website_url.trim().trim_end_matches('/');
        match trimmed.find("/files") {
            Some(pos) => trimmed[..pos].trim_end_matches('/').to_string(),
            None => trimmed.to_string(),
        }
    };
    format!("{base}/files/all")
}

fn extract_cf_slug_from_url(website_url: &str) -> Option<String> {
    let trimmed = website_url.trim().trim_end_matches('/');
    for marker in ["/mc-mods/", "/texture-packs/", "/shaders/", "/modpacks/"] {
        if let Some(pos) = trimmed.find(marker) {
            let rest = &trimmed[pos + marker.len()..];
            let slug = rest.split('/').next().unwrap_or("").trim();
            if !slug.is_empty() {
                return Some(slug.to_string());
            }
        }
    }
    None
}

/// Batch-fetches CurseForge file metadata (`POST /v1/mods/files`) in chunks of 100.
pub async fn fetch_curseforge_files_batch(
    http: &HttpClient,
    api_key: &str,
    file_ids: &[u64],
) -> Result<Vec<CfFileInfo>> {
    fetch_curseforge_files_batch_with_base(http, CURSEFORGE_API_BASE, api_key, file_ids).await
}

pub async fn fetch_curseforge_files_batch_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    file_ids: &[u64],
) -> Result<Vec<CfFileInfo>> {
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }
    if file_ids.is_empty() {
        return Ok(Vec::new());
    }

    let url = format!("{}/v1/mods/files", base_url.trim_end_matches('/'));
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
    let mut out = Vec::with_capacity(file_ids.len());

    for chunk in file_ids.chunks(100) {
        let body = CfBatchFileIdsRequest { file_ids: chunk };
        let resp: CfFilesResponse = http.post_json_with_headers(&url, &headers, &body).await?;
        for f in resp.data {
            let sha1 = f
                .hashes
                .iter()
                .find(|h| h.algo == CF_HASH_ALGO_SHA1)
                .map(|h| h.value.to_ascii_lowercase());
            out.push(CfFileInfo {
                id: f.id,
                mod_id: f.mod_id,
                display_name: f.display_name,
                file_name: f.file_name,
                download_url: non_empty(f.download_url),
                sha1,
                file_length: f.file_length,
                is_available: f.is_available,
                file_status: f.file_status,
            });
        }
    }

    Ok(out)
}

/// Batch-fetches CurseForge project summaries (`POST /v1/mods`) in chunks of 100.
pub async fn fetch_curseforge_mods_batch(
    http: &HttpClient,
    api_key: &str,
    mod_ids: &[u64],
) -> Result<HashMap<u64, CfModSummary>> {
    fetch_curseforge_mods_batch_with_base(http, CURSEFORGE_API_BASE, api_key, mod_ids).await
}

pub async fn fetch_curseforge_mods_batch_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mod_ids: &[u64],
) -> Result<HashMap<u64, CfModSummary>> {
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }
    if mod_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let mut unique: Vec<u64> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();
    for &id in mod_ids {
        if seen.insert(id) {
            unique.push(id);
        }
    }

    let url = format!("{}/v1/mods", base_url.trim_end_matches('/'));
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
    let mut out = HashMap::with_capacity(unique.len());

    for chunk in unique.chunks(100) {
        let body = CfBatchModIdsRequest { mod_ids: chunk };
        let resp: CfModsBatchResponse = http.post_json_with_headers(&url, &headers, &body).await?;
        for m in resp.data {
            let website_url = non_empty(m.links.website_url)
                .unwrap_or_else(|| format!("https://www.curseforge.com/projects/{}", m.id));
            let icon_url = extract_logo_url(m.logo.as_ref());
            out.insert(
                m.id,
                CfModSummary {
                    id: m.id,
                    name: m.name,
                    slug: m.slug,
                    class_id: m.class_id,
                    website_url,
                    icon_url,
                },
            );
        }
    }

    Ok(out)
}

fn non_empty(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn extract_logo_url(logo: Option<&CfLogo>) -> Option<String> {
    let l = logo?;
    non_empty(l.thumbnail_url.clone()).or_else(|| non_empty(l.url.clone()))
}

fn cf_release_channel(rt: u32) -> VersionChannel {
    match rt {
        2 => VersionChannel::Beta,
        3 => VersionChannel::Alpha,
        _ => VersionChannel::Release,
    }
}

fn cf_dep_kind(rel: u32) -> Option<DependencyKind> {
    match rel {
        CF_DEP_REQUIRED => Some(DependencyKind::Required),
        CF_DEP_OPTIONAL => Some(DependencyKind::Optional),
        CF_DEP_INCOMPATIBLE => Some(DependencyKind::Incompatible),
        CF_DEP_EMBEDDED => Some(DependencyKind::Embedded),
        _ => None,
    }
}

fn split_cf_game_versions(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let mut mc_versions = Vec::new();
    let mut loaders = Vec::new();
    for tag in raw {
        let trimmed = tag.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "fabric" | "forge" | "neoforge" | "quilt" | "rift" | "liteloader" => {
                loaders.push(lower);
            }
            "client" | "server" | "" => {}
            _ => {
                if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    mc_versions.push(trimmed.to_string());
                }
            }
        }
    }
    (mc_versions, loaders)
}

fn cf_loader_label(loader: &ModLoader) -> Option<&'static str> {
    match loader {
        ModLoader::Vanilla => None,
        ModLoader::Fabric { .. } => Some("fabric"),
        ModLoader::Forge { .. } => Some("forge"),
        ModLoader::NeoForge { .. } => Some("neoforge"),
    }
}

fn extract_cf_incompatible_ids(deps: &[CfDependency]) -> Vec<String> {
    let mut ids = Vec::new();
    for d in deps {
        if d.relation_type == CF_DEP_INCOMPATIBLE {
            let s = d.mod_id.to_string();
            if !ids.contains(&s) {
                ids.push(s);
            }
        }
    }
    ids
}

fn cf_file_to_version_item(
    mod_id: u64,
    file: &CfFileRaw,
    compatible_with_instance: bool,
) -> ProjectVersionItem {
    let sha1 = file
        .hashes
        .iter()
        .find(|h| h.algo == CF_HASH_ALGO_SHA1)
        .map(|h| h.value.clone());

    let dependencies = file
        .dependencies
        .iter()
        .filter_map(|d| {
            let kind = cf_dep_kind(d.relation_type)?;
            Some(ModDependencyInfo {
                kind,
                project_id: d.mod_id.to_string(),
                version_id: None,
                resolved_title: None,
            })
        })
        .collect();

    let (game_versions, loaders) = split_cf_game_versions(&file.game_versions);

    ProjectVersionItem {
        source: ModSource::CurseForge,
        project_id: mod_id.to_string(),
        version_id: file.id.to_string(),
        name: if file.display_name.trim().is_empty() {
            file.file_name.clone()
        } else {
            file.display_name.clone()
        },
        version_number: file.display_name.clone(),
        channel: cf_release_channel(file.release_type),
        date_published: file.file_date.clone(),
        downloads: file.download_count,
        file_name: file.file_name.clone(),
        file_size_bytes: file.file_length,
        download_url: non_empty(file.download_url.clone()),
        sha1,
        changelog_markdown: None,
        dependencies,
        game_versions,
        loaders,
        compatible_with_instance,
    }
}

/// Searches CurseForge API v1 for mods, resource packs, or shaders with sorting and category filtering.
#[allow(clippy::too_many_arguments)]
pub async fn search_curseforge(
    http: &HttpClient,
    api_key: &str,
    query: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    sort: CatalogSort,
    category: CatalogCategory,
    limit: u32,
    offset: u32,
) -> Result<ModSearchPage> {
    search_curseforge_with_base(
        http,
        CURSEFORGE_API_BASE,
        api_key,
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
pub async fn search_curseforge_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    query: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    sort: CatalogSort,
    category: CatalogCategory,
    limit: u32,
    offset: u32,
) -> Result<ModSearchPage> {
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }

    let mut params = vec![
        format!("gameId={MINECRAFT_GAME_ID}"),
        format!("classId={}", kind.curseforge_class_id()),
        format!("pageSize={}", limit.clamp(1, 50)),
        format!("index={offset}"),
        format!("sortField={}", sort.curseforge_sort_field()),
        "sortOrder=desc".to_string(),
    ];

    let mc_trimmed = mc_version.trim();
    if !mc_trimmed.is_empty() {
        params.push(format!("gameVersion={}", percent_encode(mc_trimmed)));
    }

    if kind.requires_loader() {
        let Some(lid) = loader_to_curseforge_type(loader) else {
            return Err(KosterError::ModNotCompatible(
                "Для поиска модов требуется загрузчик Fabric, Forge или NeoForge".to_string(),
            ));
        };
        params.push(format!("modLoaderType={lid}"));

        if let Some(cat_id) = category.curseforge_category_id() {
            params.push(format!("categoryId={cat_id}"));
        }
    } else if kind == ContentKind::Modpacks
        && let Some(lid) = loader_to_curseforge_type(loader)
    {
        params.push(format!("modLoaderType={lid}"));
    }

    let q_trimmed = query.trim();
    if !q_trimmed.is_empty() {
        params.push(format!("searchFilter={}", percent_encode(q_trimmed)));
    }

    let url = format!(
        "{}/v1/mods/search?{}",
        base_url.trim_end_matches('/'),
        params.join("&")
    );
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
    let resp: CfSearchResponse = http.get_json_with_headers(&url, &headers).await?;

    let hits = resp
        .data
        .into_iter()
        .map(|m| {
            let author = m
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default();
            let website_url = non_empty(m.links.website_url).unwrap_or_else(|| {
                format!("https://www.curseforge.com/minecraft/mc-mods/{}", m.slug)
            });
            let icon_url = extract_logo_url(m.logo.as_ref());
            let categories = m
                .categories
                .into_iter()
                .map(|c| c.name)
                .filter(|n| !n.is_empty())
                .collect();
            ModSearchHit {
                source: ModSource::CurseForge,
                kind,
                id: m.id.to_string(),
                slug: m.slug,
                title: m.name,
                description: m.summary,
                author,
                downloads: m.download_count,
                website_url,
                icon_url,
                categories,
                client_side: None,
                server_side: None,
            }
        })
        .collect();

    Ok(ModSearchPage {
        hits,
        total_hits: resp.pagination.total_count,
    })
}

/// Fetches full project metadata + HTML->Markdown description and screenshots from CurseForge.
pub async fn fetch_curseforge_project_details(
    http: &HttpClient,
    api_key: &str,
    mod_id: u64,
    kind: ContentKind,
) -> Result<ProjectDetails> {
    fetch_curseforge_project_details_with_base(http, CURSEFORGE_API_BASE, api_key, mod_id, kind)
        .await
}

pub async fn fetch_curseforge_project_details_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mod_id: u64,
    kind: ContentKind,
) -> Result<ProjectDetails> {
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }

    let base = base_url.trim_end_matches('/');
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];

    let mod_url = format!("{base}/v1/mods/{mod_id}");
    let desc_url = format!("{base}/v1/mods/{mod_id}/description");

    let (mod_res, desc_res) = tokio::join!(
        http.get_json_with_headers::<CfSingleModResponse>(&mod_url, &headers),
        http.get_json_with_headers::<CfStringDataResponse>(&desc_url, &headers),
    );

    let m = mod_res?.data;
    let body_markdown = match desc_res {
        Ok(desc) => html_to_markdown(&desc.data),
        Err(err) => {
            warn!(mod_id, error = %err, "Failed to fetch CurseForge HTML description");
            m.summary.clone()
        }
    };

    let author = m
        .authors
        .first()
        .map(|a| a.name.clone())
        .unwrap_or_default();
    let website_url = non_empty(m.links.website_url)
        .unwrap_or_else(|| format!("https://www.curseforge.com/minecraft/mc-mods/{}", m.slug));

    let gallery = m
        .screenshots
        .into_iter()
        .filter_map(|s| {
            let url = non_empty(s.url).or_else(|| non_empty(s.thumbnail_url.clone()))?;
            Some(ProjectGalleryImage {
                raw_url: Some(url.clone()),
                url: non_empty(s.thumbnail_url).unwrap_or(url),
                title: non_empty(s.title),
                description: non_empty(s.description),
            })
        })
        .collect();

    Ok(ProjectDetails {
        source: ModSource::CurseForge,
        kind,
        id: m.id.to_string(),
        slug: m.slug,
        title: m.name,
        summary: m.summary,
        body_markdown,
        author,
        downloads: m.download_count,
        followers: None,
        icon_url: extract_logo_url(m.logo.as_ref()),
        categories: m
            .categories
            .into_iter()
            .map(|c| c.name)
            .filter(|n| !n.is_empty())
            .collect(),
        license: None,
        client_side: SideSupport::Unknown,
        server_side: SideSupport::Unknown,
        links: ProjectLinks {
            website_url,
            source_url: non_empty(m.links.source_url),
            wiki_url: non_empty(m.links.wiki_url),
            issues_url: non_empty(m.links.issues_url),
            discord_url: None,
        },
        gallery,
    })
}

/// Fetches files/versions for a CurseForge project.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_curseforge_project_versions(
    http: &HttpClient,
    api_key: &str,
    mod_id: u64,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    include_all_mc_versions: bool,
) -> Result<Vec<ProjectVersionItem>> {
    fetch_curseforge_project_versions_with_base(
        http,
        CURSEFORGE_API_BASE,
        api_key,
        mod_id,
        mc_version,
        loader,
        kind,
        include_all_mc_versions,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_curseforge_project_versions_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mod_id: u64,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    include_all_mc_versions: bool,
) -> Result<Vec<ProjectVersionItem>> {
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }

    let mut query_parts = Vec::new();
    let mc_trimmed = mc_version.trim();
    if !include_all_mc_versions {
        if !mc_trimmed.is_empty() {
            query_parts.push(format!("gameVersion={}", percent_encode(mc_trimmed)));
        }
        if kind.requires_loader() {
            let Some(lid) = loader_to_curseforge_type(loader) else {
                return Err(KosterError::ModNotCompatible(
                    "Для просмотра версий модов требуется загрузчик Fabric, Forge или NeoForge"
                        .to_string(),
                ));
            };
            query_parts.push(format!("modLoaderType={lid}"));
        } else if kind == ContentKind::Modpacks
            && let Some(lid) = loader_to_curseforge_type(loader)
        {
            query_parts.push(format!("modLoaderType={lid}"));
        }
    }

    let url = if query_parts.is_empty() {
        format!("{}/v1/mods/{mod_id}/files", base_url.trim_end_matches('/'))
    } else {
        format!(
            "{}/v1/mods/{mod_id}/files?{}",
            base_url.trim_end_matches('/'),
            query_parts.join("&")
        )
    };
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
    let resp: CfFilesResponse = http.get_json_with_headers(&url, &headers).await?;

    let want_loader = cf_loader_label(loader);
    let mut items: Vec<ProjectVersionItem> = resp
        .data
        .iter()
        .map(|f| {
            let compatible = if !include_all_mc_versions {
                true
            } else {
                let (mc_vers, loaders) = split_cf_game_versions(&f.game_versions);
                let mc_ok = mc_trimmed.is_empty()
                    || mc_vers.iter().any(|v| v.eq_ignore_ascii_case(mc_trimmed));
                let loader_ok = !kind.requires_loader()
                    || want_loader.is_some_and(|want| {
                        loaders.is_empty()
                            || loaders.iter().any(|l| l.eq_ignore_ascii_case(want))
                    });
                mc_ok && loader_ok
            };
            cf_file_to_version_item(mod_id, f, compatible)
        })
        .collect();
    items.sort_by(|a, b| b.date_published.cmp(&a.date_published));
    Ok(items)
}

/// Fetches a CurseForge file's HTML changelog and converts it to Markdown.
pub async fn fetch_curseforge_file_changelog(
    http: &HttpClient,
    api_key: &str,
    mod_id: u64,
    file_id: u64,
) -> Result<String> {
    fetch_curseforge_file_changelog_with_base(http, CURSEFORGE_API_BASE, api_key, mod_id, file_id)
        .await
}

pub async fn fetch_curseforge_file_changelog_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mod_id: u64,
    file_id: u64,
) -> Result<String> {
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }

    let url = format!(
        "{}/v1/mods/{mod_id}/files/{file_id}/changelog",
        base_url.trim_end_matches('/')
    );
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
    let resp: CfStringDataResponse = http.get_json_with_headers(&url, &headers).await?;
    Ok(html_to_markdown(&resp.data))
}

/// Installs a specific CurseForge file (`mod_id`, `file_id`), replacing any previous JAR
/// of the same project and recursively installing required dependencies (`relationType == 3`).
#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_specific_file(
    http: &HttpClient,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    file_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    replace_filename: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_curseforge_specific_file_with_bases(
        http,
        CURSEFORGE_API_BASE,
        Some(MODRINTH_API_BASE),
        api_key,
        mgr,
        instance_id,
        mod_id,
        file_id,
        mod_name_hint,
        icon_url_hint,
        website_url_hint,
        replace_filename,
        mc_version,
        loader,
        kind,
        on_progress,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_specific_file_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    file_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    replace_filename: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_curseforge_specific_file_with_bases(
        http,
        base_url,
        None,
        api_key,
        mgr,
        instance_id,
        mod_id,
        file_id,
        mod_name_hint,
        icon_url_hint,
        website_url_hint,
        replace_filename,
        mc_version,
        loader,
        kind,
        on_progress,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_specific_file_with_bases(
    http: &HttpClient,
    base_url: &str,
    modrinth_fallback_base: Option<&str>,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    file_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    replace_filename: Option<&str>,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }

    let url = format!(
        "{}/v1/mods/{mod_id}/files/{file_id}",
        base_url.trim_end_matches('/')
    );
    let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
    let file = http
        .get_json_with_headers::<CfSingleFileResponse>(&url, &headers)
        .await?
        .data;

    let display_name = if !mod_name_hint.trim().is_empty() {
        mod_name_hint.trim().to_string()
    } else if !file.display_name.trim().is_empty() {
        file.display_name.trim().to_string()
    } else {
        format!("CurseForge #{mod_id}")
    };

    let file_page_url = curseforge_file_page_url(website_url_hint, mod_id, file.id);
    let sha1_hex = file
        .hashes
        .iter()
        .find(|h| h.algo == CF_HASH_ALGO_SHA1)
        .map(|h| h.value.to_ascii_lowercase());

    // Legal fallback when CurseForge author disables third-party downloadUrl:
    // 1) Exact SHA-1 lookup on official Modrinth API (`POST /v2/version_files`)
    // 2) Cross-platform slug install on Modrinth for the same (mc_version, loader, kind)
    // 3) Return ModDistributionRestricted with direct file page link
    let resolved_download_url: String = match file
        .download_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        Some(u) => u.to_string(),
        None => {
            if let Some(mr_base) = modrinth_fallback_base {
                let mut found_url: Option<String> = None;
                if let Some(sha) = sha1_hex.as_deref()
                    && let Ok(map) =
                        lookup_modrinth_files_by_sha1_with_base(http, mr_base, &[sha.to_string()])
                            .await
                    && let Some(m) = map.get(sha)
                {
                    info!(
                        mod_id,
                        file_id,
                        modrinth_project = %m.project_id,
                        "Resolved restricted CurseForge file legally via Modrinth SHA-1"
                    );
                    found_url = Some(m.download_url.clone());
                }

                if let Some(u) = found_url {
                    u
                } else {
                    if let Some(slug) = extract_cf_slug_from_url(website_url_hint)
                        && let Ok(mr_outcome) = install_modrinth_project_with_base(
                            http,
                            mr_base,
                            mgr,
                            instance_id,
                            &slug,
                            Some(&display_name),
                            icon_url_hint,
                            mc_version,
                            loader,
                            kind,
                            false,
                            on_progress,
                            cancel,
                        )
                        .await
                    {
                        info!(
                            mod_id,
                            slug = %slug,
                            "Resolved restricted CurseForge mod legally via Modrinth slug"
                        );
                        return Ok(mr_outcome);
                    }

                    return Err(KosterError::ModDistributionRestricted {
                        mod_name: display_name,
                        website_url: file_page_url,
                    });
                }
            } else {
                return Err(KosterError::ModDistributionRestricted {
                    mod_name: display_name,
                    website_url: file_page_url,
                });
            }
        }
    };

    let safe_filename = sanitize_download_filename(&file.file_name)?;
    let target_dir = mgr.game_dir(instance_id)?.join(kind.game_subdir());
    tokio::fs::create_dir_all(&target_dir).await?;
    let dest_path = target_dir.join(&safe_filename);

    let sha1 = sha1_hex.as_deref().map(ExpectedHash::sha1);
    http.download_file_cancellable(
        &resolved_download_url,
        &dest_path,
        sha1.as_ref(),
        on_progress,
        cancel,
    )
    .await?;

    // Clean up previous JAR(s) of the same CurseForge project
    let mgr_clean = mgr.clone();
    let inst_clean = instance_id.to_string();
    let pid_clean = mod_id.to_string();
    let keep_fname = safe_filename.clone();
    let replace_owned = replace_filename.map(str::to_string);

    tokio::task::spawn_blocking(move || -> Result<()> {
        let _ = remove_existing_project_files(
            &mgr_clean,
            &inst_clean,
            kind,
            ModSource::CurseForge,
            Some(&pid_clean),
            None,
            Some(&keep_fname),
        )?;
        if let Some(old_fname) = replace_owned
            && !base_filename(&old_fname).eq_ignore_ascii_case(&keep_fname)
        {
            let _ = remove_content(&mgr_clean, &inst_clean, kind, &old_fname);
        }
        Ok(())
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let meta = InstalledModMeta {
        filename: safe_filename.clone(),
        name: display_name,
        source: ModSource::CurseForge,
        project_id: Some(mod_id.to_string()),
        slug: None,
        version_id: Some(file.id.to_string()),
        version_number: Some(file.display_name.clone()),
        installed_by_optimizer: false,
        icon_url: icon_url_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        incompatible_ids: extract_cf_incompatible_ids(&file.dependencies),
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

    if kind == ContentKind::Mods {
        let mut visited = HashSet::new();
        visited.insert(mod_id);
        for dep in &file.dependencies {
            if dep.relation_type != CF_DEP_REQUIRED {
                continue;
            }
            install_cf_recursive(
                http,
                base_url,
                modrinth_fallback_base,
                api_key,
                mgr,
                instance_id,
                dep.mod_id,
                "",
                None,
                "",
                mc_version,
                loader,
                kind,
                None,
                cancel,
                1,
                &mut visited,
                &mut outcome,
            )
            .await?;
        }
    }

    Ok(outcome)
}

/// Installs a CurseForge mod (convenience wrapper targeting [`ContentKind::Mods`]).
#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_mod(
    http: &HttpClient,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    mc_version: &str,
    loader: &ModLoader,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_curseforge_content(
        http,
        api_key,
        mgr,
        instance_id,
        mod_id,
        mod_name_hint,
        icon_url_hint,
        website_url_hint,
        mc_version,
        loader,
        ContentKind::Mods,
        on_progress,
        cancel,
    )
    .await
}

/// Installs CurseForge content (mod, resource pack, or shader) and recursively resolves required dependencies.
#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_content(
    http: &HttpClient,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_curseforge_content_with_bases(
        http,
        CURSEFORGE_API_BASE,
        Some(MODRINTH_API_BASE),
        api_key,
        mgr,
        instance_id,
        mod_id,
        mod_name_hint,
        icon_url_hint,
        website_url_hint,
        mc_version,
        loader,
        kind,
        on_progress,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_content_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    install_curseforge_content_with_bases(
        http,
        base_url,
        None,
        api_key,
        mgr,
        instance_id,
        mod_id,
        mod_name_hint,
        icon_url_hint,
        website_url_hint,
        mc_version,
        loader,
        kind,
        on_progress,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_content_with_bases(
    http: &HttpClient,
    base_url: &str,
    modrinth_fallback_base: Option<&str>,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mod_id: u64,
    mod_name_hint: &str,
    icon_url_hint: Option<&str>,
    website_url_hint: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> Result<InstallModOutcome> {
    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Укажите CurseForge API-ключ в Настройках".to_string(),
        ));
    }

    let mut visited = HashSet::new();
    let mut outcome = InstallModOutcome::default();

    install_cf_recursive(
        http,
        base_url,
        modrinth_fallback_base,
        api_key,
        mgr,
        instance_id,
        mod_id,
        mod_name_hint,
        icon_url_hint,
        website_url_hint,
        mc_version,
        loader,
        kind,
        on_progress,
        cancel,
        0,
        &mut visited,
        &mut outcome,
    )
    .await?;

    Ok(outcome)
}

fn select_best_cf_file(mut files: Vec<CfFileRaw>) -> Option<CfFileRaw> {
    if files.is_empty() {
        return None;
    }

    files.sort_by(|a, b| {
        let rank = |rt: u32| match rt {
            1 => 0_u8,
            2 => 1_u8,
            _ => 2_u8,
        };
        rank(a.release_type)
            .cmp(&rank(b.release_type))
            .then_with(|| b.file_date.cmp(&a.file_date))
            .then_with(|| b.id.cmp(&a.id))
    });

    files.into_iter().next()
}

#[allow(clippy::too_many_arguments)]
fn install_cf_recursive<'a>(
    http: &'a HttpClient,
    base_url: &'a str,
    modrinth_fallback_base: Option<&'a str>,
    api_key: &'a str,
    mgr: &'a InstanceManager,
    instance_id: &'a str,
    mod_id: u64,
    mod_name_hint: &'a str,
    icon_url_hint: Option<&'a str>,
    website_url_hint: &'a str,
    mc_version: &'a str,
    loader: &'a ModLoader,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&'a LaunchCancelToken>,
    depth: usize,
    visited: &'a mut HashSet<u64>,
    outcome: &'a mut InstallModOutcome,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }
        if !visited.insert(mod_id) {
            return Ok(());
        }

        let mod_id_str = mod_id.to_string();
        let mgr_c = mgr.clone();
        let inst_c = instance_id.to_string();
        let pid_c = mod_id_str.clone();
        let already = tokio::task::spawn_blocking(move || {
            is_project_installed(
                &mgr_c,
                &inst_c,
                kind,
                ModSource::CurseForge,
                Some(&pid_c),
                None,
            )
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

        if already {
            debug!(mod_id, "CurseForge project already installed; skipping");
            outcome.skipped_already_installed.push(mod_id_str);
            return Ok(());
        }

        let mut query_parts = Vec::new();
        let mc_trimmed = mc_version.trim();
        if !mc_trimmed.is_empty() {
            query_parts.push(format!("gameVersion={}", percent_encode(mc_trimmed)));
        }
        if kind.requires_loader() {
            let Some(lid) = loader_to_curseforge_type(loader) else {
                return Err(KosterError::ModNotCompatible(
                    "Для установки модов требуется загрузчик Fabric, Forge или NeoForge".to_string(),
                ));
            };
            query_parts.push(format!("modLoaderType={lid}"));
        }

        let url = if query_parts.is_empty() {
            format!("{}/v1/mods/{mod_id}/files", base_url.trim_end_matches('/'))
        } else {
            format!(
                "{}/v1/mods/{mod_id}/files?{}",
                base_url.trim_end_matches('/'),
                query_parts.join("&")
            )
        };
        let headers = vec![("x-api-key".to_string(), api_key.trim().to_string())];
        let resp: CfFilesResponse = http.get_json_with_headers(&url, &headers).await?;

        let Some(file) = select_best_cf_file(resp.data) else {
            return Err(KosterError::ModNotCompatible(format!(
                "Нет совместимого файла CurseForge (ID {mod_id}) для MC {mc_version} ({loader})"
            )));
        };

        let display_name = if !mod_name_hint.trim().is_empty() {
            mod_name_hint.trim().to_string()
        } else if !file.display_name.trim().is_empty() {
            file.display_name.trim().to_string()
        } else {
            format!("CurseForge #{mod_id}")
        };

        let file_page_url = curseforge_file_page_url(website_url_hint, mod_id, file.id);
        let sha1_hex = file
            .hashes
            .iter()
            .find(|h| h.algo == CF_HASH_ALGO_SHA1)
            .map(|h| h.value.to_ascii_lowercase());

        let resolved_download_url: String = match file
            .download_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            Some(u) => u.to_string(),
            None => {
                if let Some(mr_base) = modrinth_fallback_base {
                    let mut found_url: Option<String> = None;
                    if let Some(sha) = sha1_hex.as_deref()
                        && let Ok(map) = lookup_modrinth_files_by_sha1_with_base(
                            http,
                            mr_base,
                            &[sha.to_string()],
                        )
                        .await
                        && let Some(m) = map.get(sha)
                    {
                        info!(
                            mod_id,
                            file_id = file.id,
                            modrinth_project = %m.project_id,
                            "Resolved restricted CurseForge file legally via Modrinth SHA-1"
                        );
                        found_url = Some(m.download_url.clone());
                    }

                    if let Some(u) = found_url {
                        u
                    } else {
                        if let Some(slug) = extract_cf_slug_from_url(website_url_hint)
                            && let Ok(mr_outcome) = install_modrinth_project_with_base(
                                http,
                                mr_base,
                                mgr,
                                instance_id,
                                &slug,
                                Some(&display_name),
                                icon_url_hint,
                                mc_version,
                                loader,
                                kind,
                                false,
                                if depth == 0 { on_progress } else { None },
                                cancel,
                            )
                            .await
                        {
                            info!(
                                mod_id,
                                slug = %slug,
                                "Resolved restricted CurseForge mod legally via Modrinth slug"
                            );
                            outcome.installed_files.extend(mr_outcome.installed_files);
                            outcome
                                .skipped_already_installed
                                .extend(mr_outcome.skipped_already_installed);
                            outcome
                                .installed_dependencies
                                .extend(mr_outcome.installed_dependencies);
                            return Ok(());
                        }

                        return Err(KosterError::ModDistributionRestricted {
                            mod_name: display_name,
                            website_url: file_page_url,
                        });
                    }
                } else {
                    return Err(KosterError::ModDistributionRestricted {
                        mod_name: display_name,
                        website_url: file_page_url,
                    });
                }
            }
        };

        let safe_filename = sanitize_download_filename(&file.file_name)?;
        let target_dir = mgr.game_dir(instance_id)?.join(kind.game_subdir());
        tokio::fs::create_dir_all(&target_dir).await?;
        let dest_path = target_dir.join(&safe_filename);
        let disabled_path = target_dir.join(format!("{safe_filename}.disabled"));

        let already_on_disk = tokio::fs::try_exists(&dest_path).await.unwrap_or(false)
            || tokio::fs::try_exists(&disabled_path).await.unwrap_or(false);

        let meta = InstalledModMeta {
            filename: safe_filename.clone(),
            name: display_name,
            source: ModSource::CurseForge,
            project_id: Some(mod_id_str),
            slug: None,
            version_id: Some(file.id.to_string()),
            version_number: Some(file.display_name.clone()),
            installed_by_optimizer: false,
            icon_url: icon_url_hint
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            incompatible_ids: extract_cf_incompatible_ids(&file.dependencies),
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
            let sha1 = sha1_hex.as_deref().map(ExpectedHash::sha1);
            http.download_file_cancellable(
                &resolved_download_url,
                &dest_path,
                sha1.as_ref(),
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

            info!(file = %safe_filename, mod_id, depth, "Installed CurseForge content");
            outcome.installed_files.push(safe_filename.clone());
            if depth > 0 {
                outcome.installed_dependencies.push(safe_filename);
            }
        }

        if kind == ContentKind::Mods && depth < MAX_DEPENDENCY_DEPTH {
            for dep in &file.dependencies {
                if dep.relation_type != CF_DEP_REQUIRED {
                    continue;
                }
                install_cf_recursive(
                    http,
                    base_url,
                    modrinth_fallback_base,
                    api_key,
                    mgr,
                    instance_id,
                    dep.mod_id,
                    "",
                    None,
                    "",
                    mc_version,
                    loader,
                    kind,
                    None,
                    cancel,
                    depth + 1,
                    visited,
                    outcome,
                )
                .await?;
            }
        }

        Ok(())
    })
}

/// Checks for updates among installed CurseForge mods/packs recorded in instance metadata.
pub async fn check_curseforge_updates(
    http: &HttpClient,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
) -> Result<Vec<ModUpdateCandidate>> {
    check_curseforge_updates_with_base(
        http,
        CURSEFORGE_API_BASE,
        api_key,
        mgr,
        instance_id,
        mc_version,
        loader,
        kind,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn check_curseforge_updates_with_base(
    http: &HttpClient,
    base_url: &str,
    api_key: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    mc_version: &str,
    loader: &ModLoader,
    kind: ContentKind,
) -> Result<Vec<ModUpdateCandidate>> {
    if api_key.trim().is_empty() {
        return Ok(Vec::new());
    }

    struct CfTrackedMod {
        filename: String,
        mod_name: String,
        mod_id: u64,
        current_ver_id: Option<String>,
        current_ver_num: Option<String>,
        local_sha: Option<String>,
    }

    let mgr_scan = mgr.clone();
    let inst_scan = instance_id.to_string();
    let cf_items: Vec<CfTrackedMod> = tokio::task::spawn_blocking(move || -> Result<_> {
        let installed = list_installed_content(&mgr_scan, &inst_scan, kind)?;
        let dir = mgr_scan.game_dir(&inst_scan)?.join(kind.game_subdir());
        let mut out = Vec::new();
        for entry in installed {
            let Some(meta) = entry.meta else {
                continue;
            };
            if meta.source != ModSource::CurseForge {
                continue;
            }
            let Some(mod_id) = meta.project_id.as_deref().and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            let local_sha =
                compute_file_hash(&dir.join(&entry.filename), HashAlgorithm::Sha1).ok();
            out.push(CfTrackedMod {
                filename: entry.filename,
                mod_name: meta.name,
                mod_id,
                current_ver_id: meta.version_id,
                current_ver_num: meta.version_number,
                local_sha,
            });
        }
        Ok(out)
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let mut updates = Vec::new();
    for item in cf_items {
        let CfTrackedMod {
            filename,
            mod_name,
            mod_id,
            current_ver_id,
            current_ver_num,
            local_sha,
        } = item;
        let Ok(versions) = fetch_curseforge_project_versions_with_base(
            http, base_url, api_key, mod_id, mc_version, loader, kind, false,
        )
        .await
        else {
            continue;
        };

        let Some(latest) = versions
            .iter()
            .find(|v| v.channel == VersionChannel::Release)
            .or_else(|| versions.first())
            .cloned()
        else {
            continue;
        };

        let same_id = current_ver_id.as_deref() == Some(latest.version_id.as_str());
        let same_sha = local_sha
            .as_deref()
            .zip(latest.sha1.as_deref())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));

        if !same_id && !same_sha {
            updates.push(ModUpdateCandidate {
                installed_filename: filename,
                mod_name,
                source: ModSource::CurseForge,
                project_id: mod_id.to_string(),
                current_version: current_ver_num,
                latest_version: latest,
            });
        }
    }

    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use sha1::{Digest, Sha1};
    use tempfile::tempdir;

    use crate::config::{MirrorConfig, ProxyConfig};
    use crate::paths::KosterPaths;

    #[tokio::test]
    async fn curseforge_handles_distribution_restricted_and_cyclic_dependencies() {
        let jar_1 = b"cf-mod-100";
        let jar_2 = b"cf-mod-200-dep";
        let sha1_1 = hex::encode(Sha1::digest(jar_1));
        let sha1_2 = hex::encode(Sha1::digest(jar_2));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let base_c = base.clone();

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

                let (ctype, body): (&str, Vec<u8>) = if path.starts_with("/v1/mods/999/files") {
                    (
                        "application/json",
                        r#"{"data":[{"id":1,"displayName":"RestrictedMod","fileName":"restricted.jar","releaseType":1,"fileDate":"2026-01-01T00:00:00Z","downloadUrl":null,"hashes":[],"dependencies":[]}]}"#.as_bytes().to_vec(),
                    )
                } else if path.starts_with("/v1/mods/100/files") {
                    let json = format!(
                        r#"{{"data":[{{"id":10,"displayName":"CF Main","fileName":"cf-main.jar","releaseType":1,"fileDate":"2026-02-01T00:00:00Z","downloadUrl":"{base_c}/dl/cf-main.jar","hashes":[{{"value":"{sha1_1}","algo":1}}],"dependencies":[{{"modId":200,"relationType":3}}]}}]}}"#
                    );
                    ("application/json", json.into_bytes())
                } else if path.starts_with("/v1/mods/200/files") {
                    let json = format!(
                        r#"{{"data":[{{"id":20,"displayName":"CF Dep","fileName":"cf-dep.jar","releaseType":1,"fileDate":"2026-02-01T00:00:00Z","downloadUrl":"{base_c}/dl/cf-dep.jar","hashes":[{{"value":"{sha1_2}","algo":1}}],"dependencies":[{{"modId":100,"relationType":3}}]}}]}}"#
                    );
                    ("application/json", json.into_bytes())
                } else if path == "/dl/cf-main.jar" {
                    ("application/octet-stream", jar_1.to_vec())
                } else if path == "/dl/cf-dep.jar" {
                    ("application/octet-stream", jar_2.to_vec())
                } else {
                    ("text/plain", b"404".to_vec())
                };

                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);
        let loader = ModLoader::Forge {
            version: "47.4.28".to_string(),
        };
        let inst = mgr.create("CfTest", "1.20.1", loader.clone(), None).unwrap();

        let restricted_err = install_curseforge_content_with_base(
            &client,
            &base,
            "test-api-key",
            &mgr,
            &inst.id,
            999,
            "RestrictedMod",
            None,
            "https://www.curseforge.com/minecraft/mc-mods/restricted-mod",
            "1.20.1",
            &loader,
            ContentKind::Mods,
            None,
            None,
        )
        .await
        .unwrap_err();

        match restricted_err {
            KosterError::ModDistributionRestricted {
                mod_name,
                website_url,
            } => {
                assert_eq!(mod_name, "RestrictedMod");
                assert_eq!(
                    website_url,
                    "https://www.curseforge.com/minecraft/mc-mods/restricted-mod/files/1"
                );
            }
            other => panic!("Expected ModDistributionRestricted, got {other:?}"),
        }

        let outcome = install_curseforge_content_with_base(
            &client,
            &base,
            "test-api-key",
            &mgr,
            &inst.id,
            100,
            "CF Main",
            Some("https://media.forgecdn.net/icon.png"),
            "https://www.curseforge.com/minecraft/mc-mods/cf-main",
            "1.20.1",
            &loader,
            ContentKind::Mods,
            None,
            None,
        )
        .await
        .unwrap();

        assert_eq!(outcome.installed_files, vec!["cf-main.jar", "cf-dep.jar"]);
        assert_eq!(outcome.installed_dependencies, vec!["cf-dep.jar"]);

        server.join().unwrap();
    }

    #[tokio::test]
    async fn curseforge_project_details_html_to_md_and_file_changelog() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        let server = std::thread::spawn(move || {
            for _ in 0..3 {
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

                let body = if path == "/v1/mods/555" {
                    r#"{
                        "data": {
                            "id": 555,
                            "slug": "create",
                            "name": "Create",
                            "summary": "Building tools and contraptions",
                            "downloadCount": 90000000,
                            "authors": [{"name": "simibubi"}],
                            "links": {"websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/create", "sourceUrl": "https://github.com/Creators-of-Create/Create"},
                            "logo": {"thumbnailUrl": "https://media.forgecdn.net/create.png"},
                            "categories": [{"name": "Technology"}],
                            "screenshots": [{"title": "Factory", "url": "https://media.forgecdn.net/s1.png"}]
                        }
                    }"#
                } else if path == "/v1/mods/555/description" {
                    r#"{"data": "<h2>Welcome to Create</h2><p>Build <strong>kinetic</strong> machines!</p>"}"#
                } else if path == "/v1/mods/555/files/777/changelog" {
                    r#"{"data": "<ul><li>Fixed <code>gears</code> crash</li></ul>"}"#
                } else {
                    r#"{"data": ""}"#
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

        let details = fetch_curseforge_project_details_with_base(
            &client,
            &base,
            "cf-key",
            555,
            ContentKind::Mods,
        )
        .await
        .unwrap();

        assert_eq!(details.title, "Create");
        assert_eq!(details.author, "simibubi");
        assert!(details.body_markdown.contains("## Welcome to Create"));
        assert!(details.body_markdown.contains("Build **kinetic** machines!"));
        assert_eq!(details.gallery.len(), 1);

        let changelog = fetch_curseforge_file_changelog_with_base(&client, &base, "cf-key", 555, 777)
            .await
            .unwrap();
        assert!(changelog.contains("- Fixed `gears` crash"));

        server.join().unwrap();
    }

    #[test]
    fn curseforge_files_list_url_and_archived_file_status() {
        assert_eq!(
            curseforge_files_list_url(
                "https://www.curseforge.com/minecraft/mc-mods/book-of-dragons/",
                991122
            ),
            "https://www.curseforge.com/minecraft/mc-mods/book-of-dragons/files/all"
        );
        assert_eq!(
            curseforge_files_list_url(
                "https://www.curseforge.com/minecraft/mc-mods/book-of-dragons/files/7870334",
                991122
            ),
            "https://www.curseforge.com/minecraft/mc-mods/book-of-dragons/files/all"
        );
        assert_eq!(
            curseforge_files_list_url("", 991122),
            "https://www.curseforge.com/projects/991122/files/all"
        );

        let archived: CfFileRaw = serde_json::from_str(
            r#"{
                "id": 7870334,
                "modId": 991122,
                "displayName": "BookOfDragons-1.20.1-1.0.jar",
                "fileName": "BookOfDragons-1.20.1-1.0.jar",
                "isAvailable": false,
                "fileStatus": 8
            }"#,
        )
        .unwrap();
        assert!(!archived.is_available);
        assert_eq!(archived.file_status, 8);

        let info_archived = CfFileInfo {
            id: archived.id,
            mod_id: archived.mod_id,
            display_name: archived.display_name,
            file_name: archived.file_name,
            download_url: None,
            sha1: None,
            file_length: None,
            is_available: archived.is_available,
            file_status: archived.file_status,
        };
        assert!(info_archived.is_archived());

        let normal: CfFileRaw = serde_json::from_str(
            r#"{"id": 1, "modId": 2, "fileName": "normal.jar"}"#,
        )
        .unwrap();
        assert!(normal.is_available);
        assert_eq!(normal.file_status, 4);
    }
}
