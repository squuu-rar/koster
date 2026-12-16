import { useEffect, useMemo, useRef, useState } from "react";
import { kosterUrl } from "../api";
import type { BackgroundConfig, InstanceSummary, TopTab } from "../types";

interface LiveBackgroundProps {
  background: BackgroundConfig;
  activeTab: TopTab;
  selectedInstance: InstanceSummary | null;
  bgRev: number;
  isGameRunning: boolean;
}

interface EmberSpec {
  left: string;
  bottom: string;
  size: number;
  duration: string;
  delay: string;
  drift: string;
  color: string;
}

const EMBERS: EmberSpec[] = [
  { left: "58%", bottom: "22%", size: 3, duration: "6.4s", delay: "0s", drift: "-18px", color: "#fb923c" },
  { left: "60%", bottom: "20%", size: 2.5, duration: "7.8s", delay: "-1.5s", drift: "16px", color: "#fde047" },
  { left: "61.5%", bottom: "24%", size: 4, duration: "5.8s", delay: "-3.1s", drift: "-24px", color: "#f97316" },
  { left: "63%", bottom: "19%", size: 2, duration: "8.2s", delay: "-0.8s", drift: "14px", color: "#fbbf24" },
  { left: "64.5%", bottom: "23%", size: 3.5, duration: "6.9s", delay: "-4.2s", drift: "-14px", color: "#fb923c" },
  { left: "59%", bottom: "25%", size: 2, duration: "7.2s", delay: "-2.4s", drift: "22px", color: "#fde68a" },
  { left: "62%", bottom: "21%", size: 3, duration: "6.1s", delay: "-5.0s", drift: "-20px", color: "#ea580c" },
  { left: "66%", bottom: "20%", size: 2.5, duration: "8.6s", delay: "-1.1s", drift: "-28px", color: "#f59e0b" },
  { left: "60.5%", bottom: "22%", size: 3, duration: "5.5s", delay: "-2.9s", drift: "12px", color: "#fde047" },
  { left: "63.5%", bottom: "26%", size: 2, duration: "7.5s", delay: "-3.8s", drift: "-18px", color: "#fb923c" },
  { left: "57%", bottom: "19%", size: 2.5, duration: "9.0s", delay: "-6.2s", drift: "18px", color: "#f97316" },
  { left: "65%", bottom: "22%", size: 3, duration: "6.7s", delay: "-0.4s", drift: "-22px", color: "#fbbf24" },
  { left: "61%", bottom: "18%", size: 2, duration: "8.0s", delay: "-4.7s", drift: "16px", color: "#fef08a" },
  { left: "62.5%", bottom: "27%", size: 3.5, duration: "6.2s", delay: "-1.9s", drift: "-12px", color: "#fb923c" },
  { left: "64%", bottom: "21%", size: 2, duration: "7.4s", delay: "-5.5s", drift: "20px", color: "#f59e0b" },
  { left: "59.5%", bottom: "23%", size: 3, duration: "6.8s", delay: "-3.4s", drift: "-16px", color: "#fde047" },
];

