//! Built-in offline Markdown user documentation embedded into the `kraut` binary.
//! Shared by both the TUI `/help` Docs tab and the `kraut docs [topic]` CLI subcommand.

/// One embedded Markdown documentation page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinDoc {
    pub slug: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub markdown: &'static str,
}

/// All built-in user documentation guides compiled directly into `kraut`.
pub const BUILTIN_DOCS: &[BuiltinDoc] = &[
    BuiltinDoc {
        slug: "getting-started",
        title: "Getting Started",
        summary: "Install, first run, slash commands, and Claude Code compatibility",
        markdown: include_str!("../../../docs/guide/getting-started.md"),
    },
    BuiltinDoc {
        slug: "providers",
        title: "Providers & Keyring",
        summary: "32 providers, prefixes, OS keyring, --model auto, and Kev-0.6B",
        markdown: include_str!("../../../docs/guide/providers.md"),
    },
    BuiltinDoc {
        slug: "sessions-and-archive",
        title: "Sessions & Archive",
        summary: "Resume, fork, export, OpenCode/Kimi scanning, base64 dedup, GUI",
        markdown: include_str!("../../../docs/guide/sessions-and-archive.md"),
    },
    BuiltinDoc {
        slug: "usage-and-routing",
        title: "Usage & Retro",
        summary: "Color-coded provider/model cost breakdowns, retro analysis, caching",
        markdown: include_str!("../../../docs/guide/usage-and-routing.md"),
    },
    BuiltinDoc {
        slug: "search-and-sandbox",
        title: "Search & Sandbox",
        summary: "Brave/x402/CDP/DDG search, spend cap, Seatbelt & Bubblewrap",
        markdown: include_str!("../../../docs/guide/search-and-sandbox.md"),
    },
    BuiltinDoc {
        slug: "updates-and-signing",
        title: "Updates & PQC",
        summary: "Auto-update, rollback, SHA-384 verification, azlin-crypto Suite 4/3",
        markdown: include_str!("../../../docs/guide/updates-and-signing.md"),
    },
];

/// Finds a built-in doc by exact slug, index (1-based), or case-insensitive prefix/substring.
pub fn find_builtin_doc(query: &str) -> Option<&'static BuiltinDoc> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    if let Ok(idx) = q.parse::<usize>()
        && idx >= 1
        && idx <= BUILTIN_DOCS.len()
    {
        return BUILTIN_DOCS.get(idx - 1);
    }
    BUILTIN_DOCS
        .iter()
        .find(|d| d.slug == q)
        .or_else(|| {
            BUILTIN_DOCS
                .iter()
                .find(|d| d.slug.starts_with(&q) || d.title.to_ascii_lowercase().contains(&q))
        })
        .or_else(|| {
            BUILTIN_DOCS
                .iter()
                .find(|d| d.summary.to_ascii_lowercase().contains(&q))
        })
        .or_else(|| {
            BUILTIN_DOCS
                .iter()
                .find(|d| d.markdown.to_ascii_lowercase().contains(&q))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_docs_are_embedded_and_searchable() {
        assert_eq!(BUILTIN_DOCS.len(), 6);
        for d in BUILTIN_DOCS {
            assert!(!d.slug.is_empty());
            assert!(!d.title.is_empty());
            assert!(d.markdown.starts_with("# "));
        }
        assert_eq!(
            find_builtin_doc("providers").map(|d| d.slug),
            Some("providers")
        );
        assert_eq!(
            find_builtin_doc("3").map(|d| d.slug),
            Some("sessions-and-archive")
        );
        assert_eq!(
            find_builtin_doc("sha-384").map(|d| d.slug),
            Some("updates-and-signing")
        );
        assert!(find_builtin_doc("zzzz-nonexistent-topic").is_none());
    }
}
