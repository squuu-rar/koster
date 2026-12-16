import { useEffect, useRef, useState } from "react";
import {
  Check,
  ExternalLink,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Trash2,
  Upload,
  User,
  X,
} from "lucide-react";
import { api, kosterUrl, openExternalUrl, pickSkinPngFile } from "../api";
import type {
  Account,
  AccountSkinInfo,
  InstanceSummary,
  LibrarySkinEntry,
  SkinModel,
} from "../types";
import { SkinHeadAvatar } from "./CampfireLogo";

interface SkinModalProps {
  account: Account;
  skinInfo: AccountSkinInfo | null;
  skinRev: number;
  selectedInstance: InstanceSummary | null;
  onClose: () => void;
  onSkinUpdated: () => Promise<void>;
  onRefreshInstances: () => Promise<void>;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

/**
 * Crisp pixel-art 2D full-body Minecraft skin canvas renderer.
 * Supports 64x64 modern 2-layer skins, 64x32 legacy skins, HD skins (128x128+),
 * Classic (4px) and Slim (3px) arm models, plus Front/Back toggle.
 */
function SkinCharacterPreview({
  skinUrl,
  model,
  side,
  scale = 7,
}: {
  skinUrl: string | null;
  model: SkinModel;
  side: "front" | "back";
  scale?: number;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const w = 16 * scale;
    const h = 32 * scale;
    canvas.width = w;
    canvas.height = h;
    ctx.clearRect(0, 0, w, h);
    ctx.imageSmoothingEnabled = false;

    if (!skinUrl) {
      setLoaded(false);
      // Draw crisp Steve pixel silhouette placeholder
      const drawRect = (x: number, y: number, rw: number, rh: number, color: string) => {
        ctx.fillStyle = color;
        ctx.fillRect(x * scale, y * scale, rw * scale, rh * scale);
      };
      const aw = model === "slim" ? 3 : 4;
      // Head
      drawRect(4, 0, 8, 8, "#B68B6B");
      drawRect(4, 0, 8, 2, "#3B2516");
      drawRect(4, 2, 1, 1, "#3B2516");
      drawRect(11, 2, 1, 1, "#3B2516");
      if (side === "front") {
        drawRect(5, 4, 1, 1, "#FFFFFF");
        drawRect(6, 4, 1, 1, "#493982");
        drawRect(9, 4, 1, 1, "#493982");
        drawRect(10, 4, 1, 1, "#FFFFFF");
        drawRect(7, 5, 2, 1, "#8C5F42");
        drawRect(6, 6, 1, 2, "#4B2F1D");
        drawRect(9, 6, 1, 2, "#4B2F1D");
        drawRect(7, 7, 2, 1, "#4B2F1D");
      } else {
        drawRect(4, 2, 8, 4, "#3B2516");
      }
      // Torso (cyan shirt)
      drawRect(4, 8, 8, 12, "#00A8A8");
      // Arms
      drawRect(4 - aw, 8, aw, 4, "#00A8A8");
      drawRect(4 - aw, 12, aw, 8, "#B68B6B");
      drawRect(12, 8, aw, 4, "#00A8A8");
      drawRect(12, 12, aw, 8, "#B68B6B");
      // Legs (blue pants + boots)
      drawRect(4, 20, 4, 10, "#38388C");
      drawRect(8, 20, 4, 10, "#38388C");
      drawRect(4, 30, 4, 2, "#575757");
      drawRect(8, 30, 4, 2, "#575757");
      return;
    }

    let cancelled = false;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      if (cancelled) return;
      ctx.clearRect(0, 0, w, h);
      ctx.imageSmoothingEnabled = false;

      const u = Math.max(1, img.width / 64);
      const isModern = img.height >= img.width;
      const aw = model === "slim" ? 3 : 4;

      const part = (
        sx: number,
        sy: number,
        sw: number,
        sh: number,
        dx: number,
        dy: number,
        dw: number,
        dh: number,
        flipX = false
      ) => {
        if (flipX) {
          ctx.save();
          ctx.translate((dx + dw) * scale, dy * scale);
          ctx.scale(-1, 1);
          ctx.drawImage(img, sx * u, sy * u, sw * u, sh * u, 0, 0, dw * scale, dh * scale);
          ctx.restore();
        } else {
          ctx.drawImage(
            img,
            sx * u,
            sy * u,
            sw * u,
            sh * u,
            dx * scale,
            dy * scale,
            dw * scale,
            dh * scale
          );
        }
      };

      if (side === "front") {
        // Head + Hat
        part(8, 8, 8, 8, 4, 0, 8, 8);
        part(40, 8, 8, 8, 4, 0, 8, 8);
        // Body + Jacket
        part(20, 20, 8, 12, 4, 8, 8, 12);
        if (isModern) part(20, 36, 8, 12, 4, 8, 8, 12);
        // Right Arm (viewer's left)
        part(44, 20, aw, 12, 4 - aw, 8, aw, 12);
        if (isModern) part(44, 36, aw, 12, 4 - aw, 8, aw, 12);
        // Left Arm (viewer's right)
        if (isModern) {
          part(36, 52, aw, 12, 12, 8, aw, 12);
          part(52, 52, aw, 12, 12, 8, aw, 12);
        } else {
          part(44, 20, aw, 12, 12, 8, aw, 12, true);
        }
        // Right Leg (viewer's left)
        part(4, 20, 4, 12, 4, 20, 4, 12);
        if (isModern) part(4, 36, 4, 12, 4, 20, 4, 12);
        // Left Leg (viewer's right)
        if (isModern) {
          part(20, 52, 4, 12, 8, 20, 4, 12);
          part(4, 52, 4, 12, 8, 20, 4, 12);
        } else {
          part(4, 20, 4, 12, 8, 20, 4, 12, true);
        }
      } else {
        // Head Back + Hat Back
        part(24, 8, 8, 8, 4, 0, 8, 8);
        part(56, 8, 8, 8, 4, 0, 8, 8);
        // Body Back + Jacket Back
        part(32, 20, 8, 12, 4, 8, 8, 12);
        if (isModern) part(32, 36, 8, 12, 4, 8, 8, 12);
        // Left Arm Back (viewer's left)
        const leftArmBackX = 40 + aw;
        const leftSleeveBackX = 56 + aw;
        const rightArmBackX = 48 + aw;
        if (isModern) {
          part(leftArmBackX, 52, aw, 12, 4 - aw, 8, aw, 12);
          part(leftSleeveBackX, 52, aw, 12, 4 - aw, 8, aw, 12);
        } else {
          part(rightArmBackX, 20, aw, 12, 4 - aw, 8, aw, 12, true);
        }
        // Right Arm Back (viewer's right)
        part(rightArmBackX, 20, aw, 12, 12, 8, aw, 12);
        if (isModern) part(rightArmBackX, 36, aw, 12, 12, 8, aw, 12);
        // Left Leg Back (viewer's left)
        if (isModern) {
          part(28, 52, 4, 12, 4, 20, 4, 12);
          part(12, 52, 4, 12, 4, 20, 4, 12);
        } else {
          part(12, 20, 4, 12, 4, 20, 4, 12, true);
        }
        // Right Leg Back (viewer's right)
        part(12, 20, 4, 12, 8, 20, 4, 12);
        if (isModern) part(12, 36, 4, 12, 8, 20, 4, 12);
      }

      setLoaded(true);
    };
    img.onerror = () => {
      if (!cancelled) setLoaded(false);
    };
    img.src = skinUrl;
    return () => {
      cancelled = true;
    };
  }, [skinUrl, model, side, scale]);

  return (
    <canvas
      ref={canvasRef}
      width={16 * scale}
      height={32 * scale}
      data-loaded={loaded ? "1" : "0"}
      style={{ imageRendering: "pixelated", width: 16 * scale, height: 32 * scale }}
      className="drop-shadow-[0_12px_24px_rgba(0,0,0,0.65)]"
    />
  );
}

