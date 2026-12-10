use regex::RegexBuilder;

use crate::screen::TerminalScreen;

const MAX_SEARCH_MATCHES: usize = 10_000;
const REGEX_COMPILE_LIMIT: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub use_regex: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub abs_line: usize,
    pub start_col: usize,
    pub end_col: usize,
}

pub fn search_screen(
    screen: &TerminalScreen,
    query: &str,
    opts: &SearchOptions,
) -> Result<Vec<SearchMatch>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }

    let pattern = if opts.use_regex {
        query.to_string()
    } else {
        regex::escape(query)
    };

    let regex = RegexBuilder::new(&pattern)
        .case_insensitive(!opts.case_sensitive)
        .size_limit(REGEX_COMPILE_LIMIT)
        .dfa_size_limit(REGEX_COMPILE_LIMIT)
        .build()
        .map_err(|e| format!("Invalid search pattern: {e}"))?;

    let mut matches = Vec::new();
    let total = screen.total_lines();

    for abs_line in 0..total {
        let Some(row) = screen.line_at_abs(abs_line) else {
            continue;
        };
        let (text, byte_to_col) = row.plain_text_with_column_map();
        if text.trim().is_empty() && !query.chars().all(char::is_whitespace) {
            continue;
        }
        for mat in regex.find_iter(&text) {
            if mat.start() == mat.end() {
                continue;
            }
            let start_col = byte_to_col.get(mat.start()).copied().unwrap_or(0);
            let end_col = byte_to_col
                .get(mat.end().saturating_sub(1))
                .copied()
                .unwrap_or(start_col);
            matches.push(SearchMatch {
                abs_line,
                start_col,
                end_col,
            });
            if matches.len() >= MAX_SEARCH_MATCHES {
                return Ok(matches);
            }
        }
    }

    Ok(matches)
}
