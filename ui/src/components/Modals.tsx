import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Archive,
  Check,
  Download,
  ExternalLink,
  FolderOpen,
  Map as MapIcon,
  Plus,
  RefreshCw,
  Upload,
  X,
} from "lucide-react";
import { api, openExternalUrl, pickArchiveFile, pickDirectory } from "../api";
import type {
  ExternalLauncherKind,
  ExternalProfile,
  ExternalWorld,
  InstanceSummary,
  LoaderKind,
  ManualDownloadItem,
  ModLoader,
  ModpackPreview,
} from "../types";
import { formatBytes, loaderLabel } from "../types";

// ---------------------------------------------------------------------------
// 1. Create Instance Modal
// ---------------------------------------------------------------------------

interface CreateInstanceModalProps {
  mcReleases: string[];
  mcAllVersions: string[];
  defaultMemoryMb: number;
  onClose: () => void;
  onCreated: (created: InstanceSummary) => Promise<void>;
}

export function CreateInstanceModal({
  mcReleases,
  mcAllVersions,
  defaultMemoryMb,
  onClose,
  onCreated,
}: CreateInstanceModalProps) {
  const [name, setName] = useState("");
  const [mcVersion, setMcVersion] = useState(mcReleases[0] ?? "1.21.4");
  const [showSnapshots, setShowSnapshots] = useState(false);
  const [loaderKind, setLoaderKind] = useState<LoaderKind>("fabric");
  const [loaderVersion, setLoaderVersion] = useState("");
  const [loaderVersions, setLoaderVersions] = useState<string[]>([]);
  const [loaderLoading, setLoaderLoading] = useState(false);
  const [memoryInput, setMemoryInput] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const mcOptions = useMemo(() => {
    const src = showSnapshots ? mcAllVersions : mcReleases;
    const list =
      src.length > 0 ? [...src] : ["26.4", "1.21.4", "1.21.1", "1.20.1", "1.19.2", "1.12.2"];
    if (mcVersion && !list.includes(mcVersion)) list.unshift(mcVersion);
    return list;
  }, [showSnapshots, mcAllVersions, mcReleases, mcVersion]);

  useEffect(() => {
    if (loaderKind === "vanilla" || !mcVersion.trim()) {
      setLoaderVersions([]);
      return;
    }
    let cancelled = false;
    setLoaderLoading(true);
    const param = loaderKind === "neo_forge" ? "neoforge" : loaderKind;
    api
      .fetchLoaderVersions(param, mcVersion.trim())
      .then((vers) => {
        if (!cancelled) setLoaderVersions(vers);
      })
      .catch(() => {
        if (!cancelled) setLoaderVersions([]);
      })
      .finally(() => {
        if (!cancelled) setLoaderLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [loaderKind, mcVersion]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!name.trim()) {
      setError("Введите название сборки");
      return;
    }
    let memoryMb: number | null = null;
    if (memoryInput.trim()) {
      const parsed = Number(memoryInput.trim());
      if (!Number.isFinite(parsed) || parsed < 512 || parsed > 65536) {
        setError("ОЗУ должна быть числом от 512 до 65536 МБ (или пустой)");
        return;
      }
      memoryMb = Math.round(parsed);
    }

    const loader: ModLoader =
      loaderKind === "vanilla"
        ? { type: "vanilla" }
        : { type: loaderKind, version: loaderVersion.trim() };

    setSubmitting(true);
    try {
      const created = await api.createInstance({
        name: name.trim(),
        mc_version: mcVersion.trim(),
        loader,
        memory_mb: memoryMb,
      });
      await onCreated(created);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-md flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-[min(500px,94vw)] max-h-[88vh] overflow-y-auto rounded-[22px] glass-popover p-5 lg:p-6 space-y-4 flex flex-col"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <h2 className="text-lg font-bold text-white">Новая сборка</h2>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-3.5">
          <div>
            <label className="block text-xs text-slate-400 mb-1">Название сборки</label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Например: Выживание 1.21.4"
              className="w-full px-3.5 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-amber-400/60"
              autoFocus
            />
          </div>

          <div>
            <div className="flex items-center justify-between mb-1">
              <label className="text-xs text-slate-400">Версия Minecraft</label>
              <label className="flex items-center gap-1.5 text-xs text-slate-400 cursor-pointer">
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
              className="w-full px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-sm text-white"
            >
              {mcOptions.map((v) => (
                <option key={v} value={v}>
                  {v}
                </option>
              ))}
            </select>
          </div>

          <div className="space-y-2">
            <label className="block text-xs text-slate-400">Загрузчик</label>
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
                  className={`px-3 py-1.5 rounded-xl text-xs font-semibold border cursor-pointer ${
                    loaderKind === l.id
                      ? "bg-amber-500/25 border-amber-400/50 text-amber-100"
                      : "bg-white/[0.05] border-white/10 text-slate-300"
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
                className="w-full px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white"
              >
                <option value="">
                  {loaderLoading ? "Загрузка версий..." : "Авто (рекомендуемая)"}
                </option>
                {loaderVersions.map((lv) => (
                  <option key={lv} value={lv}>
                    {lv}
                  </option>
                ))}
              </select>
            )}
          </div>

          <div>
            <label className="block text-xs text-slate-400 mb-1">
              ОЗУ (МБ, пусто = авто / {defaultMemoryMb} МБ)
            </label>
            <input
              type="text"
              value={memoryInput}
              onChange={(e) => setMemoryInput(e.target.value)}
              placeholder="По умолчанию"
              className="w-full px-3.5 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white placeholder-slate-500"
            />
          </div>

          {error && (
            <div className="rounded-xl bg-red-500/15 border border-red-400/35 px-3 py-2 text-xs text-red-200">
              {error}
            </div>
          )}

          <div className="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-xl bg-white/[0.07] hover:bg-white/14 text-xs font-semibold text-slate-200 cursor-pointer"
            >
              Отмена
            </button>
            <button
              type="submit"
              disabled={submitting}
              className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
            >
              <Plus className="w-4 h-4" />
              {submitting ? "Создание..." : "Создать сборку"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 2. 3-Tab Import Wizard Modal
// ---------------------------------------------------------------------------

interface ImportWizardModalProps {
  initialTab: "launchers" | "modpack" | "world";
  instances: InstanceSummary[];
  selectedInstanceId: string | null;
  mcReleases: string[];
  isModpackInstalling: boolean;
  onClose: () => void;
  onRefreshInstances: () => Promise<void>;
  onInstallLocalModpack: (path: string, customName: string | null) => Promise<void>;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

interface EditableProfileRow {
  profile: ExternalProfile;
  customName: string;
  mcVersion: string;
  loader: LoaderKind;
  copyMods: boolean;
  copySaves: boolean;
  copyResourcepacks: boolean;
  copyShaderpacks: boolean;
  copyConfig: boolean;
  copyOptions: boolean;
  imported: boolean;
}

function launcherKindLabel(k: ExternalLauncherKind): string {
  switch (k) {
    case "t_launcher":
      return "TLauncher";
    case "official_minecraft":
      return "Minecraft (.minecraft)";
    case "prism_launcher":
      return "Prism Launcher";
    case "multi_mc":
      return "MultiMC";
    case "modrinth_app":
      return "Modrinth App";
    default:
      return "Своя папка";
  }
}

export function ImportWizardModal({
  initialTab,
  instances,
  selectedInstanceId,
  mcReleases,
  isModpackInstalling,
  onClose,
  onRefreshInstances,
  onInstallLocalModpack,
  onToast,
}: ImportWizardModalProps) {
  const [tab, setTab] = useState<"launchers" | "modpack" | "world">(initialTab);
  const [scanning, setScanning] = useState(false);
  const [profiles, setProfiles] = useState<EditableProfileRow[]>([]);
  const [worlds, setWorlds] = useState<ExternalWorld[]>([]);
  const [importingIdx, setImportingIdx] = useState<number | null>(null);
  const [importedWorlds, setImportedWorlds] = useState<Record<string, boolean>>({});
  const [targetInstId, setTargetInstId] = useState<string>(
    selectedInstanceId ?? instances[0]?.config.id ?? ""
  );

  // Local modpack file state
  const [modpackPath, setModpackPath] = useState<string | null>(null);
  const [modpackPreview, setModpackPreview] = useState<ModpackPreview | null>(null);
  const [modpackCustomName, setModpackCustomName] = useState("");
  const [worldBusy, setWorldBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const defaultMc = mcReleases[0] ?? "1.21.4";

  const toRow = (p: ExternalProfile): EditableProfileRow => ({
    profile: p,
    customName: p.name,
    mcVersion: p.mc_version_hint || defaultMc,
    loader: p.loader_hint?.type ?? "vanilla",
    copyMods: p.mods_count > 0,
    copySaves: p.worlds_count > 0,
    copyResourcepacks: p.resourcepacks_count > 0,
    copyShaderpacks: p.shaderpacks_count > 0,
    copyConfig: true,
    copyOptions: p.has_options_txt || p.has_servers_dat,
    imported: false,
  });

  const scanLaunchers = async () => {
    setScanning(true);
    setError(null);
    try {
      const disc = await api.discoverExternalLaunchers();
      setProfiles(disc.profiles.map(toRow));
      setWorlds(disc.worlds);
    } catch (err) {
      setError(String(err));
    } finally {
      setScanning(false);
    }
  };

  useEffect(() => {
    if (tab === "launchers" && profiles.length === 0 && worlds.length === 0 && !scanning) {
      void scanLaunchers();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab]);

  const handlePickCustomFolder = async () => {
    const dir = await pickDirectory("Выберите папку .minecraft или сборки другого лаунчера");
    if (!dir) return;
    setError(null);
    try {
      const p = await api.inspectCustomFolder(dir);
      setProfiles((prev) =>
        prev.some((r) => r.profile.game_dir === p.game_dir) ? prev : [toRow(p), ...prev]
      );
      setNotice("Папка добавлена в список импорта.");
    } catch (err) {
      setError(String(err));
    }
  };

  const handleImportProfile = async (idx: number) => {
    const row = profiles[idx];
    if (!row) return;
    setImportingIdx(idx);
    setError(null);
    try {
      const loader: ModLoader =
        row.profile.loader_hint && row.profile.loader_hint.type === row.loader
          ? row.profile.loader_hint
          : row.loader === "vanilla"
          ? { type: "vanilla" }
          : { type: row.loader, version: "" };

      const created = await api.importExternalProfile({
        profile: row.profile,
        new_name: row.customName.trim() || row.profile.name,
        mc_version: row.mcVersion.trim() || defaultMc,
        loader,
        options: {
          copy_saves: row.copySaves,
          copy_mods: row.copyMods,
          copy_config: row.copyConfig,
          copy_resourcepacks: row.copyResourcepacks,
          copy_shaderpacks: row.copyShaderpacks,
          copy_options: row.copyOptions,
          copy_servers: row.copyOptions,
        },
      });
      setProfiles((prev) =>
        prev.map((r, i) => (i === idx ? { ...r, imported: true } : r))
      );
      if (!targetInstId) setTargetInstId(created.config.id);
      await onRefreshInstances();
      setNotice(`Сборка «${created.config.name}» импортирована!`);
      onToast("success", `Импортирована сборка «${created.config.name}»`);
    } catch (err) {
      setError(String(err));
    } finally {
      setImportingIdx(null);
    }
  };

  const handleTransferExternalWorld = async (w: ExternalWorld) => {
    if (!targetInstId) {
      setError("Сначала создайте или импортируйте хотя бы одну сборку.");
      return;
    }
    setError(null);
    try {
      const name = await api.importWorldFolder(targetInstId, w.path);
      setImportedWorlds((prev) => ({ ...prev, [w.path]: true }));
      await onRefreshInstances();
      setNotice(`Мир «${name}» перенесён!`);
      onToast("success", `Мир «${name}» перенесён!`);
    } catch (err) {
      setError(String(err));
    }
  };

  const handlePickModpackFile = async () => {
    const file = await pickArchiveFile("Выберите .mrpack или CurseForge .zip", [
      "mrpack",
      "zip",
    ]);
    if (!file) return;
    setModpackPath(file);
    setModpackPreview(null);
    setError(null);
    try {
      const preview = await api.inspectLocalModpack(file);
      setModpackPreview(preview);
      setModpackCustomName(preview.name);
    } catch (err) {
      setError(String(err));
    }
  };

  const handlePickMapZip = async () => {
    if (!targetInstId) return;
    const file = await pickArchiveFile("Выберите ZIP-архив карты Minecraft", ["zip"]);
    if (!file) return;
    setWorldBusy(true);
    setError(null);
    try {
      const wName = await api.importWorldZip(targetInstId, file);
      await onRefreshInstances();
      setNotice(`Карта «${wName}» успешно импортирована!`);
      onToast("success", `Карта «${wName}» импортирована!`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorldBusy(false);
    }
  };

  const handlePickMapFolder = async () => {
    if (!targetInstId) return;
    const dir = await pickDirectory("Выберите папку мира Minecraft (с level.dat)");
    if (!dir) return;
    setWorldBusy(true);
    setError(null);
    try {
      const wName = await api.importWorldFolder(targetInstId, dir);
      await onRefreshInstances();
      setNotice(`Мир «${wName}» успешно импортирован!`);
      onToast("success", `Мир «${wName}» импортирован!`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorldBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-md flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-[min(780px,94vw)] h-[min(620px,88vh)] max-h-[88vh] rounded-[22px] glass-popover p-5 flex flex-col gap-3.5 overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between shrink-0">
          <div className="flex items-center gap-2">
            <Upload className="w-5 h-5 text-amber-400" />
            <h2 className="text-lg font-bold text-white">Импорт в Костёр</h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* 3 Tabs */}
        <div className="flex items-center gap-1 bg-black/35 rounded-xl p-1 border border-white/[0.06] shrink-0">
          {(
            [
              { id: "launchers", label: "Из лаунчеров" },
              { id: "modpack", label: "Файл модпака (.mrpack / .zip)" },
              { id: "world", label: "Карта / Мир" },
            ] as const
          ).map((t) => (
            <button
              key={t.id}
              type="button"
              onClick={() => {
                setTab(t.id);
                setError(null);
                setNotice(null);
              }}
              className={`flex-1 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer ${
                tab === t.id
                  ? "bg-amber-500/25 border border-amber-400/45 text-amber-100"
                  : "border border-transparent text-slate-300 hover:text-white"
              }`}
            >
              {t.label}
            </button>
          ))}
        </div>

        {error && (
          <div className="rounded-xl bg-red-500/15 border border-red-400/35 px-3 py-2 text-xs text-red-200 shrink-0">
            {error}
          </div>
        )}
        {notice && !error && (
          <div className="rounded-xl bg-emerald-500/15 border border-emerald-400/35 px-3 py-2 text-xs text-emerald-200 shrink-0">
            {notice}
          </div>
        )}

        {/* Tab 1: External Launchers */}
        {tab === "launchers" && (
          <div className="flex-1 min-h-0 flex flex-col gap-3">
            <div className="flex items-center gap-2 shrink-0">
              <div className="flex-1 px-3 py-1.5 rounded-xl bg-emerald-500/10 border border-emerald-400/25 text-[11px] text-emerald-200">
                Только чтение: файлы других лаунчеров копируются и никогда не изменяются.
              </div>
              <button
                type="button"
                disabled={scanning}
                onClick={() => void scanLaunchers()}
                className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/14 border border-white/10 text-xs text-slate-200 flex items-center gap-1.5 cursor-pointer"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${scanning ? "animate-spin" : ""}`} />
                Пересканировать
              </button>
              <button
                type="button"
                onClick={() => void handlePickCustomFolder()}
                className="px-3 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                Указать папку…
              </button>
            </div>

            <div className="flex-1 min-h-0 overflow-y-auto space-y-2.5 pr-1">
              {scanning ? (
                <div className="py-16 text-center text-xs text-slate-400">
                  Поиск профилей TLauncher, .minecraft, Prism Launcher, MultiMC и Modrinth App...
                </div>
              ) : profiles.length === 0 && worlds.length === 0 ? (
                <div className="py-16 text-center text-xs text-slate-400 space-y-1">
                  <div className="text-sm font-semibold text-slate-200">
                    Другие лаунчеры не найдены
                  </div>
                  <p>Нажмите «Указать папку…» и выберите папку .minecraft или сборку.</p>
                </div>
              ) : (
                <>
                  {profiles.map((row, idx) => (
                    <div
                      key={row.profile.game_dir}
                      className="rounded-xl bg-white/[0.04] border border-white/10 p-3.5 space-y-2.5"
                    >
                      <div className="flex items-center justify-between gap-3">
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="text-sm font-bold text-white truncate">
                              {row.profile.name}
                            </span>
                            <span className="px-2 py-0.5 rounded-full bg-sky-500/20 text-sky-200 text-[10px] font-semibold">
                              {launcherKindLabel(row.profile.launcher)}
                            </span>
                          </div>
                          <div className="text-[11px] text-slate-400 truncate">
                            {row.profile.game_dir}
                          </div>
                          <div className="text-[11px] text-slate-300">
                            Моды: {row.profile.mods_count} · Миры: {row.profile.worlds_count} ·
                            Ресурспаки: {row.profile.resourcepacks_count} · Шейдеры:{" "}
                            {row.profile.shaderpacks_count}
                          </div>
                        </div>

                        {row.imported ? (
                          <span className="px-3 py-1.5 rounded-xl bg-emerald-500/20 text-emerald-300 text-xs font-semibold flex items-center gap-1 shrink-0">
                            <Check className="w-3.5 h-3.5" />
                            Импортировано
                          </span>
                        ) : (
                          <button
                            type="button"
                            disabled={importingIdx !== null}
                            onClick={() => void handleImportProfile(idx)}
                            className="px-3.5 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs shrink-0 cursor-pointer"
                          >
                            {importingIdx === idx ? "Копирование..." : "Импортировать"}
                          </button>
                        )}
                      </div>

                      <div className="flex flex-wrap items-center gap-2">
                        <input
                          type="text"
                          value={row.customName}
                          onChange={(e) =>
                            setProfiles((prev) =>
                              prev.map((r, i) =>
                                i === idx ? { ...r, customName: e.target.value } : r
                              )
                            )
                          }
                          className="flex-1 min-w-[160px] px-2.5 py-1 rounded-lg bg-black/40 border border-white/10 text-xs text-white"
                          placeholder="Название"
                        />
                        <input
                          type="text"
                          value={row.mcVersion}
                          onChange={(e) =>
                            setProfiles((prev) =>
                              prev.map((r, i) =>
                                i === idx ? { ...r, mcVersion: e.target.value } : r
                              )
                            )
                          }
                          className="w-24 px-2.5 py-1 rounded-lg bg-black/40 border border-white/10 text-xs text-white"
                          placeholder="1.21.4"
                        />
                        <select
                          value={row.loader}
                          onChange={(e) =>
                            setProfiles((prev) =>
                              prev.map((r, i) =>
                                i === idx
                                  ? { ...r, loader: e.target.value as LoaderKind }
                                  : r
                              )
                            )
                          }
                          className="px-2.5 py-1 rounded-lg bg-[#0b101b] border border-white/10 text-xs text-white"
                        >
                          <option value="vanilla">Vanilla</option>
                          <option value="fabric">Fabric</option>
                          <option value="neo_forge">NeoForge</option>
                          <option value="forge">Forge</option>
                        </select>
                      </div>

                      <div className="flex flex-wrap gap-3 text-[11px] text-slate-300">
                        {(
                          [
                            ["copyMods", "Моды"],
                            ["copySaves", "Миры"],
                            ["copyResourcepacks", "Ресурспаки"],
                            ["copyShaderpacks", "Шейдеры"],
                            ["copyConfig", "Конфиги"],
                            ["copyOptions", "options.txt"],
                          ] as const
                        ).map(([field, label]) => (
                          <label key={field} className="flex items-center gap-1 cursor-pointer">
                            <input
                              type="checkbox"
                              checked={row[field]}
                              onChange={(e) =>
                                setProfiles((prev) =>
                                  prev.map((r, i) =>
                                    i === idx ? { ...r, [field]: e.target.checked } : r
                                  )
                                )
                              }
                              className="accent-amber-500"
                            />
                            {label}
                          </label>
                        ))}
                      </div>
                    </div>
                  ))}

                  {worlds.length > 0 && (
                    <div className="rounded-xl bg-white/[0.03] border border-white/10 p-3.5 space-y-2">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-xs font-bold text-white flex items-center gap-1.5">
                          <MapIcon className="w-4 h-4 text-amber-400" />
                          Найденные миры ({worlds.length})
                        </span>
                        {instances.length > 0 && (
                          <select
                            value={targetInstId}
                            onChange={(e) => setTargetInstId(e.target.value)}
                            className="px-2.5 py-1 rounded-lg bg-[#0b101b] border border-white/10 text-xs text-white"
                          >
                            {instances.map((i) => (
                              <option key={i.config.id} value={i.config.id}>
                                В: {i.config.name}
                              </option>
                            ))}
                          </select>
                        )}
                      </div>
                      {worlds.map((w) => (
                        <div
                          key={w.path}
                          className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-black/25 text-xs"
                        >
                          <div className="min-w-0">
                            <div className="font-semibold text-white truncate">
                              {w.folder_name}
                            </div>
                            <div className="text-[11px] text-slate-400">
                              {launcherKindLabel(w.launcher)} · {w.profile_name} ·{" "}
                              {formatBytes(w.size_bytes)}
                            </div>
                          </div>
                          {importedWorlds[w.path] ? (
                            <span className="text-emerald-300 font-semibold text-xs">
                              Перенесён ✓
                            </span>
                          ) : (
                            <button
                              type="button"
                              disabled={!targetInstId}
                              onClick={() => void handleTransferExternalWorld(w)}
                              className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-white/18 text-white text-xs cursor-pointer disabled:opacity-40"
                            >
                              Перенести
                            </button>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </>
              )}
            </div>
          </div>
        )}

        {/* Tab 2: Local Modpack File */}
        {tab === "modpack" && (
          <div className="flex-1 space-y-4">
            <div className="rounded-xl bg-white/[0.04] border border-white/10 p-4 flex items-center justify-between gap-4">
              <div>
                <div className="text-sm font-bold text-white">Локальный архив модпака</div>
                <p className="text-xs text-slate-400 mt-0.5">
                  Поддерживаются Modrinth (.mrpack) и CurseForge (.zip). Закрытые файлы CurseForge ищутся на Modrinth по SHA-1.
                </p>
              </div>
              <button
                type="button"
                disabled={isModpackInstalling}
                onClick={() => void handlePickModpackFile()}
                className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 shrink-0 cursor-pointer"
              >
                <Archive className="w-4 h-4" />
                Выбрать .mrpack / .zip…
              </button>
            </div>

            {modpackPreview && modpackPath && (
              <div className="rounded-xl bg-white/[0.05] border border-white/12 p-4 space-y-3">
                <div className="flex items-center justify-between gap-2">
                  <div className="text-base font-bold text-white">{modpackPreview.name}</div>
                  <span className="px-2.5 py-0.5 rounded-full bg-amber-500/20 text-amber-200 text-xs font-semibold">
                    {modpackPreview.format === "modrinth_mrpack"
                      ? "Modrinth (.mrpack)"
                      : "CurseForge (.zip)"}
                  </span>
                </div>
                <div className="flex flex-wrap gap-2 text-xs">
                  <span className="px-2.5 py-0.5 rounded-full bg-white/10 text-slate-200">
                    MC {modpackPreview.mc_version}
                  </span>
                  <span className="px-2.5 py-0.5 rounded-full bg-purple-500/20 text-purple-200">
                    {loaderLabel(modpackPreview.loader)}
                  </span>
                  <span className="px-2.5 py-0.5 rounded-full bg-sky-500/20 text-sky-200">
                    Файлов: {modpackPreview.file_count}
                  </span>
                </div>
                {modpackPreview.summary && (
                  <p className="text-xs text-slate-300">{modpackPreview.summary}</p>
                )}
                <div>
                  <label className="block text-xs text-slate-400 mb-1">
                    Название новой сборки
                  </label>
                  <input
                    type="text"
                    value={modpackCustomName}
                    onChange={(e) => setModpackCustomName(e.target.value)}
                    className="w-full px-3 py-2 rounded-xl bg-black/40 border border-white/12 text-sm text-white"
                  />
                </div>
                <div className="flex justify-end">
                  <button
                    type="button"
                    disabled={isModpackInstalling}
                    onClick={() => {
                      void onInstallLocalModpack(
                        modpackPath,
                        modpackCustomName.trim() || null
                      );
                      onClose();
                    }}
                    className="px-5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    <Download className="w-4 h-4" />
                    Установить модпак
                  </button>
                </div>
              </div>
            )}
          </div>
        )}

        {/* Tab 3: World / Map */}
        {tab === "world" && (
          <div className="flex-1">
            {instances.length === 0 ? (
              <div className="py-16 text-center text-sm text-slate-400">
                Сначала создайте хотя бы одну сборку, чтобы добавить туда карту.
              </div>
            ) : (
              <div className="rounded-xl bg-white/[0.04] border border-white/10 p-5 space-y-4">
                <div>
                  <div className="text-sm font-bold text-white">
                    Импорт карты или мира Minecraft
                  </div>
                  <p className="text-xs text-slate-400 mt-1">
                    Костёр сам найдёт level.dat внутри вложенных папок ZIP-архива и защитит от Zip Slip.
                  </p>
                </div>
                <div>
                  <label className="block text-xs text-slate-400 mb-1">Целевая сборка</label>
                  <select
                    value={targetInstId}
                    onChange={(e) => setTargetInstId(e.target.value)}
                    className="w-full px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-sm text-white"
                  >
                    {instances.map((i) => (
                      <option key={i.config.id} value={i.config.id}>
                        {i.config.name} (MC {i.config.mc_version})
                      </option>
                    ))}
                  </select>
                </div>
                <div className="flex items-center gap-3">
                  <button
                    type="button"
                    disabled={worldBusy}
                    onClick={() => void handlePickMapZip()}
                    className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    <Archive className="w-4 h-4" />
                    Выбрать ZIP-архив карты…
                  </button>
                  <button
                    type="button"
                    disabled={worldBusy}
                    onClick={() => void handlePickMapFolder()}
                    className="px-4 py-2 rounded-xl bg-white/[0.08] hover:bg-white/14 border border-white/10 text-slate-200 font-semibold text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    <FolderOpen className="w-4 h-4" />
                    Выбрать папку мира…
                  </button>
                </div>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 3. Prism-Style Manual CurseForge Downloads Modal
// ---------------------------------------------------------------------------

interface ManualDownloadsModalProps {
  instanceId: string;
  instanceName: string;
  items: ManualDownloadItem[];
  onUpdateItems: (remaining: ManualDownloadItem[]) => void;
  onClose: () => void;
  onRefreshInstances: () => Promise<void>;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

export function ManualDownloadsModal({
  instanceId,
  instanceName,
  items,
  onUpdateItems,
  onClose,
  onRefreshInstances,
  onToast,
}: ManualDownloadsModalProps) {
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const openBatch = async () => {
    const batch = items.slice(0, 5);
    for (const item of batch) {
      await openExternalUrl(item.website_url).catch(() => {});
    }
    setNote(
      `Открыто ${batch.length} страниц на CurseForge. Сохраните файлы в «Загрузки» и нажмите «Подхватить из Загрузок».`
    );
  };

  const runPickup = async (extraDir: string | null) => {
    setBusy(true);
    setNote(null);
    try {
      const res = await api.pickupManualDownloads(instanceId, items, extraDir);
      await onRefreshInstances();
      if (res.remaining.length === 0) {
        onToast("success", `Все недостающие файлы добавлены в «${instanceName}»!`);
        onClose();
      } else {
        onUpdateItems(res.remaining);
        setNote(
          res.picked_up.length > 0
            ? `Подхвачено файлов: ${res.picked_up.length}. Осталось скачать: ${res.remaining.length}.`
            : "Подходящих файлов не найдено. Проверьте, что загрузка завершилась."
        );
      }
    } catch (err) {
      setNote(`Ошибка: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-md flex items-center justify-center p-4">
      <div className="w-full max-w-[min(740px,94vw)] h-[min(540px,88vh)] max-h-[88vh] rounded-[22px] glass-popover p-5 flex flex-col gap-3 overflow-hidden">
        <div className="flex items-center justify-between shrink-0">
          <div className="flex items-center gap-2">
            <AlertTriangle className="w-5 h-5 text-amber-400" />
            <h2 className="text-lg font-bold text-white">
              Требуется ручная докачка ({items.length})
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <p className="text-xs text-slate-300 shrink-0">
          Для сборки «{instanceName}» авторы этих файлов запретили автозагрузку через API CurseForge (и копии на Modrinth по SHA-1 не нашлось). Сохраните их в «Загрузки» и нажмите «Подхватить из Загрузок».
        </p>

        {items.length > 10 && (
          <div className="rounded-xl bg-white/[0.05] border border-white/10 px-3 py-1.5 text-[11px] text-amber-200 shrink-0">
            Файлов больше 10 — кнопка «Открыть в браузере» открывает порциями по 5 вкладок.
          </div>
        )}

        {note && (
          <div className="rounded-xl bg-amber-500/15 border border-amber-400/35 px-3 py-2 text-xs text-amber-100 shrink-0">
            {note}
          </div>
        )}

        <div className="flex-1 min-h-0 overflow-y-auto space-y-1.5 pr-1">
          {items.map((item) => (
            <div
              key={`${item.file_name}:${item.website_url}`}
              className="rounded-xl bg-white/[0.04] border border-white/10 px-3 py-2 flex items-center justify-between gap-3"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="text-xs font-bold text-white truncate">{item.mod_name}</span>
                  <span className="px-1.5 py-0.5 rounded bg-white/10 text-[10px] text-slate-300">
                    {item.target_subdir}
                  </span>
                </div>
                <div className="text-[11px] text-slate-400 truncate">{item.file_name}</div>
              </div>
              <button
                type="button"
                onClick={() => void openExternalUrl(item.website_url)}
                className="px-3 py-1.5 rounded-lg bg-white/10 hover:bg-white/18 text-xs text-slate-100 flex items-center gap-1 shrink-0 cursor-pointer"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                Открыть на CurseForge
              </button>
            </div>
          ))}
        </div>

        <div className="flex flex-wrap items-center gap-2 pt-2 border-t border-white/10 shrink-0">
          <button
            type="button"
            onClick={() => void openBatch()}
            className="px-3 py-2 rounded-xl bg-white/[0.08] hover:bg-white/14 border border-white/10 text-xs font-semibold text-white flex items-center gap-1.5 cursor-pointer"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            Открыть в браузере ({Math.min(5, items.length)})
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void runPickup(null)}
            className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <Download className="w-3.5 h-3.5" />
            {busy ? "Проверка..." : "Подхватить из Загрузок"}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={async () => {
              const dir = await pickDirectory("Выберите папку со скачанными модами");
              if (dir) await runPickup(dir);
            }}
            className="px-3 py-2 rounded-xl bg-white/[0.08] hover:bg-white/14 border border-white/10 text-xs font-semibold text-slate-200 flex items-center gap-1.5 cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Другая папка…
          </button>
          <div className="flex-1" />
          <button
            type="button"
            onClick={onClose}
            className="px-3 py-2 rounded-xl text-xs text-slate-400 hover:text-white cursor-pointer"
          >
            Завершить без оставшихся
          </button>
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 4. Restricted CurseForge Modpack Modal (`downloadUrl: null`)
// ---------------------------------------------------------------------------

interface RestrictedModpackModalProps {
  title: string;
  websiteUrl: string;
  hintName: string;
  iconUrl: string | null;
  onClose: () => void;
  onInstallLocalArchive: (path: string, customName: string, iconUrl: string | null) => void;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

export function RestrictedModpackModal({
  title,
  websiteUrl,
  hintName,
  iconUrl,
  onClose,
  onInstallLocalArchive,
  onToast,
}: RestrictedModpackModalProps) {
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const handleOpenPage = async () => {
    try {
      await openExternalUrl(websiteUrl);
      setNote(
        "Страница открыта в браузере. Сохраните архив модпака в «Загрузки» и нажмите «Подхватить из Загрузок и установить»."
      );
    } catch (err) {
      setNote(`Не удалось открыть ссылку: ${String(err)}`);
    }
  };

  const handlePickupFromDownloads = async () => {
    setBusy(true);
    setNote(null);
    try {
      const foundPath = await api.findDownloadedModpack(hintName || title);
      if (foundPath) {
        onToast("success", `Найден скачанный архив модпака — начинаю установку «${title}»`);
        onClose();
        onInstallLocalArchive(foundPath, title, iconUrl);
      } else {
        setNote(
          "Архив модпака пока не найден в «Загрузках». Дождитесь окончания скачивания .zip в браузере или выберите файл вручную."
        );
      }
    } catch (err) {
      setNote(`Ошибка поиска в Загрузках: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handlePickManually = async () => {
    const picked = await pickArchiveFile("Выберите скачанный архив модпака (.zip или .mrpack)", [
      "zip",
      "mrpack",
    ]);
    if (!picked) return;
    onClose();
    onInstallLocalArchive(picked, title, iconUrl);
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-md flex items-center justify-center p-4">
      <div className="w-full max-w-[min(560px,94vw)] rounded-[22px] glass-popover p-5 flex flex-col gap-4">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-xl bg-amber-500/20 border border-amber-400/40 flex items-center justify-center shrink-0 mt-0.5">
              <AlertTriangle className="w-5 h-5 text-amber-300" />
            </div>
            <div className="min-w-0">
              <h2 className="text-base font-bold text-white leading-snug">
                Автор запретил автоскачивание архива модпака
              </h2>
              <div className="mt-1 inline-flex items-center px-2 py-0.5 rounded-lg bg-white/[0.08] border border-white/12 text-xs font-semibold text-amber-200 max-w-full truncate">
                {title}
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white cursor-pointer shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <p className="text-xs text-slate-300 leading-relaxed">
          Скачайте небольшой <code className="text-amber-200">.zip</code>-архив модпака в браузере, затем нажмите{" "}
          <strong>«Подхватить из Загрузок и установить»</strong> — Костёр сам создаст сборку и скачает все моды.
        </p>

        {note && (
          <div className="rounded-xl bg-amber-500/14 border border-amber-400/35 px-3.5 py-2.5 text-xs text-amber-100 leading-relaxed">
            {note}
          </div>
        )}

        <div className="flex flex-col gap-2 pt-1">
          <button
            type="button"
            onClick={() => void handleOpenPage()}
            className="w-full py-2.5 px-4 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs flex items-center justify-center gap-2 transition cursor-pointer"
          >
            <ExternalLink className="w-4 h-4" />
            Открыть страницу скачивания ↗
          </button>

          <button
            type="button"
            disabled={busy}
            onClick={() => void handlePickupFromDownloads()}
            className="w-full py-2.5 px-4 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-2 transition cursor-pointer"
          >
            <Download className="w-4 h-4" />
            {busy ? "Поиск в Загрузках…" : "Подхватить из Загрузок и установить"}
          </button>

          <button
            type="button"
            disabled={busy}
            onClick={() => void handlePickManually()}
            className="w-full py-2 px-4 rounded-xl bg-white/[0.08] hover:bg-white/14 border border-white/12 text-slate-100 font-semibold text-xs flex items-center justify-center gap-2 transition cursor-pointer"
          >
            <FolderOpen className="w-4 h-4" />
            Выбрать .zip / .mrpack вручную…
          </button>
        </div>
      </div>
    </div>
  );
}
