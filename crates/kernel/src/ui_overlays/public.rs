//! The public pages' texts (bo-public-pages, ADR 030 decision 13): the pages people see before they sign in. Each
//! page has a title, a text and, where it has one, a button, as core labels `public.<page>.<part>`
//! (`packs/core/i18n/public.<lang>.yaml`). A tenant rewords them like any text, through the overlay's draft and
//! publish. The words are all a tenant changes: when a page shows, its links, times and checks are the kernel's and
//! the identity provider's, never text.

/// The label prefix of every public page text.
pub const PREFIX: &str = "public.";

/// A public page: its id and whether it has a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicPage {
    pub id: &'static str,
    pub button: bool,
}

/// The public pages, in the order the console lists them.
pub const PAGES: &[PublicPage] = &[
    PublicPage {
        id: "join",
        button: true,
    },
    PublicPage {
        id: "accepted",
        button: true,
    },
    PublicPage {
        id: "link_expired",
        button: false,
    },
    PublicPage {
        id: "password_reset",
        button: true,
    },
    PublicPage {
        id: "maintenance",
        button: false,
    },
    PublicPage {
        id: "space_closed",
        button: false,
    },
];

impl PublicPage {
    /// The page's parts (`title`, `text`, then `button` where it has one) with their label keys.
    pub fn parts(&self) -> Vec<(&'static str, String)> {
        let mut parts = vec!["title", "text"];
        if self.button {
            parts.push("button");
        }
        parts
            .into_iter()
            .map(|p| (p, format!("{PREFIX}{}.{p}", self.id)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every part of every page is a core label in English and French, and no other `public.` label exists: a page
    /// the console lists always has its words, and a stray text never sits unlisted.
    #[test]
    fn every_public_text_is_declared_once_in_each_language() {
        let m = manifest::tutoring();
        let want: Vec<String> = PAGES
            .iter()
            .flat_map(|p| p.parts())
            .map(|(_, k)| k)
            .collect();
        for k in &want {
            assert!(
                m.labels.contains_key(k),
                "public pages: {k} has no English text"
            );
            let fr = m.translations.get("fr").and_then(|t| t.get(k));
            assert!(
                fr.is_some_and(|fr| fr != &m.labels[k]),
                "public pages: {k} has no French text of its own"
            );
        }
        let mut have: Vec<&String> = m.labels.keys().filter(|k| k.starts_with(PREFIX)).collect();
        have.sort();
        let mut want_sorted: Vec<&String> = want.iter().collect();
        want_sorted.sort();
        assert_eq!(
            have, want_sorted,
            "public pages: a public. label no page lists"
        );
    }
}
