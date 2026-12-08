use std::{collections::BTreeSet, ops::Range, path::PathBuf};

pub(super) fn extract_explicit_absolute_paths(content: &str) -> Vec<PathBuf> {
    let quoted = matched_quoted_candidates(content);
    let quoted_ranges: Vec<Range<usize>> = quoted.iter().map(|(range, _)| range.clone()).collect();
    let mut candidates: Vec<String> = quoted.into_iter().map(|(_, candidate)| candidate).collect();
    // Unquoted scanning must not re-interpret the inside of a matched
    // quoted span: a quoted path that does not exist would otherwise be
    // split at its spaces and its existing parent directory bound instead.
    candidates.extend(unquoted_whitespace_tokens(content, &quoted_ranges));
    let mut line_offset = 0;
    for line in content.lines() {
        candidates.extend(existing_absolute_paths_in_line(
            line,
            line_offset,
            &quoted_ranges,
        ));
        line_offset += line.len();
        if content[line_offset..].starts_with("\r\n") {
            line_offset += 2;
        } else if content[line_offset..].starts_with('\n') {
            line_offset += 1;
        }
    }

    let mut unique = BTreeSet::new();
    for candidate in candidates {
        let cleaned = clean_candidate(&candidate);
        if cleaned.is_empty() {
            continue;
        }
        let path = PathBuf::from(cleaned);
        if !path.is_absolute() || !path.exists() {
            continue;
        }
        let Ok(canonical) = path.canonicalize() else {
            continue;
        };
        if canonical.parent().is_none() {
            continue;
        }
        unique.insert(canonical);
        if unique.len() >= 64 {
            break;
        }
    }
    unique.into_iter().collect()
}

fn matched_quoted_candidates(content: &str) -> Vec<(Range<usize>, String)> {
    let mut candidates = Vec::new();
    // (delimiter, opening index, interior start)
    let mut quoted = None::<(char, usize, usize)>;
    for (index, ch) in content.char_indices() {
        if matches!(ch, '`' | '"' | '\'') {
            match quoted {
                Some((delimiter, opening, start)) if delimiter == ch => {
                    candidates.push((
                        opening..index + ch.len_utf8(),
                        content[start..index].to_owned(),
                    ));
                    quoted = None;
                }
                Some(_) => {}
                None => {
                    quoted = Some((ch, index, index + ch.len_utf8()));
                }
            }
        }
    }
    candidates
}

fn overlaps_quoted(token: Range<usize>, quoted_ranges: &[Range<usize>]) -> bool {
    quoted_ranges
        .iter()
        .any(|range| token.start < range.end && range.start < token.end)
}

fn unquoted_whitespace_tokens(content: &str, quoted_ranges: &[Range<usize>]) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut token_start = None::<usize>;
    for (index, ch) in content.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = token_start.take() {
                if !overlaps_quoted(start..index, quoted_ranges) {
                    tokens.push(content[start..index].to_owned());
                }
            }
        } else if token_start.is_none() {
            token_start = Some(index);
        }
    }
    if let Some(start) = token_start {
        if !overlaps_quoted(start..content.len(), quoted_ranges) {
            tokens.push(content[start..].to_owned());
        }
    }
    tokens
}

fn existing_absolute_paths_in_line(
    line: &str,
    line_offset: usize,
    quoted_ranges: &[Range<usize>],
) -> Vec<String> {
    let mut results = Vec::new();
    let indices = line
        .char_indices()
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    for start in indices {
        if quoted_ranges
            .iter()
            .any(|range| range.contains(&(line_offset + start)))
        {
            continue;
        }
        let tail = &line[start..];
        if !looks_like_absolute_path_start(line, start, tail) {
            continue;
        }
        if let Some(path) = longest_existing_prefix(tail) {
            results.push(path);
        }
    }
    results
}

fn looks_like_absolute_path_start(line: &str, start: usize, tail: &str) -> bool {
    let boundary = start == 0
        || line[..start].chars().next_back().is_some_and(|ch| {
            ch.is_whitespace() || matches!(ch, ':' | '=' | '(' | '[' | '{' | '`' | '"' | '\'')
        });
    if !boundary {
        return false;
    }
    let bytes = tail.as_bytes();
    let windows = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    windows || tail.starts_with('/')
}

fn longest_existing_prefix(tail: &str) -> Option<String> {
    let mut ends = tail
        .char_indices()
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    ends.push(tail.len());
    ends.sort_unstable_by(|left, right| right.cmp(left));
    for end in ends {
        let cleaned = clean_candidate(&tail[..end]);
        if cleaned.is_empty() {
            continue;
        }
        let path = PathBuf::from(cleaned);
        if path.is_absolute() && path.exists() {
            return Some(cleaned.to_owned());
        }
    }
    None
}

fn clean_candidate(candidate: &str) -> &str {
    candidate.trim().trim_matches(|ch: char| {
        matches!(
            ch,
            '`' | '"' | '\'' | ',' | ';' | ':' | '(' | ')' | '[' | ']' | '{' | '}'
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn extracts_unquoted_existing_path_with_spaces() {
        let root = TempDir::new().expect("temp root");
        let folder = root.path().join("folder with spaces");
        std::fs::create_dir_all(&folder).expect("create folder");
        let content = format!("Thư mục dự án: {} để thực hiện yêu cầu", folder.display());
        let paths = extract_explicit_absolute_paths(&content);
        assert!(paths.contains(&folder.canonicalize().expect("canonical folder")));
    }

    #[test]
    fn quoted_path_remains_supported() {
        let root = TempDir::new().expect("temp root");
        let folder = root.path().join("quoted folder");
        std::fs::create_dir_all(&folder).expect("create folder");
        let content = format!("project `{}`", folder.display());
        let paths = extract_explicit_absolute_paths(&content);
        assert!(paths.contains(&folder.canonicalize().expect("canonical folder")));
    }

    #[test]
    fn quoted_nonexistent_path_with_spaces_does_not_authorize_parent() {
        let root = TempDir::new().expect("temp root");
        let missing = root.path().join("missing project");
        assert!(!missing.exists());
        for delimiter in ['`', '"', '\''] {
            let content = format!("Kiểm tra dự án {delimiter}{}{delimiter}", missing.display());
            let paths = extract_explicit_absolute_paths(&content);
            assert!(
                paths.is_empty(),
                "exact quoted nonexistent path must not authorize its parent \
                 (delimiter `{delimiter}`): {paths:?}"
            );
        }
    }

    #[test]
    fn relative_paths_are_not_granted() {
        assert!(extract_explicit_absolute_paths("src/runtime_host").is_empty());
    }
}
