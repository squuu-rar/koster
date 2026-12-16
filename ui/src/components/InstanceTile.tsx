import type { ReactNode } from "react";
import { kosterUrl } from "../api";
import type { InstanceSummary, ModLoader } from "../types";

interface InstanceTileProps {
  instance: InstanceSummary;
  instanceId?: string;
  instanceName?: string;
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

/** 1. Crisp 16x16 pixel-art Minecraft Grass Block. */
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
      {/* Lush top grass + overhanging turf */}
      <rect x="0" y="0" width="16" height="4" fill="#52A435" />
      <rect x="0" y="0" width="16" height="2" fill="#66BD42" />
      <rect x="2" y="1" width="3" height="1" fill="#7ED356" />
      <rect x="9" y="0" width="4" height="1" fill="#7ED356" />
      <rect x="13" y="2" width="2" height="1" fill="#46902C" />
      <rect x="5" y="2" width="2" height="2" fill="#46902C" />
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

/** 2. Crisp 16x16 pixel-art cozy night Campfire. */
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
      <rect width="16" height="16" fill="#131A2C" />
      <rect x="0" y="10" width="16" height="6" fill="#1B2A20" />
      <rect x="0" y="12" width="16" height="4" fill="#273623" />
      <rect x="2" y="2" width="1" height="1" fill="#E2E8F0" />
      <rect x="12" y="1" width="1" height="1" fill="#FDE68A" />
      <rect x="14" y="4" width="1" height="1" fill="#CBD5E1" />
      <rect x="1" y="5" width="3" height="5" fill="#123126" />
      <rect x="2" y="4" width="1" height="1" fill="#123126" />
      <rect x="12" y="6" width="3" height="4" fill="#123126" />
      <rect x="13" y="5" width="1" height="1" fill="#123126" />
      <rect x="7" y="2" width="1" height="1" fill="#FDE047" />
      <rect x="9" y="3" width="1" height="1" fill="#FB923C" />
      <rect x="7" y="5" width="2" height="1" fill="#EA580C" />
      <rect x="6" y="6" width="4" height="4" fill="#EA580C" />
      <rect x="6" y="7" width="4" height="3" fill="#F59E0B" />
      <rect x="7" y="8" width="2" height="2" fill="#FDE047" />
      <rect x="7" y="9" width="2" height="1" fill="#FEF9C3" />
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

/** 3. Crisp 16x16 pixel-art Steel Anvil with glowing forge sparks. */
function PixelSteelAnvilIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      <rect width="16" height="16" fill="#0F1C2E" />
      <rect x="0" y="13" width="16" height="3" fill="#172A45" />
      <rect x="7" y="1" width="2" height="1" fill="#38BDF8" />
      <rect x="4" y="2" width="1" height="1" fill="#7DD3FC" />
      <rect x="11" y="2" width="1" height="1" fill="#F59E0B" />
      <rect x="8" y="3" width="1" height="1" fill="#E0F2FE" />
      <rect x="2" y="5" width="12" height="3" fill="#64748B" />
      <rect x="3" y="5" width="10" height="1" fill="#94A3B8" />
      <rect x="4" y="5" width="4" height="1" fill="#CBD5E1" />
      <rect x="1" y="6" width="2" height="1" fill="#475569" />
      <rect x="13" y="6" width="2" height="1" fill="#475569" />
      <rect x="5" y="8" width="6" height="3" fill="#334155" />
      <rect x="6" y="8" width="4" height="2" fill="#475569" />
      <rect x="6" y="9" width="4" height="1" fill="#38BDF8" />
      <rect x="3" y="11" width="10" height="3" fill="#475569" />
      <rect x="4" y="11" width="8" height="1" fill="#64748B" />
      <rect x="3" y="13" width="10" height="1" fill="#1E293B" />
    </svg>
  );
}

/** 4. Crisp 16x16 pixel-art Minecraft Crafting Table. */
function PixelCraftingTableIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      <rect width="16" height="16" fill="#8B5A2B" />
      <rect x="0" y="0" width="16" height="4" fill="#6B3F1E" />
      <rect x="1" y="1" width="14" height="2" fill="#A67240" />
      <rect x="4" y="1" width="1" height="2" fill="#4A2C14" />
      <rect x="8" y="1" width="1" height="2" fill="#4A2C14" />
      <rect x="11" y="1" width="1" height="2" fill="#4A2C14" />
      <rect x="0" y="4" width="16" height="1" fill="#4A2C14" />
      <rect x="1" y="5" width="14" height="10" fill="#B5834C" />
      <rect x="0" y="5" width="1" height="11" fill="#6B3F1E" />
      <rect x="15" y="5" width="1" height="11" fill="#6B3F1E" />
      <rect x="0" y="15" width="16" height="1" fill="#4A2C14" />
      <rect x="1" y="9" width="14" height="1" fill="#8B5A2B" />
      <rect x="1" y="13" width="14" height="1" fill="#8B5A2B" />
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

