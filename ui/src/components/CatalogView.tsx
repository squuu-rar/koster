import { useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  AlertTriangle,
  Archive,
  ArrowLeft,
  Check,
  ChevronLeft,
  ChevronRight,
  Compass,
  Download,
  ExternalLink,
  FolderOpen,
  Globe,
  Layers,
  Maximize2,
  Package,
  Search,
  Sparkles,
  Star,
  X,
} from "lucide-react";
import { api, kosterUrl, openExternalUrl } from "../api";
import type {
  ActiveModInstall,
  ActiveModpackInstall,
  AppConfig,
  CatalogCategory,
  CatalogSort,
  ContentKind,
  InstalledModEntry,
  InstanceSummary,
  ModConflict,
  ModLoader,
  ModSearchHit,
  ModSource,
  ProjectDetails,
  ProjectVersionItem,
  SideSupport,
  VersionChannel,
} from "../types";
import { formatBytes, formatDownloads, loaderLabel } from "../types";

interface CatalogViewProps {
  instances: InstanceSummary[];
  selectedInstance: InstanceSummary | null;
  onSelectInstance: (id: string) => void;
  config: AppConfig;
  hasCurseForgeKey: boolean;
  mcReleases: string[];
  initialKind: ContentKind;
  imageCache: Record<string, string>;
  onRegisterImages: (urls: string[], gallery?: boolean) => void;
  activeModInstalls: Record<string, ActiveModInstall>;
  activeModpackInstall: ActiveModpackInstall | null;
  onStartModInstall: (instanceId: string, hit: ModSearchHit) => Promise<void>;
  onStartSpecificVersionInstall: (input: {
    instance_id: string;
    version: ProjectVersionItem;
    title: string;
    slug: string;
    icon_url: string | null;
    website_url: string;
    kind: ContentKind;
  }) => Promise<void>;
  onCancelModInstall: (key: string) => void;
  onStartModpackInstall: (input: {
    source: ModSource;
    project_id: string;
    specific_version_id: string | null;
    title: string;
    icon_url: string | null;
    website_url: string;
    mc_version_filter: string;
    loader_filter: ModLoader;
  }) => Promise<void>;
  onCancelModpackInstall: () => void;
  restrictedBanner: { modName: string; websiteUrl: string } | null;
  onDismissRestricted: () => void;
  onToggleAutoTranslate: () => Promise<void>;
  onSwitchToFabric: (id: string) => Promise<void>;
  onOpenSettings: () => void;
  onOpenInstanceContent: () => void;
  onOpenImportModpack: () => void;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
  contentRefreshTick: number;
}

const CONTENT_TABS: { id: ContentKind; label: string }[] = [
  { id: "mods", label: "Моды" },
  { id: "modpacks", label: "Модпаки" },
  { id: "resource_packs", label: "Ресурспаки" },
  { id: "shaders", label: "Шейдеры" },
];

const SORT_OPTIONS: { id: CatalogSort; label: string }[] = [
  { id: "downloads", label: "По популярности" },
  { id: "relevance", label: "По релевантности" },
  { id: "updated", label: "Обновлённые" },
  { id: "newest", label: "Новые" },
];

const CATEGORY_OPTIONS: { id: CatalogCategory; label: string }[] = [
  { id: "all", label: "Все" },
  { id: "optimization", label: "Оптимизация" },
  { id: "technology", label: "Технологии" },
  { id: "magic", label: "Магия" },
  { id: "adventure", label: "Приключения" },
  { id: "decoration", label: "Декор" },
  { id: "storage", label: "Хранение" },
  { id: "utility", label: "Утилиты" },
  { id: "worldgen", label: "Генерация" },
  { id: "equipment", label: "Снаряжение" },
  { id: "mobs", label: "Мобы" },
];

function projectKey(source: ModSource, id: string): string {
  const s = source === "modrinth" ? "Modrinth" : source === "curse_forge" ? "CurseForge" : "Local";
  return `${s}:${id}`;
}

function sideSupportLabel(s: SideSupport): string {
  switch (s) {
    case "required":
      return "Обязателен";
    case "optional":
      return "Опционально";
    case "unsupported":
      return "Не поддерживается";
    default:
      return "Не указано";
  }
}

