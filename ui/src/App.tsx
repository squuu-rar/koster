import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { X } from "lucide-react";
import { api, kosterUrl } from "./api";
import { CatalogView } from "./components/CatalogView";
import { ConsoleView } from "./components/ConsoleView";
import { FriendsView } from "./components/FriendsView";
import { GlassNavbar } from "./components/GlassNavbar";
import { InstancesView } from "./components/InstancesView";
import { LiveBackground } from "./components/LiveBackground";
import {
  CreateInstanceModal,
  ImportWizardModal,
  ManualDownloadsModal,
  RestrictedModpackModal,
} from "./components/Modals";
import { SettingsView } from "./components/SettingsView";
import { SkinModal } from "./components/SkinModal";
import type {
  Account,
  AccountSkinInfo,
  ActiveModInstall,
  ActiveModpackInstall,
  AppConfig,
  AppUpdateInfo,
  AppUpdateProgressEvent,
  ContentKind,
  DrawerTab,
  HardwareProfile,
  InstanceSummary,
  LaunchEventEnvelope,
  LogLineEntry,
  ManualDownloadItem,
  ModInstallEventPayload,
  ModLoader,
  ModSearchHit,
  ModSource,
  ModUpdateCandidate,
  ModpackInstallEvent,
  ModpackRestrictedEvent,
  P2pLanDetectedEvent,
  P2pSyncProgressEvent,
  P2pUiState,
  ProjectVersionItem,
  ToastMessage,
  TopTab,
} from "./types";

const MAX_CONSOLE_LINES = 2000;