/** 5. Crisp 16x16 pixel-art Minecraft Enchanting Table (obsidian, red cloth, floating book). */
function PixelEnchantingTableIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Arcane midnight background */}
      <rect width="16" height="16" fill="#130D24" />
      <rect x="0" y="12" width="16" height="4" fill="#1B1233" />
      {/* Floating enchantment rune sparkles */}
      <rect x="2" y="2" width="1" height="1" fill="#38BDF8" />
      <rect x="13" y="2" width="1" height="1" fill="#E879F9" />
      <rect x="1" y="6" width="1" height="1" fill="#C084FC" />
      <rect x="14" y="5" width="1" height="1" fill="#7DD3FC" />
      {/* Floating open spell book */}
      <rect x="3" y="5" width="10" height="2" fill="#7C2D12" />
      <rect x="4" y="2" width="4" height="4" fill="#FEF3C7" />
      <rect x="8" y="2" width="4" height="4" fill="#FDE68A" />
      <rect x="7" y="3" width="2" height="3" fill="#D97706" />
      <rect x="5" y="3" width="2" height="1" fill="#94A3B8" />
      <rect x="5" y="5" width="2" height="1" fill="#94A3B8" />
      <rect x="9" y="3" width="2" height="1" fill="#94A3B8" />
      <rect x="9" y="5" width="2" height="1" fill="#94A3B8" />
      {/* Obsidian base */}
      <rect x="1" y="10" width="14" height="5" fill="#1E1833" />
      <rect x="2" y="11" width="12" height="3" fill="#2D234A" />
      <rect x="3" y="12" width="2" height="1" fill="#4C3B75" />
      <rect x="11" y="13" width="2" height="1" fill="#4C3B75" />
      <rect x="1" y="14" width="14" height="1" fill="#0F0B1C" />
      {/* Crimson cloth top + diamond corners + draped front */}
      <rect x="2" y="8" width="12" height="2" fill="#DC2626" />
      <rect x="3" y="8" width="10" height="1" fill="#EF4444" />
      <rect x="2" y="8" width="1" height="1" fill="#22D3EE" />
      <rect x="13" y="8" width="1" height="1" fill="#22D3EE" />
      <rect x="5" y="9" width="6" height="1" fill="#FBBF24" />
      <rect x="5" y="10" width="6" height="2" fill="#B91C1C" />
      <rect x="6" y="11" width="4" height="1" fill="#991B1B" />
      <rect x="7" y="10" width="2" height="1" fill="#F59E0B" />
    </svg>
  );
}

/** 6. Crisp 16x16 pixel-art Minecraft Deepslate Diamond Ore. */
function PixelDiamondOreIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Deepslate stone base */}
      <rect width="16" height="16" fill="#3B404A" />
      <rect x="0" y="0" width="16" height="2" fill="#4A505C" />
      <rect x="0" y="3" width="10" height="2" fill="#2E333C" />
      <rect x="6" y="6" width="10" height="2" fill="#2C313A" />
      <rect x="0" y="8" width="8" height="2" fill="#484E5A" />
      <rect x="4" y="12" width="12" height="2" fill="#2A2E37" />
      <rect x="0" y="14" width="16" height="2" fill="#23272F" />
      <rect x="7" y="2" width="2" height="1" fill="#565D6B" />
      <rect x="1" y="7" width="3" height="1" fill="#23272F" />
      <rect x="13" y="8" width="2" height="2" fill="#4F5663" />
      <rect x="7" y="14" width="3" height="1" fill="#3B404A" />
      {/* Diamond vein 1 (top-left) */}
      <rect x="2" y="2" width="4" height="3" fill="#0E7490" />
      <rect x="2" y="2" width="3" height="2" fill="#06B6D4" />
      <rect x="3" y="2" width="2" height="2" fill="#22D3EE" />
      <rect x="3" y="2" width="1" height="1" fill="#CFFAFE" />
      {/* Diamond vein 2 (top-right) */}
      <rect x="10" y="3" width="4" height="3" fill="#0E7490" />
      <rect x="11" y="3" width="3" height="2" fill="#22D3EE" />
      <rect x="11" y="4" width="2" height="1" fill="#67E8F9" />
      <rect x="12" y="3" width="1" height="1" fill="#ECFEFF" />
      {/* Diamond vein 3 (center) */}
      <rect x="6" y="7" width="3" height="2" fill="#06B6D4" />
      <rect x="7" y="7" width="1" height="1" fill="#A5F3FC" />
      {/* Diamond vein 4 (bottom-left) */}
      <rect x="2" y="10" width="4" height="4" fill="#0E7490" />
      <rect x="3" y="10" width="3" height="3" fill="#06B6D4" />
      <rect x="3" y="11" width="2" height="2" fill="#22D3EE" />
      <rect x="3" y="11" width="1" height="1" fill="#CFFAFE" />
      {/* Diamond vein 5 (bottom-right) */}
      <rect x="10" y="10" width="4" height="3" fill="#0E7490" />
      <rect x="10" y="10" width="3" height="2" fill="#22D3EE" />
      <rect x="11" y="11" width="2" height="1" fill="#67E8F9" />
      <rect x="11" y="10" width="1" height="1" fill="#ECFEFF" />
    </svg>
  );
}