export function SkinModal({
  account,
  skinInfo,
  skinRev,
  selectedInstance,
  onClose,
  onSkinUpdated,
  onRefreshInstances,
  onToast,
}: SkinModalProps) {
  const [library, setLibrary] = useState<LibrarySkinEntry[]>([]);
  const [libLoading, setLibLoading] = useState(true);
  const [side, setSide] = useState<"front" | "back">("front");
  const [model, setModel] = useState<SkinModel>(skinInfo?.model ?? account.skin_model ?? "classic");
  const [busy, setBusy] = useState(false);
  const [cslInstalled, setCslInstalled] = useState<boolean | null>(null);
  const [cslBusy, setCslBusy] = useState(false);
  const [libRev, setLibRev] = useState(1);

  const isEly = account.kind.type === "ely_by";
  const isMs = account.kind.type === "microsoft";
  const previewUrl = skinInfo?.koster_path ? kosterUrl(skinInfo.koster_path, skinRev) : null;

  useEffect(() => {
    setModel(skinInfo?.model ?? account.skin_model ?? "classic");
  }, [skinInfo?.model, account.skin_model]);

  const loadLibrary = async () => {
    setLibLoading(true);
    try {
      const list = await api.listSkinLibrary();
      setLibrary(list);
      setLibRev((r) => r + 1);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setLibLoading(false);
    }
  };

  useEffect(() => {
    void loadLibrary();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!selectedInstance) {
      setCslInstalled(null);
      return;
    }
    let cancelled = false;
    api
      .checkInstanceHasCsl(selectedInstance.config.id)
      .then((has) => {
        if (!cancelled) setCslInstalled(has);
      })
      .catch(() => {
        if (!cancelled) setCslInstalled(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedInstance]);

  const handleUploadSkin = async () => {
    const file = await pickSkinPngFile("Выберите PNG-файл скина Minecraft (64×64 или 64×32)");
    if (!file) return;
    setBusy(true);
    try {
      await api.uploadAccountSkin(account.id, file, model);
      await onSkinUpdated();
      await loadLibrary();
      onToast("success", `Скин загружен и применён к «${account.username}»!`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSelectLibrary = async (filename: string) => {
    setBusy(true);
    try {
      await api.selectLibrarySkin(account.id, filename, model);
      await onSkinUpdated();
      onToast("success", `Скин выбран для «${account.username}»`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleChangeModel = async (nextModel: SkinModel) => {
    setModel(nextModel);
    try {
      await api.setAccountSkinModel(account.id, nextModel);
      await onSkinUpdated();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleClearSkin = async () => {
    setBusy(true);
    try {
      await api.clearAccountSkin(account.id);
      await onSkinUpdated();
      onToast(
        "info",
        isMs
          ? "Локальный скин сброшен — снова используется официальный скин Microsoft"
          : isEly
          ? "Локальный скин сброшен — снова используется скин Ely.by"
          : "Скин сброшен на стандартный"
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteLibraryItem = async (filename: string) => {
    try {
      await api.deleteLibrarySkin(filename);
      await loadLibrary();
      onToast("info", "Скин удалён из галереи");
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleInstallCsl = async () => {
    if (!selectedInstance) return;
    setCslBusy(true);
    try {
      await api.installSkinsPreset(selectedInstance.config.id);
      setCslInstalled(true);
      await onRefreshInstances();
      onToast("success", "CustomSkinLoader установлен и настроен под локальные скины + Ely.by!");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setCslBusy(false);
    }
  };

  const sourceBadge =
    skinInfo?.source === "local"
      ? { label: "Свой файл (.png)", cls: "bg-amber-500/20 border-amber-400/40 text-amber-200" }
      : skinInfo?.source === "microsoft"
      ? { label: "Официальный скин Microsoft", cls: "bg-sky-500/20 border-sky-400/40 text-sky-200" }
      : skinInfo?.source === "ely_by"
      ? { label: "Скин Ely.by", cls: "bg-emerald-500/20 border-emerald-400/40 text-emerald-200" }
      : { label: "Стандартный Steve", cls: "bg-white/10 border-white/15 text-slate-300" };

  return (
    <div
      className="fixed inset-0 z-50 bg-black/70 backdrop-blur-md flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-[min(48rem,94vw)] max-h-[88vh] rounded-[22px] glass-popover flex flex-col overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="px-5 py-4 border-b border-white/10 flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-3 min-w-0">
            <SkinHeadAvatar skinUrl={previewUrl} size={36} />
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h2 className="text-base font-bold text-white truncate">
                  Скин игрока · {account.username}
                </h2>
                <span className={`px-2 py-0.5 rounded-full border text-[10px] font-semibold ${sourceBadge.cls}`}>
                  {sourceBadge.label}
                </span>
              </div>
              <p className="text-xs text-slate-400">
                Загрузите PNG-скин (64×64 / 64×32 / HD) или выберите ранее загруженный из галереи
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-xl bg-white/[0.06] hover:bg-white/12 text-slate-300 hover:text-white cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 min-h-0 overflow-y-auto p-5 grid grid-cols-1 md:grid-cols-[260px_1fr] gap-5">
          {/* Left: Live 2D Skin Preview & Actions */}
          <div className="flex flex-col items-center gap-3">
            <div className="w-full rounded-2xl bg-gradient-to-b from-[#151d2e] via-[#101624] to-[#0b0f17] border border-white/10 p-5 flex flex-col items-center gap-3 relative overflow-hidden">
              <div
                className="absolute inset-0 pointer-events-none"
                style={{
                  background:
                    "radial-gradient(circle at 50% 65%, rgba(245, 158, 11, 0.14), transparent 62%)",
                }}
              />
              <div className="relative z-10 py-1">
                <SkinCharacterPreview skinUrl={previewUrl} model={model} side={side} scale={6} />
              </div>

              {/* Front / Back switch */}
              <div className="relative z-10 flex items-center gap-1 bg-black/40 rounded-xl p-1 border border-white/10">
                <button
                  type="button"
                  onClick={() => setSide("front")}
                  className={`px-3 py-1 rounded-lg text-[11px] font-semibold transition cursor-pointer ${
                    side === "front" ? "bg-amber-500/25 text-amber-200" : "text-slate-400 hover:text-white"
                  }`}
                >
                  Спереди
                </button>
                <button
                  type="button"
                  onClick={() => setSide("back")}
                  className={`px-3 py-1 rounded-lg text-[11px] font-semibold transition cursor-pointer ${
                    side === "back" ? "bg-amber-500/25 text-amber-200" : "text-slate-400 hover:text-white"
                  }`}
                >
                  Сзади
                </button>
              </div>
            </div>

            {/* Arm Model Switch */}
            <div className="w-full space-y-1">
              <div className="text-[11px] font-medium text-slate-400">Модель рук</div>
              <div className="grid grid-cols-2 gap-1.5 bg-black/35 rounded-xl p-1 border border-white/10">
                <button
                  type="button"
                  onClick={() => void handleChangeModel("classic")}
                  className={`py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer ${
                    model === "classic"
                      ? "bg-white/14 text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  Steve (4 px)
                </button>
                <button
                  type="button"
                  onClick={() => void handleChangeModel("slim")}
                  className={`py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer ${
                    model === "slim"
                      ? "bg-white/14 text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  Alex (3 px)
                </button>
              </div>
            </div>

            {/* Primary Upload / Reset Buttons */}
            <button
              type="button"
              disabled={busy}
              onClick={handleUploadSkin}
              className="w-full py-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
            >
              <Upload className="w-4 h-4" />
              {busy ? "Загрузка..." : "Загрузить скин (.png)…"}
            </button>

            {account.skin_file && (
              <button
                type="button"
                disabled={busy}
                onClick={handleClearSkin}
                className="w-full py-2 rounded-xl bg-white/[0.06] hover:bg-red-500/20 border border-white/10 text-slate-300 hover:text-red-200 font-semibold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                {isEly ? "Вернуть скин с Ely.by" : "Сбросить скин"}
              </button>
            )}

            {isEly && (
              <button
                type="button"
                onClick={() => void openExternalUrl("https://ely.by/skins")}
                className="w-full py-2 rounded-xl bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-400/35 text-emerald-200 font-semibold text-xs flex items-center justify-center gap-1.5 transition cursor-pointer"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                Каталог скинов Ely.by
              </button>
            )}
          </div>

          {/* Right: Skin Wardrobe + How it works in Minecraft */}
          <div className="flex flex-col gap-4 min-w-0">
            {/* In-game sync status card */}
            <div className="rounded-xl bg-white/[0.04] border border-white/10 p-3.5 space-y-2">
              <div className="flex items-center gap-2 text-xs font-bold text-white">
                <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0" />
                <span>Как скин работает в Minecraft</span>
              </div>
              {isMs && !account.skin_file ? (
                <p className="text-[11.5px] text-sky-200/90 leading-relaxed">
                  Для лицензионного аккаунта <strong>Microsoft</strong> официальный скин загружается напрямую с серверов Mojang и виден всем игрокам.
                </p>
              ) : isEly && !account.skin_file ? (
                <p className="text-[11.5px] text-slate-300 leading-relaxed">
                  Для аккаунта <strong>Ely.by</strong> скин подгружается автоматически через{" "}
                  <code className="text-emerald-300">authlib-injector</code>. На серверах с Ely.by его видят все игроки.
                </p>
              ) : selectedInstance && cslInstalled ? (
                <p className="text-[11.5px] text-emerald-200/90 leading-relaxed">
                  В сборке «<strong>{selectedInstance.config.name}</strong>» установлен{" "}
                  <strong>CustomSkinLoader</strong> — ваш локальный скин автоматически применится только к вашему нику, а у остальных игроков загрузятся их скины с Ely.by/Mojang.
                </p>
              ) : (
                <div className="space-y-2">
                  <p className="text-[11.5px] text-slate-300 leading-relaxed">
                    Локальный скин применяется в игре автоматически при запуске через встроенный ресурспак{" "}
                    <code className="text-amber-300">koster-local-skin.zip</code> (работает даже на чистой Vanilla 1.12–26.4).
                  </p>
                  {selectedInstance && selectedInstance.config.loader.type !== "vanilla" && (
                    <button
                      type="button"
                      disabled={cslBusy}
                      onClick={handleInstallCsl}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/35 text-emerald-200 text-[11px] font-semibold cursor-pointer disabled:opacity-50"
                    >
                      <Sparkles className="w-3.5 h-3.5" />
                      {cslBusy
                        ? "Установка CustomSkinLoader..."
                        : `Установить CustomSkinLoader в «${selectedInstance.config.name}»`}
                    </button>
                  )}
                </div>
              )}
            </div>

            {/* Saved Local Skins Gallery */}
            <div className="flex-1 flex flex-col gap-2.5 min-h-0">
              <div className="flex items-center justify-between">
                <div className="text-xs font-bold uppercase tracking-wider text-slate-300">
                  Моя галерея скинов ({library.length})
                </div>
                <span className="text-[11px] text-slate-500">Кликните по скину, чтобы надеть</span>
              </div>

              {libLoading ? (
                <div className="py-10 text-center text-xs text-slate-400">Загрузка галереи...</div>
              ) : library.length === 0 ? (
                <div className="rounded-2xl bg-black/25 border border-dashed border-white/12 py-10 px-5 text-center space-y-2.5">
                  <User className="w-8 h-8 text-slate-500 mx-auto" />
                  <div className="text-sm font-semibold text-slate-200">
                    В галерее пока нет сохранённых скинов
                  </div>
                  <p className="text-xs text-slate-400 max-w-sm mx-auto">
                    Нажмите «Загрузить скин (.png)…» слева — каждый загруженный файл сохранится здесь, чтобы быстро переключать скины в 1 клик.
                  </p>
                </div>
              ) : (
                <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
                  {library.map((item) => {
                    const url = kosterUrl(
                      `library-skin/${encodeURIComponent(item.filename)}`,
                      libRev
                    );
                    return (
                      <div
                        key={item.filename}
                        className="group relative rounded-xl bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 hover:border-amber-400/45 p-2.5 transition flex flex-col items-center gap-2"
                      >
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleSelectLibrary(item.filename)}
                          className="w-full flex flex-col items-center gap-2 cursor-pointer disabled:opacity-50"
                        >
                          <div className="h-24 flex items-center justify-center">
                            <SkinCharacterPreview skinUrl={url} model={model} side="front" scale={2.8} />
                          </div>
                          <div className="w-full text-center">
                            <div className="text-xs font-semibold text-white truncate">
                              {item.display_name}
                            </div>
                            <div className="text-[10px] text-slate-400">
                              {item.width}×{item.height}
                            </div>
                          </div>
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-amber-500/20 text-amber-200 text-[10px] font-semibold">
                            <Check className="w-2.5 h-2.5" /> Выбрать
                          </span>
                        </button>

                        <button
                          type="button"
                          onClick={() => void handleDeleteLibraryItem(item.filename)}
                          className="absolute top-2 right-2 p-1 rounded-lg bg-black/50 text-slate-400 hover:text-red-300 hover:bg-red-500/25 opacity-0 group-hover:opacity-100 transition cursor-pointer"
                          title="Удалить из галереи"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
