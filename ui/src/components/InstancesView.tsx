import {
  AlertTriangle,
  Check,
  Download,
  FolderOpen,
  Globe,
  Package,
  Play,
  Plus,
  SlidersHorizontal,
  Sparkles,
  Square,
} from "lucide-react";
import { api, pickImageFile } from "../api";
import type {
  AppConfig,
  ContentKind,
  DrawerTab,
  HardwareProfile,
  InstanceSummary,
  ModUpdateCandidate,
} from "../types";
import { formatModsCount, loaderShortName } from "../types";
import { CampfireLogo } from "./CampfireLogo";
import { InstanceDrawer } from "./InstanceDrawer";
import { InstanceTile } from "./InstanceTile";

interface InstancesViewProps {
  instances: InstanceSummary[];
  selectedInstance: InstanceSummary | null;
  onSelectInstance: (id: string) => void;
  drawerTab: DrawerTab | null;
  onSetDrawerTab: (tab: DrawerTab | null) => void;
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
  onOpenCreateModal: () => void;
  onOpenImportModal: (initialTab?: "launchers" | "modpack" | "world") => void;
  onOpenCatalogFor: (kind: ContentKind) => void;
  onLaunch: (id: string) => void;
  onStopLaunch: () => void;
  launchState:
    | { status: "idle" }
    | { status: "preparing"; instanceId: string; stage: string; current: number; total: number }
    | { status: "running"; instanceId: string; pid: number };
  selectedConflictsCount: number;
  instanceUpdates: Record<string, Partial<Record<ContentKind, Record<string, ModUpdateCandidate>>>>;
  onSetKindUpdates: (
    instanceId: string,
    kind: ContentKind,
    map: Record<string, ModUpdateCandidate>
  ) => void;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
  contentRefreshTick: number;
}