export function CatalogView({
  instances,
  selectedInstance,
  onSelectInstance,
  config,
  hasCurseForgeKey,
  mcReleases,
  initialKind,
  imageCache,
  onRegisterImages,
  activeModInstalls,
  activeModpackInstall,
  onStartModInstall,
  onStartSpecificVersionInstall,
  onCancelModInstall,
  onStartModpackInstall,
  onCancelModpackInstall,
  restrictedBanner,
  onDismissRestricted,
  onToggleAutoTranslate,
  onSwitchToFabric,
  onOpenSettings,
  onOpenInstanceContent,
  onOpenImportModpack,
  onToast,
  contentRefreshTick,
}: CatalogViewProps) {
  const [kind, setKind] = useState<ContentKind>(
    instances.length === 0 ? "modpacks" : initialKind
  );
  const [source, setSource] = useState<"all" | "modrinth" | "curseforge">("all");
  const [sort, setSort] = useState<CatalogSort>("downloads");
  const [category, setCategory] = useState<CatalogCategory>("all");
  const [query, setQuery] = useState("");
  const [submittedQuery, setSubmittedQuery] = useState("");
  const [modpackMc, setModpackMc] = useState("");
  const [modpackLoader, setModpackLoader] = useState<"any" | "fabric" | "neo_forge" | "forge">(
    "any"
  );

  const [hits, setHits] = useState<ModSearchHit[]>([]);
  const [totalHits, setTotalHits] = useState(0);
  const [offset, setOffset] = useState(0);
  const [loading, setLoading] = useState(false);
  const [translatedSummaries, setTranslatedSummaries] = useState<Record<string, string>>({});
  const [installedEntries, setInstalledEntries] = useState<InstalledModEntry[]>([]);
  const indexedSessionsRef = useRef<Set<string>>(new Set());

  // Active Project Details page
  const [activeProject, setActiveProject] = useState<{
    source: ModSource;
    kind: ContentKind;
    id: string;
    slug: string;
    title: string;
    author: string;
    iconUrl: string | null;
    websiteUrl: string;
  } | null>(null);
  const [projDetails, setProjDetails] = useState<ProjectDetails | null>(null);
  const [projDetailsLoading, setProjDetailsLoading] = useState(false);
  const [projVersions, setProjVersions] = useState<ProjectVersionItem[]>([]);
  const [projVersionsLoading, setProjVersionsLoading] = useState(false);
  const [projConflicts, setProjConflicts] = useState<ModConflict[]>([]);
  const [projSubTab, setProjSubTab] = useState<"description" | "versions" | "gallery">(
    "description"
  );
  const [projAllMc, setProjAllMc] = useState(false);
  const [projChannel, setProjChannel] = useState<"all" | VersionChannel>("all");
  const [projBodyRu, setProjBodyRu] = useState<string | null>(null);
  const [projShowRu, setProjShowRu] = useState(config.auto_translate_ru);
  const [projTranslating, setProjTranslating] = useState(false);
  const [changelogs, setChangelogs] = useState<Record<string, string>>({});
  const [loadingChangelog, setLoadingChangelog] = useState<string | null>(null);
  const [galleryIdx, setGalleryIdx] = useState(0);
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);

  useEffect(() => {
    setKind(instances.length === 0 ? "modpacks" : initialKind);
    setActiveProject(null);
  }, [initialKind, instances.length]);

  const isModpacks = kind === "modpacks";
  const needsLoaderBlock =
    kind === "mods" && selectedInstance?.config.loader.type === "vanilla";

  const modpackLoaderObj: ModLoader = useMemo(() => {
    if (modpackLoader === "any") return { type: "vanilla" };
    return { type: modpackLoader, version: "" };
  }, [modpackLoader]);

  // Keep installed content list synced for "Установлен" badges and lazily SHA-1 index untracked files
  useEffect(() => {
    if (isModpacks || !selectedInstance) {
      setInstalledEntries([]);
      return;
    }
    const instId = selectedInstance.config.id;
    const sessionKey = `${instId}:${kind}`;
    let cancelled = false;
    api
      .listInstanceContent(instId, kind)
      .then((res) => {
        if (cancelled) return;
        setInstalledEntries(res.entries);

        const hasUntracked = res.entries.some((e) => e.meta === null);
        if (hasUntracked && !indexedSessionsRef.current.has(sessionKey)) {
          indexedSessionsRef.current.add(sessionKey);
          api
            .indexUntrackedContent(instId, kind)
            .then((indexedCount) => {
              if (cancelled || indexedCount <= 0) return;
              return api.listInstanceContent(instId, kind).then((fresh) => {
                if (!cancelled) setInstalledEntries(fresh.entries);
              });
            })
            .catch(() => {
              // Non-fatal: fallback filename matching still works offline
            });
        }
      })
      .catch(() => {
        if (!cancelled) setInstalledEntries([]);
      });
    return () => {
      cancelled = true;
    };
  }, [isModpacks, selectedInstance, kind, contentRefreshTick]);

  // Search catalog
  const runSearch = async (append: boolean, nextOffset: number) => {
    if (!isModpacks && (!selectedInstance || needsLoaderBlock)) {
      setHits([]);
      setTotalHits(0);
      return;
    }
    const mcVer = isModpacks ? modpackMc : selectedInstance?.config.mc_version ?? "";
    const loader = isModpacks
      ? modpackLoaderObj
      : selectedInstance?.config.loader ?? { type: "vanilla" };

    setLoading(true);
    try {
      const page = await api.searchCatalog({
        query: submittedQuery,
        mc_version: mcVer,
        loader,
        kind,
        source,
        sort,
        category: kind === "mods" ? category : "all",
        limit: 20,
        offset: nextOffset,
      });

      const newHits = page.hits;
      setHits((prev) => {
        if (!append) return newHits;
        const seen = new Set(prev.map((h) => `${h.source}:${h.id}`));
        return [...prev, ...newHits.filter((h) => !seen.has(`${h.source}:${h.id}`))];
      });
      setTotalHits(page.total_hits);
      setOffset(nextOffset + 20);

      const iconUrls = newHits.map((h) => h.icon_url).filter((u): u is string => Boolean(u));
      if (iconUrls.length > 0) onRegisterImages(iconUrls, false);

      if (config.auto_translate_ru && newHits.length > 0) {
        const items = newHits
          .filter((h) => h.description.trim().length > 0)
          .map((h) => ({ key: projectKey(h.source, h.id), text: h.description }));
        if (items.length > 0) {
          api
            .translateSummaries(items)
            .then((map) => setTranslatedSummaries((prev) => ({ ...prev, ...map })))
            .catch(() => {});
        }
      }
    } catch (err) {
      onToast("error", `Ошибка поиска каталога: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (activeProject) return;
    void runSearch(false, 0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    kind,
    source,
    sort,
    category,
    submittedQuery,
    modpackMc,
    modpackLoader,
    selectedInstance?.config.id,
    selectedInstance?.config.mc_version,
    selectedInstance?.config.loader.type,
  ]);

  // Translate summaries if user toggles RU on
  useEffect(() => {
    if (!config.auto_translate_ru || hits.length === 0) return;
    const missing = hits
      .filter((h) => h.description.trim() && !translatedSummaries[projectKey(h.source, h.id)])
      .map((h) => ({ key: projectKey(h.source, h.id), text: h.description }));
    if (missing.length === 0) return;
    api
      .translateSummaries(missing)
      .then((map) => setTranslatedSummaries((prev) => ({ ...prev, ...map })))
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config.auto_translate_ru]);

  // Open Project Details
  const openProject = (proj: {
    source: ModSource;
    kind: ContentKind;
    id: string;
    slug: string;
    title: string;
    author: string;
    iconUrl: string | null;
    websiteUrl: string;
  }) => {
    setActiveProject(proj);
    setProjDetails(null);
    setProjVersions([]);
    setProjConflicts([]);
    setProjSubTab("description");
    setProjAllMc(proj.kind === "modpacks" && !modpackMc);
    setProjChannel("all");
    setProjBodyRu(null);
    setProjShowRu(config.auto_translate_ru);
    setChangelogs({});
    setGalleryIdx(0);
    setLightboxUrl(null);
    if (proj.iconUrl) onRegisterImages([proj.iconUrl], false);
  };

  useEffect(() => {
    if (!activeProject) return;
    let cancelled = false;
    setProjDetailsLoading(true);
    api
      .fetchProjectDetails(
        activeProject.source,
        activeProject.id,
        activeProject.author || null,
        activeProject.kind
      )
      .then((det) => {
        if (cancelled) return;
        setProjDetails(det);
        const urls: string[] = [];
        if (det.icon_url) urls.push(det.icon_url);
        if (urls.length > 0) onRegisterImages(urls, false);
        const galUrls = det.gallery
          .slice(0, 4)
          .map((g) => (det.source === "curse_forge" ? g.raw_url ?? g.url : g.url));
        if (galUrls.length > 0) onRegisterImages(galUrls, true);

        const bodyMd = det.body_markdown.trim() || det.summary;
        if (config.auto_translate_ru && bodyMd) {
          setProjTranslating(true);
          api
            .translateMarkdown(bodyMd)
            .then((ru) => {
              if (!cancelled) setProjBodyRu(ru);
            })
            .catch(() => {})
            .finally(() => {
              if (!cancelled) setProjTranslating(false);
            });
        }
      })
      .catch((err) => {
        if (!cancelled) onToast("error", `Не удалось загрузить проект: ${String(err)}`);
      })
      .finally(() => {
        if (!cancelled) setProjDetailsLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeProject?.source, activeProject?.id]);

  // Fetch Project Versions
  useEffect(() => {
    if (!activeProject) return;
    let cancelled = false;
    const isMp = activeProject.kind === "modpacks";
    const mcVer = isMp ? modpackMc : selectedInstance?.config.mc_version ?? "";
    const loader = isMp
      ? modpackLoaderObj
      : selectedInstance?.config.loader ?? { type: "vanilla" };

    setProjVersionsLoading(true);
    api
      .fetchProjectVersions(
        activeProject.source,
        activeProject.id,
        mcVer,
        loader,
        activeProject.kind,
        projAllMc
      )
      .then((vers) => {
        if (cancelled) return;
        setProjVersions(vers);

        if (activeProject.kind === "mods" && selectedInstance) {
          const incompatIds = Array.from(
            new Set(
              vers.flatMap((v) =>
                v.dependencies.filter((d) => d.kind === "incompatible").map((d) => d.project_id)
              )
            )
          );
          api
            .checkCandidateConflicts(
              selectedInstance.config.id,
              activeProject.id,
              activeProject.slug,
              activeProject.title,
              incompatIds
            )
            .then((c) => {
              if (!cancelled) setProjConflicts(c);
            })
            .catch(() => {});
        }
      })
      .catch((err) => {
        if (!cancelled) onToast("error", `Ошибка загрузки версий: ${String(err)}`);
      })
      .finally(() => {
        if (!cancelled) setProjVersionsLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeProject?.source, activeProject?.id, projAllMc]);

  const CONTENT_STOP_WORDS = useMemo(
    () => new Set(["shaders", "shader", "forge", "neoforge", "fabric", "quilt", "mc"]),
    []
  );

  const normalizeSlugKey = (raw: string): string =>
    raw.trim().toLowerCase().replace(/[^a-z0-9а-яё]/g, "");

  const normalizeContentRoot = (raw: string): string => {
    let s = raw.trim().toLowerCase();
    s = s.replace(/\.disabled$/i, "");
    s = s.replace(/\.(jar|zip)$/i, "");
    // Strip version suffixes starting at `-v1`, `_v10`, `_r5`, ` v1`, `-9.4`, `+mc`, `+1.`
    const verIdx = s.search(/(?:[-_\s]v\d|[-_\s]r\d|[-_\s]\d|\+mc|\+\d+\.)/i);
    if (verIdx > 0) {
      s = s.slice(0, verIdx);
    }
    const tokens = s
      .split(/[^a-z0-9а-яё]+/i)
      .filter((t) => t.length > 0 && !CONTENT_STOP_WORDS.has(t));
    return tokens.join("");
  };

  const isHitInstalled = (
    src: ModSource,
    id: string,
    slug: string,
    title?: string
  ): InstalledModEntry | undefined => {
    const idLower = id.trim().toLowerCase();
    const slugKey = normalizeSlugKey(slug);
    const slugRoot = normalizeContentRoot(slug);
    const titleRoot = title ? normalizeContentRoot(title) : "";

    // 1. Exact same-platform project ID match
    if (idLower) {
      const exact = installedEntries.find(
        (e) =>
          e.meta?.source === src &&
          e.meta.project_id &&
          e.meta.project_id.trim().toLowerCase() === idLower
      );
      if (exact) return exact;
    }

    // 2. Cross-platform slug match (Modrinth <-> CurseForge)
    if (slugKey.length >= 3 || slugRoot.length >= 3) {
      const bySlug = installedEntries.find((e) => {
        if (!e.meta?.slug) return false;
        const entrySlugKey = normalizeSlugKey(e.meta.slug);
        if (slugKey.length >= 3 && entrySlugKey === slugKey) return true;
        const entrySlugRoot = normalizeContentRoot(e.meta.slug);
        return (
          entrySlugRoot.length >= 3 &&
          (entrySlugRoot === slugRoot || (titleRoot.length >= 3 && entrySlugRoot === titleRoot))
        );
      });
      if (bySlug) return bySlug;
    }

    // 3. Normalized filename & title root match (works for untracked files, overrides, and cross-platform packs)
    if (slugRoot.length < 3 && titleRoot.length < 3) return undefined;
    return installedEntries.find((e) => {
      const fileRoot = normalizeContentRoot(e.filename);
      if (
        fileRoot.length >= 3 &&
        ((slugRoot.length >= 3 && fileRoot === slugRoot) ||
          (titleRoot.length >= 3 && fileRoot === titleRoot))
      ) {
        return true;
      }
      if (e.meta?.name) {
        const metaRoot = normalizeContentRoot(e.meta.name);
        if (
          metaRoot.length >= 3 &&
          ((slugRoot.length >= 3 && metaRoot === slugRoot) ||
            (titleRoot.length >= 3 && metaRoot === titleRoot))
        ) {
          return true;
        }
      }
      return false;
    });
  };

  const handleToggleProjectTranslation = async () => {
    const next = !projShowRu;
    setProjShowRu(next);
    if (next && !projBodyRu && projDetails && !projTranslating) {
      const md = projDetails.body_markdown.trim() || projDetails.summary;
      if (md) {
        setProjTranslating(true);
        try {
          const ru = await api.translateMarkdown(md);
          setProjBodyRu(ru);
        } catch {
          // keep original
        } finally {
          setProjTranslating(false);
        }
      }
    }
  };

  const handleToggleChangelog = async (ver: ProjectVersionItem) => {
    if (changelogs[ver.version_id] !== undefined) {
      setChangelogs((prev) => {
        const next = { ...prev };
        delete next[ver.version_id];
        return next;
      });
      return;
    }
    if (ver.changelog_markdown !== null) {
      setChangelogs((prev) => ({
        ...prev,
        [ver.version_id]: ver.changelog_markdown?.trim() || "_Описание изменений не указано._",
      }));
      return;
    }
    if (ver.source === "curse_forge") {
      const modId = Number(ver.project_id);
      const fileId = Number(ver.version_id);
      if (Number.isFinite(modId) && Number.isFinite(fileId)) {
        setLoadingChangelog(ver.version_id);
        try {
          const md = await api.fetchCfChangelog(modId, fileId);
          setChangelogs((prev) => ({
            ...prev,
            [ver.version_id]: md.trim() || "_Описание изменений не указано._",
          }));
        } catch (err) {
          setChangelogs((prev) => ({
            ...prev,
            [ver.version_id]: `_Ошибка загрузки changelog: ${String(err)}_`,
          }));
        } finally {
          setLoadingChangelog(null);
        }
        return;
      }
    }
    setChangelogs((prev) => ({
      ...prev,
      [ver.version_id]: "_Описание изменений не указано._",
    }));
  };

  const renderCachedIcon = (url: string | null, title: string, sizeClass = "w-13 h-13") => {
    const sha = url ? imageCache[url] : undefined;
    if (sha) {
      return (
        <img
          src={kosterUrl(`cached-image/${sha}`)}
          alt={title}
          className={`${sizeClass} rounded-xl object-cover border border-white/12 bg-slate-900 shrink-0`}
        />
      );
    }
    return (
      <div
        className={`${sizeClass} rounded-xl border border-white/12 bg-white/[0.06] flex items-center justify-center text-lg font-bold text-amber-300 shrink-0`}
      >
        {title.trim().slice(0, 1).toUpperCase() || "?"}
      </div>
    );
  };

  const mcFilterOpts = useMemo(
    () => (mcReleases.length > 0 ? mcReleases.slice(0, 40) : ["26.4", "1.21.4", "1.21.1", "1.20.1", "1.19.2", "1.12.2"]),
    [mcReleases]
  );

  return (
    <div className="relative z-10 flex-1 min-h-0 flex flex-col px-3 lg:px-4 pt-3 lg:pt-3.5 pb-4 gap-3">
      {/* Top Glass Store Bar */}
      <div className="rounded-[20px] glass-surface px-3.5 py-2.5 flex flex-wrap items-center gap-2.5 shrink-0">
        <div className="flex items-center gap-1 bg-black/30 rounded-xl p-1 border border-white/[0.06]">
          {CONTENT_TABS.map((t) => {
            const active = kind === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => {
                  setKind(t.id);
                  setActiveProject(null);
                  if (t.id !== "mods") setCategory("all");
                }}
                className={`px-3.5 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer ${
                  active
                    ? "bg-amber-500/25 border border-amber-400/45 text-amber-100"
                    : "border border-transparent text-slate-300 hover:text-white hover:bg-white/[0.06]"
                }`}
              >
                {t.label}
              </button>
            );
          })}
        </div>

        {!isModpacks && selectedInstance && (
          <button
            type="button"
            onClick={onOpenInstanceContent}
            className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-xs font-medium text-slate-200 flex items-center gap-1.5 cursor-pointer"
          >
            <Package className="w-3.5 h-3.5 text-amber-300" />
            Контент ({installedEntries.length})
          </button>
        )}

        <div className="flex-1" />

        {isModpacks ? (
          <button
            type="button"
            onClick={onOpenImportModpack}
            className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/12 border border-white/10 text-xs font-medium text-slate-200 flex items-center gap-1.5 cursor-pointer"
          >
            <Archive className="w-3.5 h-3.5 text-amber-300" />
            Импорт .mrpack / .zip
          </button>
        ) : (
          selectedInstance && (
            <select
              value={selectedInstance.config.id}
              onChange={(e) => onSelectInstance(e.target.value)}
              className="px-3 py-1.5 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white max-w-[220px]"
            >
              {instances.map((i) => (
                <option key={i.config.id} value={i.config.id}>
                  {i.config.name} (MC {i.config.mc_version})
                </option>
              ))}
            </select>
          )
        )}

        <button
          type="button"
          onClick={onToggleAutoTranslate}
          className={`px-3 py-1.5 rounded-xl border text-xs font-bold flex items-center gap-1.5 transition cursor-pointer ${
            config.auto_translate_ru
              ? "bg-amber-500/20 border-amber-400/45 text-amber-200"
              : "bg-white/[0.06] border-white/10 text-slate-400 hover:text-white"
          }`}
          title="Автоперевод описаний на русский"
        >
          <Globe className="w-3.5 h-3.5" />
          {config.auto_translate_ru ? "RU" : "EN"}
        </button>

        {!isModpacks && selectedInstance && (
          <button
            type="button"
            onClick={() =>
              void api.openInstanceFolder(
                selectedInstance.config.id,
                kind === "mods"
                  ? "mods"
                  : kind === "resource_packs"
                  ? "resourcepacks"
                  : "shaderpacks"
              )
            }
            className="p-2 rounded-xl bg-white/[0.06] hover:bg-white/12 border border-white/10 text-slate-300 cursor-pointer"
            title="Открыть папку контента"
          >
            <FolderOpen className="w-4 h-4" />
          </button>
        )}
      </div>

      {/* Active Modpack Install Progress Banner */}
      {activeModpackInstall && (
        <div className="rounded-2xl bg-[#0e1420]/85 backdrop-blur-xl border border-amber-400/40 px-4 py-3 space-y-2 shrink-0">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2 min-w-0">
              <Archive className="w-4 h-4 text-amber-400 shrink-0" />
              <span className="text-sm font-bold text-white truncate">
                Установка модпака «{activeModpackInstall.title}»
              </span>
            </div>
            <button
              type="button"
              onClick={onCancelModpackInstall}
              className="px-3 py-1 rounded-lg bg-red-500/20 hover:bg-red-500/35 border border-red-400/35 text-red-200 text-xs font-semibold flex items-center gap-1 cursor-pointer"
            >
              <X className="w-3.5 h-3.5" />
              Отмена
            </button>
          </div>
          <div className="text-xs text-slate-300">{activeModpackInstall.stage}</div>
          <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
            <div
              className="h-full bg-gradient-to-r from-amber-400 to-emerald-400 transition-all"
              style={{
                width: `${
                  activeModpackInstall.total > 0
                    ? Math.min(
                        100,
                        Math.round(
                          (activeModpackInstall.current / activeModpackInstall.total) * 100
                        )
                      )
                    : 15
                }%`,
              }}
            />
          </div>
        </div>
      )}

      {/* Restricted CurseForge mod notice */}
      {restrictedBanner && (
        <div className="rounded-xl bg-amber-500/15 border border-amber-400/35 px-3.5 py-2.5 flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2 text-xs text-amber-100 min-w-0">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0" />
            <span className="truncate">
              Автор «{restrictedBanner.modName}» запретил автозагрузку через API CurseForge.
            </span>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => void openExternalUrl(restrictedBanner.websiteUrl)}
              className="px-3 py-1 rounded-lg bg-amber-500 hover:bg-amber-400 text-slate-950 font-semibold text-xs flex items-center gap-1 cursor-pointer"
            >
              <ExternalLink className="w-3 h-3" />
              Открыть на сайте
            </button>
            <button
              type="button"
              onClick={onDismissRestricted}
              className="p-1 rounded-lg text-slate-300 hover:text-white cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>
      )}

      {/* Main Catalog Body */}
      {!isModpacks && !selectedInstance ? (
        <div className="flex-1 rounded-2xl bg-[#0e1420]/65 backdrop-blur-xl border border-white/10 flex flex-col items-center justify-center text-center p-8 space-y-3">
          <Compass className="w-10 h-10 text-slate-400" />
          <div className="text-lg font-bold text-white">Нет активной сборки</div>
          <p className="text-xs text-slate-400 max-w-md">
            Создайте сборку на вкладке «Сборки» или перейдите в раздел «Модпаки» выше, чтобы установить готовую сборку.
          </p>
          <button
            type="button"
            onClick={() => setKind("modpacks")}
            className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs cursor-pointer"
          >
            Смотреть модпаки
          </button>
        </div>
      ) : needsLoaderBlock && selectedInstance ? (
        <div className="flex-1 rounded-2xl bg-[#0e1420]/65 backdrop-blur-xl border border-white/10 flex flex-col items-center justify-center text-center p-8 space-y-3">
          <Layers className="w-10 h-10 text-purple-400" />
          <div className="text-lg font-bold text-white">
            Для модов нужен Fabric, NeoForge или Forge
          </div>
          <p className="text-xs text-slate-300 max-w-md">
            Сборка «{selectedInstance.config.name}» использует Vanilla. Переведите её на Fabric в один клик или выберите «Модпаки» / «Ресурспаки» / «Шейдеры».
          </p>
          <button
            type="button"
            onClick={() => void onSwitchToFabric(selectedInstance.config.id)}
            className="px-4 py-2 rounded-xl bg-purple-500 hover:bg-purple-400 text-white font-bold text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <Sparkles className="w-4 h-4" />
            Перевести сборку на Fabric (Авто)
          </button>
        </div>
      ) : activeProject ? (
        /* ================= 2-COLUMN PROJECT DETAILS PAGE ================= */
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex items-center justify-between gap-2 shrink-0">
            <button
              type="button"
              onClick={() => setActiveProject(null)}
              className="px-3 py-1.5 rounded-xl bg-[#0e1420]/70 hover:bg-white/12 border border-white/12 text-xs font-semibold text-slate-200 flex items-center gap-1.5 cursor-pointer"
            >
              <ArrowLeft className="w-4 h-4" />
              Назад в каталог
            </button>
            <span className="px-3 py-1 rounded-full bg-white/[0.08] border border-white/10 text-[11px] font-medium text-slate-300">
              {activeProject.kind === "modpacks"
                ? "Модпак · создаст новую сборку"
                : selectedInstance
                ? `MC ${selectedInstance.config.mc_version} · ${loaderLabel(selectedInstance.config.loader)}`
                : ""}
            </span>
          </div>

          <div className="flex-1 min-h-0 overflow-y-auto lg:overflow-hidden grid grid-cols-1 lg:grid-cols-12 gap-4">
            {/* Left ~68% (8 cols on lg+, full width stacked on narrow screens) */}
            <div className="lg:col-span-8 min-w-0 min-h-0 flex flex-col gap-3">
              {/* Project Header */}
              <div className="rounded-2xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/10 p-4 flex items-center gap-4 shrink-0">
                {renderCachedIcon(
                  projDetails?.icon_url ?? activeProject.iconUrl,
                  projDetails?.title ?? activeProject.title,
                  "w-16 h-16"
                )}
                <div className="min-w-0 flex-1 space-y-1">
                  <h2 className="text-xl font-bold text-white truncate">
                    {projDetails?.title ?? activeProject.title}
                  </h2>
                  {(projDetails?.author || activeProject.author) && (
                    <div className="text-xs text-slate-400">
                      Автор: {projDetails?.author || activeProject.author}
                    </div>
                  )}
                  {projDetails && (
                    <p className="text-xs text-slate-300 line-clamp-2">
                      {(config.auto_translate_ru &&
                        translatedSummaries[projectKey(activeProject.source, activeProject.id)]) ||
                        projDetails.summary}
                    </p>
                  )}
                </div>
              </div>

              {/* Subtabs Bar */}
              <div className="flex items-center justify-between gap-2 shrink-0">
                <div className="flex items-center gap-1 bg-[#0e1420]/70 rounded-xl p-1 border border-white/10">
                  <button
                    type="button"
                    onClick={() => setProjSubTab("description")}
                    className={`px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                      projSubTab === "description"
                        ? "bg-amber-500/25 text-amber-100"
                        : "text-slate-300 hover:text-white"
                    }`}
                  >
                    Описание
                  </button>
                  <button
                    type="button"
                    onClick={() => setProjSubTab("versions")}
                    className={`px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                      projSubTab === "versions"
                        ? "bg-amber-500/25 text-amber-100"
                        : "text-slate-300 hover:text-white"
                    }`}
                  >
                    Версии ({projVersionsLoading ? "..." : projVersions.length})
                  </button>
                  {projDetails && projDetails.gallery.length > 0 && (
                    <button
                      type="button"
                      onClick={() => setProjSubTab("gallery")}
                      className={`px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                        projSubTab === "gallery"
                          ? "bg-amber-500/25 text-amber-100"
                          : "text-slate-300 hover:text-white"
                      }`}
                    >
                      Галерея ({projDetails.gallery.length})
                    </button>
                  )}
                </div>

                {projSubTab === "description" && projDetails && (
                  <button
                    type="button"
                    disabled={projTranslating}
                    onClick={handleToggleProjectTranslation}
                    className="px-3 py-1.5 rounded-xl bg-[#0e1420]/70 hover:bg-white/12 border border-white/12 text-xs font-medium text-amber-200 flex items-center gap-1.5 cursor-pointer"
                  >
                    <Globe className="w-3.5 h-3.5" />
                    {projTranslating
                      ? "Перевод RU..."
                      : projShowRu && projBodyRu
                      ? "Показать оригинал"
                      : "Перевод RU"}
                  </button>
                )}

                {projSubTab === "versions" && (
                  <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={projAllMc}
                      onChange={(e) => setProjAllMc(e.target.checked)}
                      className="accent-amber-500"
                    />
                    Показать все версии MC
                  </label>
                )}
              </div>

              {/* Subtab Content */}
              <div className="flex-1 min-h-0 overflow-y-auto rounded-2xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/10 p-5">
                {projSubTab === "description" &&
                  (projDetailsLoading ? (
                    <div className="py-12 text-center text-xs text-slate-400">
                      Загрузка описания...
                    </div>
                  ) : projDetails ? (
                    <div className="koster-markdown select-text">
                      <ReactMarkdown
                        remarkPlugins={[remarkGfm]}
                        components={{
                          a: ({ href, children }) => (
                            <a
                              href={href}
                              onClick={(e) => {
                                e.preventDefault();
                                if (href) void openExternalUrl(href);
                              }}
                            >
                              {children}
                            </a>
                          ),
                        }}
                      >
                        {(projShowRu && projBodyRu) ||
                          projDetails.body_markdown ||
                          projDetails.summary ||
                          "Описание отсутствует."}
                      </ReactMarkdown>
                    </div>
                  ) : (
                    <div className="text-xs text-slate-400">Не удалось загрузить описание.</div>
                  ))}

                {projSubTab === "versions" && (
                  <div className="space-y-3">
                    <div className="flex items-center gap-1.5">
                      {(["all", "release", "beta", "alpha"] as const).map((ch) => (
                        <button
                          key={ch}
                          type="button"
                          onClick={() => setProjChannel(ch)}
                          className={`px-2.5 py-1 rounded-lg text-xs font-semibold border cursor-pointer ${
                            projChannel === ch
                              ? "bg-amber-500/25 border-amber-400/45 text-amber-100"
                              : "bg-white/[0.04] border-white/10 text-slate-300"
                          }`}
                        >
                          {ch === "all"
                            ? "Все"
                            : ch === "release"
                            ? "Release"
                            : ch === "beta"
                            ? "Beta"
                            : "Alpha"}
                        </button>
                      ))}
                    </div>

                    {projVersionsLoading ? (
                      <div className="py-10 text-center text-xs text-slate-400">
                        Загрузка версий...
                      </div>
                    ) : (
                      projVersions
                        .filter((v) => projChannel === "all" || v.channel === projChannel)
                        .map((ver) => {
                          const pkey = projectKey(ver.source, ver.project_id);
                          const activeInst = activeModInstalls[pkey];
                          const isMp = activeProject.kind === "modpacks";
                          return (
                            <div
                              key={ver.version_id}
                              className="rounded-xl bg-white/[0.04] border border-white/[0.08] p-3 space-y-2"
                            >
                              <div className="flex items-center justify-between gap-3">
                                <div className="min-w-0">
                                  <div className="flex items-center gap-2 flex-wrap">
                                    <span className="text-sm font-semibold text-white">
                                      {ver.name}
                                    </span>
                                    <span
                                      className={`px-2 py-0.5 rounded-full text-[10px] font-bold uppercase ${
                                        ver.channel === "release"
                                          ? "bg-emerald-500/20 text-emerald-300"
                                          : ver.channel === "beta"
                                          ? "bg-amber-500/20 text-amber-300"
                                          : "bg-red-500/20 text-red-300"
                                      }`}
                                    >
                                      {ver.channel}
                                    </span>
                                    <span className="text-xs text-slate-400">
                                      v{ver.version_number}
                                    </span>
                                    {!ver.compatible_with_instance && (
                                      <span className="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-[10px]">
                                        Другая MC / загрузчик
                                      </span>
                                    )}
                                  </div>
                                  <div className="text-[11px] text-slate-400 mt-0.5">
                                    {ver.date_published.slice(0, 10)}
                                    {ver.file_size_bytes
                                      ? ` · ${formatBytes(ver.file_size_bytes)}`
                                      : ""}
                                    {ver.downloads > 0
                                      ? ` · ${formatDownloads(ver.downloads)} скач.`
                                      : ""}
                                    {` · ${ver.file_name}`}
                                  </div>
                                </div>

                                <div className="flex items-center gap-2 shrink-0">
                                  <button
                                    type="button"
                                    onClick={() => void handleToggleChangelog(ver)}
                                    className="px-2.5 py-1.5 rounded-lg bg-white/[0.07] hover:bg-white/14 text-xs text-slate-200 cursor-pointer"
                                  >
                                    {loadingChangelog === ver.version_id
                                      ? "..."
                                      : changelogs[ver.version_id] !== undefined
                                      ? "Скрыть"
                                      : "Changelog"}
                                  </button>
                                  {isMp ? (
                                    <button
                                      type="button"
                                      disabled={Boolean(activeModpackInstall)}
                                      onClick={() =>
                                        void onStartModpackInstall({
                                          source: ver.source,
                                          project_id: ver.project_id,
                                          specific_version_id: ver.version_id,
                                          title: projDetails?.title ?? activeProject.title,
                                          icon_url:
                                            projDetails?.icon_url ?? activeProject.iconUrl,
                                          website_url:
                                            projDetails?.links.website_url ??
                                            activeProject.websiteUrl,
                                          mc_version_filter: modpackMc,
                                          loader_filter: modpackLoaderObj,
                                        })
                                      }
                                      className="px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs cursor-pointer"
                                    >
                                      Установить сборку
                                    </button>
                                  ) : (
                                    <button
                                      type="button"
                                      disabled={Boolean(activeInst) || !selectedInstance}
                                      onClick={() => {
                                        if (!selectedInstance) return;
                                        void onStartSpecificVersionInstall({
                                          instance_id: selectedInstance.config.id,
                                          version: ver,
                                          title: projDetails?.title ?? activeProject.title,
                                          slug: projDetails?.slug ?? activeProject.slug,
                                          icon_url:
                                            projDetails?.icon_url ?? activeProject.iconUrl,
                                          website_url:
                                            projDetails?.links.website_url ??
                                            activeProject.websiteUrl,
                                          kind: activeProject.kind,
                                        });
                                      }}
                                      className="px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs cursor-pointer"
                                    >
                                      {activeInst ? "Загрузка..." : "Установить"}
                                    </button>
                                  )}
                                </div>
                              </div>

                              {ver.dependencies.length > 0 && (
                                <div className="flex flex-wrap gap-1.5">
                                  {ver.dependencies.map((d, idx) => (
                                    <span
                                      key={idx}
                                      className={`px-2 py-0.5 rounded-md text-[10px] font-medium ${
                                        d.kind === "required"
                                          ? "bg-amber-500/20 text-amber-200"
                                          : d.kind === "incompatible"
                                          ? "bg-red-500/20 text-red-300"
                                          : "bg-white/8 text-slate-300"
                                      }`}
                                    >
                                      {d.kind === "required"
                                        ? "Обязательно: "
                                        : d.kind === "incompatible"
                                        ? "Несовместимо: "
                                        : d.kind === "optional"
                                        ? "Опционально: "
                                        : "Встроено: "}
                                      {d.resolved_title || d.project_id}
                                    </span>
                                  ))}
                                </div>
                              )}

                              {changelogs[ver.version_id] !== undefined && (
                                <div className="rounded-lg bg-black/30 border border-white/[0.06] p-3 koster-markdown text-xs">
                                  <ReactMarkdown remarkPlugins={[remarkGfm]}>
                                    {changelogs[ver.version_id]}
                                  </ReactMarkdown>
                                </div>
                              )}
                            </div>
                          );
                        })
                    )}
                  </div>
                )}

                {projSubTab === "gallery" && projDetails && projDetails.gallery.length > 0 && (
                  <div className="space-y-3">
                    {(() => {
                      const img = projDetails.gallery[galleryIdx] ?? projDetails.gallery[0];
                      const rawUrl =
                        projDetails.source === "curse_forge" ? img.raw_url ?? img.url : img.url;
                      const sha = imageCache[rawUrl];
                      const src = sha ? kosterUrl(`cached-image/${sha}`) : rawUrl;
                      return (
                        <>
                          <div className="relative rounded-xl overflow-hidden bg-black/50 border border-white/10 aspect-video flex items-center justify-center">
                            <img
                              src={src}
                              alt={img.title ?? "Скриншот"}
                              className="max-h-full max-w-full object-contain cursor-zoom-in"
                              onClick={() => setLightboxUrl(src)}
                            />
                            <button
                              type="button"
                              onClick={() => setLightboxUrl(src)}
                              className="absolute top-3 right-3 p-2 rounded-xl bg-black/60 hover:bg-black/80 text-white cursor-pointer"
                              title="Открыть во весь экран"
                            >
                              <Maximize2 className="w-4 h-4" />
                            </button>
                            {projDetails.gallery.length > 1 && (
                              <>
                                <button
                                  type="button"
                                  onClick={() =>
                                    setGalleryIdx((i) =>
                                      i === 0 ? projDetails.gallery.length - 1 : i - 1
                                    )
                                  }
                                  className="absolute left-3 top-1/2 -translate-y-1/2 p-2 rounded-full bg-black/60 hover:bg-black/80 text-white cursor-pointer"
                                >
                                  <ChevronLeft className="w-5 h-5" />
                                </button>
                                <button
                                  type="button"
                                  onClick={() =>
                                    setGalleryIdx((i) => (i + 1) % projDetails.gallery.length)
                                  }
                                  className="absolute right-3 top-1/2 -translate-y-1/2 p-2 rounded-full bg-black/60 hover:bg-black/80 text-white cursor-pointer"
                                >
                                  <ChevronRight className="w-5 h-5" />
                                </button>
                              </>
                            )}
                          </div>
                          {(img.title || img.description) && (
                            <div className="text-xs text-slate-300">
                              {img.title && <div className="font-semibold text-white">{img.title}</div>}
                              {img.description && <p className="text-slate-400">{img.description}</p>}
                            </div>
                          )}
                        </>
                      );
                    })()}
                  </div>
                )}
              </div>
            </div>

            {/* Right ~32% (4 cols on lg+, stacked cleanly below on narrow screens) */}
            <div className="lg:col-span-4 min-w-0 lg:min-h-0 lg:overflow-y-auto space-y-3 pr-0.5">
              {/* Primary Action Card */}
              <div className="rounded-2xl bg-[#0e1420]/80 backdrop-blur-xl border border-white/12 p-4 space-y-2.5">
                {activeProject.kind === "modpacks" ? (
                  <button
                    type="button"
                    disabled={Boolean(activeModpackInstall)}
                    onClick={() =>
                      void onStartModpackInstall({
                        source: activeProject.source,
                        project_id: activeProject.id,
                        specific_version_id: null,
                        title: projDetails?.title ?? activeProject.title,
                        icon_url: projDetails?.icon_url ?? activeProject.iconUrl,
                        website_url: projDetails?.links.website_url ?? activeProject.websiteUrl,
                        mc_version_filter: modpackMc,
                        loader_filter: modpackLoaderObj,
                      })
                    }
                    className="w-full py-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-sm flex items-center justify-center gap-2 cursor-pointer"
                  >
                    <Download className="w-4 h-4" />
                    {activeModpackInstall ? "Идёт установка..." : "Установить сборку"}
                  </button>
                ) : (
                  (() => {
                    const pkey = projectKey(activeProject.source, activeProject.id);
                    const activeInst = activeModInstalls[pkey];
                    const installed = isHitInstalled(
                      activeProject.source,
                      activeProject.id,
                      activeProject.slug,
                      projDetails?.title ?? activeProject.title
                    );
                    if (activeInst) {
                      return (
                        <div className="space-y-2">
                          <div className="flex items-center justify-between text-xs text-amber-300">
                            <span>
                              {activeInst.totalBytes
                                ? `${Math.round(
                                    (activeInst.downloadedBytes / activeInst.totalBytes) * 100
                                  )}%`
                                : "Загрузка..."}
                            </span>
                            <button
                              type="button"
                              onClick={() => onCancelModInstall(pkey)}
                              className="text-red-300 hover:text-red-200 font-semibold cursor-pointer"
                            >
                              Отмена
                            </button>
                          </div>
                          <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                            <div
                              className="h-full bg-amber-400 transition-all"
                              style={{
                                width: `${
                                  activeInst.totalBytes
                                    ? Math.min(
                                        100,
                                        Math.round(
                                          (activeInst.downloadedBytes / activeInst.totalBytes) * 100
                                        )
                                      )
                                    : 20
                                }%`,
                              }}
                            />
                          </div>
                        </div>
                      );
                    }
                    return (
                      <>
                        <button
                          type="button"
                          disabled={!selectedInstance}
                          onClick={() => {
                            if (!selectedInstance) return;
                            const best =
                              projVersions.find(
                                (v) => v.compatible_with_instance && v.channel === "release"
                              ) ?? projVersions.find((v) => v.compatible_with_instance);
                            if (best) {
                              void onStartSpecificVersionInstall({
                                instance_id: selectedInstance.config.id,
                                version: best,
                                title: projDetails?.title ?? activeProject.title,
                                slug: projDetails?.slug ?? activeProject.slug,
                                icon_url: projDetails?.icon_url ?? activeProject.iconUrl,
                                website_url:
                                  projDetails?.links.website_url ?? activeProject.websiteUrl,
                                kind: activeProject.kind,
                              });
                            } else {
                              void onStartModInstall(selectedInstance.config.id, {
                                source: activeProject.source,
                                kind: activeProject.kind,
                                id: activeProject.id,
                                slug: activeProject.slug,
                                title: projDetails?.title ?? activeProject.title,
                                description: projDetails?.summary ?? "",
                                author: projDetails?.author ?? activeProject.author,
                                downloads: projDetails?.downloads ?? 0,
                                website_url:
                                  projDetails?.links.website_url ?? activeProject.websiteUrl,
                                icon_url: projDetails?.icon_url ?? activeProject.iconUrl,
                                categories: [],
                                client_side: null,
                                server_side: null,
                              });
                            }
                          }}
                          className="w-full py-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-sm flex items-center justify-center gap-2 cursor-pointer"
                        >
                          <Download className="w-4 h-4" />
                          {installed ? "Обновить до последней" : "Установить последнюю"}
                        </button>
                        {installed && (
                          <div className="flex items-center justify-center gap-1.5 text-xs text-emerald-300 bg-emerald-500/15 border border-emerald-400/30 rounded-lg py-1.5">
                            <Check className="w-3.5 h-3.5" />
                            Установлена
                            {installed.meta?.version_number
                              ? ` v${installed.meta.version_number}`
                              : ""}
                          </div>
                        )}
                      </>
                    );
                  })()
                )}
              </div>

              {/* Pre-install Conflicts */}
              {projConflicts.length > 0 && (
                <div className="rounded-2xl bg-red-500/15 border border-red-400/35 p-3.5 space-y-1.5">
                  <div className="flex items-center gap-1.5 text-xs font-bold text-red-300">
                    <AlertTriangle className="w-4 h-4" />
                    Обнаружен конфликт
                  </div>
                  {projConflicts.map((c, idx) => (
                    <div key={idx} className="text-xs text-red-100">
                      • С <strong>{c.mod_b_name}</strong>: {c.reason}
                    </div>
                  ))}
                </div>
              )}

              {/* Metadata Card */}
              {projDetails && (
                <div className="rounded-2xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/10 p-4 space-y-2.5 text-xs">
                  <div className="flex items-center justify-between">
                    <span className="font-bold text-white">Информация</span>
                    <span
                      className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                        projDetails.source === "modrinth"
                          ? "bg-emerald-500/20 text-emerald-300"
                          : "bg-amber-500/20 text-amber-300"
                      }`}
                    >
                      {projDetails.source === "modrinth" ? "Modrinth" : "CurseForge"}
                    </span>
                  </div>
                  <div className="flex items-center justify-between text-slate-300">
                    <span className="flex items-center gap-1.5 text-slate-400">
                      <Download className="w-3.5 h-3.5" /> Скачивания
                    </span>
                    <span className="font-semibold text-white">
                      {formatDownloads(projDetails.downloads)}
                    </span>
                  </div>
                  {projDetails.followers !== null && (
                    <div className="flex items-center justify-between text-slate-300">
                      <span className="flex items-center gap-1.5 text-slate-400">
                        <Star className="w-3.5 h-3.5" /> Подписчики
                      </span>
                      <span className="font-semibold text-white">
                        {formatDownloads(projDetails.followers)}
                      </span>
                    </div>
                  )}
                  {projDetails.license && (
                    <div className="flex items-center justify-between text-slate-300">
                      <span className="text-slate-400">Лицензия</span>
                      <span>{projDetails.license}</span>
                    </div>
                  )}
                  {(projDetails.client_side !== "unknown" ||
                    projDetails.server_side !== "unknown") && (
                    <div className="flex flex-wrap gap-1.5 pt-1 border-t border-white/10">
                      {projDetails.client_side !== "unknown" && (
                        <span className="px-2 py-0.5 rounded-md bg-sky-500/15 text-sky-200 text-[11px]">
                          Клиент: {sideSupportLabel(projDetails.client_side)}
                        </span>
                      )}
                      {projDetails.server_side !== "unknown" && (
                        <span className="px-2 py-0.5 rounded-md bg-purple-500/15 text-purple-200 text-[11px]">
                          Сервер: {sideSupportLabel(projDetails.server_side)}
                        </span>
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* External Links */}
              {projDetails && (
                <div className="rounded-2xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/10 p-3.5 space-y-1">
                  <div className="text-xs font-bold text-white px-1 mb-1">Ссылки</div>
                  {[
                    { label: "Страница проекта", url: projDetails.links.website_url },
                    { label: "Исходный код", url: projDetails.links.source_url },
                    { label: "Документация / Вики", url: projDetails.links.wiki_url },
                    { label: "Трекер проблем", url: projDetails.links.issues_url },
                    { label: "Discord", url: projDetails.links.discord_url },
                  ]
                    .filter((l): l is { label: string; url: string } => Boolean(l.url))
                    .map((l) => (
                      <button
                        key={l.label}
                        type="button"
                        onClick={() => void openExternalUrl(l.url)}
                        className="w-full px-2.5 py-1.5 rounded-lg hover:bg-white/[0.07] text-xs text-slate-300 hover:text-white flex items-center justify-between cursor-pointer"
                      >
                        <span>{l.label}</span>
                        <ExternalLink className="w-3.5 h-3.5 text-slate-400" />
                      </button>
                    ))}
                </div>
              )}
            </div>
          </div>
        </div>
      ) : (
        /* ================= CATALOG SEARCH & LIST ================= */
        <div className="flex-1 min-h-0 flex flex-col gap-2.5">
          {/* Search & Filters */}
          <form
            onSubmit={(e) => {
              e.preventDefault();
              setSubmittedQuery(query.trim());
            }}
            className="flex flex-wrap items-center gap-2 shrink-0"
          >
            <div className="flex-1 min-w-[200px] flex items-center gap-2 px-3 py-2 rounded-xl bg-[#0e1420]/75 backdrop-blur-xl border border-white/12">
              <Search className="w-4 h-4 text-slate-400 shrink-0" />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={
                  isModpacks
                    ? "Поиск модпаков (пусто = популярные)..."
                    : "Поиск по каталогу (пусто = популярные)..."
                }
                className="flex-1 bg-transparent text-sm text-white placeholder-slate-400 focus:outline-none"
              />
            </div>

            {isModpacks && (
              <>
                <select
                  value={modpackMc}
                  onChange={(e) => setModpackMc(e.target.value)}
                  className="px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white"
                >
                  <option value="">Любая MC</option>
                  {mcFilterOpts.map((v) => (
                    <option key={v} value={v}>
                      MC {v}
                    </option>
                  ))}
                </select>
                <select
                  value={modpackLoader}
                  onChange={(e) =>
                    setModpackLoader(e.target.value as "any" | "fabric" | "neo_forge" | "forge")
                  }
                  className="px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white"
                >
                  <option value="any">Любой загрузчик</option>
                  <option value="fabric">Fabric</option>
                  <option value="neo_forge">NeoForge</option>
                  <option value="forge">Forge</option>
                </select>
              </>
            )}

            <select
              value={sort}
              onChange={(e) => setSort(e.target.value as CatalogSort)}
              className="px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white"
            >
              {SORT_OPTIONS.map((o) => (
                <option key={o.id} value={o.id}>
                  {o.label}
                </option>
              ))}
            </select>

            <select
              value={source}
              onChange={(e) => setSource(e.target.value as "all" | "modrinth" | "curseforge")}
              className="px-3 py-2 rounded-xl bg-[#0b101b] border border-white/12 text-xs text-white"
            >
              <option value="all">Все источники</option>
              <option value="modrinth">Modrinth</option>
              <option value="curseforge">CurseForge</option>
            </select>

            <button
              type="submit"
              className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs cursor-pointer"
            >
              Найти
            </button>
          </form>

          {/* Category Chips (Mods only) */}
          {kind === "mods" && (
            <div className="flex flex-wrap gap-1.5 shrink-0">
              {CATEGORY_OPTIONS.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  onClick={() => setCategory(c.id)}
                  className={`px-2.5 py-1 rounded-lg text-[11px] font-semibold border transition cursor-pointer ${
                    category === c.id
                      ? "bg-amber-500/25 border-amber-400/45 text-amber-100"
                      : "bg-[#0e1420]/60 border-white/10 text-slate-300 hover:bg-white/10"
                  }`}
                >
                  {c.label}
                </button>
              ))}
            </div>
          )}

          {!hasCurseForgeKey && source !== "modrinth" && (
            <div className="rounded-xl bg-[#0e1420]/65 border border-white/10 px-3.5 py-2 flex items-center justify-between gap-2 text-xs text-slate-400 shrink-0">
              <span>Для поиска на CurseForge укажите бесплатный API-ключ в Настройках.</span>
              <button
                type="button"
                onClick={onOpenSettings}
                className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-white/15 text-slate-200 font-medium cursor-pointer"
              >
                Настройки
              </button>
            </div>
          )}

          {/* Results List */}
          <div className="flex-1 min-h-0 overflow-y-auto space-y-2 pr-1">
            {loading && hits.length === 0 ? (
              <div className="h-full rounded-2xl bg-[#0e1420]/65 border border-white/10 flex items-center justify-center text-sm text-slate-400">
                Загрузка каталога...
              </div>
            ) : hits.length === 0 ? (
              <div className="h-full rounded-2xl bg-[#0e1420]/65 border border-white/10 flex items-center justify-center text-sm text-slate-400">
                Ничего не найдено для выбранных фильтров.
              </div>
            ) : (
              <>
                {hits.map((hit) => {
                  const pkey = projectKey(hit.source, hit.id);
                  const activeInst = activeModInstalls[pkey];
                  const installed =
                    !isModpacks && Boolean(isHitInstalled(hit.source, hit.id, hit.slug, hit.title));
                  const summary =
                    (config.auto_translate_ru && translatedSummaries[pkey]) || hit.description;

                  return (
                    <div
                      key={`${hit.source}:${hit.id}`}
                      className="rounded-2xl bg-[#0e1420]/65 hover:bg-[#141c2c]/78 backdrop-blur-xl border border-white/10 hover:border-white/20 p-3 flex items-center gap-3 min-w-0 transition"
                    >
                      <button
                        type="button"
                        onClick={() =>
                          openProject({
                            source: hit.source,
                            kind: hit.kind,
                            id: hit.id,
                            slug: hit.slug,
                            title: hit.title,
                            author: hit.author,
                            iconUrl: hit.icon_url,
                            websiteUrl: hit.website_url,
                          })
                        }
                        className="flex items-center gap-3.5 flex-1 min-w-0 text-left cursor-pointer"
                      >
                        {renderCachedIcon(hit.icon_url, hit.title, "w-14 h-14")}
                        <div className="min-w-0 flex-1 space-y-1">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-[15px] font-bold text-white truncate">
                              {hit.title}
                            </span>
                            <span
                              className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                                hit.source === "modrinth"
                                  ? "bg-emerald-500/20 text-emerald-300"
                                  : "bg-amber-500/20 text-amber-300"
                              }`}
                            >
                              {hit.source === "modrinth" ? "Modrinth" : "CurseForge"}
                            </span>
                            {hit.categories.slice(0, 2).map((cat) => (
                              <span
                                key={cat}
                                className="px-2 py-0.5 rounded-full bg-white/[0.07] text-[10px] text-slate-300"
                              >
                                {cat}
                              </span>
                            ))}
                          </div>
                          <p className="text-xs text-slate-300/90 line-clamp-2">{summary}</p>
                          <div className="flex items-center gap-3 text-[11px] text-slate-400">
                            {hit.author && <span>от {hit.author}</span>}
                            <span className="inline-flex items-center gap-1">
                              <Download className="w-3 h-3" />
                              {formatDownloads(hit.downloads)}
                            </span>
                          </div>
                        </div>
                      </button>

                      {/* Right Action Control */}
                      <div className="shrink-0">
                        {isModpacks ? (
                          <button
                            type="button"
                            disabled={Boolean(activeModpackInstall)}
                            onClick={() =>
                              void onStartModpackInstall({
                                source: hit.source,
                                project_id: hit.id,
                                specific_version_id: null,
                                title: hit.title,
                                icon_url: hit.icon_url,
                                website_url: hit.website_url,
                                mc_version_filter: modpackMc,
                                loader_filter: modpackLoaderObj,
                              })
                            }
                            className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
                          >
                            <Download className="w-3.5 h-3.5" />
                            Установить сборку
                          </button>
                        ) : activeInst ? (
                          <div className="flex items-center gap-1.5">
                            <span className="px-2.5 py-1.5 rounded-xl bg-amber-500/20 border border-amber-400/40 text-amber-200 text-xs font-semibold">
                              {activeInst.totalBytes
                                ? `${Math.round(
                                    (activeInst.downloadedBytes / activeInst.totalBytes) * 100
                                  )}%`
                                : "Загрузка..."}
                            </span>
                            <button
                              type="button"
                              onClick={() => onCancelModInstall(pkey)}
                              className="p-1.5 rounded-xl bg-red-500/20 hover:bg-red-500/35 text-red-300 cursor-pointer"
                              title="Отменить"
                            >
                              <X className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        ) : installed ? (
                          <span className="px-3 py-1.5 rounded-xl bg-emerald-500/18 border border-emerald-400/35 text-emerald-300 text-xs font-semibold inline-flex items-center gap-1">
                            <Check className="w-3.5 h-3.5" />
                            Установлен
                          </span>
                        ) : (
                          <button
                            type="button"
                            disabled={!selectedInstance}
                            onClick={() => {
                              if (selectedInstance) {
                                void onStartModInstall(selectedInstance.config.id, hit);
                              }
                            }}
                            className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 cursor-pointer"
                          >
                            <Download className="w-3.5 h-3.5" />
                            Установить
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}

                {hits.length < totalHits && (
                  <div className="py-3 flex justify-center">
                    <button
                      type="button"
                      disabled={loading}
                      onClick={() => void runSearch(true, offset)}
                      className="px-5 py-2 rounded-xl bg-white/10 hover:bg-white/15 border border-white/12 text-xs font-semibold text-white cursor-pointer"
                    >
                      {loading ? "Загрузка..." : "Загрузить ещё"}
                    </button>
                  </div>
                )}
              </>
            )}
          </div>
        </div>
      )}

      {/* Fullscreen Gallery Lightbox */}
      {lightboxUrl && (
        <div
          className="fixed inset-0 z-50 bg-black/88 backdrop-blur-md flex items-center justify-center p-8"
          onClick={() => setLightboxUrl(null)}
        >
          <button
            type="button"
            onClick={() => setLightboxUrl(null)}
            className="absolute top-5 right-5 p-2.5 rounded-full bg-white/10 hover:bg-white/20 text-white cursor-pointer"
          >
            <X className="w-5 h-5" />
          </button>
          <img
            src={lightboxUrl}
            alt="Просмотр скриншота"
            className="max-w-full max-h-full rounded-xl shadow-2xl object-contain"
            onClick={(e) => e.stopPropagation()}
          />
        </div>
      )}
    </div>
  );
}