/** 7. Crisp 16x16 pixel-art Minecraft Nether Portal (obsidian frame + purple swirl). */
function PixelNetherPortalIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Outer dark basalt edge */}
      <rect width="16" height="16" fill="#0E0916" />
      {/* Chunky obsidian frame */}
      <rect x="1" y="1" width="14" height="14" fill="#1D152E" />
      <rect x="1" y="1" width="14" height="1" fill="#32244D" />
      <rect x="1" y="1" width="1" height="14" fill="#2A1E42" />
      <rect x="2" y="2" width="1" height="1" fill="#4C3670" />
      <rect x="13" y="2" width="1" height="1" fill="#4C3670" />
      <rect x="2" y="13" width="1" height="1" fill="#4C3670" />
      <rect x="13" y="13" width="1" height="1" fill="#4C3670" />
      <rect x="6" y="1" width="2" height="1" fill="#4C3670" />
      <rect x="9" y="14" width="2" height="1" fill="#120C1F" />
      {/* Purple glowing vortex */}
      <rect x="3" y="3" width="10" height="10" fill="#581C87" />
      <rect x="4" y="3" width="8" height="10" fill="#7E22CE" />
      <rect x="5" y="4" width="6" height="8" fill="#9333EA" />
      {/* Swirling energy bands */}
      <rect x="4" y="4" width="2" height="3" fill="#A855F7" />
      <rect x="10" y="5" width="2" height="4" fill="#A855F7" />
      <rect x="6" y="5" width="4" height="6" fill="#C084FC" />
      <rect x="7" y="6" width="2" height="4" fill="#E9D5FF" />
      <rect x="5" y="9" width="2" height="2" fill="#D8B4FE" />
      <rect x="9" y="4" width="1" height="2" fill="#F5D0FE" />
      <rect x="6" y="7" width="1" height="1" fill="#FFFFFF" />
      <rect x="9" y="10" width="1" height="1" fill="#F5D0FE" />
      {/* Floating portal particles */}
      <rect x="0" y="4" width="1" height="1" fill="#C084FC" />
      <rect x="15" y="10" width="1" height="1" fill="#E879F9" />
    </svg>
  );
}

/** 8. Crisp 16x16 pixel-art Minecraft Oak Chest (oak planks, dark rim, iron clasp). */
function PixelOakChestIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Subtle dark ambient rim */}
      <rect width="16" height="16" fill="#1A120C" />
      {/* Outer dark wood/iron frame */}
      <rect x="1" y="1" width="14" height="14" fill="#3F230E" />
      {/* Lid planks */}
      <rect x="2" y="2" width="12" height="4" fill="#B87A35" />
      <rect x="2" y="2" width="12" height="1" fill="#CF944E" />
      <rect x="3" y="4" width="4" height="1" fill="#9E6525" />
      <rect x="10" y="3" width="3" height="1" fill="#9E6525" />
      {/* Horizontal lid seam */}
      <rect x="1" y="6" width="14" height="1" fill="#241307" />
      {/* Lower body planks */}
      <rect x="2" y="7" width="12" height="7" fill="#A66B2A" />
      <rect x="2" y="7" width="12" height="1" fill="#C2843D" />
      <rect x="2" y="10" width="12" height="1" fill="#8C561E" />
      <rect x="2" y="13" width="12" height="1" fill="#784716" />
      {/* Corner metal rivets */}
      <rect x="2" y="2" width="1" height="1" fill="#64748B" />
      <rect x="13" y="2" width="1" height="1" fill="#64748B" />
      <rect x="2" y="13" width="1" height="1" fill="#64748B" />
      <rect x="13" y="13" width="1" height="1" fill="#64748B" />
      {/* Classic silver-iron latch clasp */}
      <rect x="6" y="5" width="4" height="4" fill="#334155" />
      <rect x="7" y="5" width="2" height="3" fill="#CBD5E1" />
      <rect x="7" y="5" width="2" height="1" fill="#F8FAFC" />
      <rect x="7" y="7" width="2" height="1" fill="#94A3B8" />
    </svg>
  );
}

