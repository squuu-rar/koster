import { useEffect, useMemo, useRef, useState } from "react";
import {
  BookmarkPlus,
  Box,
  Check,
  Cloud,
  Download,
  ExternalLink,
  Eye,
  FolderDown,
  Globe,
  Layers,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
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
  ElyBySkinLookup,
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
  onSkinUpdated: (forceRefreshRemote?: boolean) => Promise<void>;
  onRefreshInstances: () => Promise<void>;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

type AnimMode = "idle" | "walk" | "paused";
type SkinTab = "gallery" | "elyby";

interface PreviewOverride {
  url: string;
  model: SkinModel;
  label: string;
  onEquip?: () => Promise<void>;
}

const RECENT_ELY_STORAGE_KEY = "koster.elyby.recentSkinNicknames";
const POPULAR_SKIN_CHIPS = ["Notch", "Technoblade", "Dream", "Grian", "MumboJumbo", "Dinnerbone"];

function loadRecentElyNicknames(): string[] {
  try {
    const raw = window.localStorage.getItem(RECENT_ELY_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((v): v is string => typeof v === "string" && v.trim().length > 0).slice(0, 6);
  } catch {
    return [];
  }
}

function saveRecentElyNickname(nick: string): string[] {
  const trimmed = nick.trim();
  if (!trimmed) return loadRecentElyNicknames();
  const prev = loadRecentElyNicknames().filter(
    (n) => n.toLowerCase() !== trimmed.toLowerCase()
  );
  const next = [trimmed, ...prev].slice(0, 6);
  try {
    window.localStorage.setItem(RECENT_ELY_STORAGE_KEY, JSON.stringify(next));
  } catch {
    // ignore storage quota errors
  }
  return next;
}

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
 * Generates an opaque dark-gradient + campfire spotlight canvas used as `viewer.loadBackground(...)`.
 * Rendering an opaque WebGL scene completely prevents WebKitGTK Linux from dropping transparent
 * WebGL canvas surfaces during hover/compositor repaints.
 */
function createOpaqueStageBackground(width: number, height: number): HTMLCanvasElement {
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  const ctx = c.getContext("2d");
  if (!ctx) return c;

  // Base vertical dark gradient matching the preview card
  const bg = ctx.createLinearGradient(0, 0, 0, height);
  bg.addColorStop(0, "#151d2e");
  bg.addColorStop(0.55, "#101624");
  bg.addColorStop(1, "#0c111c");
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, width, height);

  // Subtle warm campfire glow behind character
  const glow = ctx.createRadialGradient(
    width * 0.5,
    height * 0.48,
    10,
    width * 0.5,
    height * 0.48,
    width * 0.62
  );
  glow.addColorStop(0, "rgba(245, 158, 11, 0.20)");
  glow.addColorStop(0.6, "rgba(245, 158, 11, 0.05)");
  glow.addColorStop(1, "rgba(245, 158, 11, 0)");
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, width, height);

  // Soft floor shadow ellipse below feet
  ctx.save();
  ctx.translate(width * 0.5, height * 0.87);
  ctx.scale(1, 0.28);
  const floor = ctx.createRadialGradient(0, 0, 6, 0, 0, width * 0.34);
  floor.addColorStop(0, "rgba(0, 0, 0, 0.55)");
  floor.addColorStop(1, "rgba(0, 0, 0, 0)");
  ctx.fillStyle = floor;
  ctx.beginPath();
  ctx.arc(0, 0, width * 0.34, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();

  return c;
}

/**
 * Loads a skin PNG URL into a decoded `HTMLImageElement` via same-origin `fetch -> Blob -> objectURL`
 * first (guaranteeing zero CORS canvas tainting on Linux WebKitGTK / macOS WKWebView / Windows WebView2),
 * falling back to direct `Image` load if needed.
 */
async function loadDecodedSkinImage(
  url: string
): Promise<{ img: HTMLImageElement; revoke: () => void }> {
  const decodeFromSrc = (src: string, useCors: boolean) =>
    new Promise<HTMLImageElement>((resolve, reject) => {
      const img = new Image();
      if (useCors) img.crossOrigin = "anonymous";
      img.onload = () => {
        if (img.naturalWidth > 0 && img.naturalHeight > 0) {
          resolve(img);
        } else {
          reject(new Error("Empty image dimensions"));
        }
      };
      img.onerror = () => reject(new Error("Failed to decode image"));
      img.src = src;
    });

  let objectUrl: string | null = null;
  try {
    const resp = await fetch(url);
    if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    const blob = await resp.blob();
    objectUrl = URL.createObjectURL(blob);
    const img = await decodeFromSrc(objectUrl, false);
    const urlToRevoke = objectUrl;
    objectUrl = null;
    return { img, revoke: () => URL.revokeObjectURL(urlToRevoke) };
  } catch {
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    const img = await decodeFromSrc(url, true);
    return { img, revoke: () => {} };
  }
}

/**
 * Crisp pixel-art 2D full-body Minecraft skin canvas renderer.
 * Used for saved gallery thumbnails, Ely.by skin cards, and optional 2D / non-WebGL mode.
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
    />
  );
}

/**
 * Interactive 3D WebGL Minecraft skin viewer powered by `skinview3d`.
 * Engineered for Linux WebKitGTK stability:
 * - Opaque WebGL background texture (never relies on transparent WebGL compositing)
 * - Zero CSS `filter: drop-shadow` on `<canvas>` and zero ancestor `backdrop-filter`
 * - Pre-decoded same-origin `blob:` textures so skin changes never flicker or fail CORS
 * - Supports 360° orbit drag, volumetric 2nd layer toggle, Idle/Walk/Pause, 180° flip, and manual 2D/3D switch
 */
function Skin3DViewer({
  skinUrl,
  model,
  width = 248,
  height = 272,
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
  const [prefer2d, setPrefer2d] = useState(false);
  const [animMode, setAnimMode] = useState<AnimMode>("idle");
  const [showOuterLayer, setShowOuterLayer] = useState(true);
  const [side, setSide] = useState<"front" | "back">("front");

  const outerLayerRef = useRef(showOuterLayer);
  outerLayerRef.current = showOuterLayer;

  const use2d = webglFailed || prefer2d;

  // 1. Initialize WebGL SkinViewer cleanly whenever in 3D mode
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || use2d) return;

    let viewer: SkinViewer | null = null;
    try {
      viewer = new SkinViewer({
        canvas,
        width,
        height,
        zoom: 0.88,
        enableControls: true,
        preserveDrawingBuffer: false,
        animation: new IdleAnimation(),
      });
      viewer.loadBackground(createOpaqueStageBackground(width, height));
      viewer.controls.enableZoom = false;
      viewer.controls.enablePan = false;
      viewer.controls.enableRotate = true;
      // Start at a natural 3/4 pose so 3D depth of the 2nd layer is immediately visible
      viewer.playerWrapper.rotation.y = 0.28;
      viewer.playerObject.skin.setOuterLayerVisible(outerLayerRef.current);
      viewer.setSize(width, height);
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
  }, [width, height, use2d]);

  // 2. Load skin texture & arm geometry model safely via pre-decoded HTMLImageElement
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed || use2d) return;

    const svModel = model === "slim" ? "slim" : "default";
    let cancelled = false;

    const applySkinSource = (source: HTMLImageElement | HTMLCanvasElement) => {
      const v = viewerRef.current;
      if (cancelled || !v || v.disposed) return;
      try {
        v.loadSkin(source, { model: svModel });
        v.playerObject.skin.setOuterLayerVisible(outerLayerRef.current);
        v.render();
      } catch {
        v.loadSkin(getDefaultSteveCanvas(), { model: svModel });
        v.playerObject.skin.setOuterLayerVisible(outerLayerRef.current);
        v.render();
      }
    };

    if (!skinUrl) {
      applySkinSource(getDefaultSteveCanvas());
      return;
    }

    // Ensure mannequin is never blank while the very first async fetch runs
    if (!viewer.playerObject.skin.visible) {
      applySkinSource(getDefaultSteveCanvas());
    }

    void loadDecodedSkinImage(skinUrl)
      .then(({ img, revoke }) => {
        try {
          applySkinSource(img);
        } finally {
          revoke();
        }
      })
      .catch(() => applySkinSource(getDefaultSteveCanvas()));

    return () => {
      cancelled = true;
    };
  }, [skinUrl, model, use2d]);

  // 3. Toggle volumetric 2nd skin layer (hat, jacket, sleeves, pants)
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed || use2d) return;
    viewer.playerObject.skin.setOuterLayerVisible(showOuterLayer);
    viewer.render();
  }, [showOuterLayer, use2d]);

  // 4. Switch animation mode: Idle / Walking / Paused
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed || use2d) return;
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
  }, [animMode, use2d]);

  // Smooth 180-degree flip between Front and Back
  const handleToggleSide = () => {
    const nextSide: "front" | "back" = side === "front" ? "back" : "front";
    setSide(nextSide);

    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed || use2d) return;

    if (flipRafRef.current !== null) {
      window.cancelAnimationFrame(flipRafRef.current);
      flipRafRef.current = null;
    }

    const startY = viewer.playerWrapper.rotation.y;
    const baseTarget = nextSide === "front" ? 0.28 : Math.PI + 0.28;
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

  return (
    <div className="w-full flex flex-col items-center gap-2.5">
      {/* Stage Canvas Frame (strictly isolated GPU layer, zero CSS filter on WebGL canvas) */}
      <div
        className="relative rounded-xl overflow-hidden border border-white/[0.08] bg-[#101624] flex items-center justify-center"
        style={{ width, height, isolation: "isolate", transform: "translateZ(0)" }}
      >
        {use2d ? (
          <div className="w-full h-full flex items-center justify-center bg-gradient-to-b from-[#151d2e] via-[#101624] to-[#0c111c]">
            <SkinCharacterPreview skinUrl={skinUrl} model={model} side={side} scale={6.5} />
          </div>
        ) : (
          <canvas
            ref={canvasRef}
            width={width}
            height={height}
            className="block cursor-grab active:cursor-grabbing select-none"
            style={{ width, height }}
          />
        )}

        {/* Compact 3D / 2D view mode switch */}
        {!webglFailed && (
          <div className="absolute top-2 right-2 flex items-center gap-0.5 rounded-lg bg-black/55 border border-white/12 p-0.5">
            <button
              type="button"
              onClick={() => setPrefer2d(false)}
              className={`px-2 py-0.5 rounded-md text-[10px] font-bold transition-colors cursor-pointer ${
                !prefer2d ? "bg-amber-500 text-slate-950" : "text-slate-300 hover:text-white"
              }`}
            >
              3D
            </button>
            <button
              type="button"
              onClick={() => setPrefer2d(true)}
              className={`px-2 py-0.5 rounded-md text-[10px] font-bold transition-colors cursor-pointer ${
                prefer2d ? "bg-amber-500 text-slate-950" : "text-slate-300 hover:text-white"
              }`}
            >
              2D
            </button>
          </div>
        )}
      </div>

      {!use2d ? (
        <>
          <div className="text-[10px] text-slate-400/85">
            Потяните мышкой для вращения на 360°
          </div>

          {/* Animation Mode Switch: Idle / Walk / Pause */}
          <div className="w-full grid grid-cols-3 gap-1 bg-black/40 rounded-xl p-1 border border-white/10">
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
          <div className="w-full grid grid-cols-2 gap-1.5">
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
        </>
      ) : (
        <div className="flex items-center gap-1 bg-black/40 rounded-xl p-1 border border-white/10">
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
      )}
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
  const [rightTab, setRightTab] = useState<SkinTab>("gallery");
  const [library, setLibrary] = useState<LibrarySkinEntry[]>([]);
  const [libLoading, setLibLoading] = useState(true);
  const [model, setModel] = useState<SkinModel>(skinInfo?.model ?? account.skin_model ?? "classic");
  const [busy, setBusy] = useState(false);
  const [refreshingRemote, setRefreshingRemote] = useState(false);
  const [cslInstalled, setCslInstalled] = useState<boolean | null>(null);
  const [cslBusy, setCslBusy] = useState(false);
  const [has3dSkins, setHas3dSkins] = useState<boolean | null>(null);
  const [layers3dBusy, setLayers3dBusy] = useState(false);
  const [libRev, setLibRev] = useState(1);

  // Live 3D "Try On" preview override (does not alter equipped skin until user clicks "Надеть")
  const [previewOverride, setPreviewOverride] = useState<PreviewOverride | null>(null);

  // Ely.by skin lookup state
  const [elyQuery, setElyQuery] = useState("");
  const [elySearching, setElySearching] = useState(false);
  const [elyResult, setElyResult] = useState<ElyBySkinLookup | null>(null);
  const [elyResultRev, setElyResultRev] = useState(1);
  const [elyError, setElyError] = useState<string | null>(null);
  const [recentElyNicks, setRecentElyNicks] = useState<string[]>(() => loadRecentElyNicknames());

  const isEly = account.kind.type === "ely_by";
  const isMs = account.kind.type === "microsoft";
  const equippedUrl = skinInfo?.koster_path ? kosterUrl(skinInfo.koster_path, skinRev) : null;
  const remoteSkinUrl = skinInfo?.remote_koster_path
    ? kosterUrl(skinInfo.remote_koster_path, skinRev)
    : null;
  const remoteSkinModel: SkinModel = skinInfo?.remote_model ?? model;

  const activeViewerUrl = previewOverride ? previewOverride.url : equippedUrl;
  const activeViewerModel = previewOverride ? previewOverride.model : model;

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
      setPreviewOverride(null);
      await onSkinUpdated();
      await loadLibrary();
      onToast("success", `Скин загружен и применён к «${account.username}»!`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handlePickupDownloads = async () => {
    setBusy(true);
    try {
      await api.pickupDownloadedSkin(account.id, model);
      setPreviewOverride(null);
      await onSkinUpdated();
      await loadLibrary();
      onToast("success", `Свежий PNG-скин подхвачен из «Загрузок» и надет на «${account.username}»!`);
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
      setPreviewOverride(null);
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
    if (previewOverride) {
      setPreviewOverride({ ...previewOverride, model: nextModel });
    }
    try {
      await api.setAccountSkinModel(account.id, nextModel);
      await onSkinUpdated();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleUseRemoteCloudSkin = async () => {
    setBusy(true);
    try {
      await api.clearAccountSkin(account.id);
      setPreviewOverride(null);
      await onSkinUpdated(false);
      onToast(
        "success",
        isMs
          ? "Включён официальный скин Microsoft"
          : isEly
          ? `Включён скин профиля Ely.by (${account.username})`
          : "Скин сброшен на стандартный"
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRefreshRemoteCloudSkin = async () => {
    setRefreshingRemote(true);
    try {
      await onSkinUpdated(true);
      setPreviewOverride(null);
      onToast(
        "success",
        isEly
          ? `Скин профиля Ely.by для «${account.username}» обновлён с сервера!`
          : "Официальный скин Microsoft обновлён!"
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setRefreshingRemote(false);
    }
  };

  const handleSaveRemoteToLibrary = async () => {
    setBusy(true);
    try {
      const entry = await api.saveAccountRemoteSkinToLibrary(account.id);
      await loadLibrary();
      onToast("success", `Облачный скин сохранён в вашу галерею как «${entry.display_name}»`);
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

  const handleLookupElyBy = async (overrideNick?: string) => {
    const target = (overrideNick ?? elyQuery).trim();
    if (!target) {
      setElyError("Введите ник игрока на Ely.by");
      return;
    }
    if (overrideNick !== undefined) {
      setElyQuery(target);
    }
    setElySearching(true);
    setElyError(null);
    try {
      const found = await api.lookupElyBySkin(target);
      const nextRev = elyResultRev + 1;
      setElyResultRev(nextRev);
      setElyResult(found);
      setRecentElyNicks(saveRecentElyNickname(found.nickname));
      const foundUrl = kosterUrl(found.koster_path, nextRev);
      setPreviewOverride({
        url: foundUrl,
        model: found.model,
        label: `Ely.by · ${found.nickname}`,
        onEquip: async () => {
          await handleImportElySkin(found.nickname, true);
        },
      });
    } catch (err) {
      setElyError(String(err));
      setElyResult(null);
    } finally {
      setElySearching(false);
    }
  };

  const handleImportElySkin = async (nickname: string, applyNow: boolean) => {
    setBusy(true);
    try {
      const entry = await api.importElyBySkin(account.id, nickname, applyNow);
      await loadLibrary();
      if (applyNow) {
        setPreviewOverride(null);
        await onSkinUpdated();
        onToast("success", `Скин «${nickname}» с Ely.by сохранён в галерею и надет!`);
      } else {
        onToast("success", `Скин «${nickname}» с Ely.by добавлен в галерею (${entry.display_name})`);
      }
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setBusy(false);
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
      ? { label: "Локальный скин", cls: "bg-amber-500/20 border-amber-400/40 text-amber-200" }
      : skinInfo?.source === "microsoft"
      ? { label: "Официальный Microsoft", cls: "bg-sky-500/20 border-sky-400/40 text-sky-200" }
      : skinInfo?.source === "ely_by"
      ? { label: "Скин Ely.by", cls: "bg-emerald-500/20 border-emerald-400/40 text-emerald-200" }
      : { label: "Стандартный Steve", cls: "bg-white/10 border-white/15 text-slate-300" };

  const isCloudSkinActive =
    (isEly && skinInfo?.source === "ely_by") || (isMs && skinInfo?.source === "microsoft");

  const elyResultUrl = useMemo(
    () => (elyResult ? kosterUrl(elyResult.koster_path, elyResultRev) : null),
    [elyResult, elyResultRev]
  );

  return (
    /* Solid translucent overlay WITHOUT backdrop-blur so WebKitGTK WebGL never loses its swapchain */
    <div
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-[min(56rem,95vw)] max-h-[91vh] rounded-[22px] bg-[#0e1422] border border-white/15 shadow-[0_28px_72px_rgba(0,0,0,0.82)] flex flex-col overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="px-5 py-3.5 border-b border-white/10 flex items-center justify-between gap-3 shrink-0 bg-[#111829]">
          <div className="flex items-center gap-3 min-w-0">
            <SkinHeadAvatar skinUrl={equippedUrl} size={36} />
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="text-base font-bold text-white truncate">
                  Скин игрока · {account.username}
                </h2>
                <span className={`px-2 py-0.5 rounded-full border text-[10px] font-semibold ${sourceBadge.cls}`}>
                  {sourceBadge.label}
                </span>
              </div>
              <p className="text-xs text-slate-400">
                3D-просмотр с объёмным 2-м слоем · локальные PNG и скины с Ely.by в одном окне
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
        <div className="flex-1 min-h-0 overflow-y-auto p-5 grid grid-cols-1 md:grid-cols-[296px_1fr] gap-5">
          {/* Left: Interactive 3D Skin Viewer & Arm Model Controls */}
          <div className="flex flex-col items-center gap-3">
            {/* Active Preview Banner when "trying on" a skin before equipping */}
            {previewOverride && (
              <div className="w-full rounded-xl bg-amber-500/15 border border-amber-400/40 px-3 py-2 flex items-center justify-between gap-2">
                <div className="min-w-0">
                  <div className="text-[10px] uppercase tracking-wider font-bold text-amber-300">
                    Примерка 3D
                  </div>
                  <div className="text-xs font-semibold text-white truncate">
                    {previewOverride.label}
                  </div>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  {previewOverride.onEquip && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void previewOverride.onEquip?.()}
                      className="px-2.5 py-1 rounded-lg bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-[11px] cursor-pointer transition-colors"
                    >
                      Надеть
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => setPreviewOverride(null)}
                    className="p-1 rounded-lg bg-black/40 hover:bg-white/15 text-slate-300 hover:text-white cursor-pointer"
                    title="Вернуть просмотр текущего скина"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            )}

            <div className="w-full rounded-2xl bg-[#111829] border border-white/10 p-3 flex flex-col items-center">
              <Skin3DViewer
                skinUrl={activeViewerUrl}
                model={activeViewerModel}
                width={252}
                height={268}
              />
            </div>

            {/* Arm Model Switch */}
            <div className="w-full space-y-1">
              <div className="text-[11px] font-medium text-slate-400">Модель рук</div>
              <div className="grid grid-cols-2 gap-1.5 bg-black/35 rounded-xl p-1 border border-white/10">
                <button
                  type="button"
                  onClick={() => void handleChangeModel("classic")}
                  className={`py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer ${
                    activeViewerModel === "classic"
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
                    activeViewerModel === "slim"
                      ? "bg-white/14 text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  Alex (3 px)
                </button>
              </div>
            </div>

            {/* Primary Upload & Downloads Pickup */}
            <div className="w-full grid grid-cols-2 gap-1.5">
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleUploadSkin()}
                className="py-2.5 px-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
              >
                <Upload className="w-3.5 h-3.5 shrink-0" />
                <span>{busy ? "Загрузка…" : "Файл PNG…"}</span>
              </button>

              <button
                type="button"
                disabled={busy}
                onClick={() => void handlePickupDownloads()}
                className="py-2.5 px-2.5 rounded-xl bg-white/[0.08] hover:bg-white/[0.14] disabled:opacity-50 border border-white/12 text-slate-100 font-semibold text-xs flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
                title="Автоматически подхватить последний скачанный PNG-скин из папки «Загрузки»"
              >
                <FolderDown className="w-3.5 h-3.5 text-amber-300 shrink-0" />
                <span>Из Загрузок</span>
              </button>
            </div>

            {account.skin_file && !isEly && !isMs && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleUseRemoteCloudSkin()}
                className="w-full py-2 rounded-xl bg-white/[0.06] hover:bg-red-500/20 border border-white/10 text-slate-300 hover:text-red-200 font-semibold text-xs flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                <span>Сбросить на Steve</span>
              </button>
            )}
          </div>

          {/* Right: Unified Tabbed Wardrobe (My Gallery + Ely.by Skins) & In-Game Sync */}
          <div className="flex flex-col gap-3.5 min-w-0">
            {/* Compact Tab Switcher: My Gallery | Ely.by Skins */}
            <div className="grid grid-cols-2 gap-1.5 bg-black/40 rounded-xl p-1 border border-white/10 shrink-0">
              <button
                type="button"
                onClick={() => setRightTab("gallery")}
                className={`py-2 px-3 rounded-lg text-xs font-bold flex items-center justify-center gap-2 transition-colors cursor-pointer ${
                  rightTab === "gallery"
                    ? "bg-amber-500/25 text-amber-100 border border-amber-400/40"
                    : "border border-transparent text-slate-400 hover:text-white"
                }`}
              >
                <User className="w-3.5 h-3.5 shrink-0" />
                <span>Мои скины ({library.length + (isEly || isMs ? 1 : 0)})</span>
              </button>

              <button
                type="button"
                onClick={() => setRightTab("elyby")}
                className={`py-2 px-3 rounded-lg text-xs font-bold flex items-center justify-center gap-2 transition-colors cursor-pointer ${
                  rightTab === "elyby"
                    ? "bg-emerald-500/25 text-emerald-100 border border-emerald-400/40"
                    : "border border-transparent text-slate-400 hover:text-white"
                }`}
              >
                <Globe className="w-3.5 h-3.5 shrink-0" />
                <span>Скины Ely.by</span>
              </button>
            </div>

            {rightTab === "gallery" ? (
              <div className="flex flex-col gap-3.5 min-w-0">
                {/* Pinned Native Cloud Skin Card (Ely.by / Microsoft) — ALWAYS visible so it NEVER disappears! */}
                {(isEly || isMs) && (
                  <div
                    className={`rounded-2xl border p-3.5 flex flex-col sm:flex-row items-center gap-3.5 transition-colors ${
                      isCloudSkinActive
                        ? "bg-emerald-500/12 border-emerald-400/45"
                        : "bg-white/[0.04] border-white/12 hover:border-emerald-400/35"
                    }`}
                  >
                    <div className="h-24 w-16 shrink-0 flex items-center justify-center rounded-xl bg-black/35 border border-white/10">
                      <SkinCharacterPreview
                        skinUrl={remoteSkinUrl}
                        model={remoteSkinModel}
                        side="front"
                        scale={2.6}
                      />
                    </div>

                    <div className="flex-1 min-w-0 text-center sm:text-left space-y-1.5">
                      <div className="flex items-center justify-center sm:justify-start gap-2 flex-wrap">
                        <span className="inline-flex items-center gap-1 text-xs font-bold text-white">
                          <Cloud className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                          {isEly ? `Мой скин Ely.by (${account.username})` : "Мой скин Microsoft"}
                        </span>
                        {isCloudSkinActive && (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/25 border border-emerald-400/40 text-emerald-200 text-[10px] font-bold">
                            <Check className="w-2.5 h-2.5" /> Надет
                          </span>
                        )}
                      </div>
                      <p className="text-[11px] text-slate-400 leading-snug">
                        {isEly
                          ? "Автоматически подгружается с профиля Ely.by через authlib-injector и виден другим игрокам."
                          : "Официальный скин вашего лицензионного профиля Minecraft."}
                      </p>

                      <div className="flex flex-wrap items-center justify-center sm:justify-start gap-1.5 pt-0.5">
                        {!isCloudSkinActive && (
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => void handleUseRemoteCloudSkin()}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 text-[11px] font-bold cursor-pointer transition-colors"
                          >
                            <Check className="w-3 h-3" />
                            <span>Надеть {isEly ? "с Ely.by" : "Microsoft"}</span>
                          </button>
                        )}
                        {remoteSkinUrl && !isCloudSkinActive && (
                          <button
                            type="button"
                            onClick={() =>
                              setPreviewOverride({
                                url: remoteSkinUrl,
                                model: remoteSkinModel,
                                label: isEly ? `Ely.by · ${account.username}` : "Microsoft",
                                onEquip: handleUseRemoteCloudSkin,
                              })
                            }
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-white/[0.08] hover:bg-white/[0.15] border border-white/10 text-slate-200 text-[11px] font-semibold cursor-pointer transition-colors"
                            title="Примерить на 3D-модели"
                          >
                            <Eye className="w-3 h-3 text-amber-300" />
                            <span>3D</span>
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={refreshingRemote}
                          onClick={() => void handleRefreshRemoteCloudSkin()}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-white/[0.07] hover:bg-white/[0.14] disabled:opacity-50 border border-white/10 text-slate-200 text-[11px] font-semibold cursor-pointer transition-colors"
                          title="Загрузить обновлённый скин с сервера Ely.by"
                        >
                          <RefreshCw
                            className={`w-3 h-3 text-emerald-300 ${refreshingRemote ? "animate-spin" : ""}`}
                          />
                          <span>Обновить</span>
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleSaveRemoteToLibrary()}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-white/[0.07] hover:bg-white/[0.14] disabled:opacity-50 border border-white/10 text-slate-200 text-[11px] font-semibold cursor-pointer transition-colors"
                          title="Сохранить копию облачного скина в локальную галерею"
                        >
                          <BookmarkPlus className="w-3 h-3 text-amber-300" />
                          <span>В галерею</span>
                        </button>
                      </div>
                    </div>
                  </div>
                )}

                {/* Saved Local Skins Gallery */}
                <div className="flex flex-col gap-2">
                  <div className="flex items-center justify-between gap-2">
                    <div className="text-xs font-bold uppercase tracking-wider text-slate-300">
                      Локальная галерея ({library.length})
                    </div>
                    <span className="text-[11px] text-slate-500">
                      «3D» — примерить · «Надеть» — применить
                    </span>
                  </div>

                  {libLoading ? (
                    <div className="py-8 text-center text-xs text-slate-400">
                      Загрузка галереи...
                    </div>
                  ) : library.length === 0 ? (
                    <div className="rounded-2xl bg-black/25 border border-dashed border-white/12 py-8 px-5 text-center space-y-2">
                      <User className="w-7 h-7 text-slate-500 mx-auto" />
                      <div className="text-sm font-semibold text-slate-200">
                        В локальной галерее пока нет скинов
                      </div>
                      <p className="text-xs text-slate-400 max-w-sm mx-auto">
                        Загрузите PNG-файл слева или найдите любой скин по нику на вкладке «Скины Ely.by».
                      </p>
                    </div>
                  ) : (
                    <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
                      {library.map((item) => {
                        const url = kosterUrl(
                          `library-skin/${encodeURIComponent(item.filename)}`,
                          libRev
                        );
                        const isEquipped =
                          skinInfo?.source === "local" &&
                          skinInfo.active_library_filename === item.filename;
                        const isPreviewing = previewOverride?.url === url;

                        return (
                          <div
                            key={item.filename}
                            className={`group relative rounded-xl border p-2.5 transition-colors flex flex-col items-center gap-2 ${
                              isEquipped
                                ? "bg-amber-500/12 border-amber-400/55"
                                : isPreviewing
                                ? "bg-sky-500/10 border-sky-400/50"
                                : "bg-white/[0.04] hover:bg-white/[0.08] border-white/10 hover:border-amber-400/40"
                            }`}
                          >
                            <button
                              type="button"
                              onClick={() =>
                                setPreviewOverride({
                                  url,
                                  model,
                                  label: item.display_name,
                                  onEquip: () => handleSelectLibrary(item.filename),
                                })
                              }
                              className="w-full flex flex-col items-center gap-1.5 cursor-pointer"
                              title="Примерить в 3D"
                            >
                              <div className="h-24 flex items-center justify-center">
                                <SkinCharacterPreview
                                  skinUrl={url}
                                  model={model}
                                  side="front"
                                  scale={2.7}
                                />
                              </div>
                              <div className="w-full text-center">
                                <div className="text-xs font-semibold text-white truncate">
                                  {item.display_name}
                                </div>
                                <div className="text-[10px] text-slate-400">
                                  {item.width}×{item.height}
                                </div>
                              </div>
                            </button>

                            <div className="w-full flex items-center gap-1">
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => void handleSelectLibrary(item.filename)}
                                className={`flex-1 py-1 px-2 rounded-lg text-[10.5px] font-bold flex items-center justify-center gap-1 transition-colors cursor-pointer disabled:opacity-50 ${
                                  isEquipped
                                    ? "bg-emerald-500/25 text-emerald-200 border border-emerald-400/40"
                                    : "bg-amber-500/20 hover:bg-amber-500/35 text-amber-200 border border-amber-400/30"
                                }`}
                              >
                                <Check className="w-3 h-3 shrink-0" />
                                <span>{isEquipped ? "Надет" : "Надеть"}</span>
                              </button>

                              <button
                                type="button"
                                onClick={() =>
                                  setPreviewOverride({
                                    url,
                                    model,
                                    label: item.display_name,
                                    onEquip: () => handleSelectLibrary(item.filename),
                                  })
                                }
                                className="py-1 px-2 rounded-lg bg-white/[0.08] hover:bg-white/[0.16] border border-white/10 text-slate-200 text-[10.5px] font-semibold flex items-center justify-center cursor-pointer transition-colors"
                                title="Примерить в 3D без сохранения"
                              >
                                <Eye className="w-3 h-3 text-amber-300" />
                              </button>
                            </div>

                            {/* `invisible group-hover:visible` avoids WebKitGTK opacity-transition layer churn */}
                            <button
                              type="button"
                              onClick={() => void handleDeleteLibraryItem(item.filename)}
                              className="absolute top-2 right-2 p-1 rounded-lg bg-black/65 text-slate-400 hover:text-red-300 hover:bg-red-500/25 invisible group-hover:visible cursor-pointer"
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
            ) : (
              /* Tab 2: Ely.by Skin Finder, Quick Imports & Official Catalog Workflow */
              <div className="flex flex-col gap-3.5 min-w-0">
                {/* Search Skin by Nickname on Ely.by */}
                <div className="rounded-2xl bg-white/[0.04] border border-white/10 p-4 space-y-3">
                  <div className="space-y-0.5">
                    <div className="text-xs font-bold text-white flex items-center gap-1.5">
                      <Search className="w-3.5 h-3.5 text-emerald-400" />
                      <span>Найти скин по нику Ely.by / Minecraft</span>
                    </div>
                    <p className="text-[11px] text-slate-400">
                      Введите любой ник — скин сразу появится на 3D-модели слева, его можно надеть или сохранить в галерею в 1 клик.
                    </p>
                  </div>

                  <form
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleLookupElyBy();
                    }}
                    className="flex items-center gap-2"
                  >
                    <input
                      type="text"
                      value={elyQuery}
                      onChange={(e) => setElyQuery(e.target.value)}
                      placeholder="Например: SQU, Technoblade, Dream…"
                      className="flex-1 min-w-0 px-3 py-2 rounded-xl bg-black/45 border border-white/12 focus:border-emerald-400/60 focus:outline-none text-xs text-white placeholder:text-slate-500"
                    />
                    <button
                      type="submit"
                      disabled={elySearching || !elyQuery.trim()}
                      className="min-w-[96px] justify-center px-3.5 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 transition-colors cursor-pointer shrink-0"
                    >
                      {elySearching ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Search className="w-3.5 h-3.5" />
                      )}
                      <span>{elySearching ? "Поиск…" : "Найти"}</span>
                    </button>
                  </form>

                  {/* Recent / Quick Nickname Chips */}
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-[10.5px] text-slate-500 mr-0.5">Быстрый поиск:</span>
                    {(recentElyNicks.length > 0 ? recentElyNicks : POPULAR_SKIN_CHIPS).map((nick) => (
                      <button
                        key={nick}
                        type="button"
                        disabled={elySearching}
                        onClick={() => void handleLookupElyBy(nick)}
                        className="px-2 py-0.5 rounded-lg bg-white/[0.06] hover:bg-emerald-500/20 border border-white/10 hover:border-emerald-400/40 text-[11px] font-medium text-slate-200 cursor-pointer transition-colors"
                      >
                        {nick}
                      </button>
                    ))}
                  </div>

                  {elyError && (
                    <div className="rounded-xl bg-red-500/12 border border-red-400/35 px-3 py-2 text-xs text-red-200">
                      {elyError}
                    </div>
                  )}

                  {elyResult && elyResultUrl && (
                    <div className="rounded-xl bg-emerald-500/10 border border-emerald-400/35 p-3 flex items-center gap-3.5">
                      <div className="h-24 w-16 shrink-0 flex items-center justify-center rounded-xl bg-black/40 border border-white/10">
                        <SkinCharacterPreview
                          skinUrl={elyResultUrl}
                          model={elyResult.model}
                          side="front"
                          scale={2.6}
                        />
                      </div>

                      <div className="flex-1 min-w-0 space-y-1.5">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-sm font-bold text-white truncate">
                            {elyResult.nickname}
                          </span>
                          <span className="px-2 py-0.5 rounded-full bg-black/40 border border-white/12 text-[10px] font-semibold text-slate-300">
                            {elyResult.width}×{elyResult.height} ·{" "}
                            {elyResult.model === "slim" ? "Alex (3 px)" : "Steve (4 px)"}
                          </span>
                        </div>

                        <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => void handleImportElySkin(elyResult.nickname, true)}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 text-[11px] font-bold cursor-pointer transition-colors"
                          >
                            <Check className="w-3.5 h-3.5" />
                            <span>Надеть сейчас</span>
                          </button>

                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => void handleImportElySkin(elyResult.nickname, false)}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.15] disabled:opacity-50 border border-white/12 text-white text-[11px] font-semibold cursor-pointer transition-colors"
                          >
                            <Download className="w-3.5 h-3.5 text-emerald-300" />
                            <span>В мою галерею</span>
                          </button>
                        </div>
                      </div>
                    </div>
                  )}
                </div>

                {/* Official Ely.by Catalog 1-click Workflow */}
                <div className="rounded-2xl bg-white/[0.04] border border-white/10 p-4 space-y-3">
                  <div className="flex items-center gap-2 text-xs font-bold text-white">
                    <Globe className="w-4 h-4 text-emerald-400 shrink-0" />
                    <span>Каталог скинов на сайте Ely.by</span>
                  </div>
                  <p className="text-[11.5px] text-slate-300 leading-relaxed">
                    Откройте каталог на <strong>ely.by/skins</strong> — вы можете либо надеть скин прямо на свой аккаунт Ely.by (чтобы его видели все игроки), либо скачать любой PNG-файл и подхватить его сюда за 1 клик.
                  </p>

                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void openExternalUrl("https://ely.by/skins")}
                      className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/40 text-emerald-100 font-semibold text-xs transition-colors cursor-pointer"
                    >
                      <ExternalLink className="w-3.5 h-3.5" />
                      <span>Открыть каталог Ely.by</span>
                    </button>

                    {isEly && (
                      <button
                        type="button"
                        disabled={refreshingRemote}
                        onClick={() => void handleRefreshRemoteCloudSkin()}
                        className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-white/[0.08] hover:bg-white/[0.14] disabled:opacity-50 border border-white/12 text-white font-semibold text-xs transition-colors cursor-pointer"
                      >
                        <RefreshCw
                          className={`w-3.5 h-3.5 text-emerald-300 ${refreshingRemote ? "animate-spin" : ""}`}
                        />
                        <span>Обновить мой скин с Ely.by</span>
                      </button>
                    )}

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handlePickupDownloads()}
                      className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-amber-500/18 hover:bg-amber-500/28 disabled:opacity-50 border border-amber-400/35 text-amber-100 font-semibold text-xs transition-colors cursor-pointer"
                    >
                      <FolderDown className="w-3.5 h-3.5 text-amber-300" />
                      <span>Подхватить PNG из Загрузок</span>
                    </button>
                  </div>
                </div>
              </div>
            )}

            {/* In-game Sync & 3D Skin Layers Card (always visible below tabs) */}
            <div className="rounded-xl bg-white/[0.04] border border-white/10 p-3.5 space-y-2.5 mt-auto">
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
                      onClick={() => void handleInstallCsl()}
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
          </div>
        </div>
      </div>
    </div>
  );
}
