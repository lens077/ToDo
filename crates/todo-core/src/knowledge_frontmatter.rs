//! Structured frontmatter editing (`docs/knowledge-editing-spec.md` M3).
//!
//! Only top-level scalar keys from [`KNOWN_KEYS`] are recognized. Parsing
//! records the byte range of each value, so a save replaces exactly that range
//! and leaves every other byte — delimiters, key order, comments, unknown
//! keys, blank lines, CRLF, BOM — untouched. Sequences, mappings, and block
//! scalars stay source-editable: formatting them through a form would rewrite
//! structure the user did not ask to change.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Scalars the desktop form edits. Anything else is left to the source editor.
pub const KNOWN_KEYS: &[&str] = &["name", "description", "tags"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ScalarStyle {
    #[default]
    Plain,
    DoubleQuoted,
    SingleQuoted,
    /// `key:` with no value (optionally followed by a comment).
    Empty,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnowledgeFrontmatterField {
    pub key: String,
    pub value: String,
    /// `scalar`, `sequence`, `mapping`, or `block`.
    pub value_kind: String,
    pub editable: bool,
    pub read_only_reason: Option<String>,
    /// Byte range of the value token in the source; `None` for non-scalars.
    #[serde(skip)]
    pub(crate) range: Option<Range<usize>>,
    #[serde(skip)]
    pub(crate) style: ScalarStyle,
    /// Whether a comment follows the value; the replacement needs a trailing
    /// space so `value # comment` stays valid.
    #[serde(skip)]
    pub(crate) trailing_space: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnowledgeFrontmatterEdit {
    pub key: String,
    pub value: String,
}

/// Byte bounds of a leading `---` block in `body` (which must already have any
/// BOM removed): the offset after the opener, the start of the closer, and the
/// offset after the closer line.
fn block_bounds(body: &str) -> Option<(usize, usize, usize)> {
    let mut position = 0usize;
    let mut opener_end = None;
    for line in body.split_inclusive('\n') {
        let start = position;
        position += line.len();
        let text = strip_line_ending(line);
        if opener_end.is_none() {
            if text != "---" {
                return None;
            }
            opener_end = Some(position);
            continue;
        }
        if text == "---" || text == "..." {
            return Some((opener_end.unwrap(), start, position));
        }
    }
    None
}

/// Returns `(present, fields)` for the document's YAML frontmatter block.
/// `present` is false when the file does not start with a `---` block.
pub(crate) fn parse(source: &str) -> (bool, Vec<KnowledgeFrontmatterField>) {
    let offset = if source.starts_with('\u{feff}') { 3 } else { 0 };
    let body = &source[offset..];
    let Some((opener_end, closer_start, _)) = block_bounds(body) else {
        return (false, Vec::new());
    };

    let mut fields: Vec<KnowledgeFrontmatterField> = Vec::new();
    let block = &body[opener_end..closer_start];
    let mut line_start = opener_end;
    for line in block.split_inclusive('\n') {
        let start = line_start;
        line_start += line.len();
        let content = strip_line_ending(line);
        let Some((key, after_colon)) = top_level_entry(content) else {
            continue;
        };
        if !KNOWN_KEYS.contains(&key) || fields.iter().any(|field| field.key == key) {
            continue;
        }
        let absolute_after_colon = offset + start + after_colon;
        fields.push(describe_field(
            key,
            absolute_after_colon,
            &content[after_colon..],
        ));
    }
    (true, fields)
}

/// The document body after the frontmatter block, for the reading projection:
/// metadata is edited by the form, not rendered as Markdown.
pub(crate) fn strip_block(source: &str) -> &str {
    let offset = if source.starts_with('\u{feff}') { 3 } else { 0 };
    let body = &source[offset..];
    match block_bounds(body) {
        Some((_, _, closer_end)) => &body[closer_end..],
        None => source,
    }
}

/// Applies `edits` to the current frontmatter values. Every byte outside the
/// edited value ranges is preserved; an unknown, non-scalar, or duplicated
/// field is rejected instead of guessed at.
pub(crate) fn apply_edits(source: &str, edits: &[KnowledgeFrontmatterEdit]) -> Result<String> {
    if edits.is_empty() {
        return Ok(source.to_string());
    }
    let (_, fields) = parse(source);
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for edit in edits {
        if seen.contains(&edit.key.as_str()) {
            return Err(Error::KnowledgeReadOnly(format!(
                "frontmatter 字段重复: {}",
                edit.key
            )));
        }
        seen.push(&edit.key);
        let field = fields
            .iter()
            .find(|field| field.key == edit.key)
            .ok_or_else(|| {
                Error::KnowledgeReadOnly(format!("frontmatter 没有可编辑字段: {}", edit.key))
            })?;
        if !field.editable {
            return Err(Error::KnowledgeReadOnly(format!(
                "frontmatter 字段 {} 不可通过表单编辑: {}",
                edit.key,
                field.read_only_reason.as_deref().unwrap_or("复杂结构")
            )));
        }
        if field.value == edit.value {
            continue;
        }
        let range = field.range.clone().ok_or_else(|| {
            Error::KnowledgeReadOnly(format!("frontmatter 字段 {} 缺少区间", edit.key))
        })?;
        replacements.push((
            range,
            format_value(&edit.value, field.style, field.trailing_space),
        ));
    }
    if replacements.is_empty() {
        return Ok(source.to_string());
    }

    replacements.sort_by_key(|(range, _)| range.start);
    for pair in replacements.windows(2) {
        if pair[0].0.end > pair[1].0.start {
            return Err(Error::KnowledgeReadOnly(
                "frontmatter 编辑区间重叠".to_string(),
            ));
        }
    }
    let mut output = source.to_string();
    for (range, replacement) in replacements.into_iter().rev() {
        output.replace_range(range, &replacement);
    }
    Ok(output)
}

fn strip_line_ending(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// Top-level `key: value` entry. Indented lines are nested YAML and skipped.
/// Returns the key and the byte offset just after the colon.
fn top_level_entry(content: &str) -> Option<(&str, usize)> {
    if content.is_empty() || content.starts_with('#') || content.starts_with([' ', '\t']) {
        return None;
    }
    let colon = content.find(':')?;
    let key = &content[..colon];
    if key.is_empty()
        || !key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return None;
    }
    Some((key, colon + 1))
}

fn describe_field(key: &str, after_colon: usize, rest: &str) -> KnowledgeFrontmatterField {
    let trimmed = rest.trim_start_matches([' ', '\t']);
    let lead = rest.len() - trimmed.len();
    let first = trimmed.chars().next();

    match first {
        None => scalar(
            key,
            "",
            ScalarStyle::Empty,
            after_colon..after_colon + rest.len(),
            false,
        ),
        Some('#') => scalar(
            key,
            "",
            ScalarStyle::Empty,
            after_colon..after_colon + lead,
            true,
        ),
        Some('[') => non_scalar(key, "sequence"),
        Some('{') => non_scalar(key, "mapping"),
        Some('|') | Some('>') => non_scalar(key, "block"),
        // YAML anchors, aliases, and tags are structure, not user text: a form
        // must not rewrite them as a quoted scalar.
        Some('&') | Some('*') | Some('!') => KnowledgeFrontmatterField {
            key: key.to_string(),
            value: String::new(),
            value_kind: "complex".to_string(),
            editable: false,
            read_only_reason: Some("锚点 / 别名 / 标签请用源码编辑".to_string()),
            range: None,
            style: ScalarStyle::Plain,
            trailing_space: false,
        },
        Some('"') => match scan_double(trimmed) {
            Some((end, value)) => scalar(
                key,
                &value,
                ScalarStyle::DoubleQuoted,
                after_colon..after_colon + lead + end,
                false,
            ),
            None => unparsable(key, "未闭合的双引号"),
        },
        Some('\'') => match scan_single(trimmed) {
            Some((end, value)) => scalar(
                key,
                &value,
                ScalarStyle::SingleQuoted,
                after_colon..after_colon + lead + end,
                false,
            ),
            None => unparsable(key, "未闭合的单引号"),
        },
        Some(_) => {
            let comment = comment_start(trimmed);
            let end = comment.unwrap_or(trimmed.len());
            let value = trimmed[..end].trim_end_matches([' ', '\t']);
            scalar(
                key,
                value,
                ScalarStyle::Plain,
                after_colon..after_colon + lead + end,
                comment.is_some(),
            )
        }
    }
}

fn scalar(
    key: &str,
    value: &str,
    style: ScalarStyle,
    range: Range<usize>,
    trailing_space: bool,
) -> KnowledgeFrontmatterField {
    KnowledgeFrontmatterField {
        key: key.to_string(),
        value: value.to_string(),
        value_kind: "scalar".to_string(),
        editable: true,
        read_only_reason: None,
        range: Some(range),
        style,
        trailing_space,
    }
}

fn non_scalar(key: &str, value_kind: &str) -> KnowledgeFrontmatterField {
    KnowledgeFrontmatterField {
        key: key.to_string(),
        value: String::new(),
        value_kind: value_kind.to_string(),
        editable: false,
        read_only_reason: Some(format!("{value_kind} 值请用源码编辑")),
        range: None,
        style: ScalarStyle::Plain,
        trailing_space: false,
    }
}

fn unparsable(key: &str, reason: &str) -> KnowledgeFrontmatterField {
    KnowledgeFrontmatterField {
        key: key.to_string(),
        value: String::new(),
        value_kind: "scalar".to_string(),
        editable: false,
        read_only_reason: Some(reason.to_string()),
        range: None,
        style: ScalarStyle::Plain,
        trailing_space: false,
    }
}

/// Position of a YAML comment marker (`#` at the start or after whitespace).
fn comment_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'#' && (index == 0 || matches!(bytes[index - 1], b' ' | b'\t')) {
            return Some(index);
        }
    }
    None
}

/// Scans a double-quoted scalar. Returns the end offset (just past the closing
/// quote) and the unescaped value.
fn scan_double(text: &str) -> Option<(usize, String)> {
    let mut chars = text.char_indices();
    chars.next()?; // opening quote
    let mut value = String::new();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '"' => return Some((index + 1, value)),
            '\\' => match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 't')) => value.push('\t'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, '"')) => value.push('"'),
                Some((_, '\\')) => value.push('\\'),
                Some((_, other)) => {
                    value.push('\\');
                    value.push(other);
                }
                None => return None,
            },
            other => value.push(other),
        }
    }
    None
}