export function InstancesView({
  instances,
  selectedInstance,
  onSelectInstance,
  drawerTab,
  onSetDrawerTab,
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
  onOpenCreateModal,
  onOpenImportModal,
  onOpenCatalogFor,
  onLaunch,
  onStopLaunch,
  launchState,
  selectedConflictsCount,
  instanceUpdates,
  onSetKindUpdates,
  onToast,
  contentRefreshTick,
}: InstancesViewProps) {
  const countUpdatesFor = (instId: string) => {
    const byKind = instanceUpdates[instId];
    if (!byKind) return 0;
    return (
      Object.keys(byKind.mods ?? {}).length +
      Object.keys(byKind.resource_packs ?? {}).length +
      Object.keys(byKind.shaders ?? {}).length
    );
  };

  const selectedUpdatesCount = selectedInstance ? countUpdatesFor(selectedInstance.config.id) : 0;
  const isAnyLaunchActive = launchState.status !== "idle";
  const isSelectedActive =
    selectedInstance !== null &&
    launchState.status !== "idle" &&
    launchState.instanceId === selectedInstance.config.id;
  const activeLaunchInst =
    launchState.status !== "idle"
      ? instances.find((i) => i.config.id === launchState.instanceId) ?? null
      : null;
  const activeInstName = activeLaunchInst?.config.name ?? "сборка";

  const toggleDrawer = (tab: DrawerTab) => {
    onSetDrawerTab(drawerTab === tab ? null : tab);
  };

  const handleQuickPickIcon = async () => {
    if (!selectedInstance) return;
    const file = await pickImageFile("Выберите иконку сборки", true);
    if (!file) return;
    try {
      await api.setInstanceIcon(selectedInstance.config.id, file);
      await onRefreshInstances(true, false);
      onToast("success", "Иконка сборки обновлена");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const progressRatio =
    launchState.status === "preparing" && launchState.total > 0
      ? Math.min(100, Math.round((launchState.current / launchState.total) * 100))
      : launchState.status === "preparing"
      ? 15
      : 0;

  return (
    <div className="relative z-10 flex-1 min-h-0 flex flex-col px-3 lg:px-4 pt-3 lg:pt-4 pb-3.5 lg:pb-4 gap-3.5">
      {/* Main Horizontal Area: Floating Left Glass Sidebar + Open Campfire OR Sliding Right Drawer */}
      <div className="flex-1 min-h-0 flex gap-3.5 lg:gap-4">
        {/* Left Glass Column: МОИ СБОРКИ (floats cleanly via self-start max-h-full) */}
        <aside className="w-[258px] lg:w-[296px] xl:w-[318px] shrink-0 self-start max-h-full rounded-[22px] glass-surface flex flex-col overflow-hidden">
          <div className="px-4 py-3.5 border-b border-white/[0.08] flex items-center justify-between gap-2 shrink-0">
            <div className="flex items-center gap-2">
              <span className="text-[11px] font-bold tracking-[0.14em] text-slate-300 uppercase">
                МОИ СБОРКИ
              </span>
              <span className="px-2 py-0.5 rounded-full bg-white/10 text-[11px] font-bold text-white">
                {instances.length}
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => onOpenImportModal("launchers")}
                className="w-8 h-8 rounded-xl bg-white/[0.07] hover:bg-white/14 border border-white/10 text-slate-200 flex items-center justify-center transition cursor-pointer"
                title="Импорт из лаунчера / .mrpack / карты"
              >
                <Download className="w-4 h-4" />
              </button>
              <button
                type="button"
                onClick={onOpenCreateModal}
                className="w-8 h-8 rounded-xl bg-amber-500/25 hover:bg-amber-500/40 border border-amber-400/45 text-amber-200 flex items-center justify-center transition cursor-pointer"
                title="Новая сборка"
              >
                <Plus className="w-4 h-4" />
              </button>
            </div>
          </div>

          <div className="overflow-y-auto p-2.5 space-y-2">
            {instances.length === 0 ? (
              <div className="flex flex-col items-center justify-center text-center px-4 py-8 space-y-3">
                <CampfireLogo size={48} />
                <div className="text-sm font-bold text-white">Пока нет сборок</div>
                <p className="text-xs text-slate-400 leading-relaxed">
                  Создайте первую сборку, импортируйте из TLauncher / Prism или выберите модпак в Каталоге.
                </p>
                <div className="flex flex-col gap-2 w-full pt-1">
                  <button
                    type="button"
                    onClick={onOpenCreateModal}
                    className="w-full py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <Plus className="w-4 h-4" />
                    Новая сборка
                  </button>
                  <button
                    type="button"
                    onClick={() => onOpenImportModal("launchers")}
                    className="w-full py-2 rounded-xl bg-white/[0.08] hover:bg-white/14 border border-white/10 text-slate-200 font-semibold text-xs flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <Download className="w-3.5 h-3.5" />
                    Импорт
                  </button>
                </div>
              </div>
            ) : (
              instances.map((inst) => {
                const isSelected = selectedInstance?.config.id === inst.config.id;
                const isRunningThis =
                  launchState.status !== "idle" && launchState.instanceId === inst.config.id;
                const instUpdateCount = countUpdatesFor(inst.config.id);
                return (
                  <button
                    key={inst.config.id}
                    type="button"
                    onClick={() => onSelectInstance(inst.config.id)}
                    className={`w-full text-left p-2.5 rounded-2xl border transition-all duration-150 flex items-center gap-3 cursor-pointer ${
                      isSelected
                        ? "glass-card-active"
                        : "border-white/[0.06] bg-white/[0.03] hover:bg-white/[0.07] hover:border-white/15"
                    }`}
                  >
                    <InstanceTile
                      instance={inst}
                      instanceId={inst.config.id}
                      instanceName={inst.config.name}
                      size={46}
                      iconRev={iconRev}
                    />
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex items-center gap-1.5">
                        <span className="text-[13.5px] font-bold text-white truncate">
                          {inst.config.name}
                        </span>
                        {isRunningThis && launchState.status === "preparing" && (
                          <span className="px-1.5 py-0.5 rounded-full bg-amber-500/20 border border-amber-400/40 text-[10px] font-mono font-bold text-amber-200 shrink-0">
                            {progressRatio}%
                          </span>
                        )}
                        {isRunningThis && launchState.status === "running" && (
                          <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse shrink-0 shadow-[0_0_8px_rgba(52,211,153,0.9)]" />
                        )}
                      </div>
                      <div className="text-[11px] text-slate-300/85 truncate">
                        MC {inst.config.mc_version} · {loaderShortName(inst.config.loader)}
                        {inst.mods_count > 0 ? ` · ${formatModsCount(inst.mods_count)}` : ""}
                      </div>
                      {(inst.is_optimized || instUpdateCount > 0) && (
                        <div className="flex flex-wrap items-center gap-1.5">
                          {inst.is_optimized && (
                            <div className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/18 border border-emerald-400/35 text-[10px] font-semibold text-emerald-300">
                              <Check className="w-2.5 h-2.5" />
                              Оптимизировано
                            </div>
                          )}
                          {instUpdateCount > 0 && (
                            <div className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-sky-500/20 border border-sky-400/40 text-[10px] font-semibold text-sky-200">
                              ↑ {instUpdateCount} обн.
                            </div>
                          )}
                        </div>
                      )}
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </aside>

        {/* Center / Right: Open Campfire Scene OR Sliding Glass Drawer */}
        {selectedInstance && drawerTab ? (
          <InstanceDrawer
            instance={selectedInstance}
            activeTab={drawerTab}
            onSelectTab={(t) => onSetDrawerTab(t)}
            onClose={() => onSetDrawerTab(null)}
            config={config}
            hardware={hardware}
            platformOs={platformOs}
            mcReleases={mcReleases}
            mcAllVersions={mcAllVersions}
            iconRev={iconRev}
            bgRev={bgRev}
            imageCache={imageCache}
            onRegisterImages={onRegisterImages}
            onRefreshInstances={onRefreshInstances}
            onOpenCatalogFor={onOpenCatalogFor}
            onToast={onToast}
            contentRefreshTick={contentRefreshTick}
            instanceUpdatesByKind={instanceUpdates[selectedInstance.config.id] ?? {}}
            onSetKindUpdates={onSetKindUpdates}
          />
        ) : (
          <div className="flex-1 min-w-0" />
        )}
      </div>

      {/* Bottom Compact Centered Floating Launch Dock (VisionOS reference capsule) */}
      {selectedInstance && (
        <div className="relative w-full max-w-[760px] mx-auto rounded-[20px] glass-dock px-3.5 lg:px-4 py-2.5 overflow-hidden shrink-0">
          <div className="flex items-center justify-between gap-2.5 lg:gap-4">
            {/* Left: Clickable Icon + Clean Instance Metadata + RAM Pill */}
            <div className="flex items-center gap-2.5 lg:gap-3 min-w-0 flex-1">
              <button
                type="button"
                onClick={handleQuickPickIcon}
                className="group relative rounded-xl transition hover:scale-[1.04] cursor-pointer shrink-0"
                title="Нажмите, чтобы сменить иконку сборки"
              >
                <InstanceTile
                  instance={selectedInstance}
                  instanceId={selectedInstance.config.id}
                  instanceName={selectedInstance.config.name}
                  size={42}
                  iconRev={iconRev}
                />
              </button>
              <div className="min-w-0 flex-1">
                <h2 className="text-[15px] font-bold text-white truncate leading-tight">
                  {selectedInstance.config.name}
                </h2>
                <div className="flex items-center gap-1.5 text-[11.5px] text-slate-300/90 mt-0.5 flex-wrap">
                  <span>MC {selectedInstance.config.mc_version}</span>
                  <span className="text-slate-500">·</span>
                  <span>{loaderShortName(selectedInstance.config.loader)}</span>
                  <span className="text-slate-500">·</span>
                  <button
                    type="button"
                    onClick={() => toggleDrawer("content")}
                    className="text-amber-300 hover:text-amber-200 font-semibold underline decoration-amber-400/40 underline-offset-2 cursor-pointer"
                  >
                    {formatModsCount(selectedInstance.mods_count)}
                  </button>
                  <span className="hidden sm:inline-flex items-center px-2 py-0.5 rounded-full bg-white/[0.08] border border-white/10 text-[10.5px] font-medium text-slate-200 ml-0.5">
                    {((selectedInstance.config.memory_mb ?? config.default_memory_mb) / 1024).toFixed(1)} ГБ ОЗУ
                  </span>
                  {selectedInstance.mods_count >= 150 &&
                    (selectedInstance.config.memory_mb ?? config.default_memory_mb) < 6144 && (
                      <button
                        type="button"
                        onClick={() => onSetDrawerTab("settings")}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-amber-500/18 hover:bg-amber-500/28 border border-amber-400/40 text-[10px] font-semibold text-amber-200 transition cursor-pointer"
                        title="Откройте настройки сборки или автооптимизацию, чтобы выделить 8 ГБ ОЗУ"
                      >
                        <AlertTriangle className="w-2.5 h-2.5 shrink-0" />
                        Для 150+ модов рекомендуем 8 ГБ ОЗУ
                      </button>
                    )}
                </div>
              </div>
            </div>

            {/* Center/Right: 5 Separate Glass Icon Buttons (no black wrapper box) */}
            <div className="flex items-center gap-1.5 shrink-0">
              <DockIconButton
                active={false}
                onClick={() => void api.openInstanceFolder(selectedInstance.config.id)}
                title="Открыть папку сборки"
              >
                <FolderOpen className="w-4 h-4" />
              </DockIconButton>
              <DockIconButton
                active={drawerTab === "content"}
                onClick={() => toggleDrawer("content")}
                title={
                  selectedUpdatesCount > 0
                    ? `Контент (доступно обновлений: ${selectedUpdatesCount})`
                    : "Контент (Моды, Ресурспаки, Шейдеры)"
                }
                badge={
                  selectedConflictsCount > 0
                    ? `!${selectedConflictsCount}`
                    : selectedUpdatesCount > 0
                    ? `↑${selectedUpdatesCount}`
                    : undefined
                }
                badgeTone={selectedConflictsCount > 0 ? "red" : "green"}
              >
                <Package className="w-4 h-4" />
              </DockIconButton>
              <DockIconButton
                active={drawerTab === "worlds"}
                onClick={() => toggleDrawer("worlds")}
                title={`Миры (${selectedInstance.worlds_count})`}
              >
                <Globe className="w-4 h-4" />
              </DockIconButton>
              <DockIconButton
                active={drawerTab === "optimization"}
                onClick={() => toggleDrawer("optimization")}
                title="Оптимизация под ваш ПК"
                badge={selectedInstance.is_optimized ? "✓" : undefined}
                badgeTone="green"
              >
                <Sparkles
                  className={`w-4 h-4 ${selectedInstance.is_optimized ? "text-emerald-400" : ""}`}
                />
              </DockIconButton>
              <DockIconButton
                active={drawerTab === "settings"}
                onClick={() => toggleDrawer("settings")}
                title="Настройки сборки (иконка, фон, RAM, JVM)"
              >
                <SlidersHorizontal className="w-4 h-4" />
              </DockIconButton>
            </div>

            {/* Right: Juicy Neon Emerald PLAY / Red STOP Button */}
            <div className="shrink-0">
              {isSelectedActive ? (
                <button
                  type="button"
                  onClick={onStopLaunch}
                  className="px-5 lg:px-7 py-2.5 rounded-xl bg-gradient-to-r from-red-500 to-rose-600 hover:brightness-110 text-white font-bold text-xs lg:text-sm tracking-wide shadow-[0_0_24px_rgba(239,68,68,0.45)] flex items-center gap-2 transition cursor-pointer"
                >
                  <Square className="w-3.5 h-3.5 lg:w-4 lg:h-4 fill-current" />
                  <span>СТОП</span>
                </button>
              ) : (
                <button
                  type="button"
                  disabled={isAnyLaunchActive}
                  onClick={() => onLaunch(selectedInstance.config.id)}
                  className="px-5 lg:px-7 py-2.5 rounded-xl bg-gradient-to-r from-[#22e574] to-[#16a34a] hover:brightness-110 disabled:opacity-45 text-[#052311] font-extrabold text-xs lg:text-sm tracking-wide shadow-[0_0_26px_rgba(34,197,94,0.48)] flex items-center gap-2 transition cursor-pointer"
                >
                  <Play className="w-3.5 h-3.5 lg:w-4 lg:h-4 fill-current" />
                  <span>ИГРАТЬ</span>
                </button>
              )}
            </div>
          </div>

          {/* Live Stage & Glowing Progress Bar scoped strictly to the launching/running instance */}
          {isSelectedActive && launchState.status === "preparing" && (
            <div className="mt-2 space-y-1">
              <div className="flex items-center justify-between text-[11px] text-amber-200/90">
                <span className="truncate">{launchState.stage}</span>
                <span className="font-mono font-semibold shrink-0 ml-2">{progressRatio}%</span>
              </div>
              <div className="h-1 rounded-full bg-white/10 overflow-hidden">
                <div
                  className="h-full bg-gradient-to-r from-amber-400 via-orange-400 to-emerald-400 shadow-[0_0_12px_rgba(251,191,36,0.75)] transition-all duration-200"
                  style={{ width: `${progressRatio}%` }}
                />
              </div>
            </div>
          )}

          {isSelectedActive && launchState.status === "running" && (
            <div className="mt-2 flex items-center gap-2 text-[11px] text-emerald-300">
              <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse" />
              <span>Minecraft запущен (PID {launchState.pid})</span>
            </div>
          )}

          {!isSelectedActive && launchState.status !== "idle" && (
            <button
              type="button"
              onClick={() => onSelectInstance(launchState.instanceId)}
              className="mt-2 w-full flex items-center justify-between gap-2 px-2.5 py-1 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/10 text-[11px] text-amber-200/90 hover:text-amber-100 transition-colors cursor-pointer"
            >
              <span className="flex items-center gap-1.5 min-w-0 truncate">
                <span
                  className={`w-1.5 h-1.5 rounded-full shrink-0 animate-pulse ${
                    launchState.status === "running" ? "bg-emerald-400" : "bg-amber-400"
                  }`}
                />
                <span className="truncate">
                  {launchState.status === "preparing"
                    ? `Запускается «${activeInstName}» (${progressRatio}%)`
                    : `Запущена «${activeInstName}» (PID ${launchState.pid})`}
                </span>
              </span>
              <span className="shrink-0 font-semibold text-amber-300">→ перейти</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function DockIconButton({
  active,
  onClick,
  title,
  badge,
  badgeTone,
  children,
}: {
  active: boolean;
  onClick: () => void;
  title: string;
  badge?: string;
  badgeTone?: "red" | "green";
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={title}
      className={`relative w-9 h-9 lg:w-10 lg:h-10 rounded-xl flex items-center justify-center transition cursor-pointer ${
        active
          ? "bg-amber-500/28 border border-amber-400/55 text-amber-100 shadow-[inset_0_1px_0_rgba(254,243,199,0.22),0_0_18px_rgba(245,158,11,0.28)]"
          : "bg-white/[0.06] hover:bg-white/[0.14] border border-white/10 text-slate-200 hover:text-white"
      }`}
    >
      {children}
      {badge && (
        <span
          className={`absolute -top-1 -right-1 px-1 min-w-[16px] h-4 rounded-full text-[9px] font-bold flex items-center justify-center shadow ${
            badgeTone === "red"
              ? "bg-red-500 text-white"
              : "bg-emerald-500 text-slate-950"
          }`}
        >
          {badge}
        </span>
      )}
    </button>
  );
}
