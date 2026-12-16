import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Archive,
  Check,
  Copy,
  Download,
  FolderOpen,
  Globe,
  Image as ImageIcon,
  Layers,
  Map as MapIcon,
  Package,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  User,
  Wallpaper,
  X,
} from "lucide-react";
import {
  api,
  kosterUrl,
  pickArchiveFile,
  pickDirectory,
  pickImageFile,
} from "../api";
import type {
  AppConfig,
  ContentKind,
  DrawerTab,
  HardwareProfile,
  InstalledModEntry,
  InstanceSummary,
  InstanceWorldEntry,
  LoaderKind,
  ModConflict,
  ModLoader,
  ModUpdateCandidate,
  OptimizationPreviewResponse,
} from "../types";
import { formatBytes, formatUnixDate } from "../types";
import { InstanceTile } from "./InstanceTile";

interface InstanceDrawerProps {
  instance: InstanceSummary;
  activeTab: DrawerTab;
  onSelectTab: (tab: DrawerTab) => void;
  onClose: () => void;
  config: AppConfig;
  hardware: HardwareProfile | null;
  platformOs: string;
  mcReleases: string[];
  mcAllVersions: string[];
  iconRev: number;
  bgRev: number;
  imageCache: Record<string, string>;
  onRegisterImages: (urls: string[]) => void;
  onRefreshInstances: (bumpIcon?: boolean, bumpBg?: boolean) => Promise<void>;
  onOpenCatalogFor: (kind: ContentKind) => void;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
  contentRefreshTick: number;
  instanceUpdatesByKind: Partial<Record<ContentKind, Record<string, ModUpdateCandidate>>>;
  onSetKindUpdates: (
    instanceId: string,
    kind: ContentKind,
    map: Record<string, ModUpdateCandidate>
  ) => void;
}

const INSTANCE_CONTENT_KINDS: { id: ContentKind; label: string }[] = [
  { id: "mods", label: "Моды" },
  { id: "resource_packs", label: "Ресурспаки" },
  { id: "shaders", label: "Шейдеры" },
];

const PRETTY_MOD_NAMES: Record<string, string> = {
  sodium: "Sodium",
  lithium: "Lithium",
  "ferrite-core": "FerriteCore",
  ferritecore: "FerriteCore",
  immediatelyfast: "ImmediatelyFast",
  "immediately-fast": "ImmediatelyFast",
  entityculling: "EntityCulling",
  "entity-culling": "EntityCulling",
  modernfix: "ModernFix",
  "modern-fix": "ModernFix",
  "dynamic-fps": "Dynamic FPS",
  dynamicfps: "Dynamic FPS",
  moreculling: "MoreCulling",
  "more-culling": "MoreCulling",
  nvidium: "Nvidium",
  embeddium: "Embeddium",
};

function prettyModName(slug: string): string {
  return PRETTY_MOD_NAMES[slug.toLowerCase()] ?? slug;
}

