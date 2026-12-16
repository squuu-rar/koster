import { useEffect, useMemo, useRef, useState } from "react";
import { Copy, Search, Square, Terminal, Trash2 } from "lucide-react";
import type { LogLineEntry } from "../types";

interface ConsoleViewProps {
  logs: LogLineEntry[];
  onClear: () => void;
  isActive: boolean;
  statusLabel: string;
  onStop: () => void;
  onToast: (tone: "info" | "success" | "error", text: string) => void;
}

export function ConsoleView({
  logs,
  onClear,
  isActive,
  statusLabel,
  onStop,
  onToast,
}: ConsoleViewProps) {
  const [filter, setFilter] = useState("");
  const [onlyErrors, setOnlyErrors] = useState(false);
  const [autoScroll, setAutoScroll] = useState(true);
  const endRef = useRef<HTMLDivElement>(null);

  const visibleLogs = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return logs.filter((entry) => {
      if (onlyErrors && !entry.isStderr && !entry.line.toLowerCase().includes("error")) {
        return false;
      }
      if (q && !entry.line.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
  }, [logs, filter, onlyErrors]);

  useEffect(() => {
    if (autoScroll) {
      endRef.current?.scrollIntoView({ behavior: "auto" });
    }
  }, [visibleLogs.length, autoScroll]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(visibleLogs.map((l) => l.line).join("\n"));
      onToast("success", `Скопировано строк: ${visibleLogs.length}`);
    } catch {
      onToast("error", "Не удалось скопировать в буфер обмена");
    }
  };

  return (
    <div className="relative z-10 flex-1 min-h-0 flex flex-col px-3 lg:px-4 pt-3 lg:pt-3.5 pb-4 gap-3">
      {/* Toolbar */}
      <div className="rounded-[20px] glass-surface px-3.5 lg:px-4 py-2.5 flex flex-wrap items-center gap-2.5 shrink-0">
        <div className="flex items-center gap-2">
          <Terminal className="w-4 h-4 text-amber-400" />
          <span className="text-sm font-bold text-white">Консоль</span>
          <span className="px-2 py-0.5 rounded-full bg-white/10 text-[11px] text-slate-300">
            {statusLabel}
          </span>
        </div>

        <div className="flex-1 min-w-[180px] flex items-center gap-2 px-3 py-1.5 rounded-xl bg-black/35 border border-white/10">
          <Search className="w-3.5 h-3.5 text-slate-400" />
          <input
            type="text"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Поиск по логам..."
            className="flex-1 bg-transparent text-xs text-white placeholder-slate-500 focus:outline-none"
          />
        </div>

        <label className="flex items-center gap-1.5 text-xs text-slate-300 cursor-pointer">
          <input
            type="checkbox"
            checked={onlyErrors}
            onChange={(e) => setOnlyErrors(e.target.checked)}
            className="accent-red-500"
          />
          Только ошибки
        </label>

        <label className="flex items-center gap-1.5 text-xs text-slate-300 cursor-pointer">
          <input
            type="checkbox"
            checked={autoScroll}
            onChange={(e) => setAutoScroll(e.target.checked)}
            className="accent-amber-500"
          />
          Автопрокрутка
        </label>

        <button
          type="button"
          onClick={handleCopy}
          className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/14 border border-white/10 text-xs font-medium text-slate-200 flex items-center gap-1.5 cursor-pointer"
        >
          <Copy className="w-3.5 h-3.5" />
          Копировать
        </button>

        <button
          type="button"
          onClick={onClear}
          className="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/14 border border-white/10 text-xs font-medium text-slate-200 flex items-center gap-1.5 cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
          Очистить
        </button>

        {isActive && (
          <button
            type="button"
            onClick={onStop}
            className="px-3.5 py-1.5 rounded-xl bg-red-500/25 hover:bg-red-500/40 border border-red-400/40 text-red-200 text-xs font-bold flex items-center gap-1.5 cursor-pointer"
          >
            <Square className="w-3.5 h-3.5 fill-current" />
            Стоп
          </button>
        )}
      </div>

      {/* Terminal Output */}
      <div className="flex-1 min-h-0 overflow-y-auto rounded-2xl bg-[#070a10]/90 backdrop-blur-xl border border-white/10 p-4 font-mono text-[12px] leading-relaxed select-text">
        {visibleLogs.length === 0 ? (
          <div className="h-full flex items-center justify-center text-slate-500 font-sans text-sm">
            Логи появятся здесь после запуска Minecraft.
          </div>
        ) : (
          <div className="space-y-0.5">
            {visibleLogs.map((entry) => {
              const isErr =
                entry.isStderr ||
                entry.line.includes("ERROR") ||
                entry.line.includes("Exception");
              const isKoster = entry.line.startsWith("[Koster]");
              return (
                <div
                  key={entry.id}
                  className={`whitespace-pre-wrap break-all ${
                    isErr
                      ? "text-red-400"
                      : isKoster
                      ? "text-amber-300"
                      : "text-slate-300"
                  }`}
                >
                  {entry.line}
                </div>
              );
            })}
            <div ref={endRef} />
          </div>
        )}
      </div>
    </div>
  );
}
