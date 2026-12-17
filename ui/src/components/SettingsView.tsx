import { useEffect, useRef, useState } from "react";
import {
  ArrowUpCircle,
  Check,
  CheckCircle2,
  Cpu,
  ExternalLink,
  Eye,
  EyeOff,
  Flame,
  Globe,
  Loader2,
  RefreshCw,
  RotateCcw,
  Save,
  Sparkles,
  Trash2,
  Wallpaper,
} from "lucide-react";
import { api, kosterUrl, openExternalUrl, pickImageFile } from "../api";
import type {
  AppConfig,
  AppUpdateInfo,
  AppUpdateProgressEvent,
  BackgroundConfig,
  HardwareProfile,
  InstanceSummary,
  ProxyConfig,
  SaveConfigResult,
} from "../types";
import { formatBytes } from "../types";

interface SettingsViewProps {
  config: AppConfig;
  hardware: HardwareProfile | null;
  selectedInstance: InstanceSummary | null;
  bgRev: number;
  appUpdate: AppUpdateInfo | null;
  appUpdateChecking: boolean;
  appUpdateBusy: boolean;
  appUpdateProgress: AppUpdateProgressEvent | null;
  appUpdateStatusMsg: string | null;
  onCheckAppUpdate: (manual?: boolean) => Promise<void>;
  onInstallAppUpdate: () => void;
  onConfigUpdated: (cfg: AppConfig, bumpBg?: boolean) => void;
  onConfigSaved: (res: SaveConfigResult) => void;
  onClearInstanceBackground: (instanceId: string) => Promise<void>;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

export function SettingsView({
  config,
  hardware,
  selectedInstance,
  bgRev,
  appUpdate,
  appUpdateChecking,
  appUpdateBusy,
  appUpdateProgress,
  appUpdateStatusMsg,
  onCheckAppUpdate,
  onInstallAppUpdate,
  onConfigUpdated,
  onConfigSaved,
  onClearInstanceBackground,
  onToast,
}: SettingsViewProps) {
  // Background controls (instant live updates!)
  const [bg, setBg] = useState<BackgroundConfig>(config.background);
  const bgReqSeqRef = useRef(0);

  // System settings form
  const [defaultMem, setDefaultMem] = useState(config.default_memory_mb);
  const [maxDownloads, setMaxDownloads] = useState(config.max_concurrent_downloads);
  const [autoOptimize, setAutoOptimize] = useState(config.auto_optimize_new_instances);
  const [autoTranslate, setAutoTranslate] = useState(config.auto_translate_ru);
  const [proxyMode, setProxyMode] = useState<ProxyConfig["mode"]>(config.proxy.mode);
  const [proxyUrl, setProxyUrl] = useState(
    config.proxy.mode === "custom" ? config.proxy.url : ""
  );
  const [cfKey, setCfKey] = useState(config.curseforge_api_key ?? "");
  const [showCfKey, setShowCfKey] = useState(false);
  const [msClientId, setMsClientId] = useState(config.microsoft_client_id ?? "");
  const [showMsClientId, setShowMsClientId] = useState(false);

  const [mMojangMeta, setMMojangMeta] = useState(config.mirrors.mojang_meta ?? "");
  const [mMojangAssets, setMMojangAssets] = useState(config.mirrors.mojang_assets ?? "");
  const [mMojangLibs, setMMojangLibs] = useState(config.mirrors.mojang_libraries ?? "");
  const [mModrinthApi, setMModrinthApi] = useState(config.mirrors.modrinth_api ?? "");
  const [mModrinthCdn, setMModrinthCdn] = useState(config.mirrors.modrinth_cdn ?? "");
  const [mCurseForge, setMCurseForge] = useState(config.mirrors.curseforge_api ?? "");
  const [mAdoptium, setMAdoptium] = useState(config.mirrors.adoptium_api ?? "");

  const [saving, setSaving] = useState(false);
  const [bgBusy, setBgBusy] = useState(false);

  useEffect(() => {
    setBg(config.background);
  }, [config.background]);

  const applyBgLive = async (nextBg: BackgroundConfig) => {
    const seq = ++bgReqSeqRef.current;
    setBg(nextBg);
    // Apply optimistically to App immediately so LiveBackground responds on the same frame
    onConfigUpdated({ ...config, background: nextBg }, false);
    try {
      const updated = await api.updateBackgroundSettings(nextBg);
      if (seq === bgReqSeqRef.current) {
        onConfigUpdated(updated, false);
      }
    } catch (err) {
      if (seq === bgReqSeqRef.current) {
        onToast("error", String(err));
      }
    }
  };

  const handlePickGlobalBg = async () => {
    const file = await pickImageFile("Выберите своё фото для фона лаунчера", false);
    if (!file) return;
    setBgBusy(true);
    const seq = ++bgReqSeqRef.current;
    try {
      const updated = await api.setGlobalBackground(file);
      if (seq === bgReqSeqRef.current) {
        setBg(updated.background);
        onConfigUpdated(updated, true);
      }
      onToast("success", "Свой фон установлен!");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBgBusy(false);
    }
  };

  const handleClearGlobalBg = async () => {
    setBgBusy(true);
    const seq = ++bgReqSeqRef.current;
    try {
      const updated = await api.clearGlobalBackground();
      if (seq === bgReqSeqRef.current) {
        setBg(updated.background);
        onConfigUpdated(updated, true);
      }
      onToast("info", "Свой фон сброшен на «Ночной костёр»");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBgBusy(false);
    }
  };

  const handleAutoPickRam = () => {
    if (!hardware) return;
    const total = hardware.total_ram_mb;
    const rec =
      total <= 5120 ? 1536 : total <= 9216 ? 3072 : total <= 18432 ? 4096 : 6144;
    setDefaultMem(rec);
    onToast("info", `Подобрана оптимальная ОЗУ: ${rec} МБ (нажмите «Сохранить»)`);
  };

  const optStr = (v: string) => {
    const t = v.trim();
    return t ? t : null;
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      const proxy: ProxyConfig =
        proxyMode === "custom"
          ? { mode: "custom", url: proxyUrl.trim() }
          : { mode: proxyMode };

      const candidate: AppConfig = {
        ...config,
        default_memory_mb: Math.max(512, Math.min(65536, defaultMem)),
        max_concurrent_downloads: Math.max(1, Math.min(32, maxDownloads)),
        auto_optimize_new_instances: autoOptimize,
        auto_translate_ru: autoTranslate,
        proxy,
        curseforge_api_key: optStr(cfKey),
        microsoft_client_id: optStr(msClientId),
        mirrors: {
          mojang_meta: optStr(mMojangMeta),
          mojang_assets: optStr(mMojangAssets),
          mojang_libraries: optStr(mMojangLibs),
          modrinth_api: optStr(mModrinthApi),
          modrinth_cdn: optStr(mModrinthCdn),
          curseforge_api: optStr(mCurseForge),
          adoptium_api: optStr(mAdoptium),
        },
        background: bg,
      };
      const saved = await api.saveConfig(candidate);
      onConfigSaved(saved);
      onToast("success", "Настройки сохранены");
    } catch (err) {
      onToast("error", `Ошибка сохранения: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleResetForm = () => {
    setDefaultMem(config.default_memory_mb);
    setMaxDownloads(config.max_concurrent_downloads);
    setAutoOptimize(config.auto_optimize_new_instances);
    setAutoTranslate(config.auto_translate_ru);
    setProxyMode(config.proxy.mode);
    setProxyUrl(config.proxy.mode === "custom" ? config.proxy.url : "");
    setCfKey(config.curseforge_api_key ?? "");
    setMsClientId(config.microsoft_client_id ?? "");
    setMMojangMeta(config.mirrors.mojang_meta ?? "");
    setMMojangAssets(config.mirrors.mojang_assets ?? "");
    setMMojangLibs(config.mirrors.mojang_libraries ?? "");
    setMModrinthApi(config.mirrors.modrinth_api ?? "");
    setMModrinthCdn(config.mirrors.modrinth_cdn ?? "");
    setMCurseForge(config.mirrors.curseforge_api ?? "");
    setMAdoptium(config.mirrors.adoptium_api ?? "");
    onToast("info", "Несохранённые изменения сброшены");
  };

  return (
    <div className="relative z-10 flex-1 min-h-0 overflow-y-auto px-3 lg:px-4 pt-3.5 pb-6">
      <div className="max-w-4xl mx-auto space-y-4">
        {/* ================= APPEARANCE & LIVE BACKGROUND ================= */}
        <section className="rounded-[22px] glass-surface p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <Wallpaper className="w-5 h-5 text-amber-400" />
              <div>
                <h2 className="text-base font-bold text-white">Оформление и задний фон</h2>
                <p className="text-xs text-slate-400">
                  Установите своё фото или выберите встроенную тему. Для отдельных сборок можно задать персональный фон.
                </p>
              </div>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <button
                type="button"
                disabled={bgBusy}
                onClick={handlePickGlobalBg}
                className="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
              >
                <Wallpaper className="w-3.5 h-3.5" />
                Выбрать своё фото…
              </button>
              {bg.custom_file && (
                <button
                  type="button"
                  disabled={bgBusy}
                  onClick={handleClearGlobalBg}
                  className="px-3 py-2 rounded-xl bg-white/[0.07] hover:bg-red-500/20 border border-white/10 text-slate-300 hover:text-red-200 text-xs flex items-center gap-1 cursor-pointer"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  Сбросить
                </button>
              )}
            </div>
          </div>

          {/* Notice if active instance has its own personal background */}
          {selectedInstance?.has_background && (
            <div className="rounded-xl bg-amber-500/12 border border-amber-400/35 px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
              <span className="text-amber-100">
                У выбранной сборки «<strong>{selectedInstance.config.name}</strong>» установлен персональный фон — на вкладке «Сборки» он перекрывает общий.
              </span>
              <button
                type="button"
                onClick={() => void onClearInstanceBackground(selectedInstance.config.id)}
                className="px-2.5 py-1 rounded-lg bg-amber-500/25 hover:bg-amber-500/40 text-amber-100 font-semibold text-[11px] cursor-pointer"
              >
                Сбросить фон сборки
              </button>
            </div>
          )}

          {/* Preset Cards */}
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            {/* Preset 1: Campfire Night */}
            <button
              type="button"
              onClick={() => void applyBgLive({ ...bg, preset: "campfire-night" })}
              className={`group relative rounded-xl overflow-hidden border text-left transition cursor-pointer ${
                bg.preset === "campfire-night"
                  ? "border-amber-400 ring-2 ring-amber-400/35"
                  : "border-white/12 hover:border-white/25"
              }`}
            >
              <div
                className="h-24 bg-cover bg-center"
                style={{ backgroundImage: 'url("/backgrounds/campfire-night.jpg")' }}
              />
              <div className="p-2.5 bg-black/50 flex items-center justify-between">
                <span className="text-xs font-semibold text-white">Ночной костёр</span>
                {bg.preset === "campfire-night" && (
                  <Check className="w-4 h-4 text-amber-400" />
                )}
              </div>
            </button>

            {/* Preset 2: Dark Minimal */}
            <button
              type="button"
              onClick={() => void applyBgLive({ ...bg, preset: "dark-minimal" })}
              className={`group relative rounded-xl overflow-hidden border text-left transition cursor-pointer ${
                bg.preset === "dark-minimal"
                  ? "border-amber-400 ring-2 ring-amber-400/35"
                  : "border-white/12 hover:border-white/25"
              }`}
            >
              <div className="h-24 bg-gradient-to-br from-[#0b0f17] via-[#131a29] to-[#1e1b2e]" />
              <div className="p-2.5 bg-black/50 flex items-center justify-between">
                <span className="text-xs font-semibold text-white">Тёмный минимализм</span>
                {bg.preset === "dark-minimal" && (
                  <Check className="w-4 h-4 text-amber-400" />
                )}
              </div>
            </button>

            {/* Preset 3: Custom Photo */}
            <button
              type="button"
              onClick={() => {
                if (bg.custom_file) {
                  void applyBgLive({ ...bg, preset: "custom" });
                } else {
                  void handlePickGlobalBg();
                }
              }}
              className={`group relative rounded-xl overflow-hidden border text-left transition cursor-pointer ${
                bg.preset === "custom" && bg.custom_file
                  ? "border-amber-400 ring-2 ring-amber-400/35"
                  : "border-white/12 hover:border-white/25"
              }`}
            >
              {bg.custom_file ? (
                <div
                  className="h-24 bg-cover bg-center"
                  style={{ backgroundImage: `url("${kosterUrl("global-bg", bgRev)}")` }}
                />
              ) : (
                <div className="h-24 bg-white/[0.04] flex flex-col items-center justify-center gap-1 text-slate-400">
                  <Wallpaper className="w-6 h-6" />
                  <span className="text-[11px]">Нажмите, чтобы выбрать</span>
                </div>
              )}
              <div className="p-2.5 bg-black/50 flex items-center justify-between">
                <span className="text-xs font-semibold text-white">Своё фото</span>
                {bg.preset === "custom" && bg.custom_file && (
                  <Check className="w-4 h-4 text-amber-400" />
                )}
              </div>
            </button>
          </div>

          {/* Sliders & Embers toggle */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 pt-1">
            <div className="space-y-1.5">
              <div className="flex items-center justify-between text-xs">
                <span className="text-slate-300 font-medium">Затемнение фона</span>
                <span className="font-mono text-amber-300">{bg.dim_percent}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={85}
                value={bg.dim_percent}
                onChange={(e) =>
                  void applyBgLive({ ...bg, dim_percent: Number(e.target.value) })
                }
                className="w-full accent-amber-500"
              />
            </div>

            <div className="space-y-1.5">
              <div className="flex items-center justify-between text-xs">
                <span className="text-slate-300 font-medium">Размытие фона</span>
                <span className="font-mono text-amber-300">{bg.blur_px} px</span>
              </div>
              <input
                type="range"
                min={0}
                max={24}
                value={bg.blur_px}
                onChange={(e) =>
                  void applyBgLive({ ...bg, blur_px: Number(e.target.value) })
                }
                className="w-full accent-amber-500"
              />
            </div>
          </div>

          <label className="flex items-center gap-2.5 text-xs text-slate-200 cursor-pointer pt-1">
            <input
              type="checkbox"
              checked={bg.show_embers}
              onChange={(e) =>
                void applyBgLive({ ...bg, show_embers: e.target.checked })
              }
              className="accent-amber-500 w-4 h-4"
            />
            <Flame className="w-4 h-4 text-orange-400" />
            <span>
              Живые искорки костра (только для фона «Ночной костёр»; автоматически ставятся на паузу при запуске Minecraft или сворачивании)
            </span>
          </label>
        </section>

        {/* ================= HARDWARE SUMMARY ================= */}
        {hardware && (
          <section className="rounded-2xl bg-[#0e1420]/70 backdrop-blur-xl border border-white/10 p-4 flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-3 min-w-0">
              <Cpu className="w-5 h-5 text-sky-400 shrink-0" />
              <div className="text-xs space-y-0.5 min-w-0">
                <div className="font-semibold text-white truncate">
                  {hardware.cpu_brand} · {hardware.physical_cores} ядер / {hardware.logical_cores}{" "}
                  потоков · {(hardware.total_ram_mb / 1024).toFixed(1)} ГБ ОЗУ
                </div>
                <div className="text-slate-400 truncate">
                  GPU: {hardware.primary_gpu?.name ?? "Не определена"}
                  {hardware.has_hybrid_graphics ? " (гибридная графика)" : ""}
                </div>
              </div>
            </div>
            <button
              type="button"
              onClick={handleAutoPickRam}
              className="px-3 py-1.5 rounded-xl bg-white/[0.08] hover:bg-white/14 border border-white/10 text-xs font-semibold text-amber-200 flex items-center gap-1.5 cursor-pointer"
            >
              <Sparkles className="w-3.5 h-3.5" />
              Подобрать ОЗУ
            </button>
          </section>
        )}

        {/* ================= SYSTEM & NETWORK FORM ================= */}
        <form onSubmit={handleSave} className="space-y-4">
          {/* Performance & Behavior */}
          <section className="rounded-2xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/10 p-5 space-y-4">
            <h3 className="text-sm font-bold text-white">Производительность и поведение</h3>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
              <div className="space-y-1.5">
                <label className="block text-xs text-slate-300">
                  ОЗУ по умолчанию ({defaultMem} МБ)
                </label>
                <div className="flex items-center gap-2.5">
                  <input
                    type="range"
                    min={512}
                    max={16384}
                    step={256}
                    value={Math.min(16384, Math.max(512, defaultMem))}
                    onChange={(e) => setDefaultMem(Number(e.target.value))}
                    className="flex-1 accent-amber-500"
                  />
                  <input
                    type="number"
                    min={512}
                    max={65536}
                    value={defaultMem}
                    onChange={(e) => setDefaultMem(Number(e.target.value) || 4096)}
                    className="w-24 px-2.5 py-1.5 rounded-xl bg-black/40 border border-white/12 text-xs text-white text-right"
                  />
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="block text-xs text-slate-300">
                  Потоков загрузки ({maxDownloads})
                </label>
                <input
                  type="range"
                  min={1}
                  max={32}
                  value={maxDownloads}
                  onChange={(e) => setMaxDownloads(Number(e.target.value))}
                  className="w-full accent-amber-500 mt-2"
                />
              </div>
            </div>

            <div className="flex flex-wrap gap-5 pt-1">
              <label className="flex items-center gap-2 text-xs text-slate-200 cursor-pointer">
                <input
                  type="checkbox"
                  checked={autoOptimize}
                  onChange={(e) => setAutoOptimize(e.target.checked)}
                  className="accent-amber-500"
                />
                Автоматически оптимизировать новые сборки под мой ПК
              </label>
              <label className="flex items-center gap-2 text-xs text-slate-200 cursor-pointer">
                <input
                  type="checkbox"
                  checked={autoTranslate}
                  onChange={(e) => setAutoTranslate(e.target.checked)}
                  className="accent-amber-500"
                />
                Автоперевод описаний модов на русский (RU)
              </label>
            </div>
          </section>

          {/* Network, Proxy, CurseForge & Mirrors */}
          <section className="rounded-2xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/10 p-5 space-y-4">
            <div className="flex items-center gap-2">
              <Globe className="w-4 h-4 text-amber-400" />
              <h3 className="text-sm font-bold text-white">Сеть, прокси, CurseForge и зеркала</h3>
            </div>

            {/* Proxy */}
            <div className="space-y-2">
              <div className="flex flex-wrap gap-2">
                {(
                  [
                    { id: "none", label: "Без прокси" },
                    { id: "system", label: "Системный" },
                    { id: "custom", label: "Свой HTTP / SOCKS5" },
                  ] as const
                ).map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => setProxyMode(m.id)}
                    className={`px-3 py-1.5 rounded-xl text-xs font-semibold border cursor-pointer ${
                      proxyMode === m.id
                        ? "bg-amber-500/25 border-amber-400/50 text-amber-100"
                        : "bg-white/[0.04] border-white/10 text-slate-300"
                    }`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
              {proxyMode === "custom" && (
                <input
                  type="text"
                  value={proxyUrl}
                  onChange={(e) => setProxyUrl(e.target.value)}
                  placeholder="socks5h://127.0.0.1:1080 или http://host:port"
                  className="w-full px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-xs text-white placeholder-slate-500"
                />
              )}
            </div>

            {/* CurseForge API key */}
            <div>
              <label className="block text-xs text-slate-300 mb-1">
                CurseForge API-ключ (console.curseforge.com)
              </label>
              <div className="flex items-center gap-2">
                <input
                  type={showCfKey ? "text" : "password"}
                  value={cfKey}
                  onChange={(e) => setCfKey(e.target.value)}
                  placeholder="Оставьте пустым, если используете только Modrinth"
                  className="flex-1 px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-xs text-white placeholder-slate-500"
                />
                <button
                  type="button"
                  onClick={() => setShowCfKey((v) => !v)}
                  className="p-2 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-300 cursor-pointer"
                >
                  {showCfKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
            </div>

            {/* Microsoft Azure Client ID */}
            <div>
              <label className="block text-xs text-slate-300 mb-1">
                Microsoft Azure Client ID (для официального входа по лицензии Minecraft)
              </label>
              <div className="flex items-center gap-2">
                <input
                  type={showMsClientId ? "text" : "password"}
                  value={msClientId}
                  onChange={(e) => setMsClientId(e.target.value)}
                  placeholder="UUID приложения Azure AD (Public Client / Device Code Flow)"
                  className="flex-1 min-w-0 px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-xs text-white placeholder-slate-500"
                />
                <button
                  type="button"
                  onClick={() => setShowMsClientId((v) => !v)}
                  className="p-2 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-slate-300 cursor-pointer shrink-0"
                  title={showMsClientId ? "Скрыть" : "Показать"}
                >
                  {showMsClientId ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <p className="text-[11px] text-slate-400 mt-1">
                Используется для OAuth 2.0 Device Code Flow (Microsoft → Xbox Live → XSTS → Minecraft). Также можно задать через переменную окружения{" "}
                <code className="text-sky-300">KOSTER_MICROSOFT_CLIENT_ID</code>.
              </p>
            </div>

            {/* 7 Mirrors */}
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
              {[
                { label: "Mojang Meta Mirror", val: mMojangMeta, set: setMMojangMeta },
                { label: "Mojang Assets Mirror", val: mMojangAssets, set: setMMojangAssets },
                { label: "Mojang Libraries Mirror", val: mMojangLibs, set: setMMojangLibs },
                { label: "Modrinth API Mirror", val: mModrinthApi, set: setMModrinthApi },
                { label: "Modrinth CDN Mirror", val: mModrinthCdn, set: setMModrinthCdn },
                { label: "CurseForge API Mirror", val: mCurseForge, set: setMCurseForge },
                { label: "Adoptium Java Mirror", val: mAdoptium, set: setMAdoptium },
              ].map((m) => (
                <div key={m.label}>
                  <label className="block text-[11px] text-slate-400 mb-1">{m.label}</label>
                  <input
                    type="text"
                    value={m.val}
                    onChange={(e) => m.set(e.target.value)}
                    placeholder="По умолчанию (официальный)"
                    className="w-full px-3 py-1.5 rounded-xl bg-black/35 border border-white/10 text-xs text-white placeholder-slate-500"
                  />
                </div>
              ))}
            </div>
          </section>

          {/* Actions */}
          <div className="flex items-center justify-end gap-2.5">
            <button
              type="button"
              onClick={handleResetForm}
              className="px-4 py-2 rounded-xl bg-white/[0.07] hover:bg-white/14 border border-white/10 text-xs font-semibold text-slate-200 flex items-center gap-1.5 cursor-pointer"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              Сбросить
            </button>
            <button
              type="submit"
              disabled={saving}
              className="min-w-[160px] justify-center px-5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition-colors cursor-pointer"
            >
              <Save className="w-4 h-4 shrink-0" />
              <span>{saving ? "Сохранение..." : "Сохранить настройки"}</span>
            </button>
          </div>
        </form>

        {/* Updates & App Version Card */}
        <section className="rounded-2xl glass-surface p-5 space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <div className="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-400/30 flex items-center justify-center shrink-0">
                <ArrowUpCircle className="w-5 h-5 text-emerald-300" />
              </div>
              <div>
                <h2 className="text-sm font-bold text-white">Обновления и версия</h2>
                <p className="text-xs text-slate-400">
                  Установлена версия:{" "}
                  <span className="text-slate-200 font-semibold font-mono">
                    Костёр v{appUpdate?.current_version ?? "1.0.7"}
                  </span>
                </p>
              </div>
            </div>

            <button
              type="button"
              disabled={appUpdateChecking || appUpdateBusy}
              onClick={() => void onCheckAppUpdate(true)}
              className="min-w-[188px] justify-center px-3.5 py-2 rounded-xl bg-white/[0.08] hover:bg-white/14 disabled:opacity-50 border border-white/12 text-xs font-semibold text-white flex items-center gap-1.5 transition-colors cursor-pointer"
            >
              {appUpdateChecking ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
              ) : (
                <RefreshCw className="w-3.5 h-3.5 shrink-0" />
              )}
              <span>{appUpdateChecking ? "Проверка…" : "Проверить обновления"}</span>
            </button>
          </div>

          {appUpdate && !appUpdate.update_available && !appUpdateStatusMsg && (
            <div className="rounded-xl bg-emerald-500/10 border border-emerald-400/30 px-3.5 py-2 text-xs text-emerald-200 flex items-center gap-2">
              <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
              <span>Установлена последняя версия ✓</span>
            </div>
          )}

          {appUpdateStatusMsg && (
            <div className="rounded-xl bg-white/[0.05] border border-white/10 px-3.5 py-2 text-xs text-slate-200">
              {appUpdateStatusMsg}
            </div>
          )}

          {appUpdate?.update_available && appUpdate.latest_version && (
            <div className="rounded-xl bg-emerald-500/12 border border-emerald-400/35 p-3.5 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-bold text-emerald-200">
                    Доступна новая версия Костёр v{appUpdate.latest_version}
                  </div>
                  <div className="text-[11px] text-slate-300/80">
                    Подписанный релиз GitHub (Ed25519)
                  </div>
                </div>
                {appUpdate.in_place_supported ? (
                  <button
                    type="button"
                    disabled={appUpdateBusy}
                    onClick={onInstallAppUpdate}
                    className="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer"
                  >
                    {appUpdateBusy ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="w-3.5 h-3.5" />
                    )}
                    <span>{appUpdateBusy ? "Установка…" : "Обновить и перезапустить"}</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => void openExternalUrl(appUpdate.release_page_url)}
                    className="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition cursor-pointer"
                  >
                    <ExternalLink className="w-3.5 h-3.5" />
                    <span>Открыть релиз v{appUpdate.latest_version} ↗</span>
                  </button>
                )}
              </div>

              {appUpdate.notes && (
                <div className="max-h-36 overflow-y-auto rounded-lg bg-black/35 border border-white/10 p-2.5 text-[11px] text-slate-200 whitespace-pre-wrap leading-relaxed">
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
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
