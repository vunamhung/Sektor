use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Filters and ranks `items` by fuzzy-matching `query` against `key(item)`.
#[must_use]
pub fn fuzzy_filter<'a, T>(items: &'a [T], query: &str, key: impl Fn(&T) -> &str) -> Vec<&'a T> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return items.iter().collect();
    }

    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(trimmed, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();

    let mut scored: Vec<(u32, &'a T)> = items
        .iter()
        .filter_map(|item| {
            let text = key(item);
            let haystack = Utf32Str::new(text, &mut buf);
            pattern
                .score(haystack, &mut matcher)
                .map(|score| (score, item))
        })
        .collect();

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    scored.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fuzzy_filter_empty_query_returns_all() {
        let items = ["Alpha", "Beta", "Gamma"];
        let got = fuzzy_filter(&items, "   ", |s| s);
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn test_fuzzy_filter_ranks_matches() {
        let items = ["Settings", "System Tray", "Note Taking", "Toggle Theme"];
        let got = fuzzy_filter(&items, "tray", |s| s);
        assert_eq!(got, vec![&"System Tray"]);
    }
}
