// Strongly-typed TypeScript DTOs mirroring koster-core & koster-tauri serde representations.

export type ProxyConfig =
  | { mode: "none" }
  | { mode: "system" }
  | { mode: "custom"; url: string };

export interface MirrorConfig {
  mojang_meta: string | null;
  mojang_assets: string | null;
  mojang_libraries: string | null;
  modrinth_api: string | null;
  modrinth_cdn: string | null;
  curseforge_api: string | null;
  adoptium_api: string | null;
}

export interface BackgroundConfig {
  preset: "campfire-night" | "dark-minimal" | "custom" | string;
  custom_file: string | null;
  dim_percent: number;
  blur_px: number;
  show_embers: boolean;
}

export interface AppConfig {
  default_memory_mb: number;
  max_concurrent_downloads: number;
  proxy: ProxyConfig;
  mirrors: MirrorConfig;
  curseforge_api_key: string | null;
  microsoft_client_id: string | null;
  last_selected_instance: string | null;
  active_account_id: string | null;
  auto_optimize_new_instances: boolean;
  auto_translate_ru: boolean;
  background: BackgroundConfig;
}

export type ModLoader =
  | { type: "vanilla" }
  | { type: "fabric"; version: string }
  | { type: "forge"; version: string }
  | { type: "neo_forge"; version: string };

export type LoaderKind = ModLoader["type"];

export interface InstanceConfig {
  id: string;
  name: string;
  mc_version: string;
  loader: ModLoader;
  memory_mb: number | null;
  java_path: string | null;
  jvm_args: string[];
  prefer_discrete_gpu: boolean;
  icon_file: string | null;
  background_file: string | null;
  created_at_unix: number;
  last_played_unix: number | null;
}

export interface InstanceSummary {
  config: InstanceConfig;
  mods_count: number;
  resourcepacks_count: number;
  shaders_count: number;
  worlds_count: number;
  is_optimized: boolean;
  has_icon: boolean;
  has_background: boolean;
}

export type SkinModel = "classic" | "slim";

export type AccountKind =
  | { type: "offline" }
  | { type: "ely_by"; access_token: string | null; client_token: string }
  | {
      type: "microsoft";
      msa_refresh_token: string;
      mc_access_token: string;
      expires_at_unix: number;
      official_skin_url: string | null;
    };

export interface MicrosoftDeviceCode {
  user_code: string;
  verification_uri: string;
  device_code: string;
  expires_in: number;
  interval: number;
  message: string;
}

export interface Account {
  id: string;
  username: string;
  mc_uuid: string;
  kind: AccountKind;
  skin_file: string | null;
  skin_model: SkinModel;
}

export interface LibrarySkinEntry {
  filename: string;
  display_name: string;
  width: number;
  height: number;
  size_bytes: number;
}

export interface AccountSkinInfo {
  account_id: string;
  source: "local" | "ely_by" | "microsoft" | "default" | string;
  koster_path: string | null;
  model: SkinModel;
  active_library_filename?: string | null;
  remote_koster_path?: string | null;
  remote_model?: SkinModel | null;
  remote_source?: "ely_by" | "microsoft" | string | null;
}

export interface ElyBySkinLookup {
  nickname: string;
  koster_path: string;
  model: SkinModel;
  width: number;
  height: number;
}

export interface GpuInfo {
  name: string;
  vendor: string;
  kind: string;
  vram_mb: number | null;
}

export interface HardwareProfile {
  cpu_brand: string;
  physical_cores: number;
  logical_cores: number;
  total_ram_mb: number;
  available_ram_mb: number;
  gpus: GpuInfo[];
  primary_gpu: GpuInfo | null;
  has_hybrid_graphics: boolean;
  os: string;
}

export interface SaveConfigResult {
  config: AppConfig;
  has_curseforge_key: boolean;
  has_microsoft_client_id: boolean;
}

export interface BootstrapState {
  config: AppConfig;
  instances: InstanceSummary[];
  accounts: Account[];
  has_curseforge_key: boolean;
  has_microsoft_client_id: boolean;
  hardware: HardwareProfile | null;
  active_launch_instance_id: string | null;
  platform_os: string;
}

export interface McVersionsResponse {
  releases: string[];
  all_versions: string[];
}