/** 9. Crisp 16x16 pixel-art Minecraft Lantern (hanging iron cage + warm amber glow). */
function PixelLanternIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Twilight sky + warm stepped radial halo */}
      <rect width="16" height="16" fill="#0E1526" />
      <rect x="2" y="4" width="12" height="10" fill="#1D2232" />
      <rect x="3" y="5" width="10" height="8" fill="#3B2B20" />
      {/* Hanging iron chain */}
      <rect x="7" y="0" width="2" height="1" fill="#64748B" />
      <rect x="7" y="1" width="1" height="2" fill="#94A3B8" />
      <rect x="8" y="1" width="1" height="2" fill="#475569" />
      {/* Lantern top cap */}
      <rect x="5" y="3" width="6" height="1" fill="#64748B" />
      <rect x="4" y="4" width="8" height="2" fill="#334155" />
      <rect x="5" y="4" width="6" height="1" fill="#475569" />
      {/* Glowing amber glass cage */}
      <rect x="4" y="6" width="8" height="7" fill="#334155" />
      <rect x="5" y="6" width="6" height="7" fill="#EA580C" />
      <rect x="5" y="7" width="6" height="5" fill="#F59E0B" />
      <rect x="6" y="7" width="4" height="5" fill="#FDE047" />
      <rect x="7" y="8" width="2" height="3" fill="#FEF9C3" />
      {/* Subtle iron side highlights */}
      <rect x="4" y="6" width="1" height="7" fill="#475569" />
      <rect x="11" y="6" width="1" height="7" fill="#1E293B" />
      {/* Lantern base */}
      <rect x="4" y="13" width="8" height="2" fill="#334155" />
      <rect x="5" y="13" width="6" height="1" fill="#64748B" />
      <rect x="4" y="14" width="8" height="1" fill="#1E293B" />
      {/* Floating warm fireflies */}
      <rect x="1" y="7" width="1" height="1" fill="#FDE68A" />
      <rect x="14" y="9" width="1" height="1" fill="#FB923C" />
    </svg>
  );
}

/** 10. Crisp 16x16 pixel-art Minecraft Bookshelf (oak shelves + colorful book spines). */
function PixelBookshelfIcon({ size }: { size: number }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Dark interior behind books */}
      <rect width="16" height="16" fill="#23150B" />
      {/* Top, middle, bottom oak shelves */}
      <rect x="0" y="0" width="16" height="2" fill="#9E6C3B" />
      <rect x="0" y="0" width="16" height="1" fill="#BA8650" />
      <rect x="0" y="7" width="16" height="2" fill="#9E6C3B" />
      <rect x="0" y="7" width="16" height="1" fill="#B5804B" />
      <rect x="0" y="14" width="16" height="2" fill="#8C5B2D" />
      <rect x="0" y="14" width="16" height="1" fill="#A87442" />
      {/* Side wood trim */}
      <rect x="0" y="0" width="1" height="16" fill="#6E441E" />
      <rect x="15" y="0" width="1" height="16" fill="#6E441E" />
      {/* Upper shelf books */}
      <rect x="1" y="2" width="2" height="5" fill="#DC2626" />
      <rect x="1" y="3" width="2" height="1" fill="#FBBF24" />
      <rect x="4" y="3" width="2" height="4" fill="#2563EB" />
      <rect x="4" y="3" width="1" height="4" fill="#3B82F6" />
      <rect x="7" y="2" width="2" height="5" fill="#16A34A" />
      <rect x="7" y="4" width="2" height="1" fill="#FEF3C7" />
      <rect x="10" y="3" width="2" height="4" fill="#D97706" />
      <rect x="10" y="3" width="1" height="4" fill="#F59E0B" />
      <rect x="13" y="2" width="2" height="5" fill="#9333EA" />
      <rect x="13" y="5" width="2" height="1" fill="#E9D5FF" />
      {/* Lower shelf books */}
      <rect x="1" y="9" width="2" height="5" fill="#0D9488" />
      <rect x="1" y="11" width="2" height="1" fill="#99F6E4" />
      <rect x="4" y="10" width="2" height="4" fill="#E2E8F0" />
      <rect x="4" y="11" width="2" height="1" fill="#EF4444" />
      <rect x="7" y="9" width="2" height="5" fill="#B91C1C" />
      <rect x="7" y="9" width="1" height="5" fill="#EF4444" />
      <rect x="10" y="10" width="2" height="4" fill="#1D4ED8" />
      <rect x="10" y="12" width="2" height="1" fill="#FDE047" />
      <rect x="13" y="9" width="2" height="5" fill="#15803D" />
      <rect x="13" y="9" width="1" height="5" fill="#22C55E" />
    </svg>
  );
}

