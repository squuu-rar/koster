import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  Account,
  AccountSkinInfo,
  AppConfig,
  AppUpdateInfo,
  BackgroundConfig,
  BootstrapState,
  CatalogCategory,
  CatalogSort,
  ClientStatusSnapshot,
  ContentKind,
  ElyByLoginResponse,
  ElyBySkinLookup,
  ExternalDiscovery,
  ExternalProfile,
  HardwareProfile,
  HostStatusSnapshot,
  ImportOptions,
  InstallModOutcome,
  InstalledModEntry,
  InstanceContentResponse,
  InstanceSummary,
  InstanceWorldEntry,
  LibrarySkinEntry,
  ManualDownloadItem,
  ManualPickupResult,
  McVersionsResponse,
  MicrosoftDeviceCode,
  ModConflict,
  ModLoader,
  ModSearchHit,
  ModSearchPage,
  ModSource,
  ModSyncReport,
  ModUpdateCandidate,
  ModpackPreview,
  OptimizationApplyResponse,
  OptimizationPreviewResponse,
  P2pModSyncInstallResult,
  P2pUiState,
  ProjectDetails,
  ProjectVersionItem,
  SaveConfigResult,
  SharedModSpec,
  SkinModel,
} from "./types";

/**
 * Builds a cross-platform URL targeting the allowlisted `koster://` custom protocol.
 * Appending `?v=<rev>` forces WebView image reload when icons/backgrounds are replaced.
 */
export function kosterUrl(route: string, rev?: number): string {
  const clean = route.replace(/^\/+/, "");
  const base = convertFileSrc(clean, "koster");
  return rev !== undefined ? `${base}?v=${rev}` : base;
}

export async function openExternalUrl(url: string): Promise<void> {
  await openUrl(url);
}

export async function pickImageFile(title: string, allowSvg: boolean): Promise<string | null> {
  const exts = allowSvg
    ? ["png", "jpg", "jpeg", "webp", "gif", "svg"]
    : ["png", "jpg", "jpeg", "webp", "gif", "avif"];
  const picked = await openDialog({
    title,
    multiple: false,
    directory: false,
    filters: [{ name: "Изображения", extensions: exts }],
  });
  return typeof picked === "string" ? picked : null;
}

export async function pickSkinPngFile(title = "Выберите файл скина Minecraft (.png)"): Promise<string | null> {
  const picked = await openDialog({
    title,
    multiple: false,
    directory: false,
    filters: [{ name: "Скин Minecraft (PNG)", extensions: ["png"] }],
  });
  return typeof picked === "string" ? picked : null;
}

export async function pickArchiveFile(title: string, extensions: string[]): Promise<string | null> {
  const picked = await openDialog({
    title,
    multiple: false,
    directory: false,
    filters: [{ name: "Архивы Minecraft", extensions }],
  });
  return typeof picked === "string" ? picked : null;
}

export async function pickDirectory(title: string): Promise<string | null> {
  const picked = await openDialog({
    title,
    multiple: false,
    directory: true,
  });
  return typeof picked === "string" ? picked : null;
}

// ---- Bootstrap, Config & Backgrounds ----