export type ContentKind = "mods" | "modpacks" | "resource_packs" | "shaders";
export type ModSource = "modrinth" | "curse_forge" | "local";
export type SideSupport = "required" | "optional" | "unsupported" | "unknown";
export type CatalogSort = "downloads" | "relevance" | "updated" | "newest";
export type CatalogCategory =
  | "all"
  | "optimization"
  | "technology"
  | "magic"
  | "adventure"
  | "decoration"
  | "storage"
  | "utility"
  | "worldgen"
  | "equipment"
  | "mobs";
export type VersionChannel = "release" | "beta" | "alpha";
export type DependencyKind = "required" | "optional" | "incompatible" | "embedded";
export type ConflictSeverity = "error" | "warning";

export interface ModConflict {
  mod_a_name: string;
  mod_a_filename: string;
  mod_b_name: string;
  mod_b_filename: string | null;
  severity: ConflictSeverity;
  reason: string;
}

export interface InstalledModMeta {
  filename: string;
  name: string;
  source: ModSource;
  project_id: string | null;
  slug: string | null;
  version_id: string | null;
  version_number: string | null;
  installed_by_optimizer: boolean;
  icon_url: string | null;
  incompatible_ids: string[];
}

export interface InstalledModEntry {
  filename: string;
  enabled: boolean;
  file_size_bytes: number;
  meta: InstalledModMeta | null;
}

export interface InstanceContentResponse {
  entries: InstalledModEntry[];
  conflicts: ModConflict[];
  cached_icon_hashes: Record<string, string>;
}

export interface InstallModOutcome {
  installed_files: string[];
  skipped_already_installed: string[];
  installed_dependencies: string[];
}

export interface ModSearchHit {
  source: ModSource;
  kind: ContentKind;
  id: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  downloads: number;
  website_url: string;
  icon_url: string | null;
  categories: string[];
  client_side: SideSupport | null;
  server_side: SideSupport | null;
}

export interface ModSearchPage {
  hits: ModSearchHit[];
  total_hits: number;
}

export interface ModDependencyInfo {
  kind: DependencyKind;
  project_id: string;
  version_id: string | null;
  resolved_title: string | null;
}

export interface ProjectGalleryImage {
  url: string;
  raw_url: string | null;
  title: string | null;
  description: string | null;
}

export interface ProjectLinks {
  website_url: string;
  source_url: string | null;
  wiki_url: string | null;
  issues_url: string | null;
  discord_url: string | null;
}

export interface ProjectDetails {
  source: ModSource;
  kind: ContentKind;
  id: string;
  slug: string;
  title: string;
  summary: string;
  body_markdown: string;
  author: string;
  downloads: number;
  followers: number | null;
  icon_url: string | null;
  categories: string[];
  license: string | null;
  client_side: SideSupport;
  server_side: SideSupport;
  links: ProjectLinks;
  gallery: ProjectGalleryImage[];
}

export interface ProjectVersionItem {
  source: ModSource;
  project_id: string;
  version_id: string;
  name: string;
  version_number: string;
  channel: VersionChannel;
  date_published: string;
  downloads: number;
  file_name: string;
  file_size_bytes: number | null;
  download_url: string | null;
  sha1: string | null;
  changelog_markdown: string | null;
  dependencies: ModDependencyInfo[];
  game_versions: string[];
  loaders: string[];
  compatible_with_instance: boolean;
}

export interface ModUpdateCandidate {
  installed_filename: string;
  mod_name: string;
  source: ModSource;
  project_id: string;
  current_version: string | null;
  latest_version: ProjectVersionItem;
}

export interface OptimizationPlan {
  tier: "low" | "medium" | "high" | "ultra";
  recommended_ram_mb: number;
  recommended_jvm_args: string[];
  prefer_discrete_gpu: boolean;
  graphics_options: [string, string][];
  summary_notes: string[];
}

export interface OptimizationBackup {
  previous_memory_mb: number | null;
  previous_jvm_args: string[];
  previous_prefer_discrete_gpu: boolean;
  had_options_txt: boolean;
  generated_options_sha256: string | null;
  installed_mod_files: string[];
  applied_tier: string | null;
  applied_ram_mb: number | null;
  applied_gc: string | null;
  applied_render_distance: string | null;
  applied_mc_version: string | null;
  applied_loader: string | null;
  installed_mod_names: string[];
  already_present_mods: string[];
  skipped_conflicts: string[];
  skipped_incompatible: string[];
}

export interface OptimizationModSpec {
  slug: string;
  fallback_slug: string | null;
  is_renderer: boolean;
  reason: string;
}

