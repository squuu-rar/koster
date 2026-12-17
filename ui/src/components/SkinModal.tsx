import { useEffect, useRef, useState } from "react";
import {
  Box,
  Check,
  ExternalLink,
  Layers,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Trash2,
  Upload,
  User,
  X,
} from "lucide-react";
import { IdleAnimation, SkinViewer, WalkingAnimation } from "skinview3d";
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

type AnimMode = "idle" | "walk" | "paused";

/** Builds a crisp classic 64x64 Minecraft Steve skin canvas for the 3D viewer when no custom skin is set. */
let cachedSteveCanvas: HTMLCanvasElement | null = null;
function getDefaultSteveCanvas(): HTMLCanvasElement {
  if (cachedSteveCanvas) return cachedSteveCanvas;
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const ctx = c.getContext("2d");
  if (!ctx) {
    cachedSteveCanvas = c;
    return c;
  }
  const fill = (x: number, y: number, w: number, h: number, color: string) => {
    ctx.fillStyle = color;
    ctx.fillRect(x, y, w, h);
  };

  // Head base (all 6 faces: skin tone + dark brown hair on top/back/sides)
  fill(8, 0, 8, 8, "#3B2516"); // top
  fill(16, 0, 8, 8, "#9A7053"); // bottom
  fill(0, 8, 8, 8, "#B68B6B"); // right side
  fill(0, 8, 8, 2, "#3B2516");
  fill(0, 10, 4, 2, "#3B2516");
  fill(8, 8, 8, 8, "#B68B6B"); // front face
  fill(8, 8, 8, 2, "#3B2516");
  fill(8, 10, 1, 1, "#3B2516");
  fill(15, 10, 1, 1, "#3B2516");
  fill(9, 12, 1, 1, "#FFFFFF");
  fill(10, 12, 1, 1, "#493982");
  fill(13, 12, 1, 1, "#493982");
  fill(14, 12, 1, 1, "#FFFFFF");
  fill(11, 13, 2, 1, "#8C5F42");
  fill(10, 14, 1, 2, "#4B2F1D");
  fill(13, 14, 1, 2, "#4B2F1D");
  fill(11, 15, 2, 1, "#4B2F1D");
  fill(16, 8, 8, 8, "#B68B6B"); // left side
  fill(16, 8, 8, 2, "#3B2516");
  fill(20, 10, 4, 2, "#3B2516");
  fill(24, 8, 8, 8, "#3B2516"); // back
  fill(24, 14, 8, 2, "#A67C5E");

  // Torso (cyan shirt)
  fill(16, 16, 24, 16, "#00A8A8");
  fill(20, 20, 8, 1, "#009595");
  fill(22, 20, 4, 1, "#B68B6B"); // collar V

  // Right arm (classic 4px sleeve + skin)
  fill(40, 16, 16, 8, "#00A8A8");
  fill(40, 24, 16, 8, "#B68B6B");
  // Left arm (modern 64x64)
  fill(32, 48, 16, 8, "#00A8A8");
  fill(32, 56, 16, 8, "#B68B6B");

  // Right leg (blue pants + grey boots)
  fill(0, 16, 16, 14, "#38388C");
  fill(0, 30, 16, 2, "#575757");
  // Left leg (modern 64x64)
  fill(16, 48, 16, 14, "#38388C");
  fill(16, 62, 16, 2, "#575757");

  cachedSteveCanvas = c;
  return c;
}