export function LiveBackground({
  background,
  activeTab,
  selectedInstance,
  bgRev,
  isGameRunning,
}: LiveBackgroundProps) {
  const [tabHidden, setTabHidden] = useState(false);

  useEffect(() => {
    const onVis = () => setTabHidden(document.hidden);
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, []);

  // Priority: 1. Active instance personal bg (on Instances tab) -> 2. Global custom -> 3. dark-minimal -> 4. campfire-night
  const targetImageUrl: string | null = useMemo(() => {
    if (activeTab === "instances" && selectedInstance?.has_background) {
      return kosterUrl(`instance-bg/${selectedInstance.config.id}`, bgRev);
    }
    if (background.preset === "custom" && background.custom_file) {
      return kosterUrl("global-bg", bgRev);
    }
    if (background.preset === "dark-minimal") {
      return null;
    }
    return "/backgrounds/campfire-night.jpg";
  }, [activeTab, selectedInstance, background.preset, background.custom_file, bgRev]);

  // Smooth 500ms crossfade between two image layers (ref avoids cleanup race on curr update)
  const activeUrlRef = useRef<string | null>(targetImageUrl);
  const [layers, setLayers] = useState<{
    prev: string | null;
    curr: string | null;
    fadingIn: boolean;
  }>({
    prev: null,
    curr: targetImageUrl,
    fadingIn: true,
  });

  useEffect(() => {
    const previous = activeUrlRef.current;
    if (targetImageUrl === previous) return;
    activeUrlRef.current = targetImageUrl;

    setLayers({ prev: previous, curr: targetImageUrl, fadingIn: false });

    let raf2 = 0;
    const raf1 = requestAnimationFrame(() => {
      raf2 = requestAnimationFrame(() => {
        setLayers((s) => (s.curr === targetImageUrl ? { ...s, fadingIn: true } : s));
      });
    });

    const timer = window.setTimeout(() => {
      setLayers((s) =>
        s.curr === targetImageUrl ? { ...s, prev: null, fadingIn: true } : s
      );
    }, 560);

    return () => {
      cancelAnimationFrame(raf1);
      cancelAnimationFrame(raf2);
      window.clearTimeout(timer);
    };
  }, [targetImageUrl]);

  const isHeavyUtilityTab =
    activeTab === "catalog" || activeTab === "console" || activeTab === "friends";
  const isSettingsTab = activeTab === "settings";
  const isCampfireScene = targetImageUrl === "/backgrounds/campfire-night.jpg";
  const effectiveBlur = Math.min(24, background.blur_px + (isHeavyUtilityTab ? 10 : 0));
  const dimOpacity = Math.max(0, Math.min(0.88, background.dim_percent / 100));
  const pauseEmbers = isGameRunning || tabHidden;
  const showEmbers =
    background.show_embers && isCampfireScene && (activeTab === "instances" || isSettingsTab);

  return (
    <div className="fixed inset-0 z-0 overflow-hidden pointer-events-none select-none bg-gradient-to-br from-[#0b0f17] via-[#0f1624] to-[#121826]">
      {/* Subtle atmospheric dark-minimal glow (visible only when dark-minimal preset is active) */}
      <div
        className="absolute inset-0 transition-opacity duration-500"
        style={{
          opacity: layers.curr ? 0 : 1,
          background:
            "radial-gradient(circle at 75% 75%, rgba(99, 102, 241, 0.10), transparent 48%), radial-gradient(circle at 22% 20%, rgba(56, 189, 248, 0.08), transparent 52%)",
        }}
      />

      {/* Previous image layer fading out during crossfade */}
      {layers.prev && (
        <img
          key={`prev:${layers.prev}`}
          src={layers.prev}
          alt=""
          decoding="sync"
          className={`absolute inset-0 w-full h-full object-cover object-center transition-opacity duration-500 ${
            effectiveBlur > 0 ? "scale-[1.04]" : ""
          }`}
          style={{
            filter: effectiveBlur > 0 ? `blur(${effectiveBlur}px)` : undefined,
            opacity: layers.fadingIn ? 0 : 1,
          }}
        />
      )}

      {/* Active image layer fading in */}
      {layers.curr && (
        <img
          key={`curr:${layers.curr}`}
          src={layers.curr}
          alt=""
          decoding="sync"
          className={`absolute inset-0 w-full h-full object-cover object-center transition-opacity duration-500 ${
            effectiveBlur > 0 ? "scale-[1.04]" : ""
          }`}
          style={{
            filter: effectiveBlur > 0 ? `blur(${effectiveBlur}px)` : undefined,
            opacity: layers.fadingIn ? 1 : 0,
          }}
        />
      )}

      {/* User-configured dim veil */}
      <div
        className="absolute inset-0 transition-all duration-300"
        style={{
          backgroundColor: `rgba(6, 9, 15, ${dimOpacity})`,
        }}
      />

      {/* Edge-only vignette on Instances, light scrim on Settings so live bg changes stay clear, frosted scrim on Catalog/Console */}
      <div
        className="absolute inset-0 transition-opacity duration-300"
        style={{
          background: isHeavyUtilityTab
            ? "rgba(8, 12, 20, 0.68)"
            : isSettingsTab
            ? "rgba(8, 12, 20, 0.22)"
            : "linear-gradient(180deg, rgba(6,9,15,0.34) 0%, rgba(6,9,15,0.0) 24%, rgba(6,9,15,0.0) 76%, rgba(6,9,15,0.42) 100%)",
        }}
      />

      {/* Rising CSS campfire ember particles (auto-paused when game runs or hidden) */}
      {showEmbers && (
        <div className={`absolute inset-0 overflow-hidden ${pauseEmbers ? "embers-paused" : ""}`}>
          {EMBERS.map((e, idx) => (
            <span
              key={idx}
              className="campfire-ember"
              style={
                {
                  left: e.left,
                  bottom: e.bottom,
                  width: `${e.size}px`,
                  height: `${e.size}px`,
                  backgroundColor: e.color,
                  boxShadow: `0 0 ${e.size * 3}px ${e.color}`,
                  animationDuration: e.duration,
                  animationDelay: e.delay,
                  "--ember-drift": e.drift,
                } as React.CSSProperties
              }
            />
          ))}
        </div>
      )}
    </div>
  );
}