export interface OptimizationModsReport {
  installed: string[];
  skipped_incompatible: string[];
  skipped_conflict: string[];
  already_present: string[];
  installed_filenames: string[];
}

export interface OptimizationPreviewResponse {
  hardware: HardwareProfile;
  plan: OptimizationPlan;
  recommended_mods: OptimizationModSpec[];
  backup: OptimizationBackup | null;
  is_up_to_date: boolean;
}

export interface OptimizationApplyResponse {
  instance: InstanceSummary;
  plan: OptimizationPlan;
  mods_report: OptimizationModsReport | null;
  backup: OptimizationBackup | null;
}

export interface InstanceWorldEntry {
  folder_name: string;
  path: string;
  size_bytes: number;
  modified_unix: number | null;
  icon_path: string | null;
}

export type ExternalLauncherKind =
  | "t_launcher"
  | "official_minecraft"
  | "prism_launcher"
  | "multi_mc"
  | "modrinth_app"
  | "custom";

export interface ExternalProfile {
  launcher: ExternalLauncherKind;
  name: string;
  game_dir: string;
  mc_version_hint: string | null;
  loader_hint: ModLoader | null;
  worlds_count: number;
  mods_count: number;
  resourcepacks_count: number;
  shaderpacks_count: number;
  has_options_txt: boolean;
  has_servers_dat: boolean;
}

export interface ExternalWorld {
  launcher: ExternalLauncherKind;
  profile_name: string;
  folder_name: string;
  path: string;
  size_bytes: number;
  modified_unix: number | null;
  icon_path: string | null;
}

export interface ExternalDiscovery {
  profiles: ExternalProfile[];
  worlds: ExternalWorld[];
}

export interface ImportOptions {
  copy_saves: boolean;
  copy_mods: boolean;
  copy_config: boolean;
  copy_resourcepacks: boolean;
  copy_shaderpacks: boolean;
  copy_options: boolean;
  copy_servers: boolean;
}

export type ModpackFormat = "modrinth_mrpack" | "curse_forge_zip";

export interface ModpackPreview {
  format: ModpackFormat;
  name: string;
  version_id: string;
  summary: string | null;
  mc_version: string;
  loader: ModLoader;
  file_count: number;
}

export interface ManualDownloadItem {
  mod_name: string;
  file_name: string;
  target_subdir: string;
  expected_sha1: string | null;
  website_url: string;
  source_project_id: string | null;
  source_file_id: string | null;
}

export interface ManualPickupResult {
  picked_up: ManualDownloadItem[];
  remaining: ManualDownloadItem[];
}

export interface ModpackInstallOutcome {
  instance: InstanceConfig;
  downloaded_files: number;
  modrinth_fallback_files: number;
  extracted_overrides: number;
  pending_manual: ManualDownloadItem[];
}

export type ModpackInstallEvent =
  | { type: "stage"; data: { label: string; current: number; total: number } }
  | { type: "finished"; data: ModpackInstallOutcome }
  | { type: "cancelled" }
  | { type: "failed"; data: string };

export type LaunchEvent =
  | { type: "stage"; label: string; current: number; total: number }
  | { type: "game_started"; pid: number }
  | { type: "log_line"; is_stderr: boolean; line: string }
  | { type: "game_exited"; exit_code: number | null }
  | { type: "failed"; error: string };

export interface LaunchEventEnvelope {
  instance_id: string;
  instance_name: string;
  event: LaunchEvent;
}

export type ModInstallEventPayload =
  | {
      type: "progress";
      key: string;
      title: string;
      downloaded_bytes: number;
      total_bytes: number | null;
    }
  | {
      type: "completed";
      key: string;
      title: string;
      outcome: InstallModOutcome;
    }
  | { type: "cancelled"; key: string; title: string }
  | {
      type: "distribution_restricted";
      key: string;
      mod_name: string;
      website_url: string;
    }
  | { type: "failed"; key: string; title: string; error: string };

export type ElyByLoginResponse =
  | { status: "success"; account: Account }
  | { status: "two_factor_required" };

// ---- P2P Multiplayer with Friends ----

export interface SharedModSpec {
  filename: string;
  title: string;
  sha1: string;
  file_size: number;
  source: ModSource | null;
  project_id: string | null;
  version_id: string | null;
}

export interface RoomManifest {
  host_name: string;
  room_name: string;
  mc_version: string;
  loader: ModLoader;
  lan_port_ready: boolean;
  mods: SharedModSpec[];
}