/**
 * Crisp pixel-art 2D full-body Minecraft skin canvas renderer.
 * Used for saved gallery thumbnails and as an automatic safe fallback if WebGL is unavailable.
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
      const drawRect = (x: number, y: number, rw: number, rh: number, color: string) => {
        ctx.fillStyle = color;
        ctx.fillRect(x * scale, y * scale, rw * scale, rh * scale);
      };
      const aw = model === "slim" ? 3 : 4;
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
      drawRect(4, 8, 8, 12, "#00A8A8");
      drawRect(4 - aw, 8, aw, 4, "#00A8A8");
      drawRect(4 - aw, 12, aw, 8, "#B68B6B");
      drawRect(12, 8, aw, 4, "#00A8A8");
      drawRect(12, 12, aw, 8, "#B68B6B");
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
        part(8, 8, 8, 8, 4, 0, 8, 8);
        part(40, 8, 8, 8, 4, 0, 8, 8);
        part(20, 20, 8, 12, 4, 8, 8, 12);
        if (isModern) part(20, 36, 8, 12, 4, 8, 8, 12);
        part(44, 20, aw, 12, 4 - aw, 8, aw, 12);
        if (isModern) part(44, 36, aw, 12, 4 - aw, 8, aw, 12);
        if (isModern) {
          part(36, 52, aw, 12, 12, 8, aw, 12);
          part(52, 52, aw, 12, 12, 8, aw, 12);
        } else {
          part(44, 20, aw, 12, 12, 8, aw, 12, true);
        }
        part(4, 20, 4, 12, 4, 20, 4, 12);
        if (isModern) part(4, 36, 4, 12, 4, 20, 4, 12);
        if (isModern) {
          part(20, 52, 4, 12, 8, 20, 4, 12);
          part(4, 52, 4, 12, 8, 20, 4, 12);
        } else {
          part(4, 20, 4, 12, 8, 20, 4, 12, true);
        }
      } else {
        part(24, 8, 8, 8, 4, 0, 8, 8);
        part(56, 8, 8, 8, 4, 0, 8, 8);
        part(32, 20, 8, 12, 4, 8, 8, 12);
        if (isModern) part(32, 36, 8, 12, 4, 8, 8, 12);
        const leftArmBackX = 40 + aw;
        const leftSleeveBackX = 56 + aw;
        const rightArmBackX = 48 + aw;
        if (isModern) {
          part(leftArmBackX, 52, aw, 12, 4 - aw, 8, aw, 12);
          part(leftSleeveBackX, 52, aw, 12, 4 - aw, 8, aw, 12);
        } else {
          part(rightArmBackX, 20, aw, 12, 4 - aw, 8, aw, 12, true);
        }
        part(rightArmBackX, 20, aw, 12, 12, 8, aw, 12);
        if (isModern) part(rightArmBackX, 36, aw, 12, 12, 8, aw, 12);
        if (isModern) {
          part(28, 52, 4, 12, 4, 20, 4, 12);
          part(12, 52, 4, 12, 4, 20, 4, 12);
        } else {
          part(12, 20, 4, 12, 4, 20, 4, 12, true);
        }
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

/**
 * Interactive 3D WebGL Minecraft skin viewer powered by `skinview3d`.
 * Supports 360-degree orbit drag, volumetric 2nd layer toggle, Idle/Walk/Pause animations,
 * smooth Front/Back 180-degree camera flip, clean WebGL disposal, and graceful 2D fallback.
 */