export default function App() {
  const [bootLoaded, setBootLoaded] = useState(false);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [instances, setInstances] = useState<InstanceSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [hasCfKey, setHasCfKey] = useState(false);
  const [hasMsClientId, setHasMsClientId] = useState(false);
  const [hardware, setHardware] = useState<HardwareProfile | null>(null);
  const [platformOs, setPlatformOs] = useState("linux");

  const [activeTab, setActiveTab] = useState<TopTab>("instances");
  const [drawerTab, setDrawerTab] = useState<DrawerTab | null>(null);
  const [catalogInitialKind, setCatalogInitialKind] = useState<ContentKind>("mods");

  // Media cache-busting & SHA-256 cached image map (`url -> sha256`)
  const [iconRev, setIconRev] = useState(1);
  const [bgRev, setBgRev] = useState(1);
  const [skinRev, setSkinRev] = useState(1);
  const [imageCache, setImageCache] = useState<Record<string, string>>({});
  const [accountSkinUrls, setAccountSkinUrls] = useState<Record<string, string | null>>({});
  const [skinModalAccountId, setSkinModalAccountId] = useState<string | null>(null);
  const [skinModalInfo, setSkinModalInfo] = useState<AccountSkinInfo | null>(null);

  // Per-instance cached update candidates across mods / resource_packs / shaders
  const [instanceUpdates, setInstanceUpdates] = useState<
    Record<string, Partial<Record<ContentKind, Record<string, ModUpdateCandidate>>>>
  >({});
  const autoCheckedUpdatesRef = useRef<Set<string>>(new Set());

  // Version lists
  const [mcReleases, setMcReleases] = useState<string[]>([]);
  const [mcAllVersions, setMcAllVersions] = useState<string[]>([]);

  // Live launch & console state
  const [launchState, setLaunchState] = useState<
    | { status: "idle" }
    | { status: "preparing"; instanceId: string; stage: string; current: number; total: number }
    | { status: "running"; instanceId: string; pid: number }
  >({ status: "idle" });
  const [logs, setLogs] = useState<LogLineEntry[]>([]);
  const logSeqRef = useRef(1);

  // Per-project mod installs & modpack install
  const [activeModInstalls, setActiveModInstalls] = useState<Record<string, ActiveModInstall>>({});
  const [activeModpackInstall, setActiveModpackInstall] = useState<ActiveModpackInstall | null>(
    null
  );
  const [restrictedBanner, setRestrictedBanner] = useState<{
    modName: string;
    websiteUrl: string;
  } | null>(null);
  const [contentRefreshTick, setContentRefreshTick] = useState(0);
  const [selectedConflictsCount, setSelectedConflictsCount] = useState(0);

  // Live P2P multiplayer state
  const [p2pState, setP2pState] = useState<P2pUiState>({
    host: null,
    client: null,
    detected_lan_port: null,
  });
  const [p2pSyncProgress, setP2pSyncProgress] = useState<P2pSyncProgressEvent | null>(null);

  // Modals
  const [showCreateModal, setShowCreateModal] = useState(false);
  const [importModalTab, setImportModalTab] = useState<"launchers" | "modpack" | "world" | null>(
    null
  );
  const [manualModal, setManualModal] = useState<{
    instanceId: string;
    instanceName: string;
    items: ManualDownloadItem[];
  } | null>(null);
  const [restrictedModpack, setRestrictedModpack] = useState<ModpackRestrictedEvent | null>(null);

  // Native self-updater state
  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [appUpdateChecking, setAppUpdateChecking] = useState(false);
  const [appUpdateBusy, setAppUpdateBusy] = useState(false);
  const [appUpdateProgress, setAppUpdateProgress] = useState<AppUpdateProgressEvent | null>(null);
  const [appUpdateStatusMsg, setAppUpdateStatusMsg] = useState<string | null>(null);

  // Toasts
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const toastSeqRef = useRef(1);

  const pushToast = useCallback((tone: "info" | "success" | "error", text: string) => {
    const id = toastSeqRef.current++;
    setToasts((prev) => [...prev.slice(-3), { id, tone, text }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 5200);
  }, []);

  const pushLog = useCallback((isStderr: boolean, line: string) => {
    const id = logSeqRef.current++;
    setLogs((prev) => {
      const next = [...prev, { id, isStderr, line }];
      return next.length > MAX_CONSOLE_LINES ? next.slice(next.length - MAX_CONSOLE_LINES) : next;
    });
  }, []);

  const refreshInstances = useCallback(
    async (bumpIcon = false, bumpBg = false) => {
      try {
        const list = await api.listInstances();
        setInstances(list);
        setSelectedId((prev) => {
          if (prev && list.some((i) => i.config.id === prev)) return prev;
          return list[0]?.config.id ?? null;
        });
        if (bumpIcon) setIconRev((r) => r + 1);
        if (bumpBg) setBgRev((r) => r + 1);
        setContentRefreshTick((t) => t + 1);
      } catch (err) {
        pushToast("error", String(err));
      }
    },
    [pushToast]
  );

  const refreshAccounts = useCallback(async () => {
    try {
      const boot = await api.getBootstrapState();
      setAccounts(boot.accounts);
      setConfig(boot.config);
      setHasCfKey(boot.has_curseforge_key);
      setHasMsClientId(boot.has_microsoft_client_id);
    } catch (err) {
      pushToast("error", String(err));
    }
  }, [pushToast]);

  const registerImages = useCallback((urls: string[], gallery = false) => {
    const clean = urls.map((u) => u.trim()).filter(Boolean);
    if (clean.length === 0) return;
    api
      .prefetchImages(clean, gallery)
      .then((immediate) => {
        if (Object.keys(immediate).length > 0) {
          setImageCache((prev) => ({ ...prev, ...immediate }));
        }
      })
      .catch(() => {});
  }, []);

  // Initial bootstrap + background hardware & Mojang versions fetch
  useEffect(() => {
    let cancelled = false;
    api
      .getBootstrapState()
      .then((boot) => {
        if (cancelled) return;
        setConfig(boot.config);
        setInstances(boot.instances);
        setAccounts(boot.accounts);
        setHasCfKey(boot.has_curseforge_key);
        setHasMsClientId(boot.has_microsoft_client_id);
        setHardware(boot.hardware);
        setPlatformOs(boot.platform_os);
        const preferred =
          boot.config.last_selected_instance &&
          boot.instances.some((i) => i.config.id === boot.config.last_selected_instance)
            ? boot.config.last_selected_instance
            : boot.instances[0]?.config.id ?? null;
        setSelectedId(preferred);
        setBootLoaded(true);
      })
      .catch((err) => {
        pushToast("error", `Ошибка инициализации: ${String(err)}`);
        setBootLoaded(true);
      });

    api
      .detectHardware()
      .then((hw) => {
        if (!cancelled) setHardware(hw);
      })
      .catch(() => {});

    api
      .fetchMcVersions()
      .then((v) => {
        if (!cancelled) {
          setMcReleases(v.releases);
          setMcAllVersions(v.all_versions);
        }
      })
      .catch(() => {});

    api
      .p2pGetState()
      .then((st) => {
        if (!cancelled) setP2pState(st);
      })
      .catch(() => {});

    return () => {
      cancelled = true;
    };
  }, [pushToast]);

  // Global Escape key handler to close modals or glass drawer
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (restrictedModpack) {
        setRestrictedModpack(null);
      } else if (skinModalAccountId) {
        setSkinModalAccountId(null);
      } else if (showCreateModal) {
        setShowCreateModal(false);
      } else if (importModalTab) {
        setImportModalTab(null);
      } else if (drawerTab) {
        setDrawerTab(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [restrictedModpack, skinModalAccountId, showCreateModal, importModalTab, drawerTab]);

  const handleCheckAppUpdate = useCallback(
    async (manual = false) => {
      setAppUpdateChecking(true);
      if (manual) setAppUpdateStatusMsg(null);
      try {
        const info = await api.checkAppUpdate();
        setAppUpdate(info);
        if (manual) {
          if (info.update_available && info.latest_version) {
            setAppUpdateStatusMsg(null);
            pushToast("info", `Доступно обновление Костёр v${info.latest_version}`);
          } else {
            setAppUpdateStatusMsg(null);
            pushToast("success", `Установлена последняя версия (v${info.current_version})`);
          }
        }
      } catch (err) {
        if (manual) {
          const msg = String(err);
          setAppUpdateStatusMsg(msg);
          pushToast("error", msg);
        }
      } finally {
        setAppUpdateChecking(false);
      }
    },
    [pushToast]
  );

  const handleInstallAppUpdate = useCallback(async () => {
    setAppUpdateBusy(true);
    setAppUpdateProgress({ downloaded_bytes: 0, total_bytes: null, phase: "downloading" });
    try {
      await api.installAppUpdate();
      pushToast("success", "Обновление установлено — перезапуск Костра…");
    } catch (err) {
      setAppUpdateBusy(false);
      setAppUpdateProgress(null);
      pushToast("error", String(err));
    }
  }, [pushToast]);

  // Silent background check for app updates 4 seconds after launch
  useEffect(() => {
    if (!bootLoaded) return;
    const timer = window.setTimeout(() => {
      void handleCheckAppUpdate(false);
    }, 4000);
    return () => window.clearTimeout(timer);
  }, [bootLoaded, handleCheckAppUpdate]);

  // Tauri streaming event subscriptions
  useEffect(() => {
    const unlisteners: (() => void)[] = [];

    const setup = async () => {
      unlisteners.push(
        await listen<LaunchEventEnvelope>("koster://launch-event", ({ payload }) => {
          const { instance_id, instance_name, event } = payload;
          switch (event.type) {
            case "stage":
              setLaunchState({
                status: "preparing",
                instanceId: instance_id,
                stage: event.label,
                current: event.current,
                total: event.total,
              });
              break;
            case "game_started":
              setLaunchState({
                status: "running",
                instanceId: instance_id,
                pid: event.pid,
              });
              pushLog(false, `[Koster] Процесс Minecraft запущен (PID ${event.pid}).`);
              pushToast("success", `Minecraft «${instance_name}» запущен (PID ${event.pid})`);
              break;
            case "log_line":
              pushLog(event.is_stderr, event.line);
              break;
            case "game_exited": {
              setLaunchState({ status: "idle" });
              const msg =
                event.exit_code === 0
                  ? `Игра «${instance_name}» завершилась штатно (код 0)`
                  : event.exit_code !== null
                  ? `Игра «${instance_name}» завершилась с кодом ${event.exit_code}`
                  : `Запуск «${instance_name}» остановлен`;
              pushLog(false, `[Koster] ${msg}.`);
              pushToast(event.exit_code === 0 || event.exit_code === null ? "info" : "error", msg);
              void refreshAccounts();
              void api
                .p2pGetState()
                .then((st) => setP2pState(st))
                .catch(() => {});
              break;
            }
            case "failed":
              setLaunchState({ status: "idle" });
              pushLog(true, `[Koster] Ошибка запуска: ${event.error}`);
              pushToast("error", `Ошибка запуска: ${event.error}`);
              break;
          }
        })
      );

      unlisteners.push(
        await listen<ModInstallEventPayload>("koster://mod-install-event", ({ payload }) => {
          switch (payload.type) {
            case "progress":
              setActiveModInstalls((prev) => {
                const cur = prev[payload.key];
                const resetStart =
                  cur && payload.downloaded_bytes < cur.downloadedBytes
                    ? Date.now()
                    : cur?.startedAt ?? Date.now();
                return {
                  ...prev,
                  [payload.key]: {
                    key: payload.key,
                    title: payload.title,
                    downloadedBytes: payload.downloaded_bytes,
                    totalBytes: payload.total_bytes,
                    startedAt: resetStart,
                  },
                };
              });
              break;
            case "completed":
              setActiveModInstalls((prev) => {
                const next = { ...prev };
                delete next[payload.key];
                return next;
              });
              void refreshInstances();
              pushToast(
                "success",
                payload.outcome.installed_files.length === 0
                  ? `«${payload.title}» уже установлен`
                  : `Установлено: «${payload.title}»${
                      payload.outcome.installed_dependencies.length > 0
                        ? ` (+${payload.outcome.installed_dependencies.length} зав.)`
                        : ""
                    }`
              );
              break;
            case "cancelled":
              setActiveModInstalls((prev) => {
                const next = { ...prev };
                delete next[payload.key];
                return next;
              });
              pushToast("info", `Установка «${payload.title}» отменена`);
              break;
            case "distribution_restricted":
              setActiveModInstalls((prev) => {
                const next = { ...prev };
                delete next[payload.key];
                return next;
              });
              setRestrictedBanner({
                modName: payload.mod_name,
                websiteUrl: payload.website_url,
              });
              pushToast(
                "info",
                `«${payload.mod_name}» запрещён для автозагрузки на CurseForge`
              );
              break;
            case "failed":
              setActiveModInstalls((prev) => {
                const next = { ...prev };
                delete next[payload.key];
                return next;
              });
              pushToast("error", `Ошибка установки «${payload.title}»: ${payload.error}`);
              break;
          }
        })
      );

      unlisteners.push(
        await listen<ModpackInstallEvent>("koster://modpack-install-event", ({ payload }) => {
          switch (payload.type) {
            case "stage":
              setActiveModpackInstall((prev) => ({
                title: prev?.title ?? "Модпак",
                stage: payload.data.label,
                current: payload.data.current,
                total: payload.data.total,
              }));
              break;
            case "finished": {
              const out = payload.data;
              setActiveModpackInstall(null);
              void refreshInstances(true, true);
              setSelectedId(out.instance.id);
              setActiveTab("instances");
              setDrawerTab("content");

              const parts = [`скачано: ${out.downloaded_files}`];
              if (out.modrinth_fallback_files > 0) {
                parts.push(`${out.modrinth_fallback_files} найдено на Modrinth по SHA-1`);
              }
              if (out.pending_manual.length > 0) {
                setManualModal({
                  instanceId: out.instance.id,
                  instanceName: out.instance.name,
                  items: out.pending_manual,
                });
                pushToast(
                  "info",
                  `Модпак «${out.instance.name}» создан (${parts.join(" · ")}) — требуется докачать ${out.pending_manual.length} файлов.`
                );
              } else {
                pushToast(
                  "success",
                  `Модпак «${out.instance.name}» установлен (${parts.join(" · ")})!`
                );
              }
              break;
            }
            case "cancelled":
              setActiveModpackInstall(null);
              pushToast("info", "Установка модпака отменена");
              break;
            case "failed":
              setActiveModpackInstall(null);
              pushToast("error", `Ошибка установки модпака: ${payload.data}`);
              break;
          }
        })
      );

      unlisteners.push(
        await listen<{ url: string; sha256: string }>("koster://image-cached", ({ payload }) => {
          setImageCache((prev) => ({ ...prev, [payload.url]: payload.sha256 }));
        })
      );

      unlisteners.push(
        await listen<P2pLanDetectedEvent>("koster://p2p-lan-detected", ({ payload }) => {
          void api
            .p2pGetState()
            .then((st) => setP2pState(st))
            .catch(() => {});
          pushToast(
            "success",
            `LAN-порт Minecraft (${payload.port}) пойман автоматически — друзья могут подключаться!`
          );
        })
      );

      unlisteners.push(
        await listen<P2pSyncProgressEvent>("koster://p2p-sync-progress", ({ payload }) => {
          setP2pSyncProgress(payload);
        })
      );

      unlisteners.push(
        await listen<AppUpdateProgressEvent>("koster://app-update-progress", ({ payload }) => {
          setAppUpdateProgress(payload);
        })
      );

      unlisteners.push(
        await listen<ModpackRestrictedEvent>("koster://modpack-restricted", ({ payload }) => {
          setActiveModpackInstall(null);
          setRestrictedModpack(payload);
        })
      );
    };

    void setup();
    return () => {
      for (const un of unlisteners) un();
    };
  }, [pushLog, pushToast, refreshAccounts, refreshInstances]);

  const selectedInstance = useMemo(
    () => instances.find((i) => i.config.id === selectedId) ?? null,
    [instances, selectedId]
  );

  const activeAccount = useMemo(
    () => accounts.find((a) => a.id === config?.active_account_id) ?? null,
    [accounts, config?.active_account_id]
  );

  // Resolve CORS-safe koster:// skin previews in parallel for ALL accounts (local PNG, Ely.by, Microsoft)
  useEffect(() => {
    if (accounts.length === 0) {
      setAccountSkinUrls({});
      return;
    }
    let cancelled = false;
    void Promise.all(
      accounts.map(async (acc) => {
        try {
          const info = await api.resolveAccountSkin(acc.id);
          const url = info.koster_path ? kosterUrl(info.koster_path, skinRev) : null;
          return [acc.id, url] as const;
        } catch {
          return [acc.id, null] as const;
        }
      })
    ).then((entries) => {
      if (cancelled) return;
      const next: Record<string, string | null> = {};
      for (const [id, url] of entries) {
        next[id] = url;
      }
      setAccountSkinUrls(next);
    });
    return () => {
      cancelled = true;
    };
  }, [accounts, skinRev]);

  // Resolve skin preview for the account currently open inside SkinModal
  const skinModalAccount = useMemo(
    () => (skinModalAccountId ? accounts.find((a) => a.id === skinModalAccountId) ?? null : null),
    [accounts, skinModalAccountId]
  );

  useEffect(() => {
    if (!skinModalAccountId) {
      setSkinModalInfo(null);
      return;
    }
    let cancelled = false;
    api
      .resolveAccountSkin(skinModalAccountId)
      .then((info) => {
        if (!cancelled) setSkinModalInfo(info);
      })
      .catch(() => {
        if (!cancelled) setSkinModalInfo(null);
      });
    return () => {
      cancelled = true;
    };
  }, [skinModalAccountId, skinRev, accounts]);

  const setKindUpdates = useCallback(
    (instanceId: string, kind: ContentKind, map: Record<string, ModUpdateCandidate>) => {
      setInstanceUpdates((prev) => ({
        ...prev,
        [instanceId]: {
          ...(prev[instanceId] ?? {}),
          [kind]: map,
        },
      }));
    },
    []
  );

  // Automatic silent background update check for selected instance across mods, resource packs & shaders
  useEffect(() => {
    if (!selectedInstance) return;
    const instId = selectedInstance.config.id;
    const checkKey = `${instId}:${selectedInstance.config.mc_version}:${selectedInstance.config.loader.type}`;
    if (autoCheckedUpdatesRef.current.has(checkKey)) return;

    const kindsToCheck: ContentKind[] = [];
    if (selectedInstance.mods_count > 0) kindsToCheck.push("mods");
    if (selectedInstance.resourcepacks_count > 0) kindsToCheck.push("resource_packs");
    if (selectedInstance.shaders_count > 0) kindsToCheck.push("shaders");
    if (kindsToCheck.length === 0) return;

    autoCheckedUpdatesRef.current.add(checkKey);
    let cancelled = false;

    void Promise.all(
      kindsToCheck.map(async (kind) => {
        try {
          const list = await api.checkContentUpdates(instId, kind);
          if (cancelled) return;
          const map: Record<string, ModUpdateCandidate> = {};
          for (const item of list) {
            map[item.installed_filename] = item;
          }
          setKindUpdates(instId, kind, map);
        } catch {
          // Silent background check: ignore transient network errors
        }
      })
    );

    return () => {
      cancelled = true;
    };
  }, [selectedInstance, setKindUpdates]);

  const activeSkinUrl = activeAccount ? accountSkinUrls[activeAccount.id] ?? null : null;

  const handleSkinUpdated = useCallback(
    async (forceRefreshRemote = false) => {
      await refreshAccounts();
      if (forceRefreshRemote && skinModalAccountId) {
        try {
          const fresh = await api.resolveAccountSkin(skinModalAccountId, true);
          setSkinModalInfo(fresh);
        } catch {
          // ignore
        }
      }
      setSkinRev((r) => r + 1);
    },
    [refreshAccounts, skinModalAccountId]
  );

  const handleClearInstanceBgFromSettings = useCallback(
    async (instanceId: string) => {
      try {
        await api.clearInstanceBackground(instanceId);
        await refreshInstances(false, true);
        pushToast("info", "Персональный фон сборки сброшен на общий");
      } catch (err) {
        pushToast("error", String(err));
      }
    },
    [refreshInstances, pushToast]
  );

  // Track conflict count on selected instance for dock badge
  useEffect(() => {
    if (!selectedId) {
      setSelectedConflictsCount(0);
      return;
    }
    let cancelled = false;
    api
      .listInstanceContent(selectedId, "mods")
      .then((res) => {
        if (!cancelled) setSelectedConflictsCount(res.conflicts.length);
      })
      .catch(() => {
        if (!cancelled) setSelectedConflictsCount(0);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId, contentRefreshTick]);

  const handleSelectInstance = (id: string) => {
    setSelectedId(id);
    void api.selectInstance(id).catch(() => {});
  };

  const handleLaunch = async (id: string) => {
    const inst = instances.find((i) => i.config.id === id);
    if (!inst) return;
    if (!activeAccount) {
      pushToast("error", "Выберите или добавьте аккаунт в шапке лаунчера");
      return;
    }
    pushLog(
      false,
      `[Koster] Запуск сборки «${inst.config.name}» (MC ${inst.config.mc_version}, аккаунт: ${activeAccount.username})`
    );
    setLaunchState({
      status: "preparing",
      instanceId: id,
      stage: "Инициализация запуска...",
      current: 0,
      total: 1,
    });
    try {
      await api.launchInstance(id);
    } catch (err) {
      setLaunchState({ status: "idle" });
      pushToast("error", String(err));
    }
  };

  const handleStopLaunch = () => {
    void api.stopLaunch().catch(() => {});
    pushToast("info", "Остановка процесса...");
  };

  const handleStartModInstall = async (instanceId: string, hit: ModSearchHit) => {
    try {
      const key = await api.installCatalogItem(instanceId, hit);
      setActiveModInstalls((prev) => ({
        ...prev,
        [key]: {
          key,
          title: hit.title,
          downloadedBytes: 0,
          totalBytes: null,
          startedAt: Date.now(),
        },
      }));
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleStartSpecificVersionInstall = async (input: {
    instance_id: string;
    version: ProjectVersionItem;
    title: string;
    slug: string;
    icon_url: string | null;
    website_url: string;
    kind: ContentKind;
  }) => {
    try {
      const key = await api.installSpecificVersion({
        ...input,
        replace_filename: null,
      });
      setActiveModInstalls((prev) => ({
        ...prev,
        [key]: {
          key,
          title: input.title,
          downloadedBytes: 0,
          totalBytes: input.version.file_size_bytes,
          startedAt: Date.now(),
        },
      }));
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleStartModpackInstall = async (input: {
    source: ModSource;
    project_id: string;
    specific_version_id: string | null;
    title: string;
    icon_url: string | null;
    website_url: string;
    mc_version_filter: string;
    loader_filter: ModLoader;
  }) => {
    setActiveModpackInstall({
      title: input.title,
      stage: "Подготовка к установке модпака...",
      current: 0,
      total: 1,
    });
    try {
      await api.installCatalogModpack({ ...input, custom_name: null });
    } catch (err) {
      setActiveModpackInstall(null);
      pushToast("error", String(err));
    }
  };

  const handleInstallLocalModpack = async (
    path: string,
    customName: string | null,
    iconUrl: string | null = null
  ) => {
    setActiveModpackInstall({
      title: customName || "Локальный модпак",
      stage: "Чтение архива модпака...",
      current: 0,
      total: 1,
    });
    try {
      await api.installLocalModpack(path, customName, iconUrl);
    } catch (err) {
      setActiveModpackInstall(null);
      pushToast("error", String(err));
    }
  };

  const handleToggleAutoTranslate = async () => {
    if (!config) return;
    const nextCfg: AppConfig = {
      ...config,
      auto_translate_ru: !config.auto_translate_ru,
    };
    try {
      const saved = await api.saveConfig(nextCfg);
      setConfig(saved.config);
      setHasCfKey(saved.has_curseforge_key);
      setHasMsClientId(saved.has_microsoft_client_id);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleSwitchToFabric = async (id: string) => {
    try {
      await api.switchToFabric(id);
      await refreshInstances();
      pushToast("success", "Сборка переведена на Fabric (Авто)");
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  if (!bootLoaded || !config) {
    return (
      <div className="w-screen h-screen bg-[#0b0f17] flex items-center justify-center text-sm text-slate-400">
        Загрузка Костра...
      </div>
    );
  }

  const consoleStatus =
    launchState.status === "running"
      ? `Запущена · PID ${launchState.pid}`
      : launchState.status === "preparing"
      ? launchState.stage
      : "Ожидание";

  return (
    <div className="relative w-screen h-screen overflow-hidden flex flex-col">
      {/* Live Fullscreen Background + Crossfade + Embers */}
      <LiveBackground
        background={config.background}
        activeTab={activeTab}
        selectedInstance={selectedInstance}
        bgRev={bgRev}
        isGameRunning={launchState.status === "running"}
      />

      {/* Centered Responsive Foreground Container (1024px -> 2560px / 21:9) */}
      <div className="relative z-10 flex-1 min-h-0 flex flex-col w-full max-w-[1840px] mx-auto">
        {/* Top Floating Glass Navbar */}
        <GlassNavbar
          activeTab={activeTab}
          onSelectTab={setActiveTab}
          isGameRunning={launchState.status === "running"}
          isPreparing={launchState.status === "preparing"}
          p2pStatus={p2pState.host ? "host" : p2pState.client ? "client" : "idle"}
          appUpdate={appUpdate}
          appUpdateBusy={appUpdateBusy}
          appUpdateProgress={appUpdateProgress}
          onInstallAppUpdate={() => void handleInstallAppUpdate()}
          accounts={accounts}
          activeAccount={activeAccount}
          hasMicrosoftClientId={hasMsClientId}
          skinUrl={activeSkinUrl}
          accountSkinUrls={accountSkinUrls}
          skinRev={skinRev}
          onOpenSkinModal={(accId) => setSkinModalAccountId(accId)}
          onOpenSettings={() => setActiveTab("settings")}
          activeModInstalls={activeModInstalls}
          activeModpackInstall={activeModpackInstall}
          onCancelModInstall={(k) => void api.cancelModInstall(k)}
          onCancelModpackInstall={() => void api.cancelModpackInstall()}
          onAccountsChanged={refreshAccounts}
          onToast={pushToast}
        />

      {/* Active Main View */}
      {activeTab === "instances" && (
        <InstancesView
          instances={instances}
          selectedInstance={selectedInstance}
          onSelectInstance={handleSelectInstance}
          drawerTab={drawerTab}
          onSetDrawerTab={setDrawerTab}
          config={config}
          hardware={hardware}
          platformOs={platformOs}
          mcReleases={mcReleases}
          mcAllVersions={mcAllVersions}
          iconRev={iconRev}
          bgRev={bgRev}
          imageCache={imageCache}
          onRegisterImages={(urls) => registerImages(urls, false)}
          onRefreshInstances={refreshInstances}
          onOpenCreateModal={() => setShowCreateModal(true)}
          onOpenImportModal={(t) => setImportModalTab(t ?? "launchers")}
          onOpenCatalogFor={(k) => {
            setCatalogInitialKind(k);
            setActiveTab("catalog");
          }}
          onLaunch={handleLaunch}
          onStopLaunch={handleStopLaunch}
          launchState={launchState}
          selectedConflictsCount={selectedConflictsCount}
          instanceUpdates={instanceUpdates}
          onSetKindUpdates={setKindUpdates}
          onToast={pushToast}
          contentRefreshTick={contentRefreshTick}
        />
      )}

      {activeTab === "catalog" && (
        <CatalogView
          instances={instances}
          selectedInstance={selectedInstance}
          onSelectInstance={handleSelectInstance}
          config={config}
          hasCurseForgeKey={hasCfKey}
          mcReleases={mcReleases}
          initialKind={catalogInitialKind}
          imageCache={imageCache}
          onRegisterImages={registerImages}
          activeModInstalls={activeModInstalls}
          activeModpackInstall={activeModpackInstall}
          onStartModInstall={handleStartModInstall}
          onStartSpecificVersionInstall={handleStartSpecificVersionInstall}
          onCancelModInstall={(k) => void api.cancelModInstall(k)}
          onStartModpackInstall={handleStartModpackInstall}
          onCancelModpackInstall={() => void api.cancelModpackInstall()}
          restrictedBanner={restrictedBanner}
          onDismissRestricted={() => setRestrictedBanner(null)}
          onToggleAutoTranslate={handleToggleAutoTranslate}
          onSwitchToFabric={handleSwitchToFabric}
          onOpenSettings={() => setActiveTab("settings")}
          onOpenInstanceContent={() => {
            setActiveTab("instances");
            setDrawerTab("content");
          }}
          onOpenImportModpack={() => setImportModalTab("modpack")}
          onToast={pushToast}
          contentRefreshTick={contentRefreshTick}
        />
      )}

      {activeTab === "friends" && (
        <FriendsView
          instances={instances}
          selectedInstance={selectedInstance}
          p2pState={p2pState}
          onP2pStateChange={setP2pState}
          syncProgress={p2pSyncProgress}
          onClearSyncProgress={() => setP2pSyncProgress(null)}
          isGameRunning={launchState.status === "running"}
          isPreparing={launchState.status === "preparing"}
          onLaunch={handleLaunch}
          onRefreshInstances={() => refreshInstances()}
          onSelectInstance={handleSelectInstance}
          onOpenManualModal={(instanceId, instanceName, items) =>
            setManualModal({ instanceId, instanceName, items })
          }
          onToast={pushToast}
        />
      )}

      {activeTab === "console" && (
        <ConsoleView
          logs={logs}
          onClear={() => setLogs([])}
          isActive={launchState.status !== "idle"}
          statusLabel={consoleStatus}
          onStop={handleStopLaunch}
          onToast={pushToast}
        />
      )}

      {activeTab === "settings" && (
        <SettingsView
          config={config}
          hardware={hardware}
          selectedInstance={selectedInstance}
          bgRev={bgRev}
          appUpdate={appUpdate}
          appUpdateChecking={appUpdateChecking}
          appUpdateBusy={appUpdateBusy}
          appUpdateProgress={appUpdateProgress}
          appUpdateStatusMsg={appUpdateStatusMsg}
          onCheckAppUpdate={handleCheckAppUpdate}
          onInstallAppUpdate={() => void handleInstallAppUpdate()}
          onConfigUpdated={(cfg, bumpBg) => {
            setConfig(cfg);
            if (bumpBg) setBgRev((r) => r + 1);
          }}
          onConfigSaved={(res) => {
            setConfig(res.config);
            setHasCfKey(res.has_curseforge_key);
            setHasMsClientId(res.has_microsoft_client_id);
          }}
          onClearInstanceBackground={handleClearInstanceBgFromSettings}
          onToast={pushToast}
        />
      )}
      </div>

      {/* Modals */}
      {skinModalAccount && (
        <SkinModal
          account={skinModalAccount}
          skinInfo={skinModalInfo}
          skinRev={skinRev}
          selectedInstance={selectedInstance}
          onClose={() => setSkinModalAccountId(null)}
          onSkinUpdated={handleSkinUpdated}
          onRefreshInstances={() => refreshInstances()}
          onToast={pushToast}
        />
      )}
      {showCreateModal && (
        <CreateInstanceModal
          mcReleases={mcReleases}
          mcAllVersions={mcAllVersions}
          defaultMemoryMb={config.default_memory_mb}
          onClose={() => setShowCreateModal(false)}
          onCreated={async (created) => {
            await refreshInstances();
            setSelectedId(created.config.id);
            pushToast("success", `Создана сборка «${created.config.name}»`);
          }}
        />
      )}

      {importModalTab && (
        <ImportWizardModal
          initialTab={importModalTab}
          instances={instances}
          selectedInstanceId={selectedId}
          mcReleases={mcReleases}
          isModpackInstalling={Boolean(activeModpackInstall)}
          onClose={() => setImportModalTab(null)}
          onRefreshInstances={() => refreshInstances(true, true)}
          onInstallLocalModpack={handleInstallLocalModpack}
          onToast={pushToast}
        />
      )}

      {manualModal && (
        <ManualDownloadsModal
          instanceId={manualModal.instanceId}
          instanceName={manualModal.instanceName}
          items={manualModal.items}
          onUpdateItems={(remaining) =>
            setManualModal((prev) => (prev ? { ...prev, items: remaining } : null))
          }
          onClose={() => setManualModal(null)}
          onRefreshInstances={() => refreshInstances()}
          onToast={pushToast}
        />
      )}

      {restrictedModpack && (
        <RestrictedModpackModal
          title={restrictedModpack.title}
          websiteUrl={restrictedModpack.website_url}
          hintName={restrictedModpack.hint_name}
          iconUrl={restrictedModpack.icon_url}
          onClose={() => setRestrictedModpack(null)}
          onInstallLocalArchive={(archivePath, customName, iconUrl) =>
            void handleInstallLocalModpack(archivePath, customName, iconUrl)
          }
          onToast={pushToast}
        />
      )}

      {/* Glass Toast Stack */}
      {toasts.length > 0 && (
        <div className="fixed bottom-5 right-5 z-50 flex flex-col gap-2 max-w-md pointer-events-none">
          {toasts.map((t) => (
            <div
              key={t.id}
              className={`pointer-events-auto rounded-xl px-4 py-2.5 backdrop-blur-xl border shadow-2xl text-xs font-medium flex items-center justify-between gap-3 ${
                t.tone === "success"
                  ? "bg-emerald-950/85 border-emerald-400/45 text-emerald-100"
                  : t.tone === "error"
                  ? "bg-red-950/90 border-red-400/45 text-red-100"
                  : "bg-[#111724]/90 border-amber-400/40 text-slate-100"
              }`}
            >
              <span>{t.text}</span>
              <button
                type="button"
                onClick={() => setToasts((prev) => prev.filter((x) => x.id !== t.id))}
                className="text-slate-400 hover:text-white cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