export function InstanceDrawer({
  instance,
  activeTab,
  onSelectTab,
  onClose,
  config,
  hardware,
  platformOs,
  mcReleases,
  mcAllVersions,
  iconRev,
  bgRev,
  imageCache,
  onRegisterImages,
  onRefreshInstances,
  onOpenCatalogFor,
  onToast,
  contentRefreshTick,
  instanceUpdatesByKind,
  onSetKindUpdates,
}: InstanceDrawerProps) {
  const instId = instance.config.id;

  // ---- Tab 1: Content state ----
  const [contentKind, setContentKind] = useState<ContentKind>("mods");
  const [contentFilter, setContentFilter] = useState("");
  const [entries, setEntries] = useState<InstalledModEntry[]>([]);
  const [conflicts, setConflicts] = useState<ModConflict[]>([]);
  const [contentLoading, setContentLoading] = useState(false);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updatingFile, setUpdatingFile] = useState<string | null>(null);
  const [updatingAll, setUpdatingAll] = useState(false);
  const [skinsBusy, setSkinsBusy] = useState(false);

  const updates = useMemo(
    () => instanceUpdatesByKind[contentKind] ?? {},
    [instanceUpdatesByKind, contentKind]
  );
  const totalUpdatesAllKinds = useMemo(
    () =>
      Object.keys(instanceUpdatesByKind.mods ?? {}).length +
      Object.keys(instanceUpdatesByKind.resource_packs ?? {}).length +
      Object.keys(instanceUpdatesByKind.shaders ?? {}).length,
    [instanceUpdatesByKind]
  );

  // ---- Tab 2: Worlds state ----
  const [worlds, setWorlds] = useState<InstanceWorldEntry[]>([]);
  const [worldsLoading, setWorldsLoading] = useState(false);
  const [confirmDeleteWorld, setConfirmDeleteWorld] = useState<string | null>(null);
  const [worldBusy, setWorldBusy] = useState(false);

  // ---- Tab 3: Optimization state ----
  const [optPreview, setOptPreview] = useState<OptimizationPreviewResponse | null>(null);
  const [optLoading, setOptLoading] = useState(false);
  const [optApplying, setOptApplying] = useState(false);
  const [fetchingIcon, setFetchingIcon] = useState(false);

  // ---- Tab 4: Settings state ----
  const [name, setName] = useState(instance.config.name);
  const [mcVersion, setMcVersion] = useState(instance.config.mc_version);
  const [showSnapshots, setShowSnapshots] = useState(false);
  const [loaderKind, setLoaderKind] = useState<LoaderKind>(instance.config.loader.type);
  const [loaderVersion, setLoaderVersion] = useState(
    instance.config.loader.type === "vanilla" ? "" : instance.config.loader.version
  );
  const [loaderVersions, setLoaderVersions] = useState<string[]>([]);
  const [loaderVersionsLoading, setLoaderVersionsLoading] = useState(false);
  const [useCustomMem, setUseCustomMem] = useState(instance.config.memory_mb !== null);
  const [memoryMb, setMemoryMb] = useState(instance.config.memory_mb ?? config.default_memory_mb);
  const [jvmArgs, setJvmArgs] = useState(instance.config.jvm_args.join(" "));
  const [javaPath, setJavaPath] = useState(instance.config.java_path ?? "");
  const [preferDiscreteGpu, setPreferDiscreteGpu] = useState(instance.config.prefer_discrete_gpu);
  const [savingSettings, setSavingSettings] = useState(false);
  const [showDupBox, setShowDupBox] = useState(false);
  const [dupName, setDupName] = useState("");
  const [confirmDeleteInst, setConfirmDeleteInst] = useState(false);

  // Sync settings form when selected instance changes
  useEffect(() => {
    setName(instance.config.name);
    setMcVersion(instance.config.mc_version);
    setLoaderKind(instance.config.loader.type);
    setLoaderVersion(
      instance.config.loader.type === "vanilla" ? "" : instance.config.loader.version
    );
    setUseCustomMem(instance.config.memory_mb !== null);
    setMemoryMb(instance.config.memory_mb ?? config.default_memory_mb);
    setJvmArgs(instance.config.jvm_args.join(" "));
    setJavaPath(instance.config.java_path ?? "");
    setPreferDiscreteGpu(instance.config.prefer_discrete_gpu);
    setShowDupBox(false);
    setConfirmDeleteInst(false);
    setConfirmDeleteWorld(null);
  }, [instance, config.default_memory_mb]);

  // Load Content
  const loadContent = async (kind: ContentKind) => {
    setContentLoading(true);
    try {
      const res = await api.listInstanceContent(instId, kind);
      setEntries(res.entries);
      setConflicts(res.conflicts);
      const urls = res.entries
        .map((e) => e.meta?.icon_url)
        .filter((u): u is string => Boolean(u));
      if (urls.length > 0) onRegisterImages(urls);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setContentLoading(false);
    }
  };

  useEffect(() => {
    if (activeTab === "content") {
      void loadContent(contentKind);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab, contentKind, instId, contentRefreshTick]);

  // Load Worlds
  const loadWorlds = async () => {
    setWorldsLoading(true);
    try {
      const list = await api.listInstanceWorlds(instId);
      setWorlds(list);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setWorldsLoading(false);
    }
  };

  useEffect(() => {
    if (activeTab === "worlds") {
      void loadWorlds();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab, instId]);

  // Load Optimization preview
  const loadOptimization = async () => {
    setOptLoading(true);
    try {
      const preview = await api.getOptimizationPreview(instId);
      setOptPreview(preview);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setOptLoading(false);
    }
  };

  useEffect(() => {
    if (activeTab === "optimization") {
      void loadOptimization();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab, instId, instance.config.mc_version, instance.config.loader.type]);

  // Fetch loader versions when editing settings
  useEffect(() => {
    if (activeTab !== "settings" || loaderKind === "vanilla" || !mcVersion.trim()) {
      setLoaderVersions([]);
      return;
    }
    let cancelled = false;
    setLoaderVersionsLoading(true);
    const loaderParam = loaderKind === "neo_forge" ? "neoforge" : loaderKind;
    api
      .fetchLoaderVersions(loaderParam, mcVersion.trim())
      .then((vers) => {
        if (!cancelled) setLoaderVersions(vers);
      })
      .catch(() => {
        if (!cancelled) setLoaderVersions([]);
      })
      .finally(() => {
        if (!cancelled) setLoaderVersionsLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [activeTab, loaderKind, mcVersion]);

  const filteredEntries = useMemo(() => {
    const q = contentFilter.trim().toLowerCase();
    if (!q) return entries;
    return entries.filter(
      (e) =>
        e.filename.toLowerCase().includes(q) ||
        (e.meta?.name ?? "").toLowerCase().includes(q)
    );
  }, [entries, contentFilter]);

  const mcOptions = useMemo(() => {
    const src = showSnapshots ? mcAllVersions : mcReleases;
    const base =
      src.length > 0 ? [...src] : ["26.4", "1.21.4", "1.21.1", "1.20.1", "1.19.2", "1.12.2"];
    if (mcVersion && !base.includes(mcVersion)) {
      base.unshift(mcVersion);
    }
    return base;
  }, [showSnapshots, mcAllVersions, mcReleases, mcVersion]);

  // ---- Handlers ----
  const handleToggleEntry = async (filename: string) => {
    try {
      await api.toggleContent(instId, contentKind, filename);
      await loadContent(contentKind);
      await onRefreshInstances();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleRemoveEntry = async (filename: string) => {
    try {
      await api.removeContent(instId, contentKind, filename);
      if (updates[filename]) {
        const next = { ...updates };
        delete next[filename];
        onSetKindUpdates(instId, contentKind, next);
      }
      await loadContent(contentKind);
      await onRefreshInstances();
      onToast("info", `Удалено: ${filename}`);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleSwitchToFabric = async () => {
    try {
      await api.switchToFabric(instId);
      await onRefreshInstances();
      onToast("success", `Сборка «${instance.config.name}» переведена на Fabric`);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleInstallSkinsPreset = async () => {
    setSkinsBusy(true);
    try {
      const outcome = await api.installSkinsPreset(instId);
      await loadContent("mods");
      await onRefreshInstances();
      onToast(
        "success",
        outcome.installed_files.length === 0
          ? "CustomSkinLoader уже установлен (конфиг Ely.by проверен)"
          : "CustomSkinLoader установлен и настроен под скины Ely.by!"
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setSkinsBusy(false);
    }
  };

  const handleCheckUpdates = async () => {
    setCheckingUpdates(true);
    try {
      const list = await api.checkContentUpdates(instId, contentKind);
      const map: Record<string, ModUpdateCandidate> = {};
      for (const c of list) {
        map[c.installed_filename] = c;
      }
      onSetKindUpdates(instId, contentKind, map);
      if (list.length === 0) {
        onToast("success", "Все установленные файлы актуальны!");
      } else {
        onToast("info", `Доступно обновлений: ${list.length}`);
      }
    } catch (err) {
      onToast("error", `Ошибка проверки обновлений: ${String(err)}`);
    } finally {
      setCheckingUpdates(false);
    }
  };

  const handleApplySingleUpdate = async (cand: ModUpdateCandidate) => {
    setUpdatingFile(cand.installed_filename);
    try {
      const entry = entries.find((e) => e.filename === cand.installed_filename);
      await api.applyContentUpdate(
        instId,
        cand,
        entry?.meta?.slug ?? "",
        entry?.meta?.icon_url ?? null,
        contentKind
      );
      const next = { ...updates };
      delete next[cand.installed_filename];
      onSetKindUpdates(instId, contentKind, next);
      await loadContent(contentKind);
      await onRefreshInstances();
      onToast("success", `Обновлено: ${cand.mod_name}`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setUpdatingFile(null);
    }
  };

  const handleApplyAllUpdates = async () => {
    const list = Object.values(updates);
    if (list.length === 0) return;
    setUpdatingAll(true);
    let okCount = 0;
    let errCount = 0;
    const remaining = { ...updates };
    for (const cand of list) {
      try {
        const entry = entries.find((e) => e.filename === cand.installed_filename);
        await api.applyContentUpdate(
          instId,
          cand,
          entry?.meta?.slug ?? "",
          entry?.meta?.icon_url ?? null,
          contentKind
        );
        okCount += 1;
        delete remaining[cand.installed_filename];
        onSetKindUpdates(instId, contentKind, { ...remaining });
      } catch {
        errCount += 1;
      }
    }
    setUpdatingAll(false);
    await loadContent(contentKind);
    await onRefreshInstances();
    if (errCount === 0) {
      onToast("success", `Обновлено файлов: ${okCount}`);
    } else {
      onToast("error", `Обновлено: ${okCount}, ошибок: ${errCount}`);
    }
  };

  const handleImportWorldZip = async () => {
    const file = await pickArchiveFile("Выберите ZIP-архив карты Minecraft", ["zip"]);
    if (!file) return;
    setWorldBusy(true);
    try {
      const wName = await api.importWorldZip(instId, file);
      await loadWorlds();
      await onRefreshInstances();
      onToast("success", `Карта «${wName}» импортирована!`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setWorldBusy(false);
    }
  };

  const handleImportWorldFolder = async () => {
    const dir = await pickDirectory("Выберите папку мира Minecraft (с level.dat)");
    if (!dir) return;
    setWorldBusy(true);
    try {
      const wName = await api.importWorldFolder(instId, dir);
      await loadWorlds();
      await onRefreshInstances();
      onToast("success", `Мир «${wName}» импортирован!`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setWorldBusy(false);
    }
  };

  const handleDeleteWorld = async (folderName: string) => {
    try {
      await api.deleteInstanceWorld(instId, folderName);
      setConfirmDeleteWorld(null);
      await loadWorlds();
      await onRefreshInstances();
      onToast("success", `Мир «${folderName}» удалён`);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleOptimize = async () => {
    setOptApplying(true);
    try {
      const res = await api.optimizeInstance(instId);
      await loadOptimization();
      await onRefreshInstances();
      const modCount = res.mods_report?.installed.length ?? 0;
      onToast(
        "success",
        modCount > 0
          ? `Сборка оптимизирована! RAM ${res.plan.recommended_ram_mb} МБ · +${modCount} FPS-модов`
          : `Сборка оптимизирована! RAM ${res.plan.recommended_ram_mb} МБ`
      );
    } catch (err) {
      onToast("error", String(err));
      await loadOptimization();
      await onRefreshInstances();
    } finally {
      setOptApplying(false);
    }
  };

  const handleRevertOptimization = async () => {
    setOptApplying(true);
    try {
      await api.revertOptimization(instId);
      await loadOptimization();
      await onRefreshInstances();
      onToast("success", "Оптимизация (RAM, JVM, options.txt и FPS-моды) откачена");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setOptApplying(false);
    }
  };

  const handlePickIcon = async () => {
    const file = await pickImageFile("Выберите иконку сборки", true);
    if (!file) return;
    try {
      await api.setInstanceIcon(instId, file);
      await onRefreshInstances(true, false);
      onToast("success", "Иконка сборки обновлена");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleClearIcon = async () => {
    try {
      await api.clearInstanceIcon(instId);
      await onRefreshInstances(true, false);
      onToast("info", "Иконка сборки сброшена");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleAutoFetchIcon = async () => {
    setFetchingIcon(true);
    try {
      await api.autoFetchInstanceIcon(instId);
      await onRefreshInstances(true, false);
      onToast("success", `Найдена и установлена обложка для «${instance.config.name}»`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setFetchingIcon(false);
    }
  };

  const handlePickBackground = async () => {
    const file = await pickImageFile("Выберите персональное фото фона сборки", false);
    if (!file) return;
    try {
      await api.setInstanceBackground(instId, file);
      await onRefreshInstances(false, true);
      onToast("success", "Персональный фон сборки установлен!");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleClearBackground = async () => {
    try {
      await api.clearInstanceBackground(instId);
      await onRefreshInstances(false, true);
      onToast("info", "Фон сборки сброшен на общий");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleSaveSettings = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingSettings(true);
    try {
      const loader: ModLoader =
        loaderKind === "vanilla"
          ? { type: "vanilla" }
          : { type: loaderKind, version: loaderVersion.trim() };
      const parsedJvm = jvmArgs
        .split(/\s+/)
        .map((s) => s.trim())
        .filter(Boolean);
      await api.updateInstance({
        id: instId,
        name: name.trim(),
        mc_version: mcVersion.trim(),
        loader,
        memory_mb: useCustomMem ? Math.max(512, Math.min(65536, memoryMb)) : null,
        java_path: javaPath.trim() ? javaPath.trim() : null,
        jvm_args: parsedJvm,
        prefer_discrete_gpu: preferDiscreteGpu,
      });
      await onRefreshInstances();
      onToast("success", "Настройки сборки сохранены");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setSavingSettings(false);
    }
  };

  const handleDuplicate = async () => {
    if (!dupName.trim()) return;
    try {
      const dup = await api.duplicateInstance(instId, dupName.trim());
      setShowDupBox(false);
      setDupName("");
      await onRefreshInstances(true, true);
      onToast("success", `Создана копия «${dup.config.name}»`);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleDeleteInstance = async () => {
    try {
      await api.deleteInstance(instId);
      setConfirmDeleteInst(false);
      onClose();
      await onRefreshInstances();
      onToast("success", `Сборка «${instance.config.name}» удалена`);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const drawerTabs: {
    id: DrawerTab;
    label: string;
    icon: typeof Package;
    badge?: string;
    badgeTone?: "red" | "green" | "muted";
  }[] = [
    {
      id: "content",
      label: "Контент",
      icon: Package,
      badge:
        conflicts.length > 0
          ? `!${conflicts.length}`
          : totalUpdatesAllKinds > 0
          ? `↑${totalUpdatesAllKinds}`
          : String(instance.mods_count + instance.resourcepacks_count + instance.shaders_count),
      badgeTone:
        conflicts.length > 0 ? "red" : totalUpdatesAllKinds > 0 ? "green" : "muted",
    },
    {
      id: "worlds",
      label: "Миры",
      icon: Globe,
      badge: String(instance.worlds_count),
      badgeTone: "muted",
    },
    {
      id: "optimization",
      label: "Оптимизация",
      icon: Sparkles,
      badge: instance.is_optimized ? "✓" : undefined,
      badgeTone: "green",
    },
    { id: "settings", label: "Настройки", icon: SlidersHorizontal },
  ];

  const updateCount = Object.keys(updates).length;

  return (
    <section className="animate-drawer-in flex-1 min-w-0 h-full rounded-[22px] glass-surface flex flex-col overflow-hidden">
      {/* Drawer Header */}
      <div className="px-4 py-3 border-b border-white/10 flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-1.5 bg-black/30 rounded-xl p-1 border border-white/[0.06] overflow-x-auto">
          {drawerTabs.map((t) => {
            const Icon = t.icon;
            const active = activeTab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => onSelectTab(t.id)}
                className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold transition whitespace-nowrap cursor-pointer ${
                  active
                    ? "bg-amber-500/25 border border-amber-400/45 text-amber-100"
                    : "border border-transparent text-slate-300 hover:text-white hover:bg-white/[0.06]"
                }`}
              >
                <Icon className={`w-3.5 h-3.5 ${active ? "text-amber-300" : "text-slate-400"}`} />
                <span>{t.label}</span>
                {t.badge && (
                  <span
                    className={`px-1.5 py-0.2 rounded-md text-[10px] font-bold ${
                      t.badgeTone === "red"
                        ? "bg-red-500/25 text-red-300 border border-red-400/40"
                        : t.badgeTone === "green"
                        ? "bg-emerald-500/20 text-emerald-300"
                        : "bg-white/10 text-slate-300"
                    }`}
                  >
                    {t.badge}
                  </span>
                )}
              </button>
            );
          })}
        </div>

        <button
          type="button"
          onClick={onClose}
          className="p-1.5 rounded-xl bg-white/[0.05] hover:bg-white/12 border border-white/10 text-slate-300 hover:text-white transition cursor-pointer shrink-0"
          title="Закрыть панель (Esc)"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Drawer Body */}
      <div className="flex-1 overflow-y-auto p-4 space-y-3">
        {/* ================= TAB 1: CONTENT ================= */}
        {activeTab === "content" && (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <div className="flex items-center gap-1 bg-black/30 rounded-xl p-1 border border-white/[0.06]">
                {INSTANCE_CONTENT_KINDS.map((k) => {
                  const count =
                    k.id === "mods"
                      ? instance.mods_count
                      : k.id === "resource_packs"
                      ? instance.resourcepacks_count
                      : instance.shaders_count;
                  const kindUpdates = Object.keys(instanceUpdatesByKind[k.id] ?? {}).length;
                  const active = contentKind === k.id;
                  return (
                    <button
                      key={k.id}
                      type="button"
                      onClick={() => setContentKind(k.id)}
                      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs font-semibold transition cursor-pointer ${
                        active
                          ? "bg-white/14 text-white"
                          : "text-slate-400 hover:text-slate-200"
                      }`}
                    >
                      <span>
                        {k.label} ({count})
                      </span>
                      {kindUpdates > 0 && (
                        <span className="px-1.5 py-0 rounded-full bg-emerald-500/25 border border-emerald-400/40 text-emerald-300 text-[10px] font-bold">
                          ↑{kindUpdates}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>

              <input
                type="text"
                value={contentFilter}
                onChange={(e) => setContentFilter(e.target.value)}
                placeholder="Фильтр..."
                className="flex-1 min-w-[140px] px-3 py-1.5 rounded-xl bg-black/35 border border-white/10 text-xs text-white placeholder-slate-500 focus:outline-none focus:border-amber-400/50"
              />

              <button
                type="button"
                onClick={() => onOpenCatalogFor(contentKind)}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-semibold text-xs transition cursor-pointer"
              >
                <Plus className="w-3.5 h-3.5" />
                Добавить из каталога
              </button>

              {contentKind === "mods" && instance.config.loader.type !== "vanilla" && (
                <button
                  type="button"
                  disabled={skinsBusy}
                  onClick={handleInstallSkinsPreset}
                  className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-200 text-xs font-medium transition cursor-pointer disabled:opacity-50"
                >
                  <User className="w-3.5 h-3.5 text-emerald-400" />
                  {skinsBusy ? "Установка..." : "Скины (CSL)"}
                </button>
              )}

              {entries.length > 0 && (
                <button
                  type="button"
                  disabled={checkingUpdates || updatingAll}
                  onClick={handleCheckUpdates}
                  className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-200 text-xs font-medium transition cursor-pointer disabled:opacity-50"
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdates ? "animate-spin" : ""}`} />
                  {checkingUpdates ? "Проверка..." : "Обновления"}
                </button>
              )}

              {updateCount > 0 && (
                <button
                  type="button"
                  disabled={updatingAll}
                  onClick={handleApplyAllUpdates}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 text-xs font-semibold transition cursor-pointer disabled:opacity-50"
                >
                  <Download className="w-3.5 h-3.5" />
                  {updatingAll ? "Обновление..." : `Обновить всё (${updateCount})`}
                </button>
              )}
            </div>

            {/* Vanilla -> Fabric 1-click switch card */}
            {contentKind === "mods" && instance.config.loader.type === "vanilla" && (
              <div className="rounded-xl bg-purple-500/12 border border-purple-400/30 p-3.5 flex items-center justify-between gap-3">
                <div className="flex items-center gap-3 min-w-0">
                  <Layers className="w-6 h-6 text-purple-400 shrink-0" />
                  <div className="min-w-0">
                    <div className="text-sm font-semibold text-white">
                      Vanilla не поддерживает моды
                    </div>
                    <div className="text-xs text-slate-300">
                      Переведите сборку на Fabric в один клик (ресурспаки и шейдеры работают и на Vanilla).
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={handleSwitchToFabric}
                  className="px-3.5 py-2 rounded-xl bg-purple-500 hover:bg-purple-400 text-white text-xs font-semibold shrink-0 flex items-center gap-1.5 transition cursor-pointer"
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  Перевести на Fabric
                </button>
              </div>
            )}

            {/* Conflicts Card */}
            {contentKind === "mods" && conflicts.length > 0 && (
              <div className="rounded-xl bg-red-500/12 border border-red-400/35 p-3 space-y-2">
                <div className="flex items-center gap-2 text-xs font-bold text-red-300">
                  <AlertTriangle className="w-4 h-4 shrink-0" />
                  Обнаружены конфликты модов ({conflicts.length})
                </div>
                <div className="space-y-1.5">
                  {conflicts.map((c, idx) => (
                    <div
                      key={idx}
                      className="flex items-center justify-between gap-2 bg-black/25 rounded-lg px-2.5 py-1.5 text-xs"
                    >
                      <div className="min-w-0">
                        <span className="font-semibold text-white">{c.mod_a_name}</span>
                        <span className="text-slate-400"> ↔ </span>
                        <span className="font-semibold text-white">{c.mod_b_name}</span>
                        <div className="text-[11px] text-slate-300">{c.reason}</div>
                      </div>
                      <button
                        type="button"
                        onClick={() => handleToggleEntry(c.mod_a_filename)}
                        className="px-2.5 py-1 rounded-lg bg-red-500/25 hover:bg-red-500/40 text-red-200 text-[11px] font-semibold shrink-0 cursor-pointer"
                      >
                        Выкл
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {/* Content List */}
            {contentLoading ? (
              <div className="py-12 text-center text-xs text-slate-400">Загрузка...</div>
            ) : filteredEntries.length === 0 ? (
              <div className="rounded-2xl bg-white/[0.03] border border-white/[0.07] py-12 px-6 text-center space-y-2.5">
                <Package className="w-9 h-9 text-slate-500 mx-auto" />
                <div className="text-sm font-semibold text-slate-200">
                  {entries.length === 0 ? "Файлов пока нет" : "По фильтру ничего не найдено"}
                </div>
                {entries.length === 0 && (
                  <button
                    type="button"
                    onClick={() => onOpenCatalogFor(contentKind)}
                    className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-semibold text-xs inline-flex items-center gap-1.5 cursor-pointer"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    Открыть каталог
                  </button>
                )}
              </div>
            ) : (
              <div className="space-y-1.5">
                {filteredEntries.map((entry) => {
                  const title = entry.meta?.name || entry.filename;
                  const iconSha = entry.meta?.icon_url ? imageCache[entry.meta.icon_url] : undefined;
                  const cand = updates[entry.filename];
                  return (
                    <div
                      key={entry.filename}
                      className={`flex items-center gap-3 px-3 py-2 rounded-xl border transition ${
                        entry.enabled
                          ? "bg-white/[0.04] border-white/[0.08] hover:bg-white/[0.07]"
                          : "bg-black/25 border-white/[0.04] opacity-60"
                      }`}
                    >
                      {iconSha ? (
                        <img
                          src={kosterUrl(`cached-image/${iconSha}`)}
                          alt={title}
                          className="w-9 h-9 rounded-lg object-cover border border-white/10 shrink-0"
                        />
                      ) : (
                        <div className="w-9 h-9 rounded-lg bg-white/[0.06] border border-white/10 flex items-center justify-center text-xs font-bold text-amber-300 shrink-0">
                          {title.slice(0, 1).toUpperCase()}
                        </div>
                      )}

                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="text-[13px] font-semibold text-white truncate">
                            {title}
                          </span>
                          {entry.meta?.version_number && (
                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-white/8 text-slate-300 shrink-0">
                              v{entry.meta.version_number}
                            </span>
                          )}
                          {entry.meta?.installed_by_optimizer && (
                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-purple-500/20 text-purple-300 shrink-0">
                              FPS
                            </span>
                          )}
                        </div>
                        <div className="text-[11px] text-slate-400 truncate">
                          {entry.filename} · {formatBytes(entry.file_size_bytes)}
                        </div>
                      </div>

                      {cand && (
                        <button
                          type="button"
                          disabled={updatingFile === entry.filename || updatingAll}
                          onClick={() => handleApplySingleUpdate(cand)}
                          className="px-2.5 py-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/35 border border-emerald-400/35 text-emerald-200 text-[11px] font-semibold shrink-0 cursor-pointer"
                        >
                          {updatingFile === entry.filename
                            ? "..."
                            : `Обновить → v${cand.latest_version.version_number}`}
                        </button>
                      )}

                      <button
                        type="button"
                        onClick={() => handleToggleEntry(entry.filename)}
                        className={`px-2.5 py-1 rounded-lg text-[11px] font-semibold border transition shrink-0 cursor-pointer ${
                          entry.enabled
                            ? "bg-emerald-500/18 border-emerald-400/35 text-emerald-300 hover:bg-emerald-500/28"
                            : "bg-white/[0.06] border-white/10 text-slate-400 hover:text-white"
                        }`}
                      >
                        {entry.enabled ? "Вкл" : "Выкл"}
                      </button>

                      <button
                        type="button"
                        onClick={() => handleRemoveEntry(entry.filename)}
                        className="p-1.5 rounded-lg text-slate-400 hover:text-red-400 hover:bg-red-500/15 transition cursor-pointer shrink-0"
                        title="Удалить файл"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
          </>
        )}

        {/* ================= TAB 2: WORLDS ================= */}
        {activeTab === "worlds" && (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={worldBusy}
                onClick={handleImportWorldZip}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50"
              >
                <Archive className="w-3.5 h-3.5" />
                Импорт карты (.zip)
              </button>
              <button
                type="button"
                disabled={worldBusy}
                onClick={handleImportWorldFolder}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-200 text-xs font-medium transition cursor-pointer disabled:opacity-50"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                Импорт папки мира
              </button>
              <div className="flex-1" />
              <button
                type="button"
                onClick={() => void api.openInstanceFolder(instId, "saves")}
                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-white/[0.06] hover:bg-white/12 border border-white/10 text-slate-300 text-xs transition cursor-pointer"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                Папка saves
              </button>
              <button
                type="button"
                onClick={() => void loadWorlds()}
                className="p-1.5 rounded-xl bg-white/[0.06] hover:bg-white/12 border border-white/10 text-slate-300 cursor-pointer"
                title="Обновить список миров"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${worldsLoading ? "animate-spin" : ""}`} />
              </button>
            </div>

            {confirmDeleteWorld && (
              <div className="rounded-xl bg-red-500/15 border border-red-400/35 p-3 flex items-center justify-between gap-3">
                <div className="text-xs text-red-100">
                  Удалить мир <strong>«{confirmDeleteWorld}»</strong> безвозвратно?
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={() => handleDeleteWorld(confirmDeleteWorld)}
                    className="px-3 py-1 rounded-lg bg-red-500 hover:bg-red-400 text-white text-xs font-semibold cursor-pointer"
                  >
                    Да, удалить
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmDeleteWorld(null)}
                    className="px-3 py-1 rounded-lg bg-white/10 hover:bg-white/15 text-slate-200 text-xs cursor-pointer"
                  >
                    Отмена
                  </button>
                </div>
              </div>
            )}

            {worldsLoading ? (
              <div className="py-12 text-center text-xs text-slate-400">Загрузка миров...</div>
            ) : worlds.length === 0 ? (
              <div className="rounded-2xl bg-white/[0.03] border border-white/[0.07] py-12 px-6 text-center space-y-2.5">
                <MapIcon className="w-9 h-9 text-slate-500 mx-auto" />
                <div className="text-sm font-semibold text-slate-200">
                  В этой сборке пока нет сохранённых миров
                </div>
                <div className="text-xs text-slate-400">
                  Запустите Minecraft или импортируйте готовую карту из .zip архива или папки.
                </div>
              </div>
            ) : (
              <div className="space-y-2">
                {worlds.map((w) => (
                  <div
                    key={w.folder_name}
                    className="flex items-center gap-3 p-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] hover:bg-white/[0.07] transition"
                  >
                    {w.icon_path ? (
                      <img
                        src={kosterUrl(`world-icon/${instId}/${w.folder_name}`)}
                        alt={w.folder_name}
                        className="w-12 h-12 rounded-lg object-cover border border-white/12 shrink-0"
                      />
                    ) : (
                      <div className="w-12 h-12 rounded-lg bg-white/[0.06] border border-white/10 flex items-center justify-center shrink-0">
                        <MapIcon className="w-5 h-5 text-slate-400" />
                      </div>
                    )}
                    <div className="min-w-0 flex-1">
                      <div className="text-sm font-semibold text-white truncate">
                        {w.folder_name}
                      </div>
                      <div className="text-xs text-slate-400">
                        {formatBytes(w.size_bytes)}
                        {w.modified_unix ? ` · обновлён ${formatUnixDate(w.modified_unix)}` : ""}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => void api.openWorldFolder(instId, w.folder_name)}
                      className="px-2.5 py-1.5 rounded-lg bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-200 text-xs flex items-center gap-1 cursor-pointer"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                      Папка
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmDeleteWorld(w.folder_name)}
                      className="p-1.5 rounded-lg text-slate-400 hover:text-red-400 hover:bg-red-500/15 transition cursor-pointer"
                      title="Удалить мир"
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </>
        )}

        {/* ================= TAB 3: OPTIMIZATION ================= */}
        {activeTab === "optimization" && (
          <>
            {optLoading || !optPreview ? (
              <div className="py-12 text-center text-xs text-slate-400">
                Анализ характеристик ПК...
              </div>
            ) : (
              <div className="space-y-3">
                {/* Hardware card */}
                <div className="rounded-xl bg-white/[0.04] border border-white/10 p-3.5 space-y-2">
                  <div className="flex items-center justify-between">
                    <div className="flex items-center gap-2 text-sm font-semibold text-white">
                      <Sparkles className="w-4 h-4 text-amber-400" />
                      Профиль вашего ПК
                    </div>
                    <span className="px-2.5 py-0.5 rounded-full bg-amber-500/20 border border-amber-400/35 text-amber-200 text-[11px] font-semibold uppercase">
                      {optPreview.plan.tier}
                    </span>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2 text-xs">
                    <div className="bg-black/25 rounded-lg p-2 border border-white/[0.06]">
                      <div className="text-[10px] text-slate-400">Процессор</div>
                      <div className="text-slate-100 font-medium truncate">
                        {optPreview.hardware.cpu_brand} ({optPreview.hardware.logical_cores} пот.)
                      </div>
                    </div>
                    <div className="bg-black/25 rounded-lg p-2 border border-white/[0.06]">
                      <div className="text-[10px] text-slate-400">ОЗУ</div>
                      <div className="text-slate-100 font-medium">
                        {(optPreview.hardware.total_ram_mb / 1024).toFixed(1)} ГБ
                      </div>
                    </div>
                    <div className="bg-black/25 rounded-lg p-2 border border-white/[0.06]">
                      <div className="text-[10px] text-slate-400">Видеокарта</div>
                      <div className="text-slate-100 font-medium truncate">
                        {optPreview.hardware.primary_gpu?.name ?? "Не определена"}
                      </div>
                    </div>
                  </div>
                </div>

                {/* Up-to-date Optimized Card OR Preview + Apply Card */}
                {optPreview.is_up_to_date && optPreview.backup ? (
                  <div className="rounded-xl bg-gradient-to-br from-emerald-500/15 to-emerald-950/10 border border-emerald-400/35 p-4 space-y-3">
                    <div className="flex items-center gap-3">
                      <div className="w-9 h-9 rounded-xl bg-emerald-500/20 border border-emerald-400/40 flex items-center justify-center shrink-0">
                        <Check className="w-5 h-5 text-emerald-300" />
                      </div>
                      <div>
                        <div className="text-sm font-bold text-white">
                          Сборка оптимизирована под ваш ПК
                        </div>
                        <div className="text-xs text-emerald-200/80">
                          Параметры актуальны для MC {instance.config.mc_version} ·{" "}
                          {instance.config.loader.type}
                        </div>
                      </div>
                    </div>

                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
                      <div className="bg-black/30 rounded-lg p-2">
                        <div className="text-[10px] text-slate-400">Профиль</div>
                        <div className="font-semibold text-white">
                          {optPreview.backup.applied_tier ?? optPreview.plan.tier}
                        </div>
                      </div>
                      <div className="bg-black/30 rounded-lg p-2">
                        <div className="text-[10px] text-slate-400">RAM</div>
                        <div className="font-semibold text-white">
                          {optPreview.backup.applied_ram_mb ?? optPreview.plan.recommended_ram_mb} МБ
                        </div>
                      </div>
                      <div className="bg-black/30 rounded-lg p-2">
                        <div className="text-[10px] text-slate-400">GC</div>
                        <div className="font-semibold text-white">
                          {optPreview.backup.applied_gc ?? "Авто"}
                        </div>
                      </div>
                      <div className="bg-black/30 rounded-lg p-2">
                        <div className="text-[10px] text-slate-400">Прорисовка</div>
                        <div className="font-semibold text-white">
                          {optPreview.backup.applied_render_distance ?? "12"} чанков
                        </div>
                      </div>
                    </div>

                    {optPreview.backup.installed_mod_names.length > 0 && (
                      <div className="space-y-1.5">
                        <div className="text-xs font-semibold text-slate-200">
                          Установленные FPS-моды ({optPreview.backup.installed_mod_names.length})
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          {optPreview.backup.installed_mod_names.map((slug) => (
                            <span
                              key={slug}
                              className="px-2.5 py-0.5 rounded-full bg-purple-500/20 border border-purple-400/35 text-purple-200 text-[11px] font-medium"
                            >
                              {prettyModName(slug)}
                            </span>
                          ))}
                        </div>
                      </div>
                    )}

                    {optPreview.backup.skipped_conflicts.length > 0 && (
                      <div className="text-xs text-amber-200 bg-amber-500/15 border border-amber-400/30 rounded-lg p-2">
                        Пропущено из-за конфликтов:{" "}
                        {optPreview.backup.skipped_conflicts.join(", ")}
                      </div>
                    )}

                    <div className="flex flex-wrap items-center gap-2 pt-1">
                      <button
                        type="button"
                        disabled={optApplying}
                        onClick={handleOptimize}
                        className="px-3.5 py-2 rounded-xl bg-white/10 hover:bg-white/15 border border-white/15 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                      >
                        <RefreshCw className={`w-3.5 h-3.5 ${optApplying ? "animate-spin" : ""}`} />
                        {optApplying ? "Перепроверка..." : "Перепроверить"}
                      </button>
                      <button
                        type="button"
                        disabled={optApplying}
                        onClick={handleRevertOptimization}
                        className="px-3.5 py-2 rounded-xl bg-red-500/18 hover:bg-red-500/30 border border-red-400/35 text-red-200 text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                      >
                        <RotateCcw className="w-3.5 h-3.5" />
                        Откатить всё
                      </button>
                    </div>
                  </div>
                ) : (
                  <div className="rounded-xl bg-white/[0.04] border border-white/10 p-4 space-y-3">
                    <div className="text-sm font-bold text-white">
                      Рекомендуемый план оптимизации
                    </div>
                    <ul className="space-y-1 text-xs text-slate-300 list-disc pl-4">
                      {optPreview.plan.summary_notes.map((n, i) => (
                        <li key={i}>{n}</li>
                      ))}
                    </ul>
                    {optPreview.recommended_mods.length > 0 && (
                      <div className="space-y-1.5">
                        <div className="text-xs font-semibold text-slate-200">
                          Будут подобраны FPS-моды (без дублей и конфликтов):
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          {optPreview.recommended_mods.map((m) => (
                            <span
                              key={m.slug}
                              className="px-2.5 py-0.5 rounded-full bg-purple-500/15 border border-purple-400/30 text-purple-200 text-[11px]"
                              title={m.reason}
                            >
                              {prettyModName(m.slug)}
                            </span>
                          ))}
                        </div>
                      </div>
                    )}
                    <div className="flex items-center gap-2 pt-1">
                      <button
                        type="button"
                        disabled={optApplying}
                        onClick={handleOptimize}
                        className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                      >
                        <Sparkles className="w-4 h-4" />
                        {optApplying
                          ? "Применение и подбор FPS-модов..."
                          : "Оптимизировать под мой ПК"}
                      </button>
                      {optPreview.backup && (
                        <button
                          type="button"
                          disabled={optApplying}
                          onClick={handleRevertOptimization}
                          className="px-3.5 py-2 rounded-xl bg-white/10 hover:bg-white/15 text-slate-200 text-xs font-medium flex items-center gap-1.5 cursor-pointer"
                        >
                          <RotateCcw className="w-3.5 h-3.5" />
                          Откатить
                        </button>
                      )}
                    </div>
                  </div>
                )}
              </div>
            )}
          </>
        )}

        {/* ================= TAB 4: INSTANCE SETTINGS ================= */}
        {activeTab === "settings" && (
          <form onSubmit={handleSaveSettings} className="space-y-3.5">
            {/* Icon & Personal Background Photo */}
            <div className="grid grid-cols-1 xl:grid-cols-2 gap-3">
              <div className="rounded-xl bg-black/30 border border-white/10 p-3 flex items-center gap-3">
                <InstanceTile
                  instance={instance}
                  instanceId={instance.config.id}
                  instanceName={instance.config.name}
                  size={50}
                  iconRev={iconRev}
                />
                <div className="min-w-0 flex-1">
                  <div className="text-xs font-semibold text-white">Иконка сборки</div>
                  <div className="text-[11px] text-slate-400">PNG/JPG/WebP/SVG до 4 МБ</div>
                  <div className="flex flex-wrap items-center gap-1.5 mt-1.5">
                    <button
                      type="button"
                      onClick={handlePickIcon}
                      className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-white/15 text-white text-[11px] font-medium flex items-center gap-1 cursor-pointer"
                    >
                      <ImageIcon className="w-3 h-3" />
                      Выбрать…
                    </button>
                    <button
                      type="button"
                      disabled={fetchingIcon}
                      onClick={() => void handleAutoFetchIcon()}
                      className="px-2.5 py-1 rounded-lg bg-amber-500/18 hover:bg-amber-500/28 border border-amber-400/35 disabled:opacity-50 text-amber-200 text-[11px] font-medium flex items-center gap-1 cursor-pointer"
                      title="Найти родную обложку сборки в Modrinth / CurseForge по названию"
                    >
                      <Sparkles className={`w-3 h-3 ${fetchingIcon ? "animate-spin" : ""}`} />
                      {fetchingIcon ? "Поиск…" : "Найти обложку"}
                    </button>
                    {instance.has_icon && (
                      <button
                        type="button"
                        onClick={handleClearIcon}
                        className="px-2 py-1 rounded-lg text-slate-400 hover:text-red-300 text-[11px] cursor-pointer"
                      >
                        Сбросить
                      </button>
                    )}
                  </div>
                </div>
              </div>

              <div className="rounded-xl bg-black/30 border border-white/10 p-3 flex items-center gap-3">
                <div className="w-16 h-12 rounded-lg overflow-hidden border border-white/15 bg-slate-900 shrink-0 flex items-center justify-center">
                  {instance.has_background ? (
                    <img
                      src={kosterUrl(`instance-bg/${instId}`, bgRev)}
                      alt="Фон сборки"
                      className="w-full h-full object-cover"
                    />
                  ) : (
                    <Wallpaper className="w-5 h-5 text-slate-500" />
                  )}
                </div>
                <div className="min-w-0 flex-1">
                  <div className="text-xs font-semibold text-white">Персональный фон</div>
                  <div className="text-[11px] text-slate-400">
                    {instance.has_background
                      ? "Своё фото (PNG/JPG/WebP/AVIF)"
                      : "Используется общий фон"}
                  </div>
                  <div className="flex items-center gap-1.5 mt-1.5">
                    <button
                      type="button"
                      onClick={handlePickBackground}
                      className="px-2.5 py-1 rounded-lg bg-amber-500/20 hover:bg-amber-500/30 border border-amber-400/35 text-amber-200 text-[11px] font-medium flex items-center gap-1 cursor-pointer"
                    >
                      <Wallpaper className="w-3 h-3" />
                      Своё фото…
                    </button>
                    {instance.has_background && (
                      <button
                        type="button"
                        onClick={handleClearBackground}
                        className="px-2 py-1 rounded-lg text-slate-400 hover:text-red-300 text-[11px] cursor-pointer"
                      >
                        На общий
                      </button>
                    )}
                  </div>
                </div>
              </div>
            </div>

            {/* Name + MC Version */}
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="block text-[11px] font-medium text-slate-400 mb-1">
                  Название сборки
                </label>
                <input
                  type="text"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-black/35 border border-white/12 text-sm text-white focus:outline-none focus:border-amber-400/60"
                />
              </div>

              <div>
                <div className="flex items-center justify-between mb-1">
                  <label className="text-[11px] font-medium text-slate-400">
                    Версия Minecraft
                  </label>
                  <label className="flex items-center gap-1 text-[11px] text-slate-400 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={showSnapshots}
                      onChange={(e) => setShowSnapshots(e.target.checked)}
                      className="accent-amber-500"
                    />
                    Снапшоты
                  </label>
                </div>
                <select
                  value={mcVersion}
                  onChange={(e) => {
                    setMcVersion(e.target.value);
                    setLoaderVersion("");
                  }}
                  className="w-full px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-sm text-white focus:outline-none focus:border-amber-400/60"
                >
                  {mcOptions.map((v) => (
                    <option key={v} value={v}>
                      {v}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            {/* Loader */}
            <div className="space-y-2">
              <label className="block text-[11px] font-medium text-slate-400">
                Загрузчик модов
              </label>
              <div className="flex flex-wrap gap-1.5">
                {(
                  [
                    { id: "vanilla", label: "Vanilla" },
                    { id: "fabric", label: "Fabric" },
                    { id: "neo_forge", label: "NeoForge" },
                    { id: "forge", label: "Forge" },
                  ] as { id: LoaderKind; label: string }[]
                ).map((l) => (
                  <button
                    key={l.id}
                    type="button"
                    onClick={() => {
                      setLoaderKind(l.id);
                      setLoaderVersion("");
                    }}
                    className={`px-3 py-1.5 rounded-xl text-xs font-semibold border transition cursor-pointer ${
                      loaderKind === l.id
                        ? "bg-amber-500/25 border-amber-400/50 text-amber-100"
                        : "bg-white/[0.04] border-white/10 text-slate-300 hover:bg-white/10"
                    }`}
                  >
                    {l.label}
                  </button>
                ))}
              </div>

              {loaderKind !== "vanilla" && (
                <select
                  value={loaderVersion}
                  onChange={(e) => setLoaderVersion(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white focus:outline-none focus:border-amber-400/60"
                >
                  <option value="">
                    {loaderVersionsLoading ? "Загрузка версий..." : "Авто (рекомендуемая)"}
                  </option>
                  {loaderVersion && !loaderVersions.includes(loaderVersion) && (
                    <option value={loaderVersion}>{loaderVersion}</option>
                  )}
                  {loaderVersions.map((lv) => (
                    <option key={lv} value={lv}>
                      {lv}
                    </option>
                  ))}
                </select>
              )}
            </div>

            {/* RAM */}
            <div className="rounded-xl bg-black/25 border border-white/[0.07] p-3 space-y-2">
              <label className="flex items-center gap-2 text-xs text-slate-200 cursor-pointer">
                <input
                  type="checkbox"
                  checked={useCustomMem}
                  onChange={(e) => setUseCustomMem(e.target.checked)}
                  className="accent-amber-500"
                />
                Свой лимит ОЗУ (глобальный: {config.default_memory_mb} МБ)
              </label>
              {useCustomMem && (
                <div className="flex items-center gap-3">
                  <input
                    type="range"
                    min={512}
                    max={16384}
                    step={256}
                    value={Math.min(16384, Math.max(512, memoryMb))}
                    onChange={(e) => setMemoryMb(Number(e.target.value))}
                    className="flex-1 accent-amber-500"
                  />
                  <input
                    type="number"
                    min={512}
                    max={65536}
                    value={memoryMb}
                    onChange={(e) => setMemoryMb(Number(e.target.value) || 4096)}
                    className="w-24 px-2.5 py-1 rounded-lg bg-black/40 border border-white/12 text-xs text-white text-right"
                  />
                  <span className="text-xs text-slate-400">МБ</span>
                </div>
              )}
              {instance.mods_count >= 150 &&
                (useCustomMem ? memoryMb : config.default_memory_mb) < 6144 && (
                  <div className="flex items-center justify-between gap-2 rounded-lg bg-amber-500/14 border border-amber-400/35 px-2.5 py-1.5 text-[11px] text-amber-200">
                    <span className="flex items-center gap-1.5">
                      <AlertTriangle className="w-3.5 h-3.5 text-amber-300 shrink-0" />
                      Для 150+ модов рекомендуем 8 ГБ ОЗУ
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setUseCustomMem(true);
                        setMemoryMb(8192);
                      }}
                      className="px-2 py-0.5 rounded-md bg-amber-500/25 hover:bg-amber-500/35 border border-amber-400/40 text-amber-100 font-semibold shrink-0 cursor-pointer"
                    >
                      Поставить 8 ГБ
                    </button>
                  </div>
                )}
            </div>

            {/* JVM & Java */}
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="block text-[11px] font-medium text-slate-400 mb-1">
                  Аргументы JVM
                </label>
                <input
                  type="text"
                  value={jvmArgs}
                  onChange={(e) => setJvmArgs(e.target.value)}
                  placeholder="-XX:+UseZGC"
                  className="w-full px-3 py-2 rounded-xl bg-black/35 border border-white/12 text-xs text-white placeholder-slate-500"
                />
              </div>
              <div>
                <label className="block text-[11px] font-medium text-slate-400 mb-1">
                  Свой путь к Java (пусто = авто)
                </label>
                <input
                  type="text"
                  value={javaPath}
                  onChange={(e) => setJavaPath(e.target.value)}
                  placeholder="Авто (Adoptium / система)"
                  className="w-full px-3 py-2 rounded-xl bg-black/35 border border-white/12 text-xs text-white placeholder-slate-500"
                />
              </div>
            </div>

            {(platformOs === "linux" || hardware?.has_hybrid_graphics) && (
              <label className="flex items-center gap-2 text-xs text-slate-200 cursor-pointer">
                <input
                  type="checkbox"
                  checked={preferDiscreteGpu}
                  onChange={(e) => setPreferDiscreteGpu(e.target.checked)}
                  className="accent-amber-500"
                />
                Предпочитать дискретную видеокарту (Linux PRIME)
              </label>
            )}

            {/* Save + Duplicate + Delete */}
            <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-white/10">
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => {
                    setShowDupBox((v) => !v);
                    setDupName(`${instance.config.name} (копия)`);
                  }}
                  className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-200 text-xs flex items-center gap-1.5 cursor-pointer"
                >
                  <Copy className="w-3.5 h-3.5" />
                  Дублировать
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmDeleteInst((v) => !v)}
                  className="px-3 py-1.5 rounded-xl bg-red-500/15 hover:bg-red-500/28 border border-red-400/30 text-red-300 text-xs flex items-center gap-1.5 cursor-pointer"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  Удалить
                </button>
              </div>

              <button
                type="submit"
                disabled={savingSettings}
                className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
              >
                <Save className="w-3.5 h-3.5" />
                {savingSettings ? "Сохранение..." : "Сохранить"}
              </button>
            </div>

            {showDupBox && (
              <div className="rounded-xl bg-white/[0.05] border border-white/12 p-3 flex items-center gap-2">
                <input
                  type="text"
                  value={dupName}
                  onChange={(e) => setDupName(e.target.value)}
                  placeholder="Название копии"
                  className="flex-1 px-3 py-1.5 rounded-lg bg-black/40 border border-white/12 text-xs text-white"
                />
                <button
                  type="button"
                  onClick={handleDuplicate}
                  className="px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 text-slate-950 text-xs font-semibold cursor-pointer"
                >
                  Создать копию
                </button>
              </div>
            )}

            {confirmDeleteInst && (
              <div className="rounded-xl bg-red-500/15 border border-red-400/35 p-3 flex items-center justify-between gap-3">
                <div className="text-xs text-red-100">
                  Удалить сборку <strong>«{instance.config.name}»</strong> со всеми модами и мирами?
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={handleDeleteInstance}
                    className="px-3 py-1.5 rounded-lg bg-red-500 hover:bg-red-400 text-white text-xs font-semibold cursor-pointer"
                  >
                    Да, удалить
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmDeleteInst(false)}
                    className="px-3 py-1.5 rounded-lg bg-white/10 text-slate-200 text-xs cursor-pointer"
                  >
                    Отмена
                  </button>
                </div>
              </div>
            )}
          </form>
        )}
      </div>
    </section>
  );
}
