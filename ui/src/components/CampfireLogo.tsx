import { useEffect, useState } from "react";

interface CampfireLogoProps {
  size?: number;
  className?: string;
}

/** Authentic 16x16 pixel-art Minecraft campfire SVG (`shape-rendering="crispEdges"`). */
export function CampfireLogo({ size = 32, className = "" }: CampfireLogoProps) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      className={className}
      aria-hidden="true"
    >
      {/* Floating pixel sparks */}
      <rect x="6" y="0" width="1" height="1" fill="#FB923C" />
      <rect x="10" y="1" width="1" height="1" fill="#FDE047" />
      <rect x="3" y="3" width="1" height="1" fill="#FB923C" />
      {/* Outer flame */}
      <rect x="8" y="2" width="1" height="1" fill="#EA580C" />
      <rect x="7" y="3" width="3" height="1" fill="#EA580C" />
      <rect x="6" y="4" width="5" height="1" fill="#EA580C" />
      <rect x="5" y="5" width="6" height="1" fill="#EA580C" />
      <rect x="4" y="6" width="8" height="4" fill="#EA580C" />
      <rect x="5" y="10" width="6" height="1" fill="#EA580C" />
      {/* Middle amber */}
      <rect x="8" y="4" width="1" height="1" fill="#F59E0B" />
      <rect x="7" y="5" width="3" height="1" fill="#F59E0B" />
      <rect x="6" y="6" width="5" height="1" fill="#F59E0B" />
      <rect x="5" y="7" width="6" height="3" fill="#F59E0B" />
      <rect x="6" y="10" width="4" height="1" fill="#F59E0B" />
      {/* Inner yellow */}
      <rect x="8" y="6" width="1" height="1" fill="#FDE047" />
      <rect x="7" y="7" width="3" height="1" fill="#FDE047" />
      <rect x="6" y="8" width="4" height="2" fill="#FDE047" />
      <rect x="7" y="10" width="2" height="1" fill="#FDE047" />
      {/* White-hot core */}
      <rect x="7" y="8" width="2" height="2" fill="#FEF9C3" />
      {/* Glowing ember bed */}
      <rect x="4" y="11" width="8" height="2" fill="#7F1D1D" />
      <rect x="5" y="11" width="6" height="1" fill="#DC2626" />
      <rect x="6" y="12" width="4" height="1" fill="#DC2626" />
      <rect x="7" y="11" width="2" height="2" fill="#EA580C" />
      <rect x="6" y="11" width="1" height="1" fill="#F59E0B" />
      {/* Upper crossed oak logs */}
      <rect x="1" y="11" width="3" height="2" fill="#4A2C14" />
      <rect x="1" y="11" width="2" height="1" fill="#C69C6D" />
      <rect x="1" y="12" width="2" height="1" fill="#A67B51" />
      <rect x="3" y="11" width="2" height="1" fill="#8B5A2B" />
      <rect x="3" y="12" width="2" height="1" fill="#6B3F1E" />
      <rect x="12" y="11" width="3" height="2" fill="#4A2C14" />
      <rect x="13" y="11" width="2" height="1" fill="#C69C6D" />
      <rect x="13" y="12" width="2" height="1" fill="#A67B51" />
      <rect x="11" y="11" width="2" height="1" fill="#8B5A2B" />
      <rect x="11" y="12" width="2" height="1" fill="#6B3F1E" />
      {/* Front oak log */}
      <rect x="1" y="13" width="14" height="3" fill="#4A2C14" />
      <rect x="2" y="13" width="12" height="1" fill="#6B3F1E" />
      <rect x="4" y="13" width="3" height="1" fill="#8B5A2B" />
      <rect x="9" y="13" width="3" height="1" fill="#8B5A2B" />
      <rect x="7" y="13" width="2" height="1" fill="#DC2626" />
      <rect x="2" y="14" width="12" height="1" fill="#6B3F1E" />
      <rect x="3" y="14" width="2" height="1" fill="#8B5A2B" />
      <rect x="7" y="14" width="3" height="1" fill="#8B5A2B" />
      <rect x="11" y="14" width="2" height="1" fill="#4A2C14" />
      <rect x="3" y="15" width="4" height="1" fill="#6B3F1E" />
      <rect x="9" y="15" width="4" height="1" fill="#6B3F1E" />
      <rect x="1" y="14" width="1" height="1" fill="#C69C6D" />
      <rect x="2" y="14" width="1" height="1" fill="#A67B51" />
      <rect x="14" y="14" width="1" height="1" fill="#C69C6D" />
      <rect x="13" y="14" width="1" height="1" fill="#A67B51" />
    </svg>
  );
}

interface SkinHeadAvatarProps {
  skinUrl?: string | null;
  size?: number;
}

/**
 * Renders a crisp square Minecraft head (8x8 base + 8x8 hat layer from skin sheet)
 * with graceful fallback to a crisp pixel-art Steve head.
 */
export function SkinHeadAvatar({ skinUrl, size = 26 }: SkinHeadAvatarProps) {
  const [headDataUrl, setHeadDataUrl] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    if (!skinUrl) {
      setHeadDataUrl(null);
      return;
    }

    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      if (cancelled) return;
      try {
        const canvas = document.createElement("canvas");
        canvas.width = 64;
        canvas.height = 64;
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        ctx.imageSmoothingEnabled = false;
        const u = Math.max(1, img.width / 64);
        // Face (8,8 -> 8x8 scaled by skin unit)
        ctx.drawImage(img, 8 * u, 8 * u, 8 * u, 8 * u, 4, 4, 56, 56);
        // Hat overlay (40,8 -> 8x8 scaled by skin unit)
        ctx.drawImage(img, 40 * u, 8 * u, 8 * u, 8 * u, 0, 0, 64, 64);
        setHeadDataUrl(canvas.toDataURL("image/png"));
      } catch {
        setHeadDataUrl(null);
      }
    };
    img.onerror = () => {
      if (!cancelled) setHeadDataUrl(null);
    };
    img.src = skinUrl;

    return () => {
      cancelled = true;
    };
  }, [skinUrl]);

  if (headDataUrl) {
    return (
      <img
        src={headDataUrl}
        alt="Скин"
        width={size}
        height={size}
        className="rounded-md border border-white/15 object-cover shrink-0"
        style={{ imageRendering: "pixelated", width: size, height: size }}
      />
    );
  }

  // Crisp pixel-art Steve head SVG fallback
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 8 8"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      className="rounded-md border border-white/15 shrink-0"
      aria-hidden="true"
    >
      <rect width="8" height="8" fill="#B68B6B" />
      {/* Hair */}
      <rect x="0" y="0" width="8" height="2" fill="#3B2516" />
      <rect x="0" y="2" width="1" height="1" fill="#3B2516" />
      <rect x="7" y="2" width="1" height="1" fill="#3B2516" />
      {/* Eyes */}
      <rect x="1" y="4" width="1" height="1" fill="#FFFFFF" />
      <rect x="2" y="4" width="1" height="1" fill="#493982" />
      <rect x="5" y="4" width="1" height="1" fill="#493982" />
      <rect x="6" y="4" width="1" height="1" fill="#FFFFFF" />
      {/* Nose */}
      <rect x="3" y="5" width="2" height="1" fill="#8C5F42" />
      {/* Beard/mouth */}
      <rect x="2" y="6" width="1" height="2" fill="#4B2F1D" />
      <rect x="5" y="6" width="1" height="2" fill="#4B2F1D" />
      <rect x="3" y="7" width="2" height="1" fill="#4B2F1D" />
      <rect x="3" y="6" width="2" height="1" fill="#9E6E52" />
    </svg>
  );
}