export interface ConnectedPeerInfo {
  peer_id: string;
  player_name: string;
  connected_at_unix: number;
  active_streams: number;
  bytes_tx: number;
  bytes_rx: number;
}

export interface HostStatusSnapshot {
  running: boolean;
  room_key: string;
  instance_id: string;
  room_name: string;
  mc_version: string;
  loader: ModLoader;
  lan_port: number | null;
  lan_port_auto_detected: boolean;
  mods_count: number;
  peers: ConnectedPeerInfo[];
  total_bytes_tx: number;
  total_bytes_rx: number;
}

export interface ClientStatusSnapshot {
  connected: boolean;
  local_bind_addr: string;
  local_port: number;
  rtt_ms: number | null;
  manifest: RoomManifest;
  active_streams: number;
  total_bytes_tx: number;
  total_bytes_rx: number;
}

export interface ModSyncReport {
  mc_version_matches: boolean;
  loader_matches: boolean;
  matched_count: number;
  missing_installable: SharedModSpec[];
  missing_manual: SharedModSpec[];
  extra_client_mods: string[];
}

export interface P2pLanDetectedEvent {
  port: number;
}

export interface P2pUiState {
  host: HostStatusSnapshot | null;
  client: ClientStatusSnapshot | null;
  detected_lan_port: number | null;
}

export interface P2pSyncProgressEvent {
  current: number;
  total: number;
  mod_name: string;
}

export interface P2pModSyncInstallResult {
  installed: string[];
  skipped: string[];
  failed: string[];
  restricted: ManualDownloadItem[];
}

// ---- Native Self-Updater & Restricted Modpack Pickup ----

export interface AppUpdateInfo {
  current_version: string;
  update_available: boolean;
  latest_version: string | null;
  notes: string | null;
  published_at: string | null;
  in_place_supported: boolean;
  release_page_url: string;
}

export interface AppUpdateProgressEvent {
  downloaded_bytes: number;
  total_bytes: number | null;
  phase: "downloading" | "installing" | string;
}

export interface ModpackRestrictedEvent {
  title: string;
  website_url: string;
  hint_name: string;
  icon_url: string | null;
}

export type TopTab = "instances" | "catalog" | "friends" | "console" | "settings";
export type DrawerTab = "content" | "worlds" | "optimization" | "settings";

export interface ActiveModInstall {
  key: string;
  title: string;
  downloadedBytes: number;
  totalBytes: number | null;
  startedAt: number;
}

export interface ActiveModpackInstall {
  title: string;
  stage: string;
  current: number;
  total: number;
}

export interface LogLineEntry {
  id: number;
  isStderr: boolean;
  line: string;
}

export interface ToastMessage {
  id: number;
  tone: "info" | "success" | "error";
  text: string;
}

// Helper formatters
export function loaderLabel(loader: ModLoader): string {
  switch (loader.type) {
    case "vanilla":
      return "Vanilla";
    case "fabric":
      return loader.version ? `Fabric ${loader.version}` : "Fabric";
    case "forge":
      return loader.version ? `Forge ${loader.version}` : "Forge";
    case "neo_forge":
      return loader.version ? `NeoForge ${loader.version}` : "NeoForge";
  }
}

export function loaderShortName(loader: ModLoader): string {
  switch (loader.type) {
    case "vanilla":
      return "Vanilla";
    case "fabric":
      return "Fabric";
    case "forge":
      return "Forge";
    case "neo_forge":
      return "NeoForge";
  }
}

export function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} ГБ`;
  }
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} МБ`;
  }
  if (bytes >= 1024) {
    return `${Math.round(bytes / 1024)} КБ`;
  }
  return `${bytes} Б`;
}

export function formatDownloads(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

export function formatModsCount(n: number): string {
  const m100 = n % 100;
  const m10 = n % 10;
  if (m100 >= 11 && m100 <= 14) return `${n} модов`;
  if (m10 === 1) return `${n} мод`;
  if (m10 >= 2 && m10 <= 4) return `${n} мода`;
  return `${n} модов`;
}

export function formatUnixDate(secs: number | null): string {
  if (!secs) return "";
  const d = new Date(secs * 1000);
  const dd = String(d.getDate()).padStart(2, "0");
  const mm = String(d.getMonth() + 1).padStart(2, "0");
  const yyyy = d.getFullYear();
  return `${dd}.${mm}.${yyyy}`;
}
