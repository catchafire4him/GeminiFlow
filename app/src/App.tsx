import { useEffect, useState } from "react";
import { Notes } from "./routes/Notes";
import { DictationView } from "./routes/Dictation";
import { SettingsView, type SettingsTab } from "./routes/Settings";
import {
  api,
  onSettingsChanged,
  onStatus,
  type Settings,
  type StatusEvent,
} from "./lib/api";
import { useWindowHotkeys } from "./lib/useWindowHotkeys";

type Tab = "dictation" | "notes" | "settings";

const TABS: { id: Tab; label: string }[] = [
  { id: "dictation", label: "Dictation" },
  { id: "notes", label: "Notes" },
  { id: "settings", label: "Settings" },
];

export function App() {
  const [tab, setTab] = useState<Tab>("dictation");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [settings, setSettings] = useState<Settings | null>(null);
  const [hasKey, setHasKey] = useState<boolean | null>(null);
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
    api.hasApiKey().then(setHasKey).catch(() => setHasKey(false));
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

  function openSettings(subTab: SettingsTab = "general") {
    setSettingsTab(subTab);
    setTab("settings");
  }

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

      {hasKey === false && tab !== "settings" && (
        <div className="banner api-key-banner" data-tone="warn" role="alert">
          <div>
            <strong>No API key set.</strong> Add a Gemini API key in Settings to
            enable dictation and notes.
          </div>
          <button
            className="primary"
            style={{ padding: "6px 12px", fontSize: 13 }}
            onClick={() => openSettings("general")}
          >
            Add API key
          </button>
        </div>
      )}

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

      {tab === "dictation" && (
        <DictationView
          settings={settings}
          onOpenVocabulary={() => openSettings("vocabulary")}
        />
      )}
      {tab === "notes" && <Notes />}
      {tab === "settings" && (
        <SettingsView
          activeTab={settingsTab}
          onTabChange={setSettingsTab}
          onApiKeyChange={setHasKey}
        />
      )}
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