export const api = {
  getBootstrapState: () => invoke<BootstrapState>("get_bootstrap_state"),
  detectHardware: () => invoke<HardwareProfile>("detect_hardware_cmd"),
  saveConfig: (config: AppConfig) => invoke<SaveConfigResult>("save_config_cmd", { config }),
  updateBackgroundSettings: (background: BackgroundConfig) =>
    invoke<AppConfig>("update_background_settings_cmd", { background }),
  setGlobalBackground: (path: string) =>
    invoke<AppConfig>("set_global_background_cmd", { path }),
  clearGlobalBackground: () => invoke<AppConfig>("clear_global_background_cmd"),

  // ---- Instances ----
  listInstances: () => invoke<InstanceSummary[]>("list_instances_summary"),
  createInstance: (input: {
    name: string;
    mc_version: string;
    loader: ModLoader;
    memory_mb: number | null;
  }) => invoke<InstanceSummary>("create_instance_cmd", { input }),
  updateInstance: (input: {
    id: string;
    name: string;
    mc_version: string;
    loader: ModLoader;
    memory_mb: number | null;
    java_path: string | null;
    jvm_args: string[];
    prefer_discrete_gpu: boolean;
  }) => invoke<InstanceSummary>("update_instance_cmd", { input }),
  duplicateInstance: (id: string, newName: string) =>
    invoke<InstanceSummary>("duplicate_instance_cmd", { id, newName }),
  deleteInstance: (id: string) => invoke<void>("delete_instance_cmd", { id }),
  switchToFabric: (id: string) =>
    invoke<InstanceSummary>("switch_instance_to_fabric_cmd", { id }),
  selectInstance: (id: string) => invoke<void>("select_instance_cmd", { id }),
  setInstanceIcon: (id: string, path: string) =>
    invoke<InstanceSummary>("set_instance_icon_cmd", { id, path }),
  clearInstanceIcon: (id: string) =>
    invoke<InstanceSummary>("clear_instance_icon_cmd", { id }),
  autoFetchInstanceIcon: (id: string) =>
    invoke<InstanceSummary>("auto_fetch_instance_icon_cmd", { id }),
  setInstanceBackground: (id: string, path: string) =>
    invoke<InstanceSummary>("set_instance_background_cmd", { id, path }),
  clearInstanceBackground: (id: string) =>
    invoke<InstanceSummary>("clear_instance_background_cmd", { id }),
  openInstanceFolder: (id: string, subdir?: string | null) =>
    invoke<void>("open_instance_folder_cmd", { id, subdir: subdir ?? null }),
  openWorldFolder: (id: string, folderName: string) =>
    invoke<void>("open_world_folder_cmd", { id, folderName }),
  fetchMcVersions: () => invoke<McVersionsResponse>("fetch_mc_versions_cmd"),
  fetchLoaderVersions: (loader: string, mcVersion: string) =>
    invoke<string[]>("fetch_loader_versions_cmd", { loader, mcVersion }),
  launchInstance: (id: string) => invoke<void>("launch_instance_cmd", { id }),
  stopLaunch: () => invoke<void>("stop_launch_cmd"),
  getOptimizationPreview: (id: string) =>
    invoke<OptimizationPreviewResponse>("get_optimization_preview_cmd", { id }),
  optimizeInstance: (id: string) =>
    invoke<OptimizationApplyResponse>("optimize_instance_cmd", { id }),
  revertOptimization: (id: string) =>
    invoke<InstanceSummary>("revert_optimization_cmd", { id }),

  // ---- Instance Content, Conflicts, Updates & Worlds ----
  listInstanceContent: (id: string, kind: ContentKind) =>
    invoke<InstanceContentResponse>("list_instance_content_cmd", { id, kind }),
  indexUntrackedContent: (instanceId: string, kind: ContentKind) =>
    invoke<number>("index_untracked_content_cmd", { instanceId, kind }),
  checkCandidateConflicts: (
    instanceId: string,
    projectId: string,
    slug: string,
    title: string,
    incompatibleIds: string[]
  ) =>
    invoke<ModConflict[]>("check_candidate_conflicts_cmd", {
      instanceId,
      projectId,
      slug,
      title,
      incompatibleIds,
    }),
  toggleContent: (id: string, kind: ContentKind, filename: string) =>
    invoke<InstalledModEntry>("toggle_content_cmd", { id, kind, filename }),
  removeContent: (id: string, kind: ContentKind, filename: string) =>
    invoke<void>("remove_content_cmd", { id, kind, filename }),
  installSkinsPreset: (id: string) =>
    invoke<InstallModOutcome>("install_skins_preset_cmd", { id }),
  checkContentUpdates: (id: string, kind: ContentKind) =>
    invoke<ModUpdateCandidate[]>("check_content_updates_cmd", { id, kind }),
  applyContentUpdate: (
    instanceId: string,
    candidate: ModUpdateCandidate,
    slug: string,
    iconUrl: string | null,
    kind: ContentKind
  ) =>
    invoke<InstallModOutcome>("apply_content_update_cmd", {
      instanceId,
      candidate,
      slug,
      iconUrl,
      kind,
    }),
  listInstanceWorlds: (id: string) =>
    invoke<InstanceWorldEntry[]>("list_instance_worlds_cmd", { id }),
  deleteInstanceWorld: (id: string, folderName: string) =>
    invoke<void>("delete_instance_world_cmd", { id, folderName }),
  importWorldZip: (id: string, path: string) =>
    invoke<string>("import_world_zip_cmd", { id, path }),
  importWorldFolder: (id: string, path: string) =>
    invoke<string>("import_world_folder_cmd", { id, path }),

  // ---- Catalog, Details, Cache, Translation, Modpacks ----
  searchCatalog: (input: {
    query: string;
    mc_version: string;
    loader: ModLoader;
    kind: ContentKind;
    source: string;
    sort: CatalogSort;
    category: CatalogCategory;
    limit: number;
    offset: number;
  }) => invoke<ModSearchPage>("search_catalog_cmd", { input }),
  fetchProjectDetails: (
    source: ModSource,
    projectId: string,
    authorHint: string | null,
    kind: ContentKind
  ) =>
    invoke<ProjectDetails>("fetch_project_details_cmd", {
      source,
      projectId,
      authorHint,
      kind,
    }),
  fetchProjectVersions: (
    source: ModSource,
    projectId: string,
    mcVersion: string,
    loader: ModLoader,
    kind: ContentKind,
    includeAllMcVersions: boolean
  ) =>
    invoke<ProjectVersionItem[]>("fetch_project_versions_cmd", {
      source,
      projectId,
      mcVersion,
      loader,
      kind,
      includeAllMcVersions,
    }),
  fetchCfChangelog: (modId: number, fileId: number) =>
    invoke<string>("fetch_cf_changelog_cmd", { modId, fileId }),
  prefetchImages: (urls: string[], gallery?: boolean) =>
    invoke<Record<string, string>>("prefetch_images_cmd", {
      urls,
      gallery: gallery ?? false,
    }),
  translateSummaries: (items: { key: string; text: string }[]) =>
    invoke<Record<string, string>>("translate_summaries_cmd", { items }),
  translateMarkdown: (markdown: string) =>
    invoke<string>("translate_markdown_cmd", { markdown }),
  installCatalogItem: (instanceId: string, hit: ModSearchHit) =>
    invoke<string>("install_catalog_item_cmd", {
      input: { instance_id: instanceId, hit },
    }),
  installSpecificVersion: (input: {
    instance_id: string;
    version: ProjectVersionItem;
    title: string;
    slug: string;
    icon_url: string | null;
    website_url: string;
    replace_filename: string | null;
    kind: ContentKind;
  }) => invoke<string>("install_specific_version_cmd", { input }),
  cancelModInstall: (key: string) => invoke<void>("cancel_mod_install_cmd", { key }),
  inspectLocalModpack: (path: string) =>
    invoke<ModpackPreview>("inspect_local_modpack_cmd", { path }),
  installCatalogModpack: (input: {
    source: ModSource;
    project_id: string;
    specific_version_id: string | null;
    title: string;
    icon_url: string | null;
    website_url: string;
    mc_version_filter: string;
    loader_filter: ModLoader;
    custom_name: string | null;
  }) => invoke<void>("install_catalog_modpack_cmd", { input }),
  installLocalModpack: (
    path: string,
    customName: string | null,
    iconUrl?: string | null
  ) =>
    invoke<void>("install_local_modpack_cmd", {
      path,
      customName,
      iconUrl: iconUrl ?? null,
    }),
  cancelModpackInstall: () => invoke<void>("cancel_modpack_install_cmd"),
  pickupManualDownloads: (
    instanceId: string,
    pending: ManualDownloadItem[],
    extraDir?: string | null
  ) =>
    invoke<ManualPickupResult>("pickup_manual_downloads_cmd", {
      instanceId,
      pending,
      extraDir: extraDir ?? null,
    }),
  findDownloadedModpack: (hintName: string) =>
    invoke<string | null>("find_downloaded_modpack_cmd", { hintName }),

  // ---- Native App Self-Updater ----
  checkAppUpdate: () => invoke<AppUpdateInfo>("check_app_update_cmd"),
  installAppUpdate: () => invoke<void>("install_app_update_cmd"),

  // ---- Accounts & Skins ----
  listAccounts: () => invoke<Account[]>("list_accounts_cmd"),
  addOfflineAccount: (username: string) =>
    invoke<Account>("add_offline_account_cmd", { username }),
  loginElyBy: (username: string, password: string, totp: string | null) =>
    invoke<ElyByLoginResponse>("login_elyby_cmd", { username, password, totp }),
  startMicrosoftLogin: () => invoke<MicrosoftDeviceCode>("start_microsoft_login_cmd"),
  completeMicrosoftLogin: (deviceCode: string, interval: number, expiresIn: number) =>
    invoke<Account>("complete_microsoft_login_cmd", {
      deviceCode,
      interval,
      expiresIn,
    }),
  cancelMicrosoftLogin: () => invoke<void>("cancel_microsoft_login_cmd"),
  selectActiveAccount: (id: string) =>
    invoke<AppConfig>("select_active_account_cmd", { id }),
  deleteAccount: (id: string) => invoke<AppConfig>("delete_account_cmd", { id }),
  fetchElyBySkinUrl: (username: string) =>
    invoke<string | null>("fetch_elyby_skin_url_cmd", { username }),
  resolveAccountSkin: (accountId: string, forceRefresh = false) =>
    invoke<AccountSkinInfo>("resolve_account_skin_cmd", { accountId, forceRefresh }),
  listSkinLibrary: () => invoke<LibrarySkinEntry[]>("list_skin_library_cmd"),
  uploadAccountSkin: (accountId: string, path: string, model: SkinModel) =>
    invoke<Account>("upload_account_skin_cmd", { accountId, path, model }),
  selectLibrarySkin: (accountId: string, filename: string, model: SkinModel) =>
    invoke<Account>("select_library_skin_cmd", { accountId, filename, model }),
  setAccountSkinModel: (accountId: string, model: SkinModel) =>
    invoke<Account>("set_account_skin_model_cmd", { accountId, model }),
  clearAccountSkin: (accountId: string) =>
    invoke<Account>("clear_account_skin_cmd", { accountId }),
  deleteLibrarySkin: (filename: string) =>
    invoke<void>("delete_library_skin_cmd", { filename }),
  lookupElyBySkin: (nickname: string) =>
    invoke<ElyBySkinLookup>("lookup_elyby_skin_cmd", { nickname }),
  importElyBySkin: (accountId: string, nickname: string, applyToAccount: boolean) =>
    invoke<LibrarySkinEntry>("import_elyby_skin_cmd", {
      accountId,
      nickname,
      applyToAccount,
    }),
  saveAccountRemoteSkinToLibrary: (accountId: string) =>
    invoke<LibrarySkinEntry>("save_account_remote_skin_to_library_cmd", { accountId }),
  pickupDownloadedSkin: (accountId: string, model: SkinModel) =>
    invoke<Account>("pickup_downloaded_skin_cmd", { accountId, model }),
  checkInstanceHasCsl: (instanceId: string) =>
    invoke<boolean>("check_instance_has_csl_cmd", { instanceId }),
  checkInstanceHas3dSkins: (instanceId: string) =>
    invoke<boolean>("check_instance_has_3d_skins_cmd", { instanceId }),
  install3dSkinsMod: (instanceId: string) =>
    invoke<InstallModOutcome>("install_3d_skins_mod_cmd", { instanceId }),

  // ---- External Launcher Importer ----
  discoverExternalLaunchers: () =>
    invoke<ExternalDiscovery>("discover_external_launchers_cmd"),
  inspectCustomFolder: (path: string) =>
    invoke<ExternalProfile>("inspect_custom_folder_cmd", { path }),
  importExternalProfile: (input: {
    profile: ExternalProfile;
    new_name: string;
    mc_version: string;
    loader: ModLoader;
    options: ImportOptions;
  }) => invoke<InstanceSummary>("import_external_profile_cmd", { input }),

  // ---- P2P Multiplayer with Friends ----
  p2pGetState: () => invoke<P2pUiState>("p2p_get_state_cmd"),
  p2pStartHost: (instanceId: string, manualPort?: number | null) =>
    invoke<HostStatusSnapshot>("p2p_start_host_cmd", {
      instanceId,
      manualPort: manualPort ?? null,
    }),
  p2pSetHostLanPort: (port: number | null) =>
    invoke<HostStatusSnapshot>("p2p_set_host_lan_port_cmd", { port }),
  p2pStopHost: () => invoke<void>("p2p_stop_host_cmd"),
  p2pConnectClient: (roomKey: string) =>
    invoke<ClientStatusSnapshot>("p2p_connect_client_cmd", { roomKey }),
  p2pDisconnectClient: () => invoke<void>("p2p_disconnect_client_cmd"),
  p2pCompareMods: (instanceId: string) =>
    invoke<ModSyncReport>("p2p_compare_mods_cmd", { instanceId }),
  p2pInstallMissingMods: (instanceId: string, mods: SharedModSpec[]) =>
    invoke<P2pModSyncInstallResult>("p2p_install_missing_mods_cmd", {
      instanceId,
      mods,
    }),
};
