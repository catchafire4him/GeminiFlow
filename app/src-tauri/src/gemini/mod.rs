pub mod batch;
pub mod live;
pub mod notes;

pub const BATCH_MODEL: &str = "gemini-transcribe-1";
pub const LIVE_MODEL: &str = "gemini-transcribe-live-1";

/// Fallback structuring model, used only if the setting is somehow unreadable.
/// The configured default lives in `settings.rs`.
pub const NOTES_MODEL: &str = "gemini-3.7-flash";

/// Owner domain terms seeded into custom vocabulary (editable in Dictation).
pub const OWNER_VOCABULARY: &[&str] = &[
    "AiProConstruct",
    "Neon",
    "Hydrogen",
    "Carbon",
    "takeoff",
    "Tingler",
    "Chaosfire",
    "Antigravity",
    "T3",
    "Pip",
    "Ajay",
];

/// Seed terms so a fresh install biases toward the words a coding dictation
/// tool mangles most. Editable in the Dictation view.
pub fn starter_vocabulary() -> Vec<String> {
    let mut terms: Vec<String> = [
        "Tauri", "WASAPI", "cpal", "useCallback", "useEffect", "useState",
        "TypeScript", "Rust", "cargo", "async", "await", "struct", "enum",
        "SQLite", "GeminiFlow", "Gemini", "webhook", "middleware", "npm",
        "JSON", "API", "CSS", "SVG", "CLI", "repo", "commit", "refactor",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for term in OWNER_VOCABULARY {
        terms.push((*term).to_string());
    }
    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_models_are_transcribe_1() {
        assert_eq!(BATCH_MODEL, "gemini-transcribe-1");
        assert_eq!(LIVE_MODEL, "gemini-transcribe-live-1");
    }

    #[test]
    fn starter_vocabulary_includes_owner_terms() {
        let vocab = starter_vocabulary();
        for term in OWNER_VOCABULARY {
            assert!(
                vocab.iter().any(|t| t == term),
                "missing owner term: {term}"
            );
        }
        assert!(vocab.len() <= 1000);
    }
}
