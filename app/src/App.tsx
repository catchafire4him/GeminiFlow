import { useEffect, useState } from "react";
import { Home } from "./routes/Home";
import { Notes } from "./routes/Notes";
import { DictationView } from "./routes/Dictation";
import { SettingsView } from "./routes/Settings";
import { Diagnostics } from "./routes/Diagnostics";
import {
  api,
  onSettingsChanged,
  onStatus,
  type Settings,
  type StatusEvent,
} from "./lib/api";
import { useWindowHotkeys } from "./lib/useWindowHotkeys";

type Tab = "home" | "notes" | "dictation" | "settings" | "diagnostics";

const TABS: { id: Tab; label: string }[] = [
  { id: "home", label: "Home" },
  { id: "notes", label: "Notes" },
  { id: "dictation", label: "Dictation" },
  { id: "settings", label: "Settings" },
  { id: "diagnostics", label: "Diagnostics" },
];

export function App() {
  const [tab, setTab] = useState<Tab>("home");
  const [settings, setSettings] = useState<Settings | null>(null);
  const [startupWarning, setStartupWarning] = useState<string | null>(null);
  const [status, setStatus] = useState<StatusEvent>({
    state: "idle",
    detail: null,
    partial: null,
  });

  const dictating =
    status.state === "arming" || status.state === "recording";

  // The global hook is not called while this window has focus, so the UI
  // forwards the same keys to the engine.
  useWindowHotkeys(settings, dictating);

  useEffect(() => {
    api.getSettings().then(setSettings).catch(() => {});
    api.getState().then(setStatus).catch(() => {});
    api.getStartupWarning().then(setStartupWarning).catch(() => {});
    const unlistenStatus = onStatus(setStatus);
    const unlistenSettings = onSettingsChanged((next) => {
      setSettings(next);
      setStartupWarning(null);
    });
    return () => {
      unlistenStatus.then((fn) => fn()).catch(() => {});
      unlistenSettings.then((fn) => fn()).catch(() => {});
    };
  }, []);

  return (
    <div className="shell">
      <header className="topbar">
        <div className="brand">
          <span className="brand-dot" />
          GeminiFlow
        </div>

        <span className="status" data-state={status.state}>
          <span className="pip" />
          {status.partial ?? labelFor(status)}
        </span>

        <nav aria-label="Sections">
          {TABS.map((t) => (
            <button
              key={t.id}
              data-active={tab === t.id}
              onClick={() => setTab(t.id)}
            >
              {t.label}
            </button>
          ))}
        </nav>
      </header>

      {startupWarning && (
        <div className="error-bar" role="alert">
          <span className="error-mark" aria-hidden>
            !
          </span>
          <span>{startupWarning}</span>
          <button
            className="error-dismiss"
            aria-label="Dismiss"
            onClick={() => {
              setStartupWarning(null);
              api.dismissStartupWarning().catch(() => {});
            }}
          >
            ×
          </button>
        </div>
      )}

      {(status.state === "error" || status.state === "hookDead") &&
        status.detail && (
          <div className="error-bar" role="alert">
            <span className="error-mark" aria-hidden>
              !
            </span>
            <span>{status.detail}</span>
            {status.state === "error" && (
              <button
                className="error-dismiss"
                aria-label="Dismiss"
                onClick={() =>
                  setStatus({ state: "idle", detail: null, partial: null })
                }
              >
                ×
              </button>
            )}
          </div>
        )}

      {tab === "home" && <Home />}
      {tab === "notes" && <Notes />}
      {tab === "dictation" && <DictationView />}
      {tab === "settings" && <SettingsView />}
      {tab === "diagnostics" && <Diagnostics />}
    </div>
  );
}

function labelFor(status: StatusEvent): string {
  // Errors and hook-dead details are shown in full in the bar below, not squeezed into the pill.
  if (status.state === "error") return "Error";
  if (status.state === "hookDead") return "Not ready";
  if (status.detail) return status.detail;
  switch (status.state) {
    case "idle":
      return "Ready";
    case "arming":
      return "Starting…";
    case "recording":
      return "Listening";
    case "finalizing":
      return "Transcribing";
    case "injecting":
      return "Inserting";
    case "callRecording":
      return "Recording call";
    case "noteRecording":
      return "Recording note";
    case "noteProcessing":
      return "Writing up note";
  }
}
