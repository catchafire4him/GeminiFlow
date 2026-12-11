//! SQLite persistence under %APPDATA%/GeminiFlow.
//!
//! The schema carries the M3 tables (notes, calls) from the start so adding
//! them later is not a migration. M1 only writes `dictations`, `vocab_terms`
//! and `settings`.

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use rusqlite::{params, Connection};
use serde::Serialize;

pub struct Store {
    conn: Mutex<Connection>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Dictation {
    pub id: i64,
    pub text: String,
    pub target_app: Option<String>,
    pub latency_ms: Option<i64>,
    pub injected_ok: bool,
    pub created_at: String,
}

/// What the structuring model returns, before it is persisted.
#[derive(Debug, Default, Clone, serde::Deserialize)]
pub struct NoteDraft {
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub takeaways: Vec<String>,
    #[serde(default)]
    pub action_items: Vec<String>,
    #[serde(default)]
    pub notable: String,
    /// Call-only. Empty for ordinary notes.
    #[serde(default)]
    pub counterparty: String,
    #[serde(default)]
    pub inferred: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ActionItem {
    pub id: i64,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OpenActionItem {
    pub id: i64,
    pub note_id: i64,
    pub note_title: String,
    pub note_kind: String,
    pub note_created_at: String,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub summary: String,
    pub notable: String,
    pub transcript: String,
    pub created_at: String,
    pub duration_ms: Option<i64>,
    pub audio_path: Option<String>,
    /// 'note' or 'call'.
    pub kind: String,
    pub counterparty: String,
    pub inferred: Vec<String>,
    pub open_questions: Vec<String>,
    /// True when structuring failed and only the raw transcript was saved.
    /// The note is still usable and can be summarised later.
    pub needs_summary: bool,
    pub takeaways: Vec<String>,
    pub action_items: Vec<ActionItem>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NoteSummary {
    pub id: i64,
    pub title: String,
    pub created_at: String,
    pub duration_ms: Option<i64>,
    pub kind: String,
    pub action_count: i64,
    pub action_done: i64,
}

pub fn recordings_dir() -> Result<PathBuf> {
    let dir = data_dir()?.join("recordings");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn data_dir() -> Result<PathBuf> {
    let dir = dirs::data_dir()
        .ok_or_else(|| anyhow!("could not locate %APPDATA%"))?
        .join("GeminiFlow");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// What happened during one dictation, stored alongside the text.
///
/// Written for every dictation rather than only failures: a slow or wrong
/// one is only recognisable against the shape of the normal ones.
pub struct DictationDiagnostics {
    pub audio_seconds: f64,
    /// Loudest sample, 0.0-1.0. Distinguishes a quiet microphone from a
    /// model that misheard perfectly good audio.
    pub peak: f64,
    /// live-final, live-interim or batch. Only the first and last are
    /// smart-formatted, so this also explains surviving filler words.
    pub source: String,
    /// Milliseconds spent getting the text, however it was obtained.
    pub transcribe_ms: i64,
    /// Live was tried and did not produce usable text.
    pub fell_back: bool,
    /// Retained audio, when that setting is on.
    pub audio_path: Option<String>,
}

impl Store {
    pub fn open() -> Result<Store> {
        let path = data_dir()?.join("geminiflow.db");
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Store {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Store> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Store {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS vocab_terms (
                id      INTEGER PRIMARY KEY AUTOINCREMENT,
                term    TEXT NOT NULL UNIQUE,
                enabled INTEGER NOT NULL DEFAULT 1
            );

            -- kind: 'dictation' | 'note' | 'call'
            CREATE TABLE IF NOT EXISTS recordings (
                id             INTEGER PRIMARY KEY AUTOINCREMENT,
                kind           TEXT NOT NULL,
                created_at     TEXT NOT NULL,
                duration_ms    INTEGER,
                audio_path     TEXT,
                sample_rate    INTEGER,
                source         TEXT,
                speakerphone   INTEGER NOT NULL DEFAULT 0,
                prebuffered_ms INTEGER NOT NULL DEFAULT 0,
                stop_reason    TEXT
            );

            CREATE TABLE IF NOT EXISTS dictations (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                recording_id INTEGER REFERENCES recordings(id) ON DELETE SET NULL,
                text         TEXT NOT NULL,
                target_app   TEXT,
                injected_ok  INTEGER NOT NULL DEFAULT 1,
                latency_ms   INTEGER,
                created_at   TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_dictations_created
                ON dictations(created_at DESC);

            CREATE TABLE IF NOT EXISTS notes (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                recording_id INTEGER REFERENCES recordings(id) ON DELETE SET NULL,
                kind         TEXT NOT NULL DEFAULT 'note',
                title        TEXT NOT NULL,
                summary      TEXT NOT NULL DEFAULT '',
                notable      TEXT NOT NULL DEFAULT '',
                transcript   TEXT NOT NULL DEFAULT '',
                created_at   TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_notes_created ON notes(created_at DESC);

            CREATE TABLE IF NOT EXISTS takeaways (
                id       INTEGER PRIMARY KEY AUTOINCREMENT,
                note_id  INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                text     TEXT NOT NULL,
                position INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS action_items (
                id       INTEGER PRIMARY KEY AUTOINCREMENT,
                note_id  INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                text     TEXT NOT NULL,
                done     INTEGER NOT NULL DEFAULT 0,
                position INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS usage (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                day          TEXT NOT NULL,
                model        TEXT NOT NULL,
                seconds      REAL NOT NULL DEFAULT 0,
                est_cost_usd REAL NOT NULL DEFAULT 0
            );
            "#,
        )?;

        // Added after the notes table shipped. CREATE TABLE IF NOT EXISTS will
        // not alter an existing table, so this needs its own ALTER; an error
        // here just means the column is already present.
        for stmt in [
            "ALTER TABLE notes ADD COLUMN needs_summary INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE notes ADD COLUMN counterparty TEXT NOT NULL DEFAULT ''",
            // kind: takeaway | inferred | open_question. Calls need all three;
            // ordinary notes only ever write takeaways.
            "ALTER TABLE takeaways ADD COLUMN kind TEXT NOT NULL DEFAULT 'takeaway'",
            // Per-dictation diagnostics. Added so an intermittent fault is a
            // query over a few hundred rows rather than a read through the
            // log. Nullable throughout: rows written before this shipped have
            // no answer, and pretending they do with a default would be worse
            // than admitting it.
            "ALTER TABLE dictations ADD COLUMN audio_seconds REAL",
            "ALTER TABLE dictations ADD COLUMN peak REAL",
            // live-final | live-interim | batch
            "ALTER TABLE dictations ADD COLUMN source TEXT",
            "ALTER TABLE dictations ADD COLUMN transcribe_ms INTEGER",
            "ALTER TABLE dictations ADD COLUMN fell_back INTEGER",
            "ALTER TABLE dictations ADD COLUMN audio_path TEXT",
        ] {
            let _ = conn.execute(stmt, []);
        }

        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn vocabulary(&self) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT term FROM vocab_terms WHERE enabled = 1 ORDER BY id")
        else {
            return Vec::new();
        };
        stmt.query_map([], |row| row.get::<_, String>(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn set_vocabulary(&self, terms: &[String]) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM vocab_terms", [])?;
        {
            let mut stmt =
                tx.prepare("INSERT OR IGNORE INTO vocab_terms (term) VALUES (?1)")?;
            // The API caps custom vocabulary at 1,000 terms.
            for term in terms.iter().take(1000) {
                let trimmed = term.trim();
                if !trimmed.is_empty() {
                    stmt.execute(params![trimmed])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Appends any missing terms without removing existing ones, respecting
    /// the API's 1,000-term cap.
    pub fn merge_vocabulary(&self, terms: &[&str]) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let existing: i64 = conn
            .query_row("SELECT COUNT(*) FROM vocab_terms", [], |r| r.get(0))
            .unwrap_or(0);
        let remaining = (1000 - existing).max(0) as usize;
        if remaining == 0 {
            return Ok(());
        }
        let tx = conn.transaction()?;
        {
            let mut stmt =
                tx.prepare("INSERT OR IGNORE INTO vocab_terms (term) VALUES (?1)")?;
            let mut added = 0usize;
            for term in terms {
                if added >= remaining {
                    break;
                }
                let trimmed = term.trim();
                if !trimmed.is_empty() && stmt.execute(params![trimmed])? > 0 {
                    added += 1;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn insert_dictation(
        &self,
        text: &str,
        target_app: Option<&str>,
        latency_ms: Option<i64>,
        injected_ok: bool,
        diag: &DictationDiagnostics,
    ) -> Result<Dictation> {
        let created_at = chrono::Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO dictations
                 (text, target_app, injected_ok, latency_ms, created_at,
                  audio_seconds, peak, source, transcribe_ms, fell_back, audio_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                text,
                target_app,
                injected_ok as i32,
                latency_ms,
                created_at,
                diag.audio_seconds,
                diag.peak,
                diag.source,
                diag.transcribe_ms,
                diag.fell_back as i32,
                diag.audio_path,
            ],
        )?;
        Ok(Dictation {
            id: conn.last_insert_rowid(),
            text: text.to_string(),
            target_app: target_app.map(str::to_string),
            latency_ms,
            injected_ok,
            created_at,
        })
    }

    /// Deletes dictation audio older than `days`, leaving the rows alone.
    ///
    /// The text is the valuable part and costs almost nothing to keep; the
    /// audio is the part that grows without bound, and it is only there to
    /// settle "did the model mishear, or did we send it something bad".
    /// That question has a short shelf life.
    pub fn prune_dictation_audio(&self, days: i64) -> usize {
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(days.max(1)))
            .to_rfc3339();
        let Ok(conn) = self.conn.lock() else { return 0 };

        let Ok(mut stmt) = conn.prepare(
            "SELECT id, audio_path FROM dictations
             WHERE audio_path IS NOT NULL AND created_at < ?1",
        ) else {
            return 0;
        };
        let rows: Vec<(i64, String)> = stmt
            .query_map(params![cutoff], |row| Ok((row.get(0)?, row.get(1)?)))
            .map(|r| r.filter_map(Result::ok).collect())
            .unwrap_or_default();
        drop(stmt);

        let mut removed = 0usize;
        for (id, path) in rows {
            // Clear the column even if the file was already gone, so a
            // missing file is not rediscovered on every launch.
            match std::fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    crate::logln!("[store] could not delete {path}: {e}");
                    continue;
                }
            }
            let _ = conn.execute(
                "UPDATE dictations SET audio_path = NULL WHERE id = ?1",
                params![id],
            );
        }
        removed
    }

    pub fn list_dictations(&self, limit: i64) -> Vec<Dictation> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, text, target_app, latency_ms, injected_ok, created_at
             FROM dictations ORDER BY id DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit], |row| {
            Ok(Dictation {
                id: row.get(0)?,
                text: row.get(1)?,
                target_app: row.get(2)?,
                latency_ms: row.get(3)?,
                injected_ok: row.get::<_, i32>(4)? != 0,
                created_at: row.get(5)?,
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    pub fn delete_dictation(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM dictations WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn insert_note(
        &self,
        draft: &NoteDraft,
        transcript: &str,
        audio_path: Option<&str>,
        duration_ms: i64,
        needs_summary: bool,
        kind: &str,
        speakerphone: bool,
        prebuffered_ms: i64,
    ) -> Result<Note> {
        let created_at = chrono::Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute(
            "INSERT INTO recordings (kind, created_at, duration_ms, audio_path, sample_rate,
                                     source, speakerphone, prebuffered_ms)
             VALUES (?1, ?2, ?3, ?4, 16000, 'mic', ?5, ?6)",
            params![
                kind,
                created_at,
                duration_ms,
                audio_path,
                speakerphone as i32,
                prebuffered_ms
            ],
        )?;
        let recording_id = tx.last_insert_rowid();

        tx.execute(
            "INSERT INTO notes (recording_id, kind, title, summary, notable, transcript,
                                created_at, needs_summary, counterparty)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                recording_id,
                kind,
                draft.title,
                draft.summary,
                draft.notable,
                transcript,
                created_at,
                needs_summary as i32,
                draft.counterparty
            ],
        )?;
        let note_id = tx.last_insert_rowid();

        {
            let mut stmt = tx.prepare(
                "INSERT INTO takeaways (note_id, text, position, kind)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (i, text) in draft.takeaways.iter().enumerate() {
                stmt.execute(params![note_id, text, i as i64, "takeaway"])?;
            }
            for (i, text) in draft.inferred.iter().enumerate() {
                stmt.execute(params![note_id, text, i as i64, "inferred"])?;
            }
            for (i, text) in draft.open_questions.iter().enumerate() {
                stmt.execute(params![note_id, text, i as i64, "open_question"])?;
            }
        }
        {
            let mut stmt = tx.prepare(
                "INSERT INTO action_items (note_id, text, position) VALUES (?1, ?2, ?3)",
            )?;
            for (i, text) in draft.action_items.iter().enumerate() {
                stmt.execute(params![note_id, text, i as i64])?;
            }
        }

        tx.commit()?;
        drop(conn);

        self.note(note_id)
            .ok_or_else(|| anyhow!("note vanished immediately after being written"))
    }

    pub fn note(&self, id: i64) -> Option<Note> {
        let conn = self.conn.lock().ok()?;

        let mut note = conn
            .query_row(
                "SELECT n.id, n.title, n.summary, n.notable, n.transcript, n.created_at,
                        r.duration_ms, r.audio_path, n.needs_summary, n.kind, n.counterparty
                 FROM notes n LEFT JOIN recordings r ON r.id = n.recording_id
                 WHERE n.id = ?1",
                params![id],
                |row| {
                    Ok(Note {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        summary: row.get(2)?,
                        notable: row.get(3)?,
                        transcript: row.get(4)?,
                        created_at: row.get(5)?,
                        duration_ms: row.get(6)?,
                        audio_path: row.get(7)?,
                        needs_summary: row.get::<_, i32>(8)? != 0,
                        kind: row.get(9)?,
                        counterparty: row.get(10)?,
                        inferred: Vec::new(),
                        open_questions: Vec::new(),
                        takeaways: Vec::new(),
                        action_items: Vec::new(),
                    })
                },
            )
            .ok()?;

        if let Ok(mut stmt) = conn.prepare(
            "SELECT text, kind FROM takeaways WHERE note_id = ?1 ORDER BY position, id",
        ) {
            if let Ok(rows) = stmt.query_map(params![id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for (text, kind) in rows.flatten() {
                    match kind.as_str() {
                        "inferred" => note.inferred.push(text),
                        "open_question" => note.open_questions.push(text),
                        _ => note.takeaways.push(text),
                    }
                }
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, text, done FROM action_items WHERE note_id = ?1 ORDER BY position, id",
        ) {
            note.action_items = stmt
                .query_map(params![id], |row| {
                    Ok(ActionItem {
                        id: row.get(0)?,
                        text: row.get(1)?,
                        done: row.get::<_, i32>(2)? != 0,
                    })
                })
                .map(|rows| rows.filter_map(Result::ok).collect())
                .unwrap_or_default();
        }

        Some(note)
    }

    /// Summary rows for the sidebar; full detail is loaded per note.
    pub fn list_notes(&self, limit: i64) -> Vec<NoteSummary> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT n.id, n.title, n.created_at, r.duration_ms, n.kind,
                    (SELECT COUNT(*) FROM action_items a WHERE a.note_id = n.id),
                    (SELECT COUNT(*) FROM action_items a WHERE a.note_id = n.id AND a.done = 1)
             FROM notes n LEFT JOIN recordings r ON r.id = n.recording_id
             ORDER BY n.id DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit], |row| {
            Ok(NoteSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                duration_ms: row.get(3)?,
                kind: row.get(4)?,
                action_count: row.get(5)?,
                action_done: row.get(6)?,
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    /// Fills in a summary that failed at record time.
    pub fn apply_summary(&self, id: i64, draft: &NoteDraft) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute(
            "UPDATE notes SET title = ?2, summary = ?3, notable = ?4, counterparty = ?5,
                              needs_summary = 0
             WHERE id = ?1",
            params![id, draft.title, draft.summary, draft.notable, draft.counterparty],
        )?;
        tx.execute("DELETE FROM takeaways WHERE note_id = ?1", params![id])?;
        tx.execute("DELETE FROM action_items WHERE note_id = ?1", params![id])?;

        {
            let mut stmt = tx.prepare(
                "INSERT INTO takeaways (note_id, text, position, kind)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (i, text) in draft.takeaways.iter().enumerate() {
                stmt.execute(params![id, text, i as i64, "takeaway"])?;
            }
            for (i, text) in draft.inferred.iter().enumerate() {
                stmt.execute(params![id, text, i as i64, "inferred"])?;
            }
            for (i, text) in draft.open_questions.iter().enumerate() {
                stmt.execute(params![id, text, i as i64, "open_question"])?;
            }
        }
        {
            let mut stmt = tx.prepare(
                "INSERT INTO action_items (note_id, text, position) VALUES (?1, ?2, ?3)",
            )?;
            for (i, text) in draft.action_items.iter().enumerate() {
                stmt.execute(params![id, text, i as i64])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn transcript_of(&self, id: i64) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT transcript FROM notes WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .ok()
    }

    pub fn set_action_done(&self, id: i64, done: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE action_items SET done = ?2 WHERE id = ?1",
            params![id, done as i32],
        )?;
        Ok(())
    }

    pub fn list_open_action_items(&self, limit: i64) -> Vec<OpenActionItem> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT a.id, a.note_id, n.title, n.kind, n.created_at, a.text, a.done
             FROM action_items a
             JOIN notes n ON n.id = a.note_id
             WHERE a.done = 0
             ORDER BY n.created_at DESC, a.position ASC, a.id ASC
             LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit], |row| {
            Ok(OpenActionItem {
                id: row.get(0)?,
                note_id: row.get(1)?,
                note_title: row.get(2)?,
                note_kind: row.get(3)?,
                note_created_at: row.get(4)?,
                text: row.get(5)?,
                done: row.get::<_, i32>(6)? != 0,
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        // Logged because notes disappearing with no record of why is a bad
        // place to end up, and we have been there.
        crate::logln!("[data] deleting note {id}");
        let conn = self.conn.lock().unwrap();

        // Remove the audio file too; leaving orphans behind would quietly fill
        // the disk over months of use.
        if let Ok(path) = conn.query_row(
            "SELECT r.audio_path FROM notes n JOIN recordings r ON r.id = n.recording_id
             WHERE n.id = ?1",
            params![id],
            |row| row.get::<_, Option<String>>(0),
        ) {
            if let Some(path) = path {
                // Was silently ignored, which let deleted notes leave their
                // audio behind and the folder grow without bound. Observed:
                // eight orphans after deleting eight notes.
                match std::fs::remove_file(&path) {
                    Ok(()) => crate::logln!("[data] removed audio {path}"),
                    Err(e) => crate::logln!("[data] could NOT remove audio {path}: {e}"),
                }
            }
        }

        conn.execute(
            "DELETE FROM recordings WHERE id = (SELECT recording_id FROM notes WHERE id = ?1)",
            params![id],
        )?;
        conn.execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Audio files the database still knows about. Anything on disk that is
    /// not in here is an orphan: a recording whose note no longer exists.
    pub fn known_audio_paths(&self) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT audio_path FROM recordings WHERE audio_path IS NOT NULL")
        else {
            return Vec::new();
        };
        stmt.query_map([], |row| row.get::<_, String>(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Recovery keeps the original recording time rather than stamping
    /// everything with the moment of the import, so restored notes sort back
    /// into place instead of arriving as a block of "now".
    pub fn set_note_created(&self, id: i64, created_at: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET created_at = ?2 WHERE id = ?1",
            params![id, created_at],
        )?;
        conn.execute(
            "UPDATE recordings SET created_at = ?2
              WHERE id = (SELECT recording_id FROM notes WHERE id = ?1)",
            params![id, created_at],
        )?;
        Ok(())
    }

    pub fn counts(&self) -> (i64, i64) {
        let Ok(conn) = self.conn.lock() else {
            return (0, 0);
        };
        let dictations = conn
            .query_row("SELECT COUNT(*) FROM dictations", [], |r| r.get(0))
            .unwrap_or(0);
        let notes = conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))
            .unwrap_or(0);
        (dictations, notes)
    }

    pub fn clear_dictations(&self) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM dictations", [])?)
    }

    /// Removes every note, its recording row, and the audio file on disk.
    /// Orphaned .wav files would otherwise stay behind forever.
    pub fn delete_all_notes(&self) -> Result<usize> {
        let conn = self.conn.lock().unwrap();

        if let Ok(mut stmt) = conn.prepare(
            "SELECT r.audio_path FROM notes n JOIN recordings r ON r.id = n.recording_id",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, Option<String>>(0)) {
                for path in rows.flatten().flatten() {
                    if let Err(e) = std::fs::remove_file(&path) {
                        crate::logln!("[data] could NOT remove audio {path}: {e}");
                    }
                }
            }
        }

        conn.execute(
            "DELETE FROM recordings WHERE id IN (SELECT recording_id FROM notes)",
            [],
        )?;
        Ok(conn.execute("DELETE FROM notes", [])?)
    }

    /// Startup sweep. `days == 0` keeps everything.
    pub fn prune(&self, days: i64) -> Result<usize> {
        if days <= 0 {
            return Ok(0);
        }
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
        let conn = self.conn.lock().unwrap();
        let removed = conn.execute(
            "DELETE FROM dictations WHERE created_at < ?1",
            params![cutoff],
        )?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_open_action_items_returns_only_unchecked_with_note_context() {
        let store = Store::open_in_memory().unwrap();
        let draft = NoteDraft {
            title: "Sprint Review".into(),
            action_items: vec!["Ship UI pass".into(), "Already done".into()],
            ..Default::default()
        };
        let note = store
            .insert_note(&draft, "transcript", None, 5000, false, "note", false, 0)
            .unwrap();
        let done_id = note.action_items[1].id;
        store.set_action_done(done_id, true).unwrap();

        let open = store.list_open_action_items(50);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].note_id, note.id);
        assert_eq!(open[0].note_title, "Sprint Review");
        assert_eq!(open[0].note_kind, "note");
        assert_eq!(open[0].text, "Ship UI pass");
        assert!(!open[0].done);
    }
}
