//! Sanitized Portable Web Clipper & SHA-256 Content-Addressed Attachment Store (C019 / G042).
//!
//! Imports saved HTML or article text completely offline, strips active scripts/styles/handlers,
//! extracts title & clean readable Markdown, and deduplicates attachments by SHA-256 hash.

use std::collections::HashMap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClippedArticle {
    pub source_url: String,
    pub title: String,
    pub clipped_at: DateTime<Utc>,
    pub markdown: String,
    pub content_sha256: String,
}

/// Compute lowercase hex SHA-256 hash for content-addressed deduplication.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Insert `bytes` into a content-addressed store keyed by SHA-256; returns `(hash, was_deduplicated)`.
pub fn store_deduplicated(store: &mut HashMap<String, Vec<u8>>, bytes: Vec<u8>) -> (String, bool) {
    let hash = sha256_hex(&bytes);
    match store.entry(hash.clone()) {
        std::collections::hash_map::Entry::Occupied(_) => (hash, true),
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(bytes);
            (hash, false)
        }
    }
}

/// Remove `<script>...</script>`, `<style>...</style>`, and `<noscript>...</noscript>` blocks safely.
fn strip_block_tag(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut cur = html.to_string();
    loop {
        let lower = cur.to_ascii_lowercase();
        let Some(s) = lower.find(&open) else { break };
        if let Some(rel_e) = lower[s..].find(&close) {
            let end = s + rel_e + close.len();
            cur.replace_range(s..end, "");
        } else {
            cur.truncate(s);
            break;
        }
    }
    cur
}

fn extract_tag_text(html: &str, tag: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let s = lower.find(&open)?;
    let gt = html[s..].find('>')?;
    let start = s + gt + 1;
    let rel_e = lower[start..].find(&close)?;
    let raw = strip_all_tags(&html[start..start + rel_e]);
    let clean = raw.trim().to_string();
    (!clean.is_empty()).then_some(clean)
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn strip_all_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    decode_entities(&out)
}

/// Sanitize raw HTML into a safe, portable Markdown `ClippedArticle` (zero script execution).
pub fn clip_html(source_url: &str, raw_html: &str) -> ClippedArticle {
    let cleaned = strip_block_tag(&strip_block_tag(raw_html, "script"), "style");
    let title = extract_tag_text(&cleaned, "title")
        .or_else(|| extract_tag_text(&cleaned, "h1"))
        .unwrap_or_else(|| "Clipped Article".into());

    let mut md = format!(
        "---\nsource: {}\nclipped: {}\n---\n\n# {}\n\n",
        source_url.trim(),
        Utc::now().format("%Y-%m-%d %H:%M UTC"),
        title
    );

    // Split rough paragraphs on block boundaries while stripping every HTML tag & attribute.
    let with_breaks = cleaned
        .replace("</p>", "\n\n")
        .replace("</div>", "\n")
        .replace("</li>", "\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</h1>", "\n\n")
        .replace("</h2>", "\n\n")
        .replace("</h3>", "\n\n");
    let plain = strip_all_tags(&with_breaks);
    let mut blank_run = 0u8;
    for line in plain.lines() {
        let trimmed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if trimmed.is_empty() {
            blank_run = blank_run.saturating_add(1);
            if blank_run == 1 {
                md.push('\n');
            }
        } else {
            blank_run = 0;
            md.push_str(&trimmed);
            md.push('\n');
        }
    }
    let content_sha256 = sha256_hex(md.as_bytes());
    ClippedArticle {
        source_url: source_url.trim().to_string(),
        title,
        clipped_at: Utc::now(),
        markdown: md,
        content_sha256,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipper_strips_scripts_and_deduplicates_attachments_by_sha256() {
        let html = "<html><head><title>Optics</title><script>alert('xss')</script></head><body><p>Snell's Law</p></body></html>";
        let clip = clip_html("https://example.edu/optics", html);
        assert_eq!(clip.title, "Optics");
        assert!(clip.markdown.contains("Snell's Law"));
        assert!(!clip.markdown.contains("alert"));

        let mut store = HashMap::new();
        let (h1, dup1) = store_deduplicated(&mut store, b"diagram-bytes".to_vec());
        let (h2, dup2) = store_deduplicated(&mut store, b"diagram-bytes".to_vec());
        assert_eq!(h1, h2);
        assert!(!dup1);
        assert!(dup2);
        assert_eq!(store.len(), 1);
    }
}
