import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowUpCircle,
  Check,
  ChevronDown,
  Compass,
  Copy,
  Download,
  ExternalLink,
  KeyRound,
  Layers,
  Loader2,
  Minus,
  RefreshCw,
  Settings,
  ShieldCheck,
  Shirt,
  Square,
  Terminal,
  Trash2,
  UserPlus,
  Users,
  X,
} from "lucide-react";
import { api, kosterUrl, openExternalUrl } from "../api";
import type {
  Account,
  ActiveModInstall,
  ActiveModpackInstall,
  AppUpdateInfo,
  AppUpdateProgressEvent,
  MicrosoftDeviceCode,
  TopTab,
} from "../types";
import { formatBytes } from "../types";
import { CampfireLogo, SkinHeadAvatar } from "./CampfireLogo";

interface GlassNavbarProps {
  activeTab: TopTab;
  onSelectTab: (tab: TopTab) => void;
  isGameRunning: boolean;
  isPreparing: boolean;
  p2pStatus: "idle" | "host" | "client";
  appUpdate: AppUpdateInfo | null;
  appUpdateBusy: boolean;
  appUpdateProgress: AppUpdateProgressEvent | null;
  onInstallAppUpdate: () => void;
  accounts: Account[];
  activeAccount: Account | null;
  hasMicrosoftClientId: boolean;
  skinUrl: string | null;
  accountSkinUrls: Record<string, string | null>;
  skinRev: number;
  onOpenSkinModal: (accountId: string) => void;
  onOpenSettings: () => void;
  activeModInstalls: Record<string, ActiveModInstall>;
  activeModpackInstall: ActiveModpackInstall | null;
  onCancelModInstall: (key: string) => void;
  onCancelModpackInstall: () => void;
  onAccountsChanged: () => Promise<void>;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

export function GlassNavbar({
  activeTab,
  onSelectTab,
  isGameRunning,
  isPreparing,
  p2pStatus,
  appUpdate,
  appUpdateBusy,
  appUpdateProgress,
  onInstallAppUpdate,
  accounts,
  activeAccount,
  hasMicrosoftClientId,
  skinUrl,
  accountSkinUrls,
  skinRev,
  onOpenSkinModal,
  onOpenSettings,
  activeModInstalls,
  activeModpackInstall,
  onCancelModInstall,
  onCancelModpackInstall,
  onAccountsChanged,
  onToast,
}: GlassNavbarProps) {
  const [accountsOpen, setAccountsOpen] = useState(false);
  const [downloadsOpen, setDownloadsOpen] = useState(false);
  const [updateOpen, setUpdateOpen] = useState(false);
  const [accTab, setAccTab] = useState<"list" | "microsoft" | "elyby" | "offline">("list");

  // Offline add form
  const [offlineName, setOfflineName] = useState("");
  const [offlineBusy, setOfflineBusy] = useState(false);

  // Ely.by login form
  const [elyUser, setElyUser] = useState("");
  const [elyPass, setElyPass] = useState("");
  const [elyTotp, setElyTotp] = useState("");
  const [elyNeeds2fa, setElyNeeds2fa] = useState(false);
  const [elyBusy, setElyBusy] = useState(false);

  // Microsoft Device Code Flow state
  const [msStarting, setMsStarting] = useState(false);
  const [msPolling, setMsPolling] = useState(false);
  const [msDevice, setMsDevice] = useState<MicrosoftDeviceCode | null>(null);
  const [msCopied, setMsCopied] = useState(false);

  const [accError, setAccError] = useState<string | null>(null);

  const accRef = useRef<HTMLDivElement>(null);
  const dlRef = useRef<HTMLDivElement>(null);
  const updateRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDocClick = (e: MouseEvent) => {
      if (accRef.current && !accRef.current.contains(e.target as Node)) {
        setAccountsOpen(false);
      }
      if (dlRef.current && !dlRef.current.contains(e.target as Node)) {
        setDownloadsOpen(false);
      }
      if (updateRef.current && !updateRef.current.contains(e.target as Node)) {
        setUpdateOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocClick);
    return () => document.removeEventListener("mousedown", onDocClick);
  }, []);

