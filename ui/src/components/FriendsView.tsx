import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowDownToLine,
  ArrowUpFromLine,
  Check,
  CheckCircle2,
  ClipboardPaste,
  Copy,
  Download,
  ExternalLink,
  KeyRound,
  Layers,
  Loader2,
  PackageCheck,
  Play,
  PlusCircle,
  Power,
  Radio,
  RefreshCw,
  Server,
  ShieldCheck,
  Sparkles,
  Unplug,
  Users,
  Wifi,
} from "lucide-react";
import { api, openExternalUrl } from "../api";
import type {
  InstanceSummary,
  ManualDownloadItem,
  ModSyncReport,
  P2pSyncProgressEvent,
  P2pUiState,
} from "../types";
import { formatBytes, formatModsCount, loaderLabel, loaderShortName } from "../types";

interface FriendsViewProps {
  instances: InstanceSummary[];
  selectedInstance: InstanceSummary | null;
  p2pState: P2pUiState;
  onP2pStateChange: (next: P2pUiState) => void;
  syncProgress: P2pSyncProgressEvent | null;
  onClearSyncProgress: () => void;
  isGameRunning: boolean;
  isPreparing: boolean;
  onLaunch: (instanceId: string) => void;
  onRefreshInstances: () => Promise<void>;
  onSelectInstance: (instanceId: string) => void;
  onOpenManualModal: (instanceId: string, instanceName: string, items: ManualDownloadItem[]) => void;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

export function FriendsView({
  instances,
  selectedInstance,
  p2pState,
  onP2pStateChange,
  syncProgress,
  onClearSyncProgress,
  isGameRunning,
  isPreparing,
  onLaunch,
  onRefreshInstances,
  onSelectInstance,
  onOpenManualModal,
  onToast,
}: FriendsViewProps) {
  const [mode, setMode] = useState<"host" | "join">(() =>
    p2pState.client && !p2pState.host ? "join" : "host"
  );

  // Host state
  const [hostInstanceId, setHostInstanceId] = useState<string>(
    () => p2pState.host?.instance_id ?? selectedInstance?.config.id ?? instances[0]?.config.id ?? ""
  );
  const [hostPortInput, setHostPortInput] = useState<string>(
    () => (p2pState.host?.lan_port ? String(p2pState.host.lan_port) : "")
  );
  const [hostBusy, setHostBusy] = useState(false);
  const [portBusy, setPortBusy] = useState(false);
  const [hostError, setHostError] = useState<string | null>(null);
  const [keyCopied, setKeyCopied] = useState(false);

  // Join (client) state
  const [roomKeyInput, setRoomKeyInput] = useState("");
  const [joinBusy, setJoinBusy] = useState(false);
  const [joinError, setJoinError] = useState<string | null>(null);
  const [addrCopied, setAddrCopied] = useState(false);

  // Mod sync state for client mode
  const [targetInstanceId, setTargetInstanceId] = useState<string>("");
  const [syncReport, setSyncReport] = useState<ModSyncReport | null>(null);
  const [comparing, setComparing] = useState(false);
  const [installingMissing, setInstallingMissing] = useState(false);
  const [creatingCompatible, setCreatingCompatible] = useState(false);

  // Sync host instance default when instances list changes
  useEffect(() => {
    if (p2pState.host) {
      setHostInstanceId(p2pState.host.instance_id);
      return;
    }
    if (!hostInstanceId || !instances.some((i) => i.config.id === hostInstanceId)) {
      setHostInstanceId(selectedInstance?.config.id ?? instances[0]?.config.id ?? "");
    }
  }, [instances, selectedInstance, hostInstanceId, p2pState.host]);

  // Keep host port input in sync when host starts or auto-detects port
  useEffect(() => {
    if (p2pState.host?.lan_port) {
      setHostPortInput(String(p2pState.host.lan_port));
    }
  }, [p2pState.host?.lan_port]);

  // Poll live P2P status every 2s while on the Friends tab
  useEffect(() => {
    let active = true;
    const poll = () => {
      api
        .p2pGetState()
        .then((next) => {
          if (active) onP2pStateChange(next);
        })
        .catch(() => {});
    };
    poll();
    const timer = window.setInterval(poll, 2000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [onP2pStateChange]);

  const clientManifest = p2pState.client?.manifest ?? null;

  // Matching instances for connected room
  const matchingInstance = useMemo(() => {
    if (!clientManifest) return null;
    return (
      instances.find(
        (i) =>
          i.config.mc_version.trim() === clientManifest.mc_version.trim() &&
          i.config.loader.type === clientManifest.loader.type
      ) ?? null
    );
  }, [instances, clientManifest]);

  // Auto-select the best target instance when connected to a friend's room
  useEffect(() => {
    if (!clientManifest) {
      setSyncReport(null);
      return;
    }
    setTargetInstanceId((prev) => {
      if (prev && instances.some((i) => i.config.id === prev)) {
        return prev;
      }
      if (matchingInstance) return matchingInstance.config.id;
      return selectedInstance?.config.id ?? instances[0]?.config.id ?? "";
    });
  }, [clientManifest, matchingInstance, instances, selectedInstance]);

  const runCompareMods = useCallback(
    async (instId: string) => {
      if (!instId || !p2pState.client) {
        setSyncReport(null);
        return;
      }
      setComparing(true);
      try {
        const rep = await api.p2pCompareMods(instId);
        setSyncReport(rep);
      } catch (err) {
        onToast("error", `Не удалось сверить моды: ${String(err)}`);
      } finally {
        setComparing(false);
      }
    },
    [p2pState.client, onToast]
  );

  // Trigger mod comparison whenever target instance or connected room changes
  const clientLocalPort = p2pState.client?.local_port ?? null;
  useEffect(() => {
    if (clientLocalPort && targetInstanceId) {
      void runCompareMods(targetInstanceId);
    }
  }, [clientLocalPort, targetInstanceId, runCompareMods]);

  // ---- Host actions ----

  const handleStartHost = async () => {
    if (!hostInstanceId) {
      setHostError("Сначала создайте хотя бы одну сборку во вкладке «Сборки».");
      return;
    }
    setHostError(null);
    let parsedPort: number | null = null;
    const trimmedPort = hostPortInput.trim();
    if (trimmedPort) {
      const n = Number(trimmedPort);
      if (!Number.isInteger(n) || n < 1024 || n > 65535) {
        setHostError("Порт должен быть целым числом от 1024 до 65535.");
        return;
      }
      parsedPort = n;
    }
    setHostBusy(true);
    try {
      const hostSnap = await api.p2pStartHost(hostInstanceId, parsedPort);
      onP2pStateChange({ ...p2pState, host: hostSnap });
      onToast("success", `Комната «${hostSnap.room_name}» открыта! Отправьте ключ друзьям.`);
    } catch (err) {
      setHostError(String(err));
    } finally {
      setHostBusy(false);
    }
  };

  const handleApplyHostPort = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!p2pState.host) return;
    setHostError(null);
    const trimmed = hostPortInput.trim();
    let port: number | null = null;
    if (trimmed) {
      const n = Number(trimmed);
      if (!Number.isInteger(n) || n < 1024 || n > 65535) {
        setHostError("Укажите порт в диапазоне 1024..65535");
        return;
      }
      port = n;
    }
    setPortBusy(true);
    try {
      const updated = await api.p2pSetHostLanPort(port);
      onP2pStateChange({ ...p2pState, host: updated });
      onToast(
        "success",
        port ? `Порт Minecraft LAN установлен: ${port}` : "Ручной порт сброшен"
      );
    } catch (err) {
      setHostError(String(err));
    } finally {
      setPortBusy(false);
    }
  };

  const handleStopHost = async () => {
    setHostBusy(true);
    try {
      await api.p2pStopHost();
      onP2pStateChange({ ...p2pState, host: null });
      onToast("info", "Комната закрыта, все соединения завершены");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setHostBusy(false);
    }
  };

  const handleCopyKey = async (key: string) => {
    try {
      await navigator.clipboard.writeText(key);
      setKeyCopied(true);
      window.setTimeout(() => setKeyCopied(false), 2000);
      onToast("success", "Ключ комнаты скопирован в буфер обмена");
    } catch {
      onToast("error", "Не удалось скопировать ключ");
    }
  };

  // ---- Client actions ----

  const handleConnectClient = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleaned = roomKeyInput.trim();
    if (!cleaned) return;
    setJoinError(null);
    setJoinBusy(true);
    try {
      const clientSnap = await api.p2pConnectClient(cleaned);
      onP2pStateChange({ ...p2pState, client: clientSnap });
      setTargetInstanceId("");
      onToast(
        "success",
        `Подключено к «${clientSnap.manifest.room_name}» (${clientSnap.manifest.host_name})`
      );
    } catch (err) {
      setJoinError(String(err));
    } finally {
      setJoinBusy(false);
    }
  };

