import { kosterUrl } from "../api";
import type { InstanceSummary, ModLoader } from "../types";

interface InstanceTileProps {
  instance: InstanceSummary;
  size?: number;
  iconRev: number;
  className?: string;
}

export function loaderAccentClasses(loader: ModLoader): {
  tileBg: string;
  tileBorder: string;
  iconText: string;
  pill: string;
} {
  switch (loader.type) {
    case "vanilla":
      return {
        tileBg: "bg-gradient-to-br from-emerald-900/70 to-emerald-950/90",
        tileBorder: "border-emerald-400/35",
        iconText: "text-emerald-400",
        pill: "bg-emerald-500/15 text-emerald-300 border-emerald-400/30",
      };
    case "fabric":
      return {
        tileBg: "bg-gradient-to-br from-[#231934]/90 via-[#1a1c30]/90 to-[#2b1a14]/90",
        tileBorder: "border-amber-400/35",
        iconText: "text-amber-300",
        pill: "bg-purple-500/15 text-purple-300 border-purple-400/30",
      };
    case "neo_forge":
      return {
        tileBg: "bg-gradient-to-br from-slate-800/85 to-sky-950/90",
        tileBorder: "border-sky-400/35",
        iconText: "text-sky-300",
        pill: "bg-sky-500/15 text-sky-300 border-sky-400/30",
      };
    case "forge":
      return {
        tileBg: "bg-gradient-to-br from-amber-950/85 to-stone-900/95",
        tileBorder: "border-amber-400/35",
        iconText: "text-amber-400",
        pill: "bg-amber-500/15 text-amber-300 border-amber-400/30",
      };
  }
}

/** Crisp 16x16 pixel-art Minecraft Grass Block SVG for Vanilla instances. */
function PixelGrassBlockIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Dirt base */}
      <rect width="16" height="16" fill="#79553A" />
      <rect x="0" y="6" width="16" height="10" fill="#6D4C34" />
      <rect x="2" y="8" width="2" height="2" fill="#8B6343" />
      <rect x="6" y="10" width="2" height="2" fill="#5A3E2A" />
      <rect x="11" y="9" width="2" height="2" fill="#8B6343" />
      <rect x="1" y="13" width="3" height="2" fill="#5A3E2A" />
      <rect x="8" y="13" width="2" height="2" fill="#8B6343" />
      <rect x="13" y="12" width="2" height="3" fill="#5A3E2A" />
      <rect x="4" y="11" width="1" height="1" fill="#9A7250" />
      <rect x="10" y="14" width="2" height="1" fill="#523724" />
      <rect x="14" y="8" width="1" height="2" fill="#9A7250" />
      {/* Lush top grass + overhanging turf pixels */}
      <rect x="0" y="0" width="16" height="4" fill="#52A435" />
      <rect x="0" y="0" width="16" height="2" fill="#66BD42" />
      <rect x="2" y="1" width="3" height="1" fill="#7ED356" />
      <rect x="9" y="0" width="4" height="1" fill="#7ED356" />
      <rect x="13" y="2" width="2" height="1" fill="#46902C" />
      <rect x="5" y="2" width="2" height="2" fill="#46902C" />
      {/* Overhanging grass teeth */}
      <rect x="0" y="4" width="3" height="2" fill="#52A435" />
      <rect x="1" y="6" width="1" height="1" fill="#46902C" />
      <rect x="4" y="4" width="2" height="3" fill="#46902C" />
      <rect x="7" y="4" width="3" height="2" fill="#52A435" />
      <rect x="8" y="6" width="1" height="1" fill="#46902C" />
      <rect x="11" y="4" width="2" height="3" fill="#52A435" />
      <rect x="14" y="4" width="2" height="2" fill="#46902C" />
    </svg>
  );
}

/** Crisp 16x16 pixel-art cozy campfire night badge for Fabric instances. */
function PixelCampfireSceneIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Night sky */}
      <rect width="16" height="16" fill="#131A2C" />
      <rect x="0" y="10" width="16" height="6" fill="#1B2A20" />
      <rect x="0" y="12" width="16" height="4" fill="#273623" />
      {/* Stars */}
      <rect x="2" y="2" width="1" height="1" fill="#E2E8F0" />
      <rect x="12" y="1" width="1" height="1" fill="#FDE68A" />
      <rect x="14" y="4" width="1" height="1" fill="#CBD5E1" />
      {/* Pine silhouettes */}
      <rect x="1" y="5" width="3" height="5" fill="#123126" />
      <rect x="2" y="4" width="1" height="1" fill="#123126" />
      <rect x="12" y="6" width="3" height="4" fill="#123126" />
      <rect x="13" y="5" width="1" height="1" fill="#123126" />
      {/* Sparks */}
      <rect x="7" y="2" width="1" height="1" fill="#FDE047" />
      <rect x="9" y="3" width="1" height="1" fill="#FB923C" />
      {/* Flame */}
      <rect x="7" y="5" width="2" height="1" fill="#EA580C" />
      <rect x="6" y="6" width="4" height="4" fill="#EA580C" />
      <rect x="6" y="7" width="4" height="3" fill="#F59E0B" />
      <rect x="7" y="8" width="2" height="2" fill="#FDE047" />
      <rect x="7" y="9" width="2" height="1" fill="#FEF9C3" />
      {/* Embers + crossed logs */}
      <rect x="5" y="10" width="6" height="2" fill="#B91C1C" />
      <rect x="6" y="10" width="4" height="1" fill="#F97316" />
      <rect x="3" y="11" width="10" height="2" fill="#6B3F1E" />
      <rect x="4" y="11" width="8" height="1" fill="#8B5A2B" />
      <rect x="3" y="11" width="1" height="2" fill="#C69C6D" />
      <rect x="12" y="11" width="1" height="2" fill="#C69C6D" />
      <rect x="5" y="13" width="6" height="1" fill="#4A2C14" />
    </svg>
  );
}