  const modInstallList = Object.values(activeModInstalls);
  const totalActiveDownloads = modInstallList.length + (activeModpackInstall ? 1 : 0);

  const downloadSummaryPct = (() => {
    if (activeModpackInstall && activeModpackInstall.total > 0) {
      return Math.round((activeModpackInstall.current / activeModpackInstall.total) * 100);
    }
    const first = modInstallList[0];
    if (first && first.totalBytes && first.totalBytes > 0) {
      return Math.round((first.downloadedBytes / first.totalBytes) * 100);
    }
    return null;
  })();

  const handleMinimize = () => {
    void getCurrentWindow().minimize();
  };
  const handleToggleMaximize = () => {
    void getCurrentWindow().toggleMaximize();
  };
  const handleClose = () => {
    void getCurrentWindow().close();
  };

  const handleSelectAccount = async (id: string) => {
    try {
      await api.selectActiveAccount(id);
      await onAccountsChanged();
      setAccountsOpen(false);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleDeleteAccount = async (id: string) => {
    try {
      await api.deleteAccount(id);
      await onAccountsChanged();
      onToast("info", "Аккаунт удалён");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleAddOffline = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = offlineName.trim();
    if (!trimmed) return;
    setAccError(null);
    setOfflineBusy(true);
    try {
      const created = await api.addOfflineAccount(trimmed);
      await api.selectActiveAccount(created.id);
      await onAccountsChanged();
      setOfflineName("");
      setAccTab("list");
      onToast("success", `Добавлен офлайн-аккаунт «${created.username}»`);
    } catch (err) {
      setAccError(String(err));
    } finally {
      setOfflineBusy(false);
    }
  };

  const handleElyLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!elyUser.trim() || !elyPass) return;
    setAccError(null);
    setElyBusy(true);
    try {
      const resp = await api.loginElyBy(
        elyUser.trim(),
        elyPass,
        elyNeeds2fa && elyTotp.trim() ? elyTotp.trim() : null
      );
      if (resp.status === "two_factor_required") {
        setElyNeeds2fa(true);
        setAccError("Требуется 6-значный код 2FA (TOTP) из приложения-аутентификатора.");
      } else {
        await onAccountsChanged();
        setElyUser("");
        setElyPass("");
        setElyTotp("");
        setElyNeeds2fa(false);
        setAccTab("list");
        onToast("success", `Выполнен вход Ely.by: ${resp.account.username}`);
      }
    } catch (err) {
      setAccError(String(err));
    } finally {
      setElyBusy(false);
    }
  };

  const handleStartMicrosoftLogin = async () => {
    setAccError(null);
    setMsStarting(true);
    setMsDevice(null);
    try {
      const dc = await api.startMicrosoftLogin();
      setMsDevice(dc);
      setMsStarting(false);
      setMsPolling(true);
      try {
        const account = await api.completeMicrosoftLogin(
          dc.device_code,
          dc.interval,
          dc.expires_in
        );
        await onAccountsChanged();
        setMsDevice(null);
        setAccTab("list");
        onToast("success", `Вход Microsoft выполнен: ${account.username} (лицензия)`);
      } catch (pollErr) {
        const msg = String(pollErr);
        if (!msg.toLowerCase().includes("cancel") && !msg.toLowerCase().includes("отмен")) {
          setAccError(msg);
        }
        setMsDevice(null);
      } finally {
        setMsPolling(false);
      }
    } catch (err) {
      setAccError(String(err));
      setMsStarting(false);
      setMsPolling(false);
    }
  };

  const handleCancelMicrosoftLogin = async () => {
    try {
      await api.cancelMicrosoftLogin();
    } catch {
      // ignore
    }
    setMsDevice(null);
    setMsPolling(false);
    setMsStarting(false);
  };

  const handleCopyMsCode = async (code: string) => {
    try {
      await navigator.clipboard.writeText(code);
      setMsCopied(true);
      window.setTimeout(() => setMsCopied(false), 1800);
      onToast("info", `Код ${code} скопирован`);
    } catch {
      onToast("error", "Не удалось скопировать код");
    }
  };

  const navItems: {
    id: TopTab;
    label: string;
    icon: typeof Layers;
    dot?: "green" | "green-pulse" | "sky" | "amber";
  }[] = [
    { id: "instances", label: "Сборки", icon: Layers },
    { id: "catalog", label: "Каталог", icon: Compass },
    {
      id: "friends",
      label: "Друзья",
      icon: Users,
      dot: p2pStatus === "host" ? "green-pulse" : p2pStatus === "client" ? "sky" : undefined,
    },
    {
      id: "console",
      label: "Консоль",
      icon: Terminal,
      dot: isGameRunning ? "green" : isPreparing ? "amber" : undefined,
    },
    { id: "settings", label: "Настройки", icon: Settings },
  ];

  const activeDotColor = activeAccount
    ? activeAccount.kind.type === "microsoft"
      ? "bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.85)]"
      : activeAccount.kind.type === "ely_by"
      ? "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.85)]"
      : "bg-amber-400"
    : "bg-slate-500";

  return (
    <header
      data-tauri-drag-region
      className="relative z-30 mx-3 lg:mx-4 mt-2.5 lg:mt-3.5 h-[52px] lg:h-[56px] px-3 lg:px-4 rounded-[20px] glass-surface flex items-center justify-between gap-2 lg:gap-3 shrink-0"
    >
      {/* Left: Brand */}
      <div
        data-tauri-drag-region
        className="flex items-center gap-2.5 pl-0.5 shrink-0 cursor-default"
      >
        <div
          data-tauri-drag-region
          className="w-8 h-8 lg:w-9 lg:h-9 rounded-xl bg-gradient-to-br from-amber-500/22 to-orange-600/12 border border-amber-400/35 shadow-[0_0_18px_rgba(249,115,22,0.3)] flex items-center justify-center"
        >
          <CampfireLogo size={24} />
        </div>
        <div data-tauri-drag-region className="leading-tight">
          <div
            data-tauri-drag-region
            className="text-[14px] lg:text-[15px] font-bold tracking-tight text-white"
          >
            Костёр
          </div>
          <div
            data-tauri-drag-region
            className="hidden min-[1140px]:block text-[9px] font-bold tracking-[0.18em] text-amber-400/90 uppercase"
          >
            ЛАУНЧЕР
          </div>
        </div>
      </div>

      {/* Center: Direct Floating Tabs (zero box-in-box clutter) */}
      <nav className="flex items-center gap-0.5 lg:gap-1.5 min-w-0">
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = activeTab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelectTab(item.id)}
              className={`relative flex items-center gap-1.5 px-2 lg:px-3.5 py-1.5 rounded-xl text-xs lg:text-[13px] font-semibold transition-all duration-150 whitespace-nowrap cursor-pointer ${
                active
                  ? "bg-gradient-to-b from-amber-500/38 to-orange-600/34 border border-amber-400/55 text-amber-50 shadow-[inset_0_1px_0_rgba(254,243,199,0.28),0_0_22px_rgba(245,158,11,0.28)]"
                  : "border border-transparent text-slate-300/85 hover:text-white hover:bg-white/[0.08]"
              }`}
            >
              <Icon className={`w-4 h-4 shrink-0 ${active ? "text-amber-200" : "text-slate-400"}`} />
              <span>{item.label}</span>
              {item.dot === "green" && (
                <span className="w-2 h-2 rounded-full bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.9)]" />
              )}
              {item.dot === "green-pulse" && (
                <span className="w-2 h-2 rounded-full bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.9)] animate-pulse" />
              )}
              {item.dot === "sky" && (
                <span className="w-2 h-2 rounded-full bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.9)]" />
              )}
              {item.dot === "amber" && (
                <span className="w-2 h-2 rounded-full bg-amber-400 animate-pulse" />
              )}
            </button>
          );
        })}
      </nav>

      {/* Right: App Update Pill + Downloads Capsule + Clean Profile Pill + Minimal Window Controls */}
      <div className="flex items-center gap-1.5 lg:gap-2 shrink-0">
        {appUpdate?.update_available && appUpdate.latest_version && (
          <div ref={updateRef} className="relative">
            <button
              type="button"
              onClick={() => setUpdateOpen((v) => !v)}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/45 text-emerald-200 text-xs font-bold shadow-[0_0_16px_rgba(16,185,129,0.28)] transition cursor-pointer whitespace-nowrap"
              title={`Доступно обновление Костёр v${appUpdate.latest_version}`}
            >
              {appUpdateBusy ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-300" />
              ) : (
                <ArrowUpCircle className="w-3.5 h-3.5 text-emerald-300" />
              )}
              <span>↑ v{appUpdate.latest_version}</span>
            </button>

            {updateOpen && (
              <div className="absolute right-0 mt-2.5 w-80 max-w-[92vw] rounded-2xl glass-popover p-3.5 space-y-3 z-50">
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <div className="text-xs font-bold text-emerald-300">
                      Доступно обновление v{appUpdate.latest_version}
                    </div>
                    <div className="text-[11px] text-slate-400">
                      Установлена версия v{appUpdate.current_version}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => setUpdateOpen(false)}
                    className="p-1 rounded-lg text-slate-400 hover:text-white cursor-pointer"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>

                {appUpdate.notes && (
                  <div className="max-h-36 overflow-y-auto rounded-xl bg-black/35 border border-white/10 p-2.5 text-[11px] text-slate-200 whitespace-pre-wrap leading-relaxed">
                    {appUpdate.notes}
                  </div>
                )}

                {appUpdateBusy && appUpdateProgress && (
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between text-[11px] text-emerald-200">
                      <span>
                        {appUpdateProgress.phase === "installing"
                          ? "Установка и перезапуск…"
                          : "Скачивание обновления…"}
                      </span>
                      <span className="font-mono">
                        {appUpdateProgress.total_bytes && appUpdateProgress.total_bytes > 0
                          ? `${Math.min(
                              100,
                              Math.round(
                                (appUpdateProgress.downloaded_bytes /
                                  appUpdateProgress.total_bytes) *
                                  100
                              )
                            )}% · ${formatBytes(appUpdateProgress.downloaded_bytes)}`
                          : formatBytes(appUpdateProgress.downloaded_bytes)}
                      </span>
                    </div>
                    <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                      <div
                        className="h-full bg-gradient-to-r from-emerald-400 to-teal-400 transition-all"
                        style={{
                          width: `${
                            appUpdateProgress.phase === "installing"
                              ? 100
                              : appUpdateProgress.total_bytes && appUpdateProgress.total_bytes > 0
                              ? Math.min(
                                  100,
                                  Math.round(
                                    (appUpdateProgress.downloaded_bytes /
                                      appUpdateProgress.total_bytes) *
                                      100
                                  )
                                )
                              : 18
                          }%`,
                        }}
                      />
                    </div>
                  </div>
                )}

                {appUpdate.in_place_supported ? (
                  <button
                    type="button"
                    disabled={appUpdateBusy}
                    onClick={onInstallAppUpdate}
                    className="w-full py-2 px-3 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                  >
                    {appUpdateBusy ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="w-3.5 h-3.5" />
                    )}
                    <span>{appUpdateBusy ? "Обновление…" : "Обновить и перезапустить"}</span>
                  </button>
                ) : (
                  <div className="space-y-2">
                    <p className="text-[11px] text-slate-400 leading-relaxed">
                      Для локальной сборки Linux скачайте свежий пакет со страницы релиза GitHub.
                    </p>
                    <button
                      type="button"
                      onClick={() => void openExternalUrl(appUpdate.release_page_url)}
                      className="w-full py-2 px-3 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                    >
                      <ExternalLink className="w-3.5 h-3.5" />
                      <span>Открыть релиз v{appUpdate.latest_version} ↗</span>
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>
        )}

        {totalActiveDownloads > 0 && (
          <div ref={dlRef} className="relative">
            <button
              type="button"
              onClick={() => setDownloadsOpen((v) => !v)}
              className="flex items-center gap-1.5 px-2.5 lg:px-3 py-1.5 rounded-xl bg-amber-500/20 border border-amber-400/40 text-amber-200 text-xs font-semibold hover:bg-amber-500/30 transition cursor-pointer"
            >
              <Download className="w-3.5 h-3.5 animate-bounce" />
              <span>
                {totalActiveDownloads}
                {downloadSummaryPct !== null ? ` · ${downloadSummaryPct}%` : ""}
              </span>
            </button>

            {downloadsOpen && (
              <div className="absolute right-0 mt-2.5 w-80 max-w-[92vw] rounded-2xl glass-popover p-3 space-y-2.5 z-50">
                <div className="text-xs font-semibold text-slate-300 uppercase tracking-wider px-1">
                  Активные загрузки ({totalActiveDownloads})
                </div>

                {activeModpackInstall && (
                  <div className="rounded-xl bg-white/[0.05] border border-white/10 p-2.5 space-y-1.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-semibold text-white truncate">
                        {activeModpackInstall.title}
                      </span>
                      <button
                        type="button"
                        onClick={onCancelModpackInstall}
                        className="p-1 rounded-lg hover:bg-red-500/20 text-red-400 cursor-pointer"
                        title="Отменить установку модпака"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    </div>
                    <div className="text-[11px] text-slate-400 truncate">
                      {activeModpackInstall.stage}
                    </div>
                    <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                      <div
                        className="h-full bg-gradient-to-r from-amber-400 to-orange-500 transition-all"
                        style={{
                          width: `${
                            activeModpackInstall.total > 0
                              ? Math.min(
                                  100,
                                  Math.round(
                                    (activeModpackInstall.current / activeModpackInstall.total) *
                                      100
                                  )
                                )
                              : 10
                          }%`,
                        }}
                      />
                    </div>
                  </div>
                )}

                {modInstallList.map((m) => {
                  const pct =
                    m.totalBytes && m.totalBytes > 0
                      ? Math.min(100, Math.round((m.downloadedBytes / m.totalBytes) * 100))
                      : null;
                  return (
                    <div
                      key={m.key}
                      className="rounded-xl bg-white/[0.05] border border-white/10 p-2.5 space-y-1.5"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-xs font-semibold text-white truncate">
                          {m.title}
                        </span>
                        <button
                          type="button"
                          onClick={() => onCancelModInstall(m.key)}
                          className="p-1 rounded-lg hover:bg-red-500/20 text-red-400 cursor-pointer"
                          title="Отменить"
                        >
                          <X className="w-3.5 h-3.5" />
                        </button>
                      </div>
                      <div className="text-[11px] text-amber-300">
                        {pct !== null
                          ? `${pct}% · ${formatBytes(m.downloadedBytes)}`
                          : m.downloadedBytes > 0
                          ? formatBytes(m.downloadedBytes)
                          : "Подготовка..."}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* Clean Profile Pill (click avatar -> SkinModal; click pill -> Accounts Popover) */}
        <div ref={accRef} className="relative">
          <div className="flex items-center rounded-xl bg-white/[0.07] hover:bg-white/[0.11] border border-white/12 transition">
            <button
              type="button"
              onClick={() => {
                if (activeAccount) {
                  setAccountsOpen(false);
                  onOpenSkinModal(activeAccount.id);
                } else {
                  setAccountsOpen((v) => !v);
                }
              }}
              className="pl-1.5 py-1 pr-1 rounded-l-xl hover:brightness-110 transition cursor-pointer"
              title={activeAccount ? "Настроить скин игрока" : "Войти в аккаунт"}
            >
              <SkinHeadAvatar skinUrl={skinUrl} size={26} />
            </button>
            <button
              type="button"
              onClick={() => {
                setAccountsOpen((v) => !v);
                setAccError(null);
              }}
              className="flex items-center gap-1.5 pl-1 pr-2.5 py-1.5 rounded-r-xl cursor-pointer"
            >
              <span className="text-xs lg:text-[13px] font-semibold text-white max-w-[96px] lg:max-w-[130px] truncate">
                {activeAccount ? activeAccount.username : "Войти"}
              </span>
              <span className={`w-2 h-2 rounded-full shrink-0 ${activeDotColor}`} />
              <ChevronDown className="w-3.5 h-3.5 text-slate-400 shrink-0" />
            </button>
          </div>

          {accountsOpen && (
            <div className="absolute right-0 mt-2.5 w-[356px] max-w-[92vw] rounded-2xl glass-popover p-3.5 z-50">
              {/* Quick Skin Shortcut for Active Account */}
              {activeAccount && (
                <button
                  type="button"
                  onClick={() => {
                    setAccountsOpen(false);
                    onOpenSkinModal(activeAccount.id);
                  }}
                  className="w-full mb-3 px-3 py-2 rounded-xl bg-amber-500/14 hover:bg-amber-500/24 border border-amber-400/35 text-amber-100 text-xs font-semibold flex items-center justify-between transition cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <Shirt className="w-4 h-4 text-amber-300" />
                    <span>Скин игрока «{activeAccount.username}»…</span>
                  </span>
                  <span className="text-[10px] text-amber-200/80">Открыть</span>
                </button>
              )}

              {/* 4 Account Popover Tabs */}
              <div className="grid grid-cols-4 gap-1 bg-black/30 rounded-xl p-1 mb-3 border border-white/[0.06]">
                {(
                  [
                    { id: "list", label: `Все (${accounts.length})`, activeCls: "bg-white/14 text-white" },
                    { id: "microsoft", label: "Microsoft", activeCls: "bg-sky-500/25 text-sky-200" },
                    { id: "elyby", label: "Ely.by", activeCls: "bg-emerald-500/25 text-emerald-200" },
                    { id: "offline", label: "Offline", activeCls: "bg-amber-500/25 text-amber-200" },
                  ] as const
                ).map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => {
                      setAccTab(t.id);
                      setAccError(null);
                    }}
                    className={`py-1.5 text-[11px] font-semibold rounded-lg transition cursor-pointer ${
                      accTab === t.id ? t.activeCls : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {t.label}
                  </button>
                ))}
              </div>

              {accError && (
                <div className="mb-3 rounded-xl bg-red-500/15 border border-red-400/35 px-3 py-2 text-xs text-red-200">
                  {accError}
                </div>
              )}

              {accTab === "list" && (
                <div className="space-y-1.5 max-h-64 overflow-y-auto pr-0.5">
                  {accounts.length === 0 ? (
                    <div className="py-6 text-center text-xs text-slate-400 space-y-2">
                      <p>Нет ни одного аккаунта.</p>
                      <p>Войдите через Microsoft, Ely.by или добавьте офлайн-ник.</p>
                    </div>
                  ) : (
                    accounts.map((acc) => {
                      const isActive = activeAccount?.id === acc.id;
                      const isMs = acc.kind.type === "microsoft";
                      const isEly = acc.kind.type === "ely_by";
                      const rowSkinUrl =
                        accountSkinUrls[acc.id] ??
                        (acc.skin_file ? kosterUrl(`account-skin/${acc.id}`, skinRev) : null);
                      return (
                        <div
                          key={acc.id}
                          className={`flex items-center gap-2 p-2 rounded-xl border transition ${
                            isActive
                              ? "glass-card-active"
                              : "bg-white/[0.04] border-white/[0.06] hover:bg-white/[0.08]"
                          }`}
                        >
                          <button
                            type="button"
                            onClick={() => handleSelectAccount(acc.id)}
                            className="flex items-center gap-2.5 flex-1 text-left cursor-pointer min-w-0"
                          >
                            <SkinHeadAvatar skinUrl={rowSkinUrl} size={28} />
                            <div className="min-w-0 flex-1">
                              <div className="text-[13px] font-semibold text-white truncate">
                                {acc.username}
                              </div>
                              <div className="flex items-center gap-1.5 text-[11px] text-slate-400">
                                <span
                                  className={
                                    isMs
                                      ? "text-sky-300 font-medium"
                                      : isEly
                                      ? "text-emerald-400 font-medium"
                                      : "text-amber-300"
                                  }
                                >
                                  {isMs ? "Microsoft (лицензия)" : isEly ? "Ely.by" : "Offline"}
                                </span>
                                {acc.skin_file && (
                                  <span className="text-[10px] text-amber-200/80">· Скин</span>
                                )}
                                {isActive && (
                                  <span className="inline-flex items-center gap-0.5 text-emerald-300">
                                    <Check className="w-3 h-3" /> Активен
                                  </span>
                                )}
                              </div>
                            </div>
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              setAccountsOpen(false);
                              onOpenSkinModal(acc.id);
                            }}
                            className="p-1.5 rounded-lg text-slate-300 hover:text-amber-200 hover:bg-amber-500/20 transition cursor-pointer"
                            title="Сменить скин"
                          >
                            <Shirt className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() => handleDeleteAccount(acc.id)}
                            className="p-1.5 rounded-lg text-slate-400 hover:text-red-400 hover:bg-red-500/15 transition cursor-pointer"
                            title="Удалить аккаунт"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      );
                    })
                  )}
                </div>
              )}

              {accTab === "microsoft" && (
                <div className="space-y-3">
                  <div className="flex items-center gap-2 text-[11px] text-sky-200 bg-sky-500/12 border border-sky-400/30 rounded-xl px-2.5 py-2">
                    <ShieldCheck className="w-4 h-4 text-sky-400 shrink-0" />
                    <span>
                      Официальный вход Microsoft (OAuth Device Code Flow) для лицензионных серверов и Realms.
                    </span>
                  </div>

                  {!hasMicrosoftClientId ? (
                    <div className="rounded-xl bg-white/[0.04] border border-white/10 p-3 space-y-2.5 text-xs text-slate-300">
                      <p className="leading-relaxed">
                        Для официального входа Microsoft нужен ваш <strong>Microsoft Azure Client ID</strong> (публичное приложение с включённым Device Code Flow). Костёр не использует чужие ключи.
                      </p>
                      <button
                        type="button"
                        onClick={() => {
                          setAccountsOpen(false);
                          onOpenSettings();
                        }}
                        className="w-full py-2 rounded-xl bg-sky-500 hover:bg-sky-400 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                      >
                        <Settings className="w-3.5 h-3.5" />
                        Указать Azure Client ID в Настройках
                      </button>
                    </div>
                  ) : msDevice ? (
                    <div className="rounded-xl bg-black/35 border border-sky-400/35 p-3.5 space-y-3 text-center">
                      <div className="text-[11px] text-slate-300">
                        Откройте страницу Microsoft и введите этот код:
                      </div>
                      <div className="flex items-center justify-center gap-2">
                        <span className="font-mono text-xl font-extrabold tracking-[0.18em] text-sky-200 bg-sky-500/15 border border-sky-400/35 rounded-xl px-4 py-2 select-all">
                          {msDevice.user_code}
                        </span>
                        <button
                          type="button"
                          onClick={() => void handleCopyMsCode(msDevice.user_code)}
                          className="p-2.5 rounded-xl bg-white/[0.08] hover:bg-white/15 border border-white/10 text-slate-200 cursor-pointer"
                          title="Скопировать код"
                        >
                          {msCopied ? (
                            <Check className="w-4 h-4 text-emerald-400" />
                          ) : (
                            <Copy className="w-4 h-4" />
                          )}
                        </button>
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => void openExternalUrl(msDevice.verification_uri)}
                          className="flex-1 py-2 rounded-xl bg-sky-500 hover:bg-sky-400 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 cursor-pointer"
                        >
                          <ExternalLink className="w-3.5 h-3.5" />
                          Открыть microsoft.com/link
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleCancelMicrosoftLogin()}
                          className="px-3 py-2 rounded-xl bg-white/[0.08] hover:bg-red-500/20 border border-white/10 text-slate-200 hover:text-red-200 text-xs font-semibold cursor-pointer"
                        >
                          Отмена
                        </button>
                      </div>
                      {msPolling && (
                        <div className="flex items-center justify-center gap-2 text-[11px] text-sky-300">
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          <span>Ожидание подтверждения в браузере…</span>
                        </div>
                      )}
                    </div>
                  ) : (
                    <button
                      type="button"
                      disabled={msStarting || msPolling}
                      onClick={() => void handleStartMicrosoftLogin()}
                      className="w-full py-2.5 rounded-xl bg-sky-500 hover:bg-sky-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                    >
                      {msStarting ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <KeyRound className="w-3.5 h-3.5" />
                      )}
                      {msStarting ? "Запрос кода..." : "Войти через Microsoft (Лицензия)"}
                    </button>
                  )}
                </div>
              )}

              {accTab === "elyby" && (
                <form onSubmit={handleElyLogin} className="space-y-2.5">
                  <div className="flex items-center gap-1.5 text-[11px] text-emerald-300/90 bg-emerald-500/10 border border-emerald-400/25 rounded-xl px-2.5 py-1.5">
                    <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
                    <span>Автоматическая поддержка скинов через authlib-injector</span>
                  </div>
                  <input
                    type="text"
                    value={elyUser}
                    onChange={(e) => setElyUser(e.target.value)}
                    placeholder="Ник или Email Ely.by"
                    className="w-full px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-emerald-400/60"
                    autoFocus
                  />
                  <input
                    type="password"
                    value={elyPass}
                    onChange={(e) => setElyPass(e.target.value)}
                    placeholder="Пароль"
                    className="w-full px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-emerald-400/60"
                  />
                  {elyNeeds2fa && (
                    <input
                      type="text"
                      value={elyTotp}
                      onChange={(e) => setElyTotp(e.target.value)}
                      placeholder="6-значный код 2FA (TOTP)"
                      className="w-full px-3 py-2 rounded-xl bg-black/40 border border-amber-400/40 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-amber-400"
                    />
                  )}
                  <button
                    type="submit"
                    disabled={elyBusy || !elyUser.trim() || !elyPass}
                    className="w-full py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-semibold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                  >
                    <KeyRound className="w-3.5 h-3.5" />
                    {elyBusy ? "Авторизация..." : "Войти через Ely.by"}
                  </button>
                </form>
              )}

              {accTab === "offline" && (
                <form onSubmit={handleAddOffline} className="space-y-3">
                  <div>
                    <label className="block text-[11px] font-medium text-slate-400 mb-1">
                      Никнейм (3–16 символов: A-Z, 0-9, _)
                    </label>
                    <input
                      type="text"
                      value={offlineName}
                      onChange={(e) => setOfflineName(e.target.value)}
                      placeholder="Steve"
                      className="w-full px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-amber-400/60"
                      autoFocus
                    />
                  </div>
                  <button
                    type="submit"
                    disabled={offlineBusy || !offlineName.trim()}
                    className="w-full py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-semibold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                  >
                    <UserPlus className="w-3.5 h-3.5" />
                    {offlineBusy ? "Сохранение..." : "Добавить офлайн-аккаунт"}
                  </button>
                </form>
              )}
            </div>
          )}
        </div>

        {/* Minimalist Borderless Window Controls */}
        <div className="flex items-center gap-0.5 pl-1 border-l border-white/10">
          <button
            type="button"
            onClick={handleMinimize}
            className="w-8 h-8 rounded-lg flex items-center justify-center text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
            title="Свернуть"
          >
            <Minus className="w-4 h-4" />
          </button>
          <button
            type="button"
            onClick={handleToggleMaximize}
            className="w-8 h-8 rounded-lg flex items-center justify-center text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
            title="Развернуть"
          >
            <Square className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={handleClose}
            className="w-8 h-8 rounded-lg flex items-center justify-center text-slate-400 hover:text-white hover:bg-red-500/80 transition cursor-pointer"
            title="Закрыть"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>
    </header>
  );
}