/// Scans a single-quoted scalar (`''` is the only escape).
fn scan_single(text: &str) -> Option<(usize, String)> {
    let mut chars = text.char_indices();
    chars.next()?; // opening quote
    let mut value = String::new();
    while let Some((index, ch)) = chars.next() {
        if ch == '\'' {
            if let Some((_, '\'')) = chars.clone().next() {
                chars.next();
                value.push('\'');
            } else {
                return Some((index + 1, value));
            }
        } else {
            value.push(ch);
        }
    }
    None
}

fn format_value(value: &str, style: ScalarStyle, trailing_space: bool) -> String {
    let trailing = if trailing_space { " " } else { "" };
    if value.is_empty() {
        return format!(" {trailing}");
    }
    let formatted = match style {
        ScalarStyle::DoubleQuoted => format!("\"{}\"", escape_double(value)),
        ScalarStyle::SingleQuoted => format!("'{}'", value.replace('\'', "''")),
        ScalarStyle::Plain | ScalarStyle::Empty => {
            if plain_safe(value) {
                value.to_string()
            } else {
                format!("\"{}\"", escape_double(value))
            }
        }
    };
    format!(" {formatted}{trailing}")
}

fn escape_double(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Whether `value` survives a plain YAML scalar round trip. Anything ambiguous
/// (typing, comments, flow punctuation, leading indicators) is quoted.
fn plain_safe(value: &str) -> bool {
    if value.is_empty()
        || value.trim() != value
        || value.contains(['\n', '\r', '\t'])
        || value.contains(": ")
        || value.contains(" #")
        || value.ends_with(':')
    {
        return false;
    }
    if value
        .chars()
        .next()
        .is_some_and(|ch| "-?:,[]{}#&*!|>'\"%@`".contains(ch))
    {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "null" | "~" | "true" | "false" | "yes" | "no" | "on" | "off"
    ) {
        return false;
    }
    value.parse::<f64>().is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn field<'a>(
        fields: &'a [KnowledgeFrontmatterField],
        key: &str,
    ) -> &'a KnowledgeFrontmatterField {
        fields.iter().find(|field| field.key == key).unwrap()
    }

    #[test]
    fn parses_known_scalars_and_skips_nested_and_unknown_keys() {
        let source = "---\nname: demo\ndescription: \"一篇说明\"\ntags: [a, b]\nunknown: keep\nnested:\n  name: inner\n---\n# 标题\n";
        let (present, fields) = parse(source);
        assert!(present);
        assert_eq!(field(&fields, "name").value, "demo");
        assert_eq!(field(&fields, "description").value, "一篇说明");
        assert_eq!(field(&fields, "description").value_kind, "scalar");
        assert!(!field(&fields, "tags").editable);
        assert_eq!(field(&fields, "tags").value_kind, "sequence");
        assert!(fields.iter().all(|field| field.key != "unknown"));
        assert_eq!(
            fields.len(),
            3,
            "nested name must not become a second field"
        );
    }

    #[test]
    fn replaces_only_the_value_range() {
        let source = "---\nname: demo # 保留注释\ndescription: 旧\n---\n正文\n";
        let output = apply_edits(
            source,
            &[KnowledgeFrontmatterEdit {
                key: "name".into(),
                value: "新名字".into(),
            }],
        )
        .unwrap();
        assert_eq!(
            output,
            "---\nname: 新名字 # 保留注释\ndescription: 旧\n---\n正文\n"
        );
    }

    #[test]
    fn preserves_quote_style_and_escapes() {
        let source = "---\nname: \"a\\\"b\"\ndescription: 'it''s'\n---\n";
        let output = apply_edits(
            source,
            &[
                KnowledgeFrontmatterEdit {
                    key: "name".into(),
                    value: "x\"y".into(),
                },
                KnowledgeFrontmatterEdit {
                    key: "description".into(),
                    value: "it's".into(),
                },
            ],
        )
        .unwrap();
        assert_eq!(output, "---\nname: \"x\\\"y\"\ndescription: 'it''s'\n---\n");
    }

    #[test]
    fn plain_unsafe_values_are_quoted() {
        let source = "---\nname: demo\n---\n";
        let output = apply_edits(
            source,
            &[KnowledgeFrontmatterEdit {
                key: "name".into(),
                value: "a: b # c".into(),
            }],
        )
        .unwrap();
        assert_eq!(output, "---\nname: \"a: b # c\"\n---\n");
    }

    #[test]
    fn empty_value_round_trips_with_comment() {
        let source = "---\nname: # 注释\ndescription: 旧\n---\n";
        let output = apply_edits(
            source,
            &[KnowledgeFrontmatterEdit {
                key: "name".into(),
                value: "demo".into(),
            }],
        )
        .unwrap();
        assert_eq!(output, "---\nname: demo # 注释\ndescription: 旧\n---\n");
    }

    #[test]
    fn anchors_aliases_and_tags_are_read_only() {
        let source = "---\nname: &anchor demo\ndescription: *alias\ntags: !tag value\n---\n";
        let (present, fields) = parse(source);
        assert!(present);
        assert_eq!(fields.len(), 3);
        for field in &fields {
            assert!(!field.editable, "{} must be read-only", field.key);
            assert_eq!(field.value_kind, "complex");
            assert!(field.read_only_reason.is_some());
        }
        assert!(matches!(
            apply_edits(
                source,
                &[KnowledgeFrontmatterEdit {
                    key: "name".into(),
                    value: "changed".into(),
                }],
            ),
            Err(Error::KnowledgeReadOnly(_))
        ));
    }

    #[test]
    fn rejects_unknown_non_scalar_and_duplicate_edits() {
        let source = "---\nname: demo\ntags: [a]\n---\n";
        for edit in [
            KnowledgeFrontmatterEdit {
                key: "missing".into(),
                value: "x".into(),
            },
            KnowledgeFrontmatterEdit {
                key: "tags".into(),
                value: "x".into(),
            },
        ] {
            assert!(matches!(
                apply_edits(source, &[edit]),
                Err(Error::KnowledgeReadOnly(_))
            ));
        }
        let duplicate = vec![
            KnowledgeFrontmatterEdit {
                key: "name".into(),
                value: "a".into(),
            },
            KnowledgeFrontmatterEdit {
                key: "name".into(),
                value: "b".into(),
            },
        ];
        assert!(matches!(
            apply_edits(source, &duplicate),
            Err(Error::KnowledgeReadOnly(_))
        ));
    }

    #[test]
    fn crlf_and_bom_are_preserved() {
        let source = "\u{feff}---\r\nname: demo\r\ndescription: 旧\r\n---\r\n正文\r\n";
        let output = apply_edits(
            source,
            &[KnowledgeFrontmatterEdit {
                key: "description".into(),
                value: "新".into(),
            }],
        )
        .unwrap();
        assert_eq!(
            output,
            "\u{feff}---\r\nname: demo\r\ndescription: 新\r\n---\r\n正文\r\n"
        );
    }

    proptest! {
        /// Arbitrary input (including partial blocks and non-ASCII) must not
        /// panic, and every reported range must be a valid byte range. Editing
        /// a field to its current value is always a no-op.
        #[test]
        fn arbitrary_text_never_panics_and_ranges_are_valid(text in ".{0,200}") {
            let (present, fields) = parse(&text);
            if !present {
                return Ok(());
            }
            for field in &fields {
                if let Some(range) = &field.range {
                    prop_assert!(range.start <= range.end);
                    prop_assert!(range.end <= text.len());
                    prop_assert!(text.is_char_boundary(range.start));
                    prop_assert!(text.is_char_boundary(range.end));
                }
            }
            let edits: Vec<KnowledgeFrontmatterEdit> = fields
                .iter()
                .filter(|field| field.editable)
                .map(|field| KnowledgeFrontmatterEdit {
                    key: field.key.clone(),
                    value: field.value.clone(),
                })
                .collect();
            prop_assert_eq!(apply_edits(&text, &edits).unwrap(), text);
        }

        /// The value range is the only thing that changes: prefix and suffix
        /// around it stay byte-identical, and the file still parses back to
        /// the requested value.
        #[test]
        fn arbitrary_value_changes_only_its_range(value in "[^\\r\\n]{0,24}") {
            let source = "---\nname: demo\ndescription: 旧\n---\n正文\n";
            let (_, fields) = parse(source);
            let target = field(&fields, "description");
            let range = target.range.clone().unwrap();
            let output = apply_edits(
                source,
                &[KnowledgeFrontmatterEdit {
                    key: "description".into(),
                    value: value.clone(),
                }],
            )
            .unwrap();
            prop_assert_eq!(&output[..range.start], &source[..range.start]);
            // The replacement shifts the suffix; locate it at the end.
            prop_assert!(output.ends_with("---\n正文\n"));
            let (_, reparsed) = parse(&output);
            prop_assert_eq!(&field(&reparsed, "description").value, &value);
        }
    }
}
