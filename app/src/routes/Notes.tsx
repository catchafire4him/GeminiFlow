import { useCallback, useEffect, useMemo, useState } from "react";
import {
  api,
  noteToMarkdown,
  onNote,
  onSummaryStatus,
  type Note,
  type NoteSummary,
  type OpenActionItem,
  type Settings,
} from "../lib/api";
import { AudioPlayer } from "../components/AudioPlayer";

type NotesViewMode = "recordings" | "actions";
type KindFilter = "all" | "note" | "call";

export function Notes() {
  const [viewMode, setViewMode] = useState<NotesViewMode>("recordings");
  const [list, setList] = useState<NoteSummary[]>([]);
  const [openActions, setOpenActions] = useState<OpenActionItem[]>([]);
  const [selected, setSelected] = useState<Note | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [retrying, setRetrying] = useState(false);

  // Filters for recordings list
  const [query, setQuery] = useState("");
  const [kindFilter, setKindFilter] = useState<KindFilter>("all");
  const [openOnly, setOpenOnly] = useState(false);

  // Filters for open action items view
  const [actionQuery, setActionQuery] = useState("");
  const [actionKind, setActionKind] = useState<KindFilter>("all");

  // Distinguishes "still working on it" from "it gave up", which the
  // needsSummary flag alone cannot express.
  const [summaryState, setSummaryState] = useState<
    Record<number, "summarising" | "failed">
  >({});

  const refreshOpenActions = useCallback(async () => {
    try {
      setOpenActions(await api.listOpenActionItems(500));
    } catch {
      // ignore if backend not ready
    }
  }, []);

  const refresh = useCallback(
    async (selectId?: number) => {
      const [rows] = await Promise.all([
        api.listNotes(200),
        refreshOpenActions(),
      ]);
      setList(rows);
      const id = selectId ?? rows[0]?.id;
      if (id === undefined) {
        setSelected(null);
        return;
      }
      setSelected(await api.getNote(id));
    },
    [refreshOpenActions]
  );

  useEffect(() => {
    refresh().catch(() => {});
    api.getSettings().then(setSettings).catch(() => {});

    // Notes arrive twice: once when the transcript is saved, again when the
    // summary lands. The second must update the row in place rather than
    // adding a duplicate.
    const un = onNote((note) => {
      const row = {
        id: note.id,
        title: note.title,
        createdAt: note.createdAt,
        durationMs: note.durationMs,
        kind: note.kind,
        actionCount: note.actionItems.length,
        actionDone: note.actionItems.filter((a) => a.done).length,
      };
      setList((prev) =>
        prev.some((n) => n.id === note.id)
          ? prev.map((n) => (n.id === note.id ? row : n))
          : [row, ...prev]
      );
      if (!note.needsSummary) {
        setSummaryState((prev) => {
          const next = { ...prev };
          delete next[note.id];
          return next;
        });
      }
      setSelected((current) =>
        current === null || current.id === note.id ? note : current
      );
      refreshOpenActions().catch(() => {});
    });
    const unStatus = onSummaryStatus((s) =>
      setSummaryState((prev) => ({ ...prev, [s.id]: s.state }))
    );

    return () => {
      un.then((f) => f()).catch(() => {});
      unStatus.then((f) => f()).catch(() => {});
    };
  }, [refresh, refreshOpenActions]);

  const filteredList = useMemo(() => {
    const q = query.trim().toLowerCase();
    return list.filter((n) => {
      if (kindFilter !== "all" && n.kind !== kindFilter) return false;
      if (openOnly && n.actionCount - n.actionDone <= 0) return false;
      if (q && !n.title.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [list, query, kindFilter, openOnly]);

  const filteredActions = useMemo(() => {
    const q = actionQuery.trim().toLowerCase();
    return openActions.filter((a) => {
      if (actionKind !== "all" && a.noteKind !== actionKind) return false;
      if (q) {
        const inText = a.text.toLowerCase().includes(q);
        const inNote = a.noteTitle.toLowerCase().includes(q);
        if (!inText && !inNote) return false;
      }
      return true;
    });
  }, [openActions, actionQuery, actionKind]);

  async function toggle(itemId: number, done: boolean) {
    if (!selected) return;
    const previous = selected;
    setError(null);
    // Optimistic: the checkbox should not lag behind a disk write.
    setSelected({
      ...selected,
      actionItems: selected.actionItems.map((a) =>
        a.id === itemId ? { ...a, done } : a
      ),
    });
    try {
      await api.setActionDone(itemId, done);
      setList((prev) =>
        prev.map((n) =>
          n.id === selected.id
            ? { ...n, actionDone: n.actionDone + (done ? 1 : -1) }
            : n
        )
      );
      refreshOpenActions().catch(() => {});
    } catch (e) {
      setSelected(previous);
      setError(`Could not update action item: ${e}`);
    }
  }

  async function completeOpenAction(item: OpenActionItem) {
    const prevOpen = openActions;
    setError(null);
    setOpenActions((prev) => prev.filter((a) => a.id !== item.id));
    try {
      await api.setActionDone(item.id, true);
      setList((prev) =>
        prev.map((n) =>
          n.id === item.noteId ? { ...n, actionDone: n.actionDone + 1 } : n
        )
      );
      setSelected((curr) =>
        curr && curr.id === item.noteId
          ? {
              ...curr,
              actionItems: curr.actionItems.map((a) =>
                a.id === item.id ? { ...a, done: true } : a
              ),
            }
          : curr
      );
    } catch (e) {
      setOpenActions(prevOpen);
      setError(`Could not update action item: ${e}`);
    }
  }

  async function openNoteById(noteId: number) {
    setError(null);
    try {
      const note = await api.getNote(noteId);
      setSelected(note);
      setViewMode("recordings");
    } catch (e) {
      setError(`Could not open note: ${e}`);
    }
  }

  async function remove(id: number) {
    setError(null);
    try {
      await api.deleteNote(id);
      const rest = list.filter((n) => n.id !== id);
      setList(rest);
      setSelected(rest.length ? await api.getNote(rest[0].id) : null);
      refreshOpenActions().catch(() => {});
    } catch (e) {
      setError(`Could not delete note: ${e}`);
    }
  }

  function flash(message: string) {
    setToast(message);
    setTimeout(() => setToast(null), 2400);
  }

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="notes-mode-bar">
        <div className="subtabs" style={{ marginBottom: 0 }}>
          <button
            data-active={viewMode === "recordings"}
            onClick={() => setViewMode("recordings")}
          >
            Recordings ({list.length})
          </button>
          <button
            data-active={viewMode === "actions"}
            onClick={() => {
              setViewMode("actions");
              refreshOpenActions().catch(() => {});
            }}
          >
            Open action items ({openActions.length})
          </button>
        </div>
      </div>

      {viewMode === "actions" ? (
        <div className="card">
          <div className="section-head">
            <div>
              <h1>Open action items</h1>
              <p className="hint" style={{ marginBottom: 0 }}>
                Unchecked commitments across all notes and calls. Check one off
                here or open the source recording for full context.
              </p>
            </div>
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

          {openActions.length > 0 && (
            <div className="filter-bar">
              <input
                type="search"
                className="filter-search"
                value={actionQuery}
                onChange={(e) => setActionQuery(e.target.value)}
                placeholder="Search action items or note titles…"
                aria-label="Search open action items"
              />
              <div className="filter-pills">
                {(["all", "note", "call"] as KindFilter[]).map((k) => (
                  <button
                    key={k}
                    className={`filter-pill${actionKind === k ? " active" : ""}`}
                    onClick={() => setActionKind(k)}
                  >
                    {k === "all" ? "All" : k === "note" ? "Notes" : "Calls"}
                  </button>
                ))}
              </div>
            </div>
          )}

          {openActions.length === 0 ? (
            <div className="empty">
              All caught up — no open action items across your notes and calls.
            </div>
          ) : filteredActions.length === 0 ? (
            <div className="empty">
              No open action items match your filter.
              <br />
              <button
                className="ghost"
                style={{ marginTop: 10 }}
                onClick={() => {
                  setActionQuery("");
                  setActionKind("all");
                }}
              >
                Clear filter
              </button>
            </div>
          ) : (
            <ul className="list">
              {filteredActions.map((item) => (
                <li key={item.id} className="open-action-row">
                  <label className="open-action-check">
                    <input
                      type="checkbox"
                      checked={false}
                      onChange={() => completeOpenAction(item)}
                    />
                    <span>{item.text}</span>
                  </label>
                  <div className="meta" style={{ marginLeft: 26 }}>
                    <button
                      className="link-btn"
                      onClick={() => openNoteById(item.noteId)}
                    >
                      {item.noteKind === "call" && (
                        <span className="kind-badge">Call</span>
                      )}
                      {item.noteTitle}
                    </button>
                    <span>
                      {new Date(item.noteCreatedAt).toLocaleDateString(
                        undefined,
                        { month: "short", day: "numeric", year: "numeric" }
                      )}
                    </span>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </div>
      ) : (
        <div className="grid">
          <div className="card">
            <h2>Recordings</h2>
            {list.length > 0 && (
              <div className="sidebar-filters">
                <input
                  type="search"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder="Search notes & calls…"
                  aria-label="Search recordings"
                />
                <div className="filter-pills">
                  {(["all", "note", "call"] as KindFilter[]).map((k) => (
                    <button
                      key={k}
                      className={`filter-pill${kindFilter === k ? " active" : ""}`}
                      onClick={() => setKindFilter(k)}
                    >
                      {k === "all" ? "All" : k === "note" ? "Notes" : "Calls"}
                    </button>
                  ))}
                  <button
                    className={`filter-pill${openOnly ? " active" : ""}`}
                    onClick={() => setOpenOnly((v) => !v)}
                  >
                    Open actions
                  </button>
                </div>
              </div>
            )}

            {list.length === 0 ? (
              <div className="empty">
                No notes yet.
                <br />
                Press <kbd>{notesHotkeyLabel(settings?.notesHotkey)}</kbd> for a
                note, or <kbd>{callHotkeyLabel(settings?.callHotkey)}</kbd> for
                a phone call. Press again to stop.
              </div>
            ) : filteredList.length === 0 ? (
              <div className="empty">
                No recordings match your filter.
                <br />
                <button
                  className="ghost"
                  style={{ marginTop: 10 }}
                  onClick={() => {
                    setQuery("");
                    setKindFilter("all");
                    setOpenOnly(false);
                  }}
                >
                  Clear filters
                </button>
              </div>
            ) : (
              <ul className="list">
                {filteredList.map((n) => (
                  <li
                    key={n.id}
                    className={`note-row${selected?.id === n.id ? " selected" : ""}`}
                    onClick={async () => setSelected(await api.getNote(n.id))}
                  >
                    <div className="note-row-title">
                      {n.kind === "call" && (
                        <span className="kind-badge">Call</span>
                      )}
                      {n.title}
                    </div>
                    <div className="meta">
                      {summaryState[n.id] === "summarising" && (
                        <span className="summarising">
                          <span className="dot-spin" /> Summarising
                        </span>
                      )}
                      <span>{new Date(n.createdAt).toLocaleString()}</span>
                      {n.durationMs !== null && (
                        <span>{formatDuration(n.durationMs)}</span>
                      )}
                      {n.actionCount > 0 && (
                        <span>
                          {n.actionDone}/{n.actionCount} done
                        </span>
                      )}
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>

          {selected ? (
            <div className="card">
              {error && (
                <div className="banner" data-tone="warn" role="alert">
                  {error}
                </div>
              )}
              {toast && <div className="banner">{toast}</div>}

              {selected.needsSummary &&
                summaryState[selected.id] === "summarising" && (
                  <div className="banner">
                    <span className="dot-spin" style={{ marginRight: 8 }} />
                    <strong>Summarising…</strong> The transcript is saved. The
                    summary and action items will fill in when it finishes.
                  </div>
                )}

              {selected.needsSummary &&
                summaryState[selected.id] !== "summarising" && (
                  <div className="banner" data-tone="warn">
                    <strong>Not summarised yet.</strong> The transcript was
                    saved but the summariser was unavailable — often a temporary
                    spike.
                    <button
                      className="ghost"
                      style={{ marginLeft: 12, padding: "4px 10px" }}
                      disabled={retrying}
                      onClick={async () => {
                        setRetrying(true);
                        try {
                          const updated = await api.retryNoteSummary(
                            selected.id
                          );
                          if (updated) {
                            setSelected(updated);
                            setList((prev) =>
                              prev.map((n) =>
                                n.id === updated.id
                                  ? {
                                      ...n,
                                      title: updated.title,
                                      actionCount: updated.actionItems.length,
                                      actionDone: updated.actionItems.filter(
                                        (a) => a.done
                                      ).length,
                                    }
                                  : n
                              )
                            );
                            refreshOpenActions().catch(() => {});
                          }
                        } catch (e) {
                          flash(String(e));
                        } finally {
                          setRetrying(false);
                        }
                      }}
                    >
                      {retrying ? "Summarising…" : "Summarise now"}
                    </button>
                  </div>
                )}

              <div className="note-head">
                <h1 style={{ margin: 0 }}>
                  {selected.kind === "call" && (
                    <span className="kind-badge">Call</span>
                  )}
                  {selected.title}
                  {selected.counterparty && (
                    <span className="muted" style={{ fontWeight: 400 }}>
                      {" "}
                      — with {selected.counterparty}
                    </span>
                  )}
                </h1>
                <span className="muted">
                  {new Date(selected.createdAt).toLocaleDateString(undefined, {
                    month: "short",
                    day: "numeric",
                    year: "numeric",
                  })}
                </span>
              </div>

              {selected.summary && (
                <div className="summary-card">
                  <strong>Summary</strong>
                  <p style={{ margin: "6px 0 0" }}>{selected.summary}</p>
                </div>
              )}

              {selected.takeaways.length > 0 && (
                <>
                  <h2 style={{ marginTop: 22 }}>Key takeaways</h2>
                  <div className="chips">
                    {selected.takeaways.map((t, i) => (
                      <span className="chip" key={i}>
                        {t}
                      </span>
                    ))}
                  </div>
                </>
              )}

              <h2 style={{ marginTop: 22 }}>Action items</h2>
              {selected.actionItems.length === 0 ? (
                <p className="hint">Nothing was committed to in this note.</p>
              ) : (
                <ul className="checklist">
                  {selected.actionItems.map((a) => (
                    <li key={a.id}>
                      <label>
                        <input
                          type="checkbox"
                          checked={a.done}
                          onChange={(e) => toggle(a.id, e.target.checked)}
                        />
                        <span className={a.done ? "done" : ""}>{a.text}</span>
                      </label>
                    </li>
                  ))}
                </ul>
              )}

              {selected.openQuestions.length > 0 && (
                <>
                  <h2 style={{ marginTop: 22 }}>Check from memory</h2>
                  <p className="hint" style={{ marginBottom: 10 }}>
                    Points where you were clearly responding to something the
                    recording did not capture. Worth resolving while the call is
                    fresh.
                  </p>
                  <ul className="checklist">
                    {selected.openQuestions.map((q, i) => (
                      <li key={i}>
                        <span className="open-q">{q}</span>
                      </li>
                    ))}
                  </ul>
                </>
              )}

              {selected.inferred.length > 0 && (
                <>
                  <h2 style={{ marginTop: 22 }}>Inferred, not stated</h2>
                  <p className="hint" style={{ marginBottom: 10 }}>
                    Read out of your own words rather than heard directly. Treat
                    as a guess, not a record.
                  </p>
                  <ul className="checklist">
                    {selected.inferred.map((t, i) => (
                      <li key={i}>
                        <span className="inferred">{t}</span>
                      </li>
                    ))}
                  </ul>
                </>
              )}

              {selected.notable.trim() && (
                <>
                  <h2 style={{ marginTop: 22 }}>Notable</h2>
                  <pre className="notable">{selected.notable.trim()}</pre>
                </>
              )}

              {selected.audioPath && (
                <div style={{ marginTop: 22 }}>
                  <h2>Recording</h2>
                  <AudioPlayer noteId={selected.id} />
                </div>
              )}

              <details style={{ marginTop: 18 }}>
                <summary className="muted" style={{ cursor: "pointer" }}>
                  Full transcript
                </summary>
                <p className="hint" style={{ marginTop: 10, marginBottom: 0 }}>
                  {selected.transcript}
                </p>
              </details>

              <div className="note-actions">
                <button
                  className="ghost"
                  onClick={async () => {
                    try {
                      await navigator.clipboard.writeText(
                        noteToMarkdown(selected)
                      );
                      flash("Markdown copied.");
                    } catch (e) {
                      setError(`Could not copy Markdown: ${e}`);
                    }
                  }}
                >
                  Copy Markdown
                </button>
                <button
                  className="primary"
                  onClick={async () => {
                    try {
                      await api.sendToVsCode(noteToMarkdown(selected));
                      flash("Opened in VS Code.");
                    } catch (e) {
                      flash(String(e));
                    }
                  }}
                >
                  Send to VS Code
                </button>
                <button className="danger" onClick={() => remove(selected.id)}>
                  Delete
                </button>
              </div>
            </div>
          ) : (
            <div className="card">
              <div className="empty">Select a note, or record one.</div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function formatDuration(ms: number): string {
  const total = Math.round(ms / 1000);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function callHotkeyLabel(hotkey: string | undefined): string {
  switch (hotkey) {
    case "CtrlShiftK":
      return "Ctrl+Shift+K";
    case "CtrlShiftSemicolon":
      return "Ctrl+Shift+;";
    case "F22":
      return "F22";
    default:
      return "Ctrl+Shift+'";
  }
}

function notesHotkeyLabel(hotkey: string | undefined): string {
  switch (hotkey) {
    case "CtrlShiftQuote":
      return "Ctrl+Shift+'";
    case "F23":
      return "F23";
    default:
      return "Ctrl+Shift+;";
  }
}