interface PixelIconSpec {
  id: string;
  tileBg: string;
  tileBorder: string;
  render: (size: number) => ReactNode;
}

const PIXEL_ICONS: PixelIconSpec[] = [
  {
    id: "grass_block",
    tileBg: "bg-gradient-to-br from-emerald-900/75 to-emerald-950/95",
    tileBorder: "border-emerald-400/35",
    render: (size) => <PixelGrassBlockIcon size={size} />,
  },
  {
    id: "campfire",
    tileBg: "bg-gradient-to-br from-[#231934]/90 via-[#1a1c30]/90 to-[#2b1a14]/95",
    tileBorder: "border-amber-400/35",
    render: (size) => <PixelCampfireSceneIcon size={size} />,
  },
  {
    id: "anvil",
    tileBg: "bg-gradient-to-br from-slate-800/85 to-sky-950/95",
    tileBorder: "border-sky-400/35",
    render: (size) => <PixelSteelAnvilIcon size={size} />,
  },
  {
    id: "crafting_table",
    tileBg: "bg-gradient-to-br from-amber-950/85 to-stone-900/95",
    tileBorder: "border-amber-400/35",
    render: (size) => <PixelCraftingTableIcon size={size} />,
  },
  {
    id: "enchanting_table",
    tileBg: "bg-gradient-to-br from-[#211138]/90 to-[#0f0a1e]/95",
    tileBorder: "border-fuchsia-400/35",
    render: (size) => <PixelEnchantingTableIcon size={size} />,
  },
  {
    id: "diamond_ore",
    tileBg: "bg-gradient-to-br from-slate-800/90 to-cyan-950/95",
    tileBorder: "border-cyan-400/35",
    render: (size) => <PixelDiamondOreIcon size={size} />,
  },
  {
    id: "nether_portal",
    tileBg: "bg-gradient-to-br from-purple-950/90 to-[#12091c]/95",
    tileBorder: "border-purple-400/40",
    render: (size) => <PixelNetherPortalIcon size={size} />,
  },
  {
    id: "oak_chest",
    tileBg: "bg-gradient-to-br from-amber-950/90 to-stone-950/95",
    tileBorder: "border-orange-400/35",
    render: (size) => <PixelOakChestIcon size={size} />,
  },
  {
    id: "lantern",
    tileBg: "bg-gradient-to-br from-slate-900/90 to-amber-950/90",
    tileBorder: "border-yellow-400/35",
    render: (size) => <PixelLanternIcon size={size} />,
  },
  {
    id: "bookshelf",
    tileBg: "bg-gradient-to-br from-stone-900/90 to-amber-950/95",
    tileBorder: "border-rose-400/35",
    render: (size) => <PixelBookshelfIcon size={size} />,
  },
];

/** Deterministic 32-bit FNV-1a hash mapping an instance ID to one of the 10 pixel-art icons. */
export function hashInstanceIconIndex(seed: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < seed.length; i++) {
    hash ^= seed.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0) % PIXEL_ICONS.length;
}

export function InstanceTile({
  instance,
  instanceId,
  instanceName,
  size = 48,
  iconRev,
  className = "",
}: InstanceTileProps) {
  const resolvedId = instanceId ?? instance.config.id;
  const resolvedName = instanceName ?? instance.config.name;

  if (instance.has_icon) {
    return (
      <div
        className={`rounded-xl overflow-hidden border border-white/18 bg-slate-900/70 shadow-md shrink-0 ${className}`}
        style={{ width: size, height: size }}
      >
        <img
          src={kosterUrl(`instance-icon/${resolvedId}`, iconRev)}
          alt={resolvedName}
          className="w-full h-full object-cover"
        />
      </div>
    );
  }

  const iconSpec = PIXEL_ICONS[hashInstanceIconIndex(resolvedId || resolvedName)];

  return (
    <div
      className={`rounded-xl overflow-hidden border shadow-md flex items-center justify-center shrink-0 ${iconSpec.tileBg} ${iconSpec.tileBorder} ${className}`}
      style={{ width: size, height: size }}
    >
      {iconSpec.render(size)}
    </div>
  );
}
