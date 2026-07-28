use std::collections::HashSet;

use serde::Deserialize;
use url::Url;

/// A single ring member, parsed from an entry in the external `members.toml` file.
///
/// Order in the source file is significant: it defines the ring traversal order
/// used by `/next` and `/prev`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    /// Canonical site URL, as written in the source file (used for display and as the redirect target).
    pub url: String,
    pub description: Option<String>,
    pub owner: Option<String>,
    /// Normalized form of `url`, used as the identity key for `?site=` matching.
    pub key: String,
}

#[derive(Debug, Deserialize)]
struct MemberRaw {
    name: String,
    url: String,
    description: Option<String>,
    owner: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct MembersFile {
    #[serde(default)]
    members: Vec<MemberRaw>,
}

/// Normalizes a URL for identity comparison: lowercases scheme and host, strips
/// a trailing slash from the path. Returns an error if the string isn't a valid
/// absolute URL.
pub fn normalize_url(raw: &str) -> Result<String, url::ParseError> {
    let parsed = Url::parse(raw)?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let port = parsed
        .port()
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    let mut path = parsed.path().to_string();
    if path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    let query = parsed.query().map(|q| format!("?{q}")).unwrap_or_default();
    Ok(format!("{scheme}://{host}{port}{path}{query}"))
}

/// Parses a `members.toml` document into a validated, ordered list of members.
///
/// Entries with an unparseable URL are skipped (logged as a warning) rather than
/// aborting the whole file — one bad entry shouldn't take down the ring. Duplicate
/// URLs (by normalized key) are deduplicated, keeping the first occurrence.
pub fn parse_members_file(contents: &str) -> anyhow::Result<Vec<Member>> {
    let raw: MembersFile = toml::from_str(contents)?;

    let mut seen = HashSet::new();
    let mut members = Vec::with_capacity(raw.members.len());

    for entry in raw.members {
        let key = match normalize_url(&entry.url) {
            Ok(key) => key,
            Err(err) => {
                tracing::warn!(url = %entry.url, error = %err, "skipping member with invalid url");
                continue;
            }
        };

        if !seen.insert(key.clone()) {
            tracing::warn!(url = %entry.url, "skipping duplicate member url");
            continue;
        }

        members.push(Member {
            name: entry.name,
            url: entry.url,
            description: entry.description,
            owner: entry.owner,
            key,
        });
    }

    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_members_in_order() {
        let toml = r#"
            [[members]]
            name = "Alice"
            url = "https://alice.example.com/"
            description = "Alice's blog"

            [[members]]
            name = "Bob"
            url = "https://bob.example.org"
            owner = "bob"
        "#;

        let members = parse_members_file(toml).unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].name, "Alice");
        assert_eq!(members[1].name, "Bob");
        assert_eq!(members[1].owner.as_deref(), Some("bob"));
    }

    #[test]
    fn skips_invalid_url_but_keeps_parsing_rest() {
        let toml = r#"
            [[members]]
            name = "Bad"
            url = "not a url"

            [[members]]
            name = "Good"
            url = "https://good.example.com/"
        "#;

        let members = parse_members_file(toml).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].name, "Good");
    }

    #[test]
    fn dedupes_duplicate_urls_keeping_first() {
        let toml = r#"
            [[members]]
            name = "First"
            url = "https://Example.com/path/"

            [[members]]
            name = "Second"
            url = "https://example.com/path"
        "#;

        let members = parse_members_file(toml).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].name, "First");
    }

    #[test]
    fn normalize_url_ignores_trailing_slash_and_case() {
        let a = normalize_url("https://Foo.com/bar/").unwrap();
        let b = normalize_url("https://foo.com/bar").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn normalize_url_rejects_garbage() {
        assert!(normalize_url("not a url").is_err());
    }

    #[test]
    fn empty_members_file_parses_to_empty_vec() {
        let members = parse_members_file("").unwrap();
        assert!(members.is_empty());
    }
}
