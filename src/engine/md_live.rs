//! Byte-Preserving Markdown Live Preview Engine (C009 / G021):
//! Indexes top-level Markdown blocks with exact UTF-8 byte ranges in the source file so editing
//! any heading or paragraph patches ONLY its own byte slice while leaving frontmatter, comments,
//! code fences, and unknown Markdown extensions byte-for-byte untouched.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdSpanKind {
    Frontmatter,
    Heading(u8),
    CodeFence,
    Callout,
    ListItem,
    Paragraph,
    RawOther,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdSourceSpan {
    pub kind: MdSpanKind,
    pub byte_range: Range<usize>,
}

/// Parse `source` into contiguous, lossless byte-range spans covering the entire document.
pub fn index_markdown_spans(source: &str) -> Vec<MdSourceSpan> {
    let mut spans = Vec::new();
    let bytes = source.as_bytes();
    let n = bytes.len();
    let mut pos = 0usize;

    // 1. Preserve YAML frontmatter verbatim if present at byte 0.
    if source.starts_with("---\n") || source.starts_with("---\r\n") {
        let mut cursor = source.find('\n').map_or(n, |i| i + 1);
        while cursor < n {
            let line_end = source[cursor..].find('\n').map_or(n, |i| cursor + i + 1);
            let line = source[cursor..line_end].trim_end_matches(['\r', '\n']);
            cursor = line_end;
            if line == "---" || line == "..." {
                spans.push(MdSourceSpan { kind: MdSpanKind::Frontmatter, byte_range: 0..cursor });
                pos = cursor;
                break;
            }
        }
    }

    let mut in_fence = false;
    let mut fence_start = 0usize;
    while pos < n {
        let line_end = source[pos..].find('\n').map_or(n, |i| pos + i + 1);
        let line = source[pos..line_end].trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start();

        if in_fence {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                spans.push(MdSourceSpan { kind: MdSpanKind::CodeFence, byte_range: fence_start..line_end });
                in_fence = false;
            }
            pos = line_end;
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = true;
            fence_start = pos;
            pos = line_end;
            continue;
        }

        let kind = if trimmed.starts_with('#') {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            if hashes <= 6 && trimmed.as_bytes().get(hashes) == Some(&b' ') {
                MdSpanKind::Heading(hashes as u8)
            } else {
                MdSpanKind::Paragraph
            }
        } else if trimmed.starts_with("> [!") {
            MdSpanKind::Callout
        } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            MdSpanKind::ListItem
        } else if trimmed.starts_with("<!--") || trimmed.is_empty() {
            MdSpanKind::RawOther
        } else {
            MdSpanKind::Paragraph
        };
        spans.push(MdSourceSpan { kind, byte_range: pos..line_end });
        pos = line_end;
    }
    if in_fence {
        spans.push(MdSourceSpan { kind: MdSpanKind::CodeFence, byte_range: fence_start..n });
    }
    spans
}

/// Replace only the exact UTF-8 byte range of `span_idx`, guaranteeing untouched bytes elsewhere.
pub fn patch_markdown_span(source: &str, spans: &[MdSourceSpan], span_idx: usize, replacement: &str) -> Option<String> {
    let span = spans.get(span_idx)?;
    if !source.is_char_boundary(span.byte_range.start) || !source.is_char_boundary(span.byte_range.end) {
        return None;
    }
    let mut out = String::with_capacity(source.len() - span.byte_range.len() + replacement.len());
    out.push_str(&source[..span.byte_range.start]);
    out.push_str(replacement);
    out.push_str(&source[span.byte_range.end..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_one_heading_preserves_frontmatter_comments_and_unknown_extensions() {
        let src = "---\ntags: [physics]\ncustom_plugin: {x: 1}\n---\n# Old Title\n<!-- keep comment -->\n```dataview\nLIST\n```\nBody %%obsidian-comment%%\n";
        let spans = index_markdown_spans(src);
        let h_idx = spans.iter().position(|s| s.kind == MdSpanKind::Heading(1)).unwrap();
        let patched = patch_markdown_span(src, &spans, h_idx, "# New Title\n").unwrap();
        assert!(patched.starts_with("---\ntags: [physics]\ncustom_plugin: {x: 1}\n---\n# New Title\n"));
        assert!(patched.contains("<!-- keep comment -->\n```dataview\nLIST\n```\nBody %%obsidian-comment%%\n"));
    }
}
