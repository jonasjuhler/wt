/// Produce a single path segment safe for directory names on common OSes.
/// `/` becomes `-`; invalid or awkward characters become `-`; runs of `-` collapse;
/// leading/trailing `-`, `.`, and spaces are trimmed.
pub fn sanitize_path_segment(s: &str) -> Result<String, String> {
    let mut mapped = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\0' => mapped.push('-'),
            c if c.is_control() => mapped.push('-'),
            _ => mapped.push(ch),
        }
    }

    let mut collapsed = String::with_capacity(mapped.len());
    let mut prev_dash = false;
    for ch in mapped.chars() {
        if ch == '-' {
            if !prev_dash {
                collapsed.push('-');
            }
            prev_dash = true;
        } else {
            prev_dash = false;
            collapsed.push(ch);
        }
    }

    let trimmed = collapsed
        .trim_matches(|c| c == '-' || c == '.' || c == ' ')
        .to_string();

    if trimmed.is_empty() {
        Err("sanitizes to an empty path segment".into())
    } else {
        Ok(trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotfix_max_games() {
        assert_eq!(
            sanitize_path_segment("hotfix/max-games").unwrap(),
            "hotfix-max-games"
        );
    }

    #[test]
    fn foo_colon_bar() {
        assert_eq!(sanitize_path_segment("foo:bar").unwrap(), "foo-bar");
    }

    #[test]
    fn only_slashes() {
        assert!(sanitize_path_segment("///").is_err());
    }

    #[test]
    fn only_invalid() {
        assert!(sanitize_path_segment("???").is_err());
    }

    #[test]
    fn collapses_dashes() {
        assert_eq!(sanitize_path_segment("a//b").unwrap(), "a-b");
    }
}