function Skin3DViewer({
  skinUrl,
  model,
  width = 236,
  height = 286,
}: {
  skinUrl: string | null;
  model: SkinModel;
  width?: number;
  height?: number;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewerRef = useRef<SkinViewer | null>(null);
  const flipRafRef = useRef<number | null>(null);

  const [webglFailed, setWebglFailed] = useState(false);
  const [animMode, setAnimMode] = useState<AnimMode>("idle");
  const [showOuterLayer, setShowOuterLayer] = useState(true);
  const [side, setSide] = useState<"front" | "back">("front");

  // Keep latest outerLayer ref for async skin load completion
  const outerLayerRef = useRef(showOuterLayer);
  outerLayerRef.current = showOuterLayer;

  // 1. Initialize WebGL SkinViewer once on mount & dispose cleanly on unmount
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || webglFailed) return;

    let viewer: SkinViewer | null = null;
    try {
      viewer = new SkinViewer({
        canvas,
        width,
        height,
        zoom: 0.88,
        enableControls: true,
        animation: new IdleAnimation(),
      });
      viewer.controls.enableZoom = false;
      viewer.controls.enablePan = false;
      viewer.controls.enableRotate = true;
      // Start at a natural 3/4 pose so 3D depth of the 2nd layer is immediately visible
      viewer.playerWrapper.rotation.y = 0.26;
      viewer.playerObject.skin.setOuterLayerVisible(outerLayerRef.current);
      viewerRef.current = viewer;
    } catch {
      setWebglFailed(true);
      return;
    }

    const cancelFlip = () => {
      if (flipRafRef.current !== null) {
        window.cancelAnimationFrame(flipRafRef.current);
        flipRafRef.current = null;
      }
    };
    const onContextLost = () => {
      setWebglFailed(true);
    };
    canvas.addEventListener("pointerdown", cancelFlip);
    canvas.addEventListener("webglcontextlost", onContextLost);

    return () => {
      cancelFlip();
      canvas.removeEventListener("pointerdown", cancelFlip);
      canvas.removeEventListener("webglcontextlost", onContextLost);
      viewer?.dispose();
      viewerRef.current = null;
    };
  }, [width, height, webglFailed]);

  // 2. Load skin texture & arm geometry model reactively
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed || webglFailed) return;

    const svModel = model === "slim" ? "slim" : "default";
    let cancelled = false;

    const applyOuter = () => {
      if (!cancelled && viewerRef.current && !viewerRef.current.disposed) {
        viewerRef.current.playerObject.skin.setOuterLayerVisible(outerLayerRef.current);
        viewerRef.current.render();
      }
    };

    if (!skinUrl) {
      viewer.loadSkin(getDefaultSteveCanvas(), { model: svModel });
      applyOuter();
      return;
    }

    void viewer
      .loadSkin(skinUrl, { model: svModel })
      .then(applyOuter)
      .catch(async () => {
        // WebKitGTK / WKWebView fallback: load via fetch -> same-origin blob: URL to avoid custom-scheme canvas tainting
        let objectUrl: string | null = null;
        try {
          const resp = await fetch(skinUrl);
          if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
          const blob = await resp.blob();
          if (cancelled || !viewerRef.current || viewerRef.current.disposed) return;
          objectUrl = URL.createObjectURL(blob);
          await viewerRef.current.loadSkin(objectUrl, { model: svModel });
          applyOuter();
        } catch {
          if (!cancelled && viewerRef.current && !viewerRef.current.disposed) {
            viewerRef.current.loadSkin(getDefaultSteveCanvas(), { model: svModel });
            applyOuter();
          }
        } finally {
          if (objectUrl) URL.revokeObjectURL(objectUrl);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [skinUrl, model, webglFailed]);

  // 3. Toggle volumetric 2nd skin layer (hat, jacket, sleeves, pants)
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed) return;
    viewer.playerObject.skin.setOuterLayerVisible(showOuterLayer);
    viewer.render();
  }, [showOuterLayer]);

  // 4. Switch animation mode: Idle / Walking / Paused
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed) return;
    if (animMode === "idle") {
      viewer.animation = new IdleAnimation();
    } else if (animMode === "walk") {
      const walk = new WalkingAnimation();
      walk.speed = 0.72;
      viewer.animation = walk;
    } else {
      viewer.animation = null;
      viewer.playerObject.skin.resetJoints();
      viewer.render();
    }
  }, [animMode]);

  // Smooth 180-degree flip between Front and Back
  const handleToggleSide = () => {
    const nextSide: "front" | "back" = side === "front" ? "back" : "front";
    setSide(nextSide);

    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed) return;

    if (flipRafRef.current !== null) {
      window.cancelAnimationFrame(flipRafRef.current);
      flipRafRef.current = null;
    }

    // Smoothly rotate playerWrapper by 180 deg toward target orientation
    const startY = viewer.playerWrapper.rotation.y;
    const baseTarget = nextSide === "front" ? 0.26 : Math.PI + 0.26;
    // Pick shortest equivalent angle delta
    let delta = ((baseTarget - startY + Math.PI) % (2 * Math.PI)) - Math.PI;
    if (delta < -Math.PI) delta += 2 * Math.PI;
    const endY = startY + delta;

    const startTime = performance.now();
    const durationMs = 280;

    const step = (now: number) => {
      const v = viewerRef.current;
      if (!v || v.disposed) {
        flipRafRef.current = null;
        return;
      }
      const t = Math.min(1, (now - startTime) / durationMs);
      const eased = 1 - Math.pow(1 - t, 3);
      v.playerWrapper.rotation.y = startY + (endY - startY) * eased;
      v.render();
      if (t < 1) {
        flipRafRef.current = window.requestAnimationFrame(step);
      } else {
        flipRafRef.current = null;
      }
    };
    flipRafRef.current = window.requestAnimationFrame(step);
  };

  if (webglFailed) {
    return (
      <div className="w-full flex flex-col items-center gap-3">
        <div className="relative z-10 py-1">
          <SkinCharacterPreview skinUrl={skinUrl} model={model} side={side} scale={6} />
        </div>
        <div className="relative z-10 flex items-center gap-1 bg-black/40 rounded-xl p-1 border border-white/10">
          <button
            type="button"
            onClick={() => setSide("front")}
            className={`px-3 py-1 rounded-lg text-[11px] font-semibold transition-colors cursor-pointer ${
              side === "front" ? "bg-amber-500/25 text-amber-200" : "text-slate-400 hover:text-white"
            }`}
          >
            Спереди
          </button>
          <button
            type="button"
            onClick={() => setSide("back")}
            className={`px-3 py-1 rounded-lg text-[11px] font-semibold transition-colors cursor-pointer ${
              side === "back" ? "bg-amber-500/25 text-amber-200" : "text-slate-400 hover:text-white"
            }`}
          >
            Сзади
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="w-full flex flex-col items-center gap-2.5">
      <div className="relative z-10 flex items-center justify-center">
        <canvas
          ref={canvasRef}
          width={width}
          height={height}
          className="cursor-grab active:cursor-grabbing drop-shadow-[0_14px_28px_rgba(0,0,0,0.65)] select-none"
          style={{ width, height }}
        />
      </div>

      <div className="relative z-10 text-[10px] text-slate-400/80">
        Потяните мышкой для вращения на 360°
      </div>

      {/* Animation Mode Switch: Idle / Walk / Pause */}
      <div className="relative z-10 w-full grid grid-cols-3 gap-1 bg-black/40 rounded-xl p-1 border border-white/10">
        {(
          [
            { id: "idle", label: "Покой", icon: Sparkles },
            { id: "walk", label: "Ходьба", icon: Play },
            { id: "paused", label: "Пауза", icon: Pause },
          ] as const
        ).map((item) => {
          const Icon = item.icon;
          const active = animMode === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setAnimMode(item.id)}
              className={`py-1 px-1.5 rounded-lg text-[10.5px] font-semibold flex items-center justify-center gap-1 transition-colors cursor-pointer ${
                active
                  ? "bg-amber-500/25 text-amber-200 border border-amber-400/35"
                  : "border border-transparent text-slate-400 hover:text-white"
              }`}
            >
              <Icon className="w-3 h-3 shrink-0" />
              <span>{item.label}</span>
            </button>
          );
        })}
      </div>

      {/* Front/Back 180° Flip + 2nd Layer Volumetric Toggle */}
      <div className="relative z-10 w-full grid grid-cols-2 gap-1.5">
        <button
          type="button"
          onClick={handleToggleSide}
          className="py-1.5 px-2 rounded-xl bg-black/40 hover:bg-white/[0.1] border border-white/10 text-[11px] font-semibold text-slate-200 flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
          title="Плавно развернуть персонажа на 180°"
        >
          <RefreshCw className="w-3 h-3 text-amber-300 shrink-0" />
          <span>{side === "front" ? "Спереди → Сзади" : "Сзади → Спереди"}</span>
        </button>

        <button
          type="button"
          onClick={() => setShowOuterLayer((v) => !v)}
          className={`py-1.5 px-2 rounded-xl border text-[11px] font-semibold flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
            showOuterLayer
              ? "bg-amber-500/20 border-amber-400/40 text-amber-100"
              : "bg-black/40 border-white/10 text-slate-400 hover:text-slate-200"
          }`}
          title="Показать или скрыть объёмный 2-й слой скина (шляпа, волосы, куртка, рукава)"
        >
          <Layers className="w-3 h-3 shrink-0" />
          <span>2-й слой: {showOuterLayer ? "Вкл" : "Выкл"}</span>
        </button>
      </div>
    </div>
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
  const [model, setModel] = useState<SkinModel>(skinInfo?.model ?? account.skin_model ?? "classic");
  const [busy, setBusy] = useState(false);
  const [cslInstalled, setCslInstalled] = useState<boolean | null>(null);
  const [cslBusy, setCslBusy] = useState(false);
  const [has3dSkins, setHas3dSkins] = useState<boolean | null>(null);
  const [layers3dBusy, setLayers3dBusy] = useState(false);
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
      setHas3dSkins(null);
      return;
    }
    const instId = selectedInstance.config.id;
    let cancelled = false;
    api
      .checkInstanceHasCsl(instId)
      .then((has) => {
        if (!cancelled) setCslInstalled(has);
      })
      .catch(() => {
        if (!cancelled) setCslInstalled(false);
      });
    api
      .checkInstanceHas3dSkins(instId)
      .then((has) => {
        if (!cancelled) setHas3dSkins(has);
      })
      .catch(() => {
        if (!cancelled) setHas3dSkins(false);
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
      try {
        const now3d = await api.checkInstanceHas3dSkins(selectedInstance.config.id);
        setHas3dSkins(now3d);
      } catch {
        // ignore
      }
      await onRefreshInstances();
      onToast("success", "CustomSkinLoader установлен и настроен под локальные скины + Ely.by!");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setCslBusy(false);
    }
  };

  const handleInstall3dSkins = async () => {
    if (!selectedInstance) return;
    setLayers3dBusy(true);
    try {
      await api.install3dSkinsMod(selectedInstance.config.id);
      setHas3dSkins(true);
      await onRefreshInstances();
      onToast(
        "success",
        `3D Skin Layers установлен в «${selectedInstance.config.name}» — объёмные скины включены!`
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setLayers3dBusy(false);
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
        className="w-full max-w-[min(52rem,94vw)] max-h-[90vh] rounded-[22px] glass-popover flex flex-col overflow-hidden"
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
                Интерактивный 3D-просмотр с объёмным 2-м слоем · загрузите PNG (64×64 / 64×32 / HD)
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
        <div className="flex-1 min-h-0 overflow-y-auto p-5 grid grid-cols-1 md:grid-cols-[292px_1fr] gap-5">
          {/* Left: Interactive 3D Skin Viewer & Actions */}
          <div className="flex flex-col items-center gap-3">
            <div className="w-full rounded-2xl bg-gradient-to-b from-[#151d2e] via-[#101624] to-[#0b0f17] border border-white/10 p-3.5 flex flex-col items-center relative overflow-hidden">
              <div
                className="absolute inset-0 pointer-events-none"
                style={{
                  background:
                    "radial-gradient(circle at 50% 52%, rgba(245, 158, 11, 0.16), transparent 65%)",
                }}
              />
              <Skin3DViewer skinUrl={previewUrl} model={model} width={236} height={276} />
            </div>

            {/* Arm Model Switch */}
            <div className="w-full space-y-1">
              <div className="text-[11px] font-medium text-slate-400">Модель рук</div>
              <div className="grid grid-cols-2 gap-1.5 bg-black/35 rounded-xl p-1 border border-white/10">
                <button
                  type="button"
                  onClick={() => void handleChangeModel("classic")}
                  className={`py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer ${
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
                  className={`py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer ${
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
              className="w-full py-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
            >
              <Upload className="w-4 h-4" />
              {busy ? "Загрузка..." : "Загрузить скин (.png)…"}
            </button>

            {account.skin_file && (
              <button
                type="button"
                disabled={busy}
                onClick={handleClearSkin}
                className="w-full py-2 rounded-xl bg-white/[0.06] hover:bg-red-500/20 border border-white/10 text-slate-300 hover:text-red-200 font-semibold text-xs flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                {isEly ? "Вернуть скин с Ely.by" : "Сбросить скин"}
              </button>
            )}

            {isEly && (
              <button
                type="button"
                onClick={() => void openExternalUrl("https://ely.by/skins")}
                className="w-full py-2 rounded-xl bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-400/35 text-emerald-200 font-semibold text-xs flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                Каталог скинов Ely.by
              </button>
            )}
          </div>

          {/* Right: Skin Wardrobe + In-game Sync & 3D Skin Layers */}
          <div className="flex flex-col gap-4 min-w-0">
            {/* In-game sync status card */}
            <div className="rounded-xl bg-white/[0.04] border border-white/10 p-3.5 space-y-2.5">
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
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/35 text-emerald-200 text-[11px] font-semibold cursor-pointer disabled:opacity-50 transition-colors"
                    >
                      <Sparkles className="w-3.5 h-3.5" />
                      {cslBusy
                        ? "Установка CustomSkinLoader..."
                        : `Установить CustomSkinLoader в «${selectedInstance.config.name}»`}
                    </button>
                  )}
                </div>
              )}

              {/* 3D Skin Layers 1-click integration for modded instances */}
              {selectedInstance && selectedInstance.config.loader.type !== "vanilla" && (
                <div className="pt-2.5 border-t border-white/10 space-y-1.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    {has3dSkins ? (
                      <div className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-emerald-500/18 border border-emerald-400/35 text-[11px] font-semibold text-emerald-200">
                        <Check className="w-3.5 h-3.5 text-emerald-300 shrink-0" />
                        <span>3D Skin Layers установлен ✓</span>
                      </div>
                    ) : (
                      <button
                        type="button"
                        disabled={layers3dBusy}
                        onClick={() => void handleInstall3dSkins()}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-amber-500/20 hover:bg-amber-500/30 border border-amber-400/40 text-amber-100 text-[11px] font-semibold cursor-pointer disabled:opacity-50 transition-colors"
                      >
                        {layers3dBusy ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
                        ) : (
                          <Box className="w-3.5 h-3.5 text-amber-300 shrink-0" />
                        )}
                        <span>
                          {layers3dBusy
                            ? "Установка 3D Skin Layers…"
                            : "Включить объёмные 3D-скины в игре (3D Skin Layers)"}
                        </span>
                      </button>
                    )}
                  </div>
                  <p className="text-[11px] text-slate-400 leading-relaxed">
                    Делает все дополнительные пиксели скина (ушки, волосы, одежду) объёмными 3D-вокселями прямо внутри Minecraft.
                  </p>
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
                        className="group relative rounded-xl bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 hover:border-amber-400/45 p-2.5 transition-colors flex flex-col items-center gap-2"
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
                          className="absolute top-2 right-2 p-1 rounded-lg bg-black/50 text-slate-400 hover:text-red-300 hover:bg-red-500/25 opacity-0 group-hover:opacity-100 transition-opacity cursor-pointer"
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