  const handlePasteKey = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (text.trim()) {
        setRoomKeyInput(text.trim());
        setJoinError(null);
      }
    } catch {
      onToast("info", "Вставьте ключ сочетанием Ctrl+V");
    }
  };

  const handleDisconnectClient = async () => {
    setJoinBusy(true);
    try {
      await api.p2pDisconnectClient();
      onP2pStateChange({ ...p2pState, client: null });
      setSyncReport(null);
      onToast("info", "Отключено от комнаты друга");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setJoinBusy(false);
    }
  };

  const handleCopyLocalAddr = async (addr: string) => {
    try {
      await navigator.clipboard.writeText(addr);
      setAddrCopied(true);
      window.setTimeout(() => setAddrCopied(false), 2000);
      onToast("success", `Адрес ${addr} скопирован`);
    } catch {
      onToast("error", "Не удалось скопировать адрес");
    }
  };

  const handleCreateCompatibleInstance = async () => {
    if (!clientManifest) return;
    setCreatingCompatible(true);
    try {
      const baseName = `${clientManifest.room_name} (Друзья)`;
      const created = await api.createInstance({
        name: baseName,
        mc_version: clientManifest.mc_version,
        loader: clientManifest.loader,
        memory_mb: null,
      });
      await onRefreshInstances();
      setTargetInstanceId(created.config.id);
      onSelectInstance(created.config.id);
      onToast(
        "success",
        `Создана сборка «${created.config.name}» (${created.config.mc_version} · ${loaderShortName(
          created.config.loader
        )})`
      );
      await runCompareMods(created.config.id);
    } catch (err) {
      onToast("error", `Не удалось создать сборку: ${String(err)}`);
    } finally {
      setCreatingCompatible(false);
    }
  };

  const handleInstallMissingMods = async () => {
    if (!targetInstanceId || !syncReport || syncReport.missing_installable.length === 0) return;
    const targetInst = instances.find((i) => i.config.id === targetInstanceId);
    setInstallingMissing(true);
    onClearSyncProgress();
    try {
      const res = await api.p2pInstallMissingMods(targetInstanceId, syncReport.missing_installable);
      await onRefreshInstances();
      await runCompareMods(targetInstanceId);

      const parts: string[] = [];
      if (res.installed.length > 0) parts.push(`установлено: ${res.installed.length}`);
      if (res.skipped.length > 0) parts.push(`уже были: ${res.skipped.length}`);
      if (res.failed.length > 0) parts.push(`не найдено: ${res.failed.length}`);
      if (res.restricted.length > 0) parts.push(`вручную: ${res.restricted.length}`);

      onToast(
        res.failed.length === 0 && res.restricted.length === 0 ? "success" : "info",
        parts.length > 0 ? `Синхронизация модов: ${parts.join(" · ")}` : "Синхронизация завершена"
      );

      if (res.restricted.length > 0) {
        onOpenManualModal(
          targetInstanceId,
          targetInst?.config.name ?? targetInstanceId,
          res.restricted
        );
      }
    } catch (err) {
      onToast("error", `Ошибка синхронизации модов: ${String(err)}`);
    } finally {
      setInstallingMissing(false);
      onClearSyncProgress();
    }
  };

  const selectedHostInstance = useMemo(
    () => instances.find((i) => i.config.id === hostInstanceId) ?? null,
    [instances, hostInstanceId]
  );

  const selectedTargetInstance = useMemo(
    () => instances.find((i) => i.config.id === targetInstanceId) ?? null,
    [instances, targetInstanceId]
  );

  const host = p2pState.host;
  const client = p2pState.client;
  const isReadyToPlay =
    syncReport !== null &&
    syncReport.mc_version_matches &&
    syncReport.loader_matches &&
    syncReport.missing_installable.length === 0 &&
    syncReport.missing_manual.length === 0;

  return (
    <main className="flex-1 min-h-0 overflow-y-auto px-3 lg:px-5 py-3.5 lg:py-4">
      <div className="max-w-[1120px] mx-auto space-y-3.5 pb-6">
        {/* Top Glass Banner + Mode Switch */}
        <section className="glass-surface rounded-[22px] p-4 lg:p-5 flex flex-col md:flex-row md:items-center justify-between gap-3.5">
          <div className="flex items-start gap-3.5 min-w-0">
            <div className="w-11 h-11 rounded-2xl bg-gradient-to-br from-emerald-500/25 to-sky-500/20 border border-emerald-400/35 shadow-[0_0_24px_rgba(16,185,129,0.22)] flex items-center justify-center shrink-0">
              <Users className="w-5 h-5 text-emerald-300" />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h1 className="text-lg lg:text-xl font-bold text-white tracking-tight">
                  Игра с друзьями
                </h1>
                <span className="px-2 py-0.5 rounded-full text-[10px] font-bold uppercase tracking-wider bg-emerald-500/15 border border-emerald-400/30 text-emerald-300">
                  P2P · QUIC
                </span>
              </div>
              <p className="text-xs lg:text-[13px] text-slate-300/85 mt-0.5 leading-relaxed">
                Совместная игра по короткому ключу без Hamachi, Radmin VPN и проброса портов — с автосверкой модов.
              </p>
            </div>
          </div>

          {/* Mode Segmented Toggle */}
          <div className="flex items-center gap-1 p-1 rounded-2xl bg-black/35 border border-white/10 shrink-0 self-start md:self-center">
            <button
              type="button"
              onClick={() => setMode("host")}
              className={`flex items-center gap-2 px-3.5 py-2 rounded-xl text-xs font-semibold transition cursor-pointer ${
                mode === "host"
                  ? "bg-gradient-to-b from-amber-500/35 to-orange-600/30 border border-amber-400/50 text-amber-50 shadow-[0_0_16px_rgba(245,158,11,0.22)]"
                  : "border border-transparent text-slate-300 hover:text-white hover:bg-white/[0.06]"
              }`}
            >
              <Radio className="w-3.5 h-3.5" />
              <span>Создать комнату</span>
              {host && (
                <span className="w-2 h-2 rounded-full bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.9)] animate-pulse" />
              )}
            </button>
            <button
              type="button"
              onClick={() => setMode("join")}
              className={`flex items-center gap-2 px-3.5 py-2 rounded-xl text-xs font-semibold transition cursor-pointer ${
                mode === "join"
                  ? "bg-gradient-to-b from-sky-500/35 to-blue-600/30 border border-sky-400/50 text-sky-50 shadow-[0_0_16px_rgba(56,189,248,0.22)]"
                  : "border border-transparent text-slate-300 hover:text-white hover:bg-white/[0.06]"
              }`}
            >
              <KeyRound className="w-3.5 h-3.5" />
              <span>Подключиться по ключу</span>
              {client && (
                <span className="w-2 h-2 rounded-full bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.9)]" />
              )}
            </button>
          </div>
        </section>

        {/* ===================== HOST MODE ===================== */}
        {mode === "host" && (
          <div className="space-y-3.5">
            {!host ? (
              <div className="grid grid-cols-1 lg:grid-cols-12 gap-3.5">
                {/* Setup Card */}
                <section className="lg:col-span-7 glass-surface rounded-[22px] p-5 space-y-4">
                  <div className="flex items-center justify-between gap-2">
                    <h2 className="text-sm font-bold text-white flex items-center gap-2">
                      <Server className="w-4 h-4 text-amber-300" />
                      Открыть свой мир для друзей
                    </h2>
                    {p2pState.detected_lan_port && (
                      <span className="px-2.5 py-1 rounded-full text-[11px] font-semibold bg-emerald-500/15 border border-emerald-400/35 text-emerald-300 flex items-center gap-1.5">
                        <Wifi className="w-3.5 h-3.5" />
                        Пойман LAN-порт {p2pState.detected_lan_port}
                      </span>
                    )}
                  </div>

                  <div className="space-y-3">
                    <div>
                      <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1.5">
                        Сборка для совместной игры
                      </label>
                      {instances.length === 0 ? (
                        <div className="rounded-xl bg-amber-500/10 border border-amber-400/30 px-3.5 py-2.5 text-xs text-amber-200">
                          У вас ещё нет сборок. Создайте сборку во вкладке «Сборки», чтобы открыть комнату.
                        </div>
                      ) : (
                        <select
                          value={hostInstanceId}
                          onChange={(e) => setHostInstanceId(e.target.value)}
                          className="w-full px-3.5 py-2.5 rounded-xl bg-black/45 border border-white/12 text-sm text-white focus:outline-none focus:border-amber-400/60"
                        >
                          {instances.map((inst) => (
                            <option
                              key={inst.config.id}
                              value={inst.config.id}
                              className="bg-[#0f1624] text-white"
                            >
                              {inst.config.name} — MC {inst.config.mc_version} ·{" "}
                              {loaderShortName(inst.config.loader)} ({formatModsCount(inst.mods_count)})
                            </option>
                          ))}
                        </select>
                      )}
                    </div>

                    {selectedHostInstance && (
                      <div className="flex flex-wrap items-center gap-2 text-[11px]">
                        <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-slate-200 font-medium">
                          Minecraft {selectedHostInstance.config.mc_version}
                        </span>
                        <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-amber-200 font-medium">
                          {loaderLabel(selectedHostInstance.config.loader)}
                        </span>
                        <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-slate-300">
                          {formatModsCount(selectedHostInstance.mods_count)}
                        </span>
                      </div>
                    )}

                    <div>
                      <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1.5">
                        Порт локального мира (необязательно — Костёр поймает сам)
                      </label>
                      <input
                        type="number"
                        min={1024}
                        max={65535}
                        value={hostPortInput}
                        onChange={(e) => setHostPortInput(e.target.value)}
                        placeholder={
                          p2pState.detected_lan_port
                            ? `Авто (${p2pState.detected_lan_port})`
                            : "Автоматически после «Открыть для сети» в игре"
                        }
                        className="w-full px-3.5 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-amber-400/60"
                      />
                    </div>
                  </div>

                  {hostError && (
                    <div className="rounded-xl bg-red-500/15 border border-red-400/35 px-3.5 py-2.5 text-xs text-red-200 flex items-center gap-2">
                      <AlertTriangle className="w-4 h-4 shrink-0 text-red-400" />
                      <span>{hostError}</span>
                    </div>
                  )}

                  <button
                    type="button"
                    disabled={hostBusy || !hostInstanceId}
                    onClick={() => void handleStartHost()}
                    className="w-full py-3 rounded-xl bg-gradient-to-r from-emerald-500 to-teal-500 hover:from-emerald-400 hover:to-teal-400 disabled:opacity-50 text-slate-950 font-bold text-sm flex items-center justify-center gap-2 shadow-[0_8px_28px_rgba(16,185,129,0.28)] transition cursor-pointer"
                  >
                    {hostBusy ? (
                      <>
                        <Loader2 className="w-4 h-4 animate-spin" />
                        <span>Запуск P2P-узла и генерация ключа…</span>
                      </>
                    ) : (
                      <>
                        <Radio className="w-4 h-4" />
                        <span>Открыть комнату для друзей</span>
                      </>
                    )}
                  </button>
                </section>

                {/* 3-Step Guide Card */}
                <section className="lg:col-span-5 glass-surface rounded-[22px] p-5 flex flex-col justify-between gap-4">
                  <div className="space-y-3">
                    <h3 className="text-xs font-bold uppercase tracking-wider text-amber-300/90 flex items-center gap-1.5">
                      <Sparkles className="w-3.5 h-3.5" />
                      Как это работает
                    </h3>
                    <ol className="space-y-3 text-xs text-slate-300 leading-relaxed">
                      <li className="flex gap-2.5">
                        <span className="w-5 h-5 rounded-full bg-amber-500/20 border border-amber-400/40 text-amber-200 font-bold text-[11px] flex items-center justify-center shrink-0 mt-0.5">
                          1
                        </span>
                        <span>
                          Нажмите <strong>«Открыть комнату»</strong> — Костёр создаст защищённый QUIC-туннель и выдаст ключ <code className="text-amber-200">KOSTER-...</code>.
                        </span>
                      </li>
                      <li className="flex gap-2.5">
                        <span className="w-5 h-5 rounded-full bg-amber-500/20 border border-amber-400/40 text-amber-200 font-bold text-[11px] flex items-center justify-center shrink-0 mt-0.5">
                          2
                        </span>
                        <span>
                          Отправьте ключ другу. Внутри одиночного мира Minecraft нажмите{" "}
                          <strong>Esc → Открыть для сети</strong>.
                        </span>
                      </li>
                      <li className="flex gap-2.5">
                        <span className="w-5 h-5 rounded-full bg-amber-500/20 border border-amber-400/40 text-amber-200 font-bold text-[11px] flex items-center justify-center shrink-0 mt-0.5">
                          3
                        </span>
                        <span>
                          Костёр <strong>автоматически поймает LAN-порт</strong> из логов, сверит моды друга и покажет ваш мир прямо в «Сетевой игре».
                        </span>
                      </li>
                    </ol>
                  </div>
                  <div className="rounded-xl bg-white/[0.04] border border-white/10 px-3 py-2.5 text-[11px] text-slate-400 flex items-start gap-2">
                    <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
                    <span>
                      Сквозное шифрование QUIC (TLS 1.3). Костёр никогда не пересылает чужие .jar-файлы напрямую — друзья качают недостающие моды официально с Modrinth / CurseForge с проверкой SHA-1.
                    </span>
                  </div>
                </section>
              </div>
            ) : (
              /* Active Host Room View */
              <div className="space-y-3.5">
                {/* Active Room Header */}
                <section className="glass-surface rounded-[22px] p-5 space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="space-y-1 min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-bold bg-emerald-500/20 border border-emerald-400/40 text-emerald-300">
                          <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse" />
                          Комната открыта
                        </span>
                        <h2 className="text-base lg:text-lg font-bold text-white truncate">
                          {host.room_name}
                        </h2>
                      </div>
                      <div className="flex flex-wrap items-center gap-2 text-xs text-slate-300">
                        <span className="px-2 py-0.5 rounded-md bg-white/[0.06] border border-white/10">
                          MC {host.mc_version}
                        </span>
                        <span className="px-2 py-0.5 rounded-md bg-white/[0.06] border border-white/10 text-amber-200">
                          {loaderLabel(host.loader)}
                        </span>
                        <span className="px-2 py-0.5 rounded-md bg-white/[0.06] border border-white/10">
                          {formatModsCount(host.mods_count)}
                        </span>
                      </div>
                    </div>

                    <div className="flex items-center gap-2">
                      {!isGameRunning && !isPreparing && (
                        <button
                          type="button"
                          onClick={() => onLaunch(host.instance_id)}
                          className="px-3.5 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer"
                        >
                          <Play className="w-3.5 h-3.5 fill-current" />
                          Запустить сборку
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={hostBusy}
                        onClick={() => void handleStopHost()}
                        className="px-3.5 py-2 rounded-xl bg-red-500/20 hover:bg-red-500/30 border border-red-400/40 text-red-200 font-semibold text-xs flex items-center gap-1.5 transition cursor-pointer"
                      >
                        <Power className="w-3.5 h-3.5" />
                        Закрыть комнату
                      </button>
                    </div>
                  </div>

                  {/* Room Key Copy Block */}
                  <div className="rounded-2xl bg-black/40 border border-amber-400/30 p-3.5 space-y-2">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[11px] font-bold uppercase tracking-wider text-amber-300">
                        Ключ комнаты (отправьте друзьям)
                      </span>
                      <button
                        type="button"
                        onClick={() => void handleCopyKey(host.room_key)}
                        className="px-3 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer"
                      >
                        {keyCopied ? (
                          <>
                            <Check className="w-3.5 h-3.5" />
                            Скопировано ✓
                          </>
                        ) : (
                          <>
                            <Copy className="w-3.5 h-3.5" />
                            Копировать ключ
                          </>
                        )}
                      </button>
                    </div>
                    <div className="font-mono text-xs text-amber-100/95 bg-black/40 border border-white/10 rounded-xl px-3 py-2.5 break-all select-all leading-relaxed">
                      {host.room_key}
                    </div>
                  </div>

                  {/* LAN Port Status & Manual Override */}
                  <div className="rounded-2xl bg-white/[0.04] border border-white/10 p-3.5 flex flex-col md:flex-row md:items-center justify-between gap-3">
                    <div className="space-y-1">
                      <div className="text-[11px] font-semibold uppercase tracking-wider text-slate-400">
                        Локальный порт Minecraft LAN
                      </div>
                      {host.lan_port ? (
                        <div className="inline-flex items-center gap-2 text-xs font-semibold text-emerald-300">
                          <CheckCircle2 className="w-4 h-4 shrink-0" />
                          <span>
                            LAN-порт <strong>{host.lan_port}</strong>{" "}
                            {host.lan_port_auto_detected
                              ? "пойман автоматически ✓"
                              : "указан вручную ✓"}
                          </span>
                        </div>
                      ) : (
                        <div className="inline-flex items-center gap-2 text-xs font-semibold text-amber-300">
                          <Loader2 className="w-4 h-4 shrink-0 animate-spin" />
                          <span>
                            Ожидаю «Открыть для сети» в Minecraft… (или введите порт вручную)
                          </span>
                        </div>
                      )}
                    </div>

                    <form onSubmit={handleApplyHostPort} className="flex items-center gap-2 shrink-0">
                      <input
                        type="number"
                        min={1024}
                        max={65535}
                        value={hostPortInput}
                        onChange={(e) => setHostPortInput(e.target.value)}
                        placeholder="Порт (напр. 54321)"
                        className="w-40 px-3 py-1.5 rounded-xl bg-black/45 border border-white/12 text-xs text-white placeholder-slate-500 focus:outline-none focus:border-amber-400/60"
                      />
                      <button
                        type="submit"
                        disabled={portBusy}
                        className="px-3 py-1.5 rounded-xl bg-white/10 hover:bg-white/18 border border-white/15 text-xs font-semibold text-white transition cursor-pointer"
                      >
                        Применить
                      </button>
                    </form>
                  </div>

                  {hostError && (
                    <div className="rounded-xl bg-red-500/15 border border-red-400/35 px-3 py-2 text-xs text-red-200">
                      {hostError}
                    </div>
                  )}
                </section>

                {/* Connected Friends + Traffic Card */}
                <section className="glass-surface rounded-[22px] p-5 space-y-3.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <h3 className="text-sm font-bold text-white flex items-center gap-2">
                      <Users className="w-4 h-4 text-emerald-300" />
                      Подключённые друзья ({host.peers.length})
                    </h3>
                    <div className="flex items-center gap-3 text-xs text-slate-300">
                      <span className="inline-flex items-center gap-1">
                        <ArrowUpFromLine className="w-3.5 h-3.5 text-amber-300" />
                        {formatBytes(host.total_bytes_tx)}
                      </span>
                      <span className="inline-flex items-center gap-1">
                        <ArrowDownToLine className="w-3.5 h-3.5 text-sky-300" />
                        {formatBytes(host.total_bytes_rx)}
                      </span>
                    </div>
                  </div>

                  {host.peers.length === 0 ? (
                    <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] py-6 px-4 text-center text-xs text-slate-400">
                      Пока никто не подключился. Отправьте ключ комнаты друзьям — они появятся здесь сразу после подключения.
                    </div>
                  ) : (
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
                      {host.peers.map((peer) => (
                        <div
                          key={peer.peer_id}
                          className="rounded-xl bg-white/[0.05] border border-white/10 p-3 flex items-center justify-between gap-3"
                        >
                          <div className="min-w-0">
                            <div className="text-sm font-semibold text-white truncate flex items-center gap-2">
                              <span>{peer.player_name}</span>
                              {peer.active_streams > 0 && (
                                <span className="px-1.5 py-0.5 rounded-md text-[10px] font-bold bg-emerald-500/20 text-emerald-300 border border-emerald-400/35">
                                  В игре
                                </span>
                              )}
                            </div>
                            <div className="text-[11px] font-mono text-slate-400 truncate">
                              ID: {peer.peer_id.slice(0, 14)}…
                            </div>
                          </div>
                          <div className="text-right text-[11px] text-slate-300 shrink-0 space-y-0.5">
                            <div>↑ {formatBytes(peer.bytes_tx)}</div>
                            <div>↓ {formatBytes(peer.bytes_rx)}</div>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </section>
              </div>
            )}
          </div>
        )}

        {/* ===================== JOIN (CLIENT) MODE ===================== */}
        {mode === "join" && (
          <div className="space-y-3.5">
            {!client ? (
              <section className="glass-surface rounded-[22px] p-5 max-w-2xl mx-auto space-y-4">
                <div className="space-y-1">
                  <h2 className="text-base font-bold text-white flex items-center gap-2">
                    <KeyRound className="w-4 h-4 text-sky-300" />
                    Подключиться к комнате друга
                  </h2>
                  <p className="text-xs text-slate-300/85">
                    Вставьте ключ <code className="text-sky-200">KOSTER-...</code>, который прислал хост. Костёр поднимет локальный туннель и проверит совместимость модов.
                  </p>
                </div>

                <form onSubmit={handleConnectClient} className="space-y-3">
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={roomKeyInput}
                      onChange={(e) => {
                        setRoomKeyInput(e.target.value);
                        setJoinError(null);
                      }}
                      placeholder="KOSTER-endpoint..."
                      className="flex-1 min-w-0 px-3.5 py-2.5 rounded-xl bg-black/45 border border-white/14 font-mono text-xs lg:text-sm text-white placeholder-slate-500 focus:outline-none focus:border-sky-400/60"
                      autoFocus
                    />
                    <button
                      type="button"
                      onClick={() => void handlePasteKey()}
                      className="px-3 py-2.5 rounded-xl bg-white/[0.08] hover:bg-white/15 border border-white/12 text-slate-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer shrink-0"
                      title="Вставить из буфера обмена"
                    >
                      <ClipboardPaste className="w-4 h-4" />
                      Вставить
                    </button>
                  </div>

                  {joinError && (
                    <div className="rounded-xl bg-red-500/15 border border-red-400/35 px-3.5 py-2.5 text-xs text-red-200 flex items-center gap-2">
                      <AlertTriangle className="w-4 h-4 shrink-0 text-red-400" />
                      <span>{joinError}</span>
                    </div>
                  )}

                  <button
                    type="submit"
                    disabled={joinBusy || !roomKeyInput.trim()}
                    className="w-full py-3 rounded-xl bg-gradient-to-r from-sky-500 to-blue-500 hover:from-sky-400 hover:to-blue-400 disabled:opacity-50 text-slate-950 font-bold text-sm flex items-center justify-center gap-2 shadow-[0_8px_28px_rgba(56,189,248,0.28)] transition cursor-pointer"
                  >
                    {joinBusy ? (
                      <>
                        <Loader2 className="w-4 h-4 animate-spin" />
                        <span>Подключение к хосту…</span>
                      </>
                    ) : (
                      <>
                        <Wifi className="w-4 h-4" />
                        <span>Подключиться</span>
                      </>
                    )}
                  </button>
                </form>
              </section>
            ) : (
              /* Active Client Connection View */
              <div className="space-y-3.5">
                {/* Connected Room Summary + Local Address */}
                <div className="grid grid-cols-1 lg:grid-cols-12 gap-3.5">
                  {/* Room Meta */}
                  <section className="lg:col-span-7 glass-surface rounded-[22px] p-5 space-y-3.5">
                    <div className="flex items-start justify-between gap-3">
                      <div className="space-y-1 min-w-0">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-bold bg-sky-500/20 border border-sky-400/40 text-sky-200">
                            <span className="w-2 h-2 rounded-full bg-sky-400" />
                            Туннель активен
                          </span>
                          {client.rtt_ms !== null && (
                            <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] font-semibold bg-white/[0.08] border border-white/10 text-emerald-300">
                              <Activity className="w-3 h-3" />
                              {client.rtt_ms} мс
                            </span>
                          )}
                        </div>
                        <h2 className="text-base lg:text-lg font-bold text-white truncate">
                          {client.manifest.room_name}
                        </h2>
                        <div className="text-xs text-slate-400">
                          Хост: <span className="text-slate-200 font-medium">{client.manifest.host_name}</span>
                        </div>
                      </div>

                      <button
                        type="button"
                        disabled={joinBusy}
                        onClick={() => void handleDisconnectClient()}
                        className="px-3.5 py-2 rounded-xl bg-red-500/20 hover:bg-red-500/30 border border-red-400/40 text-red-200 font-semibold text-xs flex items-center gap-1.5 transition cursor-pointer shrink-0"
                      >
                        <Unplug className="w-3.5 h-3.5" />
                        Отключиться
                      </button>
                    </div>

                    <div className="flex flex-wrap items-center gap-2 text-xs">
                      <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-slate-100 font-medium">
                        MC {client.manifest.mc_version}
                      </span>
                      <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-amber-200 font-medium">
                        {loaderLabel(client.manifest.loader)}
                      </span>
                      <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-slate-300">
                        {formatModsCount(client.manifest.mods.length)}
                      </span>
                      {client.manifest.lan_port_ready ? (
                        <span className="px-2.5 py-1 rounded-lg bg-emerald-500/15 border border-emerald-400/35 text-emerald-300 font-semibold">
                          Мир открыт ✓
                        </span>
                      ) : (
                        <span className="px-2.5 py-1 rounded-lg bg-amber-500/15 border border-amber-400/35 text-amber-200 font-semibold">
                          Хост ещё не открыл мир для сети…
                        </span>
                      )}
                    </div>

                    <div className="flex items-center gap-4 text-[11px] text-slate-400 pt-1 border-t border-white/10">
                      <span>↑ {formatBytes(client.total_bytes_tx)}</span>
                      <span>↓ {formatBytes(client.total_bytes_rx)}</span>
                      <span>Активных потоков: {client.active_streams}</span>
                    </div>
                  </section>

                  {/* Local Address Card */}
                  <section className="lg:col-span-5 glass-surface rounded-[22px] p-5 flex flex-col justify-between gap-3">
                    <div className="space-y-2">
                      <div className="text-[11px] font-bold uppercase tracking-wider text-sky-300">
                        Адрес сервера в Minecraft
                      </div>
                      <div className="flex items-center gap-2">
                        <div className="flex-1 font-mono text-base lg:text-lg font-extrabold text-white bg-black/45 border border-sky-400/35 rounded-xl px-3.5 py-2.5 select-all truncate">
                          {client.local_bind_addr}
                        </div>
                        <button
                          type="button"
                          onClick={() => void handleCopyLocalAddr(client.local_bind_addr)}
                          className="px-3.5 py-2.5 rounded-xl bg-sky-500 hover:bg-sky-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer shrink-0"
                        >
                          {addrCopied ? (
                            <>
                              <Check className="w-4 h-4" />
                              Скопировано
                            </>
                          ) : (
                            <>
                              <Copy className="w-4 h-4" />
                              Копировать
                            </>
                          )}
                        </button>
                      </div>
                    </div>
                    <p className="text-[11px] text-slate-300/85 leading-relaxed rounded-xl bg-sky-500/10 border border-sky-400/25 px-3 py-2">
                      Мир также <strong>автоматически появится</strong> внизу списка «Сетевая игра» в Minecraft (LAN) — или подключитесь напрямую по адресу выше.
                    </p>
                  </section>
                </div>

                {/* Mod Sync & Instance Matching Card */}
                <section className="glass-surface rounded-[22px] p-5 space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <h3 className="text-sm font-bold text-white flex items-center gap-2">
                      <PackageCheck className="w-4 h-4 text-amber-300" />
                      Сверка сборки и модов
                    </h3>
                    <div className="flex items-center gap-2">
                      {targetInstanceId && (
                        <button
                          type="button"
                          disabled={comparing || installingMissing}
                          onClick={() => void runCompareMods(targetInstanceId)}
                          className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/14 border border-white/12 text-xs font-semibold text-slate-200 flex items-center gap-1.5 transition cursor-pointer"
                        >
                          <RefreshCw className={`w-3.5 h-3.5 ${comparing ? "animate-spin" : ""}`} />
                          Перепроверить
                        </button>
                      )}
                      {selectedTargetInstance && (
                        <button
                          type="button"
                          disabled={isGameRunning || isPreparing || installingMissing}
                          onClick={() => onLaunch(selectedTargetInstance.config.id)}
                          className="px-4 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer"
                        >
                          <Play className="w-3.5 h-3.5 fill-current" />
                          {isGameRunning ? "Игра запущена" : "Играть на этой сборке"}
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Instance Picker or 1-Click Create Matching Instance */}
                  <div className="grid grid-cols-1 md:grid-cols-12 gap-3 items-end">
                    <div className="md:col-span-7">
                      <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1.5">
                        Ваша сборка для игры с другом
                      </label>
                      {instances.length === 0 ? (
                        <div className="rounded-xl bg-white/[0.04] border border-white/10 px-3 py-2 text-xs text-slate-400">
                          Нет сборок — создайте подходящую сборку кнопкой справа.
                        </div>
                      ) : (
                        <select
                          value={targetInstanceId}
                          onChange={(e) => setTargetInstanceId(e.target.value)}
                          className="w-full px-3.5 py-2.5 rounded-xl bg-black/45 border border-white/12 text-sm text-white focus:outline-none focus:border-amber-400/60"
                        >
                          {instances.map((inst) => (
                            <option
                              key={inst.config.id}
                              value={inst.config.id}
                              className="bg-[#0f1624] text-white"
                            >
                              {inst.config.name} — MC {inst.config.mc_version} ·{" "}
                              {loaderShortName(inst.config.loader)} ({formatModsCount(inst.mods_count)})
                            </option>
                          ))}
                        </select>
                      )}
                    </div>

                    {!matchingInstance && (
                      <div className="md:col-span-5">
                        <button
                          type="button"
                          disabled={creatingCompatible}
                          onClick={() => void handleCreateCompatibleInstance()}
                          className="w-full py-2.5 px-3.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
                        >
                          {creatingCompatible ? (
                            <Loader2 className="w-4 h-4 animate-spin" />
                          ) : (
                            <PlusCircle className="w-4 h-4" />
                          )}
                          <span>
                            Создать подходящую сборку ({client.manifest.mc_version} ·{" "}
                            {loaderShortName(client.manifest.loader)})
                          </span>
                        </button>
                      </div>
                    )}
                  </div>

                  {/* Sync Comparison Results */}
                  {comparing && !syncReport ? (
                    <div className="flex items-center gap-2 text-xs text-slate-300 py-4">
                      <Loader2 className="w-4 h-4 animate-spin text-amber-300" />
                      <span>Сверяем версию, загрузчик и хеши модов…</span>
                    </div>
                  ) : syncReport ? (
                    <div className="space-y-3">
                      {/* Compatibility Summary Pills */}
                      <div className="flex flex-wrap items-center gap-2 text-xs">
                        <span
                          className={`px-2.5 py-1 rounded-lg border font-semibold ${
                            syncReport.mc_version_matches
                              ? "bg-emerald-500/15 border-emerald-400/35 text-emerald-300"
                              : "bg-red-500/15 border-red-400/35 text-red-200"
                          }`}
                        >
                          Версия MC: {syncReport.mc_version_matches ? "совпадает ✓" : "не совпадает ✗"}
                        </span>
                        <span
                          className={`px-2.5 py-1 rounded-lg border font-semibold ${
                            syncReport.loader_matches
                              ? "bg-emerald-500/15 border-emerald-400/35 text-emerald-300"
                              : "bg-red-500/15 border-red-400/35 text-red-200"
                          }`}
                        >
                          Загрузчик: {syncReport.loader_matches ? "совпадает ✓" : "не совпадает ✗"}
                        </span>
                        <span className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/10 text-slate-200 font-medium flex items-center gap-1.5">
                          <Layers className="w-3.5 h-3.5 text-amber-300" />
                          Моды: {syncReport.matched_count} из {client.manifest.mods.length}
                        </span>
                      </div>

                      {isReadyToPlay && (
                        <div className="rounded-xl bg-emerald-500/12 border border-emerald-400/35 px-3.5 py-2.5 text-xs text-emerald-200 flex items-center gap-2 font-medium">
                          <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                          <span>
                            Сборка полностью совместима с комнатой хоста — можно нажимать «Играть»!
                          </span>
                        </div>
                      )}

                      {/* Missing Installable Mods */}
                      {syncReport.missing_installable.length > 0 && (
                        <div className="rounded-2xl bg-black/35 border border-amber-400/30 p-3.5 space-y-3">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="text-xs font-bold text-amber-200">
                              Недостающие моды ({syncReport.missing_installable.length}) — можно скачать автоматически
                            </div>
                            <button
                              type="button"
                              disabled={installingMissing || !syncReport.mc_version_matches || !syncReport.loader_matches}
                              onClick={() => void handleInstallMissingMods()}
                              className="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer"
                              title={
                                !syncReport.mc_version_matches || !syncReport.loader_matches
                                  ? "Сначала выберите или создайте сборку с той же версией MC и загрузчиком"
                                  : undefined
                              }
                            >
                              {installingMissing ? (
                                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                              ) : (
                                <Download className="w-3.5 h-3.5" />
                              )}
                              <span>
                                {installingMissing
                                  ? "Скачивание модов…"
                                  : `Скачать недостающие моды (${syncReport.missing_installable.length})`}
                              </span>
                            </button>
                          </div>

                          {/* Live Progress Bar during Mod Sync */}
                          {installingMissing && syncProgress && (
                            <div className="space-y-1.5">
                              <div className="flex items-center justify-between text-[11px] text-amber-200">
                                <span className="truncate">
                                  Установка: <strong>{syncProgress.mod_name}</strong>
                                </span>
                                <span className="shrink-0 font-mono">
                                  {syncProgress.current} / {syncProgress.total}
                                </span>
                              </div>
                              <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                                <div
                                  className="h-full bg-gradient-to-r from-amber-400 to-orange-500 transition-all duration-200"
                                  style={{
                                    width: `${
                                      syncProgress.total > 0
                                        ? Math.min(
                                            100,
                                            Math.round(
                                              (syncProgress.current / syncProgress.total) * 100
                                            )
                                          )
                                        : 15
                                    }%`,
                                  }}
                                />
                              </div>
                            </div>
                          )}

                          <div className="max-h-48 overflow-y-auto space-y-1.5 pr-1">
                            {syncReport.missing_installable.map((m) => {
                              const modUrl =
                                m.project_id && m.source === "modrinth"
                                  ? `https://modrinth.com/project/${m.project_id}`
                                  : m.project_id && m.source === "curse_forge"
                                  ? `https://www.curseforge.com/projects/${m.project_id}`
                                  : null;
                              return (
                                <div
                                  key={`${m.filename}:${m.sha1}`}
                                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.07] text-xs"
                                >
                                  <div className="min-w-0">
                                    <div className="font-semibold text-white truncate">
                                      {m.title || m.filename}
                                    </div>
                                    <div className="text-[10px] font-mono text-slate-400 truncate">
                                      {m.filename}
                                    </div>
                                  </div>
                                  <div className="flex items-center gap-2 shrink-0">
                                    <span className="px-2 py-0.5 rounded-md text-[10px] font-semibold bg-white/[0.07] text-slate-300">
                                      {m.source === "modrinth"
                                        ? "Modrinth"
                                        : m.source === "curse_forge"
                                        ? "CurseForge"
                                        : "SHA-1"}
                                    </span>
                                    <span className="text-[11px] text-slate-400">
                                      {formatBytes(m.file_size)}
                                    </span>
                                    {modUrl && (
                                      <button
                                        type="button"
                                        onClick={() => void openExternalUrl(modUrl)}
                                        className="p-1 rounded-lg bg-white/[0.06] hover:bg-white/[0.15] border border-white/10 text-slate-300 hover:text-amber-200 transition-colors cursor-pointer"
                                        title={`Открыть страницу «${m.title || m.filename}» в браузере`}
                                      >
                                        <ExternalLink className="w-3.5 h-3.5" />
                                      </button>
                                    )}
                                  </div>
                                </div>
                              );
                            })}
                          </div>
                        </div>
                      )}

                      {/* Missing Manual Mods (not on Modrinth/CurseForge & no hash) */}
                      {syncReport.missing_manual.length > 0 && (
                        <div className="rounded-2xl bg-amber-500/10 border border-amber-400/30 p-3.5 space-y-2">
                          <div className="text-xs font-bold text-amber-200 flex items-center gap-1.5">
                            <AlertTriangle className="w-4 h-4 shrink-0" />
                            Локальные моды хоста ({syncReport.missing_manual.length}) — нужно добавить вручную
                          </div>
                          <p className="text-[11px] text-amber-100/80">
                            Эти моды не найдены в каталогах Modrinth/CurseForge. Попросите хоста поделиться файлами или отключить их, если они клиентские:
                          </p>
                          <div className="flex flex-wrap gap-1.5">
                            {syncReport.missing_manual.map((m) => (
                              <span
                                key={m.filename}
                                className="px-2.5 py-1 rounded-lg bg-black/35 border border-amber-400/25 font-mono text-[11px] text-amber-100"
                              >
                                {m.filename}
                              </span>
                            ))}
                          </div>
                        </div>
                      )}

                      {/* Extra client mods note */}
                      {syncReport.extra_client_mods.length > 0 && (
                        <div className="text-[11px] text-slate-400 px-1">
                          Лишние моды в вашей сборке ({syncReport.extra_client_mods.length}):{" "}
                          <span className="text-slate-300">
                            {syncReport.extra_client_mods.slice(0, 6).join(", ")}
                            {syncReport.extra_client_mods.length > 6
                              ? ` и ещё ${syncReport.extra_client_mods.length - 6}`
                              : ""}
                          </span>
                          {" — клиентские моды (миникарты, шейдеры, оптимизация) обычно не мешают игре."}
                        </div>
                      )}
                    </div>
                  ) : null}
                </section>
              </div>
            )}
          </div>
        )}
      </div>
    </main>
  );
}
