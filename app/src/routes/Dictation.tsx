import { useEffect, useMemo, useState } from "react";
import { api, onDictation, type Dictation, type Settings } from "../lib/api";

interface DictationViewProps {
  settings: Settings | null;
  onOpenVocabulary: () => void;
}

type DateFilter = "all" | "today" | "7d" | "30d";

export function DictationView({
  settings,
  onOpenVocabulary,
}: DictationViewProps) {
  const [items, setItems] = useState<Dictation[]>([]);
  const [query, setQuery] = useState("");
  const [appFilter, setAppFilter] = useState("all");
  const [dateFilter, setDateFilter] = useState<DateFilter>("all");
  const [failedOnly, setFailedOnly] = useState(false);
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.listDictations(500).then(setItems).catch(() => {});

    const unlisten = onDictation((d) => setItems((prev) => [d, ...prev]));
    return () => {
      unlisten.then((fn) => fn()).catch(() => {});
    };
  }, []);

  const apps = useMemo(() => {
    const set = new Set<string>();
    for (const d of items) {
      if (d.targetApp) set.add(d.targetApp);
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [items]);

  const failedCount = useMemo(
    () => items.filter((d) => !d.injectedOk).length,
    [items]
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const now = Date.now();
    const startOfToday = new Date();
    startOfToday.setHours(0, 0, 0, 0);

    return items.filter((d) => {
      if (failedOnly && d.injectedOk) return false;
      if (appFilter !== "all" && (d.targetApp ?? "") !== appFilter) return false;
      if (dateFilter !== "all") {
        const ts = Date.parse(d.createdAt);
        if (!Number.isNaN(ts)) {
          if (dateFilter === "today" && ts < startOfToday.getTime()) return false;
          if (dateFilter === "7d" && now - ts > 7 * 86_400_000) return false;
          if (dateFilter === "30d" && now - ts > 30 * 86_400_000) return false;
        }
      }
      if (q) {
        const inText = d.text.toLowerCase().includes(q);
        const inApp = (d.targetApp ?? "").toLowerCase().includes(q);
        if (!inText && !inApp) return false;
      }
      return true;
    });
  }, [items, query, appFilter, dateFilter, failedOnly]);

  const hasFilters =
    query.trim() !== "" ||
    appFilter !== "all" ||
    dateFilter !== "all" ||
    failedOnly;

  function clearFilters() {
    setQuery("");
    setAppFilter("all");
    setDateFilter("all");
    setFailedOnly(false);
  }

  async function copyItem(d: Dictation) {
    setError(null);
    try {
      await navigator.clipboard.writeText(d.text);
      setCopiedId(d.id);
      setTimeout(
        () => setCopiedId((curr) => (curr === d.id ? null : curr)),
        1500
      );
    } catch (e) {
      setError(`Could not copy: ${e}`);
    }
  }

  async function remove(id: number) {
    setError(null);
    try {
      await api.deleteDictation(id);
      setItems((prev) => prev.filter((d) => d.id !== id));
    } catch (e) {
      setError(`Could not delete dictation: ${e}`);
    }
  }

  return (
    <div className="card">
      <div className="section-head">
        <div>
          <h1>Dictation</h1>
          <p className="hint" style={{ marginBottom: 0 }}>
            Hold <kbd>{hotkeyLabel(settings?.hotkey)}</kbd> anywhere in Windows,
            speak, and release — text lands in the focused window.
          </p>
        </div>
        <button className="ghost" onClick={onOpenVocabulary}>
          Custom vocabulary
        </button>
      </div>

      {error && (
        <div
          className="banner"
          data-tone="warn"
          role="alert"
          style={{ marginTop: 14 }}
        >
          {error}
        </div>
      )}

      {items.length > 0 && (
        <div className="filter-bar">
          <input
            type="search"
            className="filter-search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search dictations or apps…"
            aria-label="Search dictation history"
          />

          <select
            className="filter-select"
            value={appFilter}
            onChange={(e) => setAppFilter(e.target.value)}
            aria-label="Filter by app"
          >
            <option value="all">All apps</option>
            {apps.map((app) => (
              <option key={app} value={app}>
                {app}
              </option>
            ))}
          </select>

          <select
            className="filter-select"
            value={dateFilter}
            onChange={(e) => setDateFilter(e.target.value as DateFilter)}
            aria-label="Filter by date"
          >
            <option value="all">Any time</option>
            <option value="today">Today</option>
            <option value="7d">Last 7 days</option>
            <option value="30d">Last 30 days</option>
          </select>

          <button
            className={`filter-pill${failedOnly ? " active" : ""}`}
            onClick={() => setFailedOnly((v) => !v)}
            title="Show only dictations where auto-paste failed"
          >
            Insert failed{failedCount > 0 ? ` (${failedCount})` : ""}
          </button>

          {hasFilters && (
            <button
              className="ghost"
              style={{ padding: "6px 10px", fontSize: 12 }}
              onClick={clearFilters}
            >
              Clear
            </button>
          )}
        </div>
      )}

      {hasFilters && items.length > 0 && (
        <div className="filter-summary">
          Showing {filtered.length} of {items.length} dictation
          {items.length === 1 ? "" : "s"}
        </div>
      )}

      {items.length === 0 ? (
        <div className="empty">
          Nothing dictated yet.
          <br />
          Hold <kbd>{hotkeyLabel(settings?.hotkey)}</kbd> anywhere and speak.
        </div>
      ) : filtered.length === 0 ? (
        <div className="empty">
          No dictations match your current filters.
          <br />
          <button
            className="ghost"
            style={{ marginTop: 10 }}
            onClick={clearFilters}
          >
            Clear filters
          </button>
        </div>
      ) : (
        <ul className="list">
          {filtered.map((d) => (
            <li key={d.id}>
              <div className="dictation-text">{d.text}</div>
              <div className="meta">
                <span>{new Date(d.createdAt).toLocaleString()}</span>
                {d.targetApp && <span>{d.targetApp}</span>}
                {d.latencyMs !== null && <span>{d.latencyMs} ms</span>}
                {!d.injectedOk && (
                  <span style={{ color: "var(--danger)", fontWeight: 550 }}>
                    insert failed
                  </span>
                )}
                <span className="meta-actions">
                  <button
                    className="ghost"
                    style={{ padding: "2px 8px", fontSize: 12 }}
                    onClick={() => copyItem(d)}
                  >
                    {copiedId === d.id ? "Copied" : "Copy"}
                  </button>
                  <button
                    className="ghost"
                    style={{ padding: "2px 8px", fontSize: 12 }}
                    onClick={() => remove(d.id)}
                  >
                    Delete
                  </button>
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function hotkeyLabel(hotkey: string | undefined): string {
  switch (hotkey) {
    case "RightAlt":
      return "Right Alt";
    case "RightShift":
      return "Right Shift";
    case "F24":
      return "F24";
    default:
      return "Right Ctrl";
  }
}