/** Crisp 16x16 pixel-art steel anvil + glowing spark for NeoForge instances. */
function PixelNeoForgeAnvilIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Background steel blueprint */}
      <rect width="16" height="16" fill="#0F1C2E" />
      <rect x="0" y="13" width="16" height="3" fill="#172A45" />
      {/* Tech sparks */}
      <rect x="7" y="1" width="2" height="1" fill="#38BDF8" />
      <rect x="4" y="2" width="1" height="1" fill="#7DD3FC" />
      <rect x="11" y="2" width="1" height="1" fill="#F59E0B" />
      <rect x="8" y="3" width="1" height="1" fill="#E0F2FE" />
      {/* Anvil top */}
      <rect x="2" y="5" width="12" height="3" fill="#64748B" />
      <rect x="3" y="5" width="10" height="1" fill="#94A3B8" />
      <rect x="4" y="5" width="4" height="1" fill="#CBD5E1" />
      <rect x="1" y="6" width="2" height="1" fill="#475569" />
      <rect x="13" y="6" width="2" height="1" fill="#475569" />
      {/* Anvil waist */}
      <rect x="5" y="8" width="6" height="3" fill="#334155" />
      <rect x="6" y="8" width="4" height="2" fill="#475569" />
      {/* Cyan energy core line */}
      <rect x="6" y="9" width="4" height="1" fill="#38BDF8" />
      {/* Anvil base */}
      <rect x="3" y="11" width="10" height="3" fill="#475569" />
      <rect x="4" y="11" width="8" height="1" fill="#64748B" />
      <rect x="3" y="13" width="10" height="1" fill="#1E293B" />
    </svg>
  );
}

/** Crisp 16x16 pixel-art Minecraft Crafting Table for Forge instances. */
function PixelForgeBenchIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Warm oak plank body */}
      <rect width="16" height="16" fill="#8B5A2B" />
      <rect x="0" y="0" width="16" height="4" fill="#6B3F1E" />
      <rect x="1" y="1" width="14" height="2" fill="#A67240" />
      {/* Dark top grid accent */}
      <rect x="4" y="1" width="1" height="2" fill="#4A2C14" />
      <rect x="8" y="1" width="1" height="2" fill="#4A2C14" />
      <rect x="11" y="1" width="1" height="2" fill="#4A2C14" />
      {/* Side planks */}
      <rect x="0" y="4" width="16" height="1" fill="#4A2C14" />
      <rect x="1" y="5" width="14" height="10" fill="#B5834C" />
      <rect x="0" y="5" width="1" height="11" fill="#6B3F1E" />
      <rect x="15" y="5" width="1" height="11" fill="#6B3F1E" />
      <rect x="0" y="15" width="16" height="1" fill="#4A2C14" />
      {/* Plank seams */}
      <rect x="1" y="9" width="14" height="1" fill="#8B5A2B" />
      <rect x="1" y="13" width="14" height="1" fill="#8B5A2B" />
      {/* Hanging Forge Hammer & Saw tools */}
      <rect x="3" y="6" width="3" height="2" fill="#475569" />
      <rect x="3" y="6" width="2" height="1" fill="#94A3B8" />
      <rect x="4" y="8" width="1" height="5" fill="#4A2C14" />
      <rect x="10" y="6" width="3" height="1" fill="#CBD5E1" />
      <rect x="10" y="7" width="3" height="4" fill="#64748B" />
      <rect x="12" y="7" width="1" height="4" fill="#94A3B8" />
      <rect x="11" y="11" width="1" height="2" fill="#F59E0B" />
    </svg>
  );
}

export function InstanceTile({
  instance,
  size = 48,
  iconRev,
  className = "",
}: InstanceTileProps) {
  const accent = loaderAccentClasses(instance.config.loader);

  if (instance.has_icon) {
    return (
      <div
        className={`rounded-xl overflow-hidden border border-white/18 bg-slate-900/70 shadow-md shrink-0 ${className}`}
        style={{ width: size, height: size }}
      >
        <img
          src={kosterUrl(`instance-icon/${instance.config.id}`, iconRev)}
          alt={instance.config.name}
          className="w-full h-full object-cover"
        />
      </div>
    );
  }

  return (
    <div
      className={`rounded-xl overflow-hidden border shadow-md flex items-center justify-center shrink-0 ${accent.tileBg} ${accent.tileBorder} ${className}`}
      style={{ width: size, height: size }}
    >
      {instance.config.loader.type === "vanilla" && <PixelGrassBlockIcon size={size} />}
      {instance.config.loader.type === "fabric" && <PixelCampfireSceneIcon size={size} />}
      {instance.config.loader.type === "neo_forge" && <PixelNeoForgeAnvilIcon size={size} />}
      {instance.config.loader.type === "forge" && <PixelForgeBenchIcon size={size} />}
    </div>
  );
}
