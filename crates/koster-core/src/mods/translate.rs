use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use tracing::{debug, warn};

use crate::error::Result;
use crate::fs_util::write_bytes_atomic;
use crate::net::{HttpClient, percent_encode};
use crate::paths::KosterPaths;

pub const GOOGLE_TRANSLATE_BASE: &str = "https://translate.googleapis.com";
const TRANSLATE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CHUNK_CHARS: usize = 1400;

/// Returns `true` if the text already has at least 30% Cyrillic letters (or contains no letters at all).
pub fn is_predominantly_cyrillic(text: &str) -> bool {
    let mut total_alpha: usize = 0;
    let mut cyrillic: usize = 0;

    for ch in text.chars() {
        if ch.is_alphabetic() {
            total_alpha += 1;
            if ('\u{0400}'..='\u{04FF}').contains(&ch) {
                cyrillic += 1;
            }
        }
    }

    if total_alpha == 0 {
        return true;
    }

    cyrillic.saturating_mul(100) >= total_alpha.saturating_mul(30)
}

fn cache_path_for(paths: &KosterPaths, kind: &str, text: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(b"v2:ru:");
    hasher.update(kind.as_bytes());
    hasher.update(b":");
    hasher.update(text.as_bytes());
    let hex_hash = hex::encode(hasher.finalize());
    paths
        .cache_dir()
        .join("translations")
        .join(format!("{hex_hash}.txt"))
}

async fn read_cache(path: &PathBuf) -> Option<String> {
    let bytes = tokio::fs::read(path).await.ok()?;
    String::from_utf8(bytes).ok()
}

async fn write_cache(path: PathBuf, translated: String) {
    let _ = tokio::task::spawn_blocking(move || write_bytes_atomic(&path, translated.as_bytes()))
        .await;
}

/// Translates a short plain-text description to Russian using the public Google Translate endpoint,
/// caching results atomically on disk under `<cache_dir>/translations/`.
///
/// On any network or parse failure, logs a warning and gracefully returns the original text.
pub async fn translate_text_to_ru(
    http: &HttpClient,
    paths: &KosterPaths,
    text: &str,
) -> Result<String> {
    translate_text_to_ru_with_base(http, GOOGLE_TRANSLATE_BASE, paths, text).await
}

pub async fn translate_text_to_ru_with_base(
    http: &HttpClient,
    base_url: &str,
    paths: &KosterPaths,
    text: &str,
) -> Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || is_predominantly_cyrillic(trimmed) {
        return Ok(text.to_string());
    }

    let cache_path = cache_path_for(paths, "txt", trimmed);
    if let Some(cached) = read_cache(&cache_path).await {
        debug!("Loaded RU text translation from disk cache");
        return Ok(cached);
    }

    match translate_possibly_overlong(http, base_url, trimmed).await {
        Ok(translated) if !translated.trim().is_empty() => {
            write_cache(cache_path, translated.clone()).await;
            Ok(translated)
        }
        Ok(_) => Ok(text.to_string()),
        Err(err) => {
            warn!(error = %err, "Failed to translate short text to RU; falling back to original");
            Ok(text.to_string())
        }
    }
}

/// Translates a Markdown document to Russian while preserving structure:
/// - Skips fenced code blocks (`` ```...``` `` and `~~~...~~~`)
/// - Skips bare URLs, image-only lines, HTML-only lines, and horizontal rules
/// - Preserves heading (`# `), blockquote (`> `), and list (`- `, `* `, `1. `) prefixes
/// - Protects inline code, inline images, and inline Markdown links `[text](url)` so URLs stay valid
/// - Caches the full translated Markdown document on disk for 0 ms repeat loads.
pub async fn translate_markdown_to_ru(
    http: &HttpClient,
    paths: &KosterPaths,
    md: &str,
) -> Result<String> {
    translate_markdown_to_ru_with_base(http, GOOGLE_TRANSLATE_BASE, paths, md).await
}

pub async fn translate_markdown_to_ru_with_base(
    http: &HttpClient,
    base_url: &str,
    paths: &KosterPaths,
    md: &str,
) -> Result<String> {
    if md.trim().is_empty() || is_predominantly_cyrillic(md) {
        return Ok(md.to_string());
    }

    let cache_path = cache_path_for(paths, "md", md);
    if let Some(cached) = read_cache(&cache_path).await {
        debug!("Loaded RU Markdown translation from disk cache");
        return Ok(cached);
    }

    let lines: Vec<&str> = md.lines().collect();
    let mut output_lines: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();

    struct PendingLine {
        line_idx: usize,
        prefix: String,
        protected_body: String,
        tokens: Vec<String>,
    }

    let mut pending: Vec<PendingLine> = Vec::new();
    let mut in_fence: Option<char> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();

        // Toggle fenced code blocks (``` or ~~~)
        if let Some(fence_ch) = in_fence {
            let marker: String = std::iter::repeat_n(fence_ch, 3).collect();
            if trimmed.starts_with(&marker) {
                in_fence = None;
            }
            continue;
        } else if trimmed.starts_with("```") {
            in_fence = Some('`');
            continue;
        } else if trimmed.starts_with("~~~") {
            in_fence = Some('~');
            continue;
        }

        if should_skip_markdown_line(trimmed) {
            continue;
        }

        let (prefix, body) = split_markdown_prefix(line);
        if body.trim().is_empty() || is_predominantly_cyrillic(body) {
            continue;
        }

        let (protected_body, tokens) = protect_inline_markdown(body);
        if is_predominantly_cyrillic(&protected_body) || !has_translatable_words(&protected_body) {
            continue;
        }

        pending.push(PendingLine {
            line_idx: idx,
            prefix: prefix.to_string(),
            protected_body,
            tokens,
        });
    }

    if pending.is_empty() {
        return Ok(md.to_string());
    }

    // Batch pending lines into chunks up to MAX_CHUNK_CHARS
    let mut any_translated = false;
    let mut chunk_start = 0;

    while chunk_start < pending.len() {
        // Handle a single overlong paragraph (> MAX_CHUNK_CHARS) independently so URL stays below HTTP 414 limits
        if pending[chunk_start].protected_body.chars().count() > MAX_CHUNK_CHARS {
            let item = &pending[chunk_start];
            match translate_possibly_overlong(http, base_url, &item.protected_body).await {
                Ok(translated_line) if !translated_line.trim().is_empty() => {
                    let restored = restore_inline_markdown(translated_line.trim(), &item.tokens);
                    output_lines[item.line_idx] = format!("{}{}", item.prefix, restored);
                    any_translated = true;
                }
                Ok(_) => {}
                Err(err) => {
                    warn!(error = %err, "Failed to translate overlong Markdown paragraph; keeping original");
                    if !any_translated {
                        return Ok(md.to_string());
                    }
                    break;
                }
            }
            chunk_start += 1;
            continue;
        }

        let mut chunk_end = chunk_start;
        let mut chunk_len = 0;

        while chunk_end < pending.len() {
            let line_len = pending[chunk_end].protected_body.chars().count() + 1;
            if chunk_end > chunk_start && chunk_len + line_len > MAX_CHUNK_CHARS {
                break;
            }
            chunk_len += line_len;
            chunk_end += 1;
        }

        let slice = &pending[chunk_start..chunk_end];
        let joined: String = slice
            .iter()
            .map(|p| p.protected_body.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        match fetch_google_translation(http, base_url, &joined).await {
            Ok(translated_block) => {
                let translated_lines: Vec<&str> = translated_block.lines().collect();
                if translated_lines.len() == slice.len() {
                    for (item, tr_line) in slice.iter().zip(translated_lines) {
                        let restored = restore_inline_markdown(tr_line, &item.tokens);
                        output_lines[item.line_idx] = format!("{}{}", item.prefix, restored);
                        any_translated = true;
                    }
                } else {
                    // Fallback: translate individual lines in this small chunk if line boundaries shifted
                    for item in slice {
                        if let Ok(single) =
                            translate_possibly_overlong(http, base_url, &item.protected_body).await
                            && !single.trim().is_empty()
                        {
                            let restored = restore_inline_markdown(single.trim(), &item.tokens);
                            output_lines[item.line_idx] = format!("{}{}", item.prefix, restored);
                            any_translated = true;
                        }
                    }
                }
            }
            Err(err) => {
                warn!(error = %err, "Failed to translate Markdown chunk; returning partial/original");
                if !any_translated {
                    return Ok(md.to_string());
                }
                break;
            }
        }

        chunk_start = chunk_end;
    }

    let result = normalize_translated_markdown(&output_lines.join("\n"));
    if any_translated {
        write_cache(cache_path, result.clone()).await;
    }
    Ok(result)
}

/// Cleans common machine-translation artifacts around Markdown `**bold**` markers
/// (`** text **` -> `**text**`, `слово:** **8 ГБ+` -> `слово: **8 ГБ+**`),
/// leaving fenced code blocks, inline code spans, and list bullets (`* item`) intact.
pub fn normalize_translated_markdown(md: &str) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_fence: Option<char> = None;

    for line in md.lines() {
        let trimmed = line.trim();
        if let Some(fence_ch) = in_fence {
            let marker: String = std::iter::repeat_n(fence_ch, 3).collect();
            if trimmed.starts_with(&marker) {
                in_fence = None;
            }
            out_lines.push(line.to_string());
            continue;
        } else if trimmed.starts_with("```") {
            in_fence = Some('`');
            out_lines.push(line.to_string());
            continue;
        } else if trimmed.starts_with("~~~") {
            in_fence = Some('~');
            out_lines.push(line.to_string());
            continue;
        }

        out_lines.push(normalize_translated_line(line));
    }

    out_lines.join("\n")
}

fn normalize_translated_line(line: &str) -> String {
    if !line.contains("**") {
        return line.to_string();
    }

    // Protect inline code spans (`...`) so `**` inside code is untouched
    let mut segments: Vec<(bool, String)> = Vec::new(); // (is_code, text)
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        if start > 0 {
            segments.push((false, rest[..start].to_string()));
        }
        let after = &rest[start + 1..];
        if let Some(end) = after.find('`') {
            segments.push((true, rest[start..=start + 1 + end].to_string()));
            rest = &after[end + 1..];
        } else {
            segments.push((false, rest[start..].to_string()));
            rest = "";
            break;
        }
    }
    if !rest.is_empty() {
        segments.push((false, rest.to_string()));
    }

    let mut rebuilt = String::with_capacity(line.len());
    for (is_code, text) in segments {
        if is_code {
            rebuilt.push_str(&text);
        } else {
            rebuilt.push_str(&fix_bold_markers_in_plain_segment(&text));
        }
    }
    rebuilt
}

fn fix_bold_markers_in_plain_segment(segment: &str) -> String {
    if !segment.contains("**") {
        return segment.to_string();
    }

    // Step 1: Repair shifted colon-bold artifacts like `слово:** **8 ГБ+` or `слово:** **8 ГБ+**`
    let mut work = segment.to_string();
    let mut search_from = 0;
    while let Some(rel) = work[search_from..].find(":**") {
        let colon_pos = search_from + rel;
        let prefix = &work[..colon_pos];
        let prefix_bold_count = prefix.matches("**").count();
        let after_marker = &work[colon_pos + 3..];
        let ws_len = after_marker.len() - after_marker.trim_start_matches(' ').len();

        // Only repair when `:**` has NO matching opening `**` before it and is followed by ` **`
        if prefix_bold_count.is_multiple_of(2)
            && ws_len > 0
            && after_marker[ws_len..].starts_with("**")
        {
            let tail_after_second = &after_marker[ws_len + 2..];
            let tail_bold_count = tail_after_second.matches("**").count();
            let mut replacement = format!(": **{}", tail_after_second.trim_start_matches(' '));
            // If there is no closing `**` after the second marker, close bold cleanly at end of phrase
            if tail_bold_count == 0 {
                let trimmed_end = replacement.trim_end();
                let trailing_ws = &replacement[trimmed_end.len()..];
                let (core, punct) = if let Some(last) = trimmed_end.chars().last()
                    && matches!(last, '.' | ',' | ';' | '!' | '?')
                {
                    let cut = trimmed_end.len() - last.len_utf8();
                    (&trimmed_end[..cut], &trimmed_end[cut..])
                } else {
                    (trimmed_end, "")
                };
                replacement = format!("{core}**{punct}{trailing_ws}");
            }
            work.replace_range(colon_pos.., &replacement);
            search_from = colon_pos + 4;
        } else {
            search_from = colon_pos + 3;
        }
    }

    // Step 2: Trim stray inner spaces inside valid `**...**` pairs without gluing adjacent words
    let mut positions: Vec<usize> = Vec::new();
    let bytes = work.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'*' {
            // Skip `***` triple markers to avoid mangling bold+italic
            if i + 2 < bytes.len() && bytes[i + 2] == b'*' {
                while i < bytes.len() && bytes[i] == b'*' {
                    i += 1;
                }
                continue;
            }
            positions.push(i);
            i += 2;
        } else {
            i += 1;
        }
    }

    if positions.len() < 2 {
        return work;
    }

    let mut out = String::with_capacity(work.len());
    let mut cursor = 0;
    let mut pair_idx = 0;

    while pair_idx + 1 < positions.len() {
        let open = positions[pair_idx];
        let close = positions[pair_idx + 1];
        let before = &work[cursor..open];
        let inner = &work[open + 2..close];
        let inner_trimmed = inner.trim_matches(' ');

        if inner_trimmed.is_empty() {
            // Leave degenerate whitespace-only pairs untouched
            out.push_str(before);
            out.push_str(&work[open..close + 2]);
            cursor = close + 2;
            pair_idx += 2;
            continue;
        }

        let had_leading_space = inner.starts_with(' ');
        let had_trailing_space = inner.ends_with(' ');

        out.push_str(before);
        if had_leading_space && !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\t') {
            out.push(' ');
        }
        out.push_str("**");
        out.push_str(inner_trimmed);
        out.push_str("**");

        let after_slice = &work[close + 2..];
        if had_trailing_space
            && let Some(next_ch) = after_slice.chars().next()
            && !next_ch.is_whitespace()
            && !matches!(next_ch, '.' | ',' | ':' | ';' | '!' | '?' | ')' | ']')
        {
            out.push(' ');
        }

        cursor = close + 2;
        pair_idx += 2;
    }

    out.push_str(&work[cursor..]);
    out
}

async fn translate_possibly_overlong(
    http: &HttpClient,
    base_url: &str,
    text: &str,
) -> std::result::Result<String, String> {
    if text.chars().count() <= MAX_CHUNK_CHARS {
        return fetch_google_translation(http, base_url, text).await;
    }

    let chunks = split_overlong_text(text, MAX_CHUNK_CHARS);
    let mut translated_parts = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let part = fetch_google_translation(http, base_url, &chunk).await?;
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            translated_parts.push(trimmed.to_string());
        }
    }
    Ok(translated_parts.join(" "))
}

fn find_placeholder_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i + 4 < bytes.len() {
        if &bytes[i..i + 3] == b"XPH" {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 3 && j < bytes.len() && bytes[j] == b'X' {
                spans.push((i, j + 1));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    spans
}

fn snap_out_of_placeholder(cut: usize, chunk_start: usize, spans: &[(usize, usize)]) -> usize {
    for &(s, e) in spans {
        if s < cut && cut < e {
            return if s > chunk_start { s } else { e };
        }
    }
    cut
}

/// Safely splits a single overlong paragraph into UTF-8 char-boundary chunks of at most
/// `max_chars` characters, preferring sentence boundaries (`. `, `! `, `? `), then spaces,
/// and never bisecting `XPH<id>X` inline Markdown placeholders.
pub(crate) fn split_overlong_text(text: &str, max_chars: usize) -> Vec<String> {
    if max_chars == 0 || text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }

    let spans = find_placeholder_spans(text);
    let mut chunks = Vec::new();
    let mut start = 0;

    while start < text.len() {
        if !chunks.is_empty() {
            let rest = &text[start..];
            let skip = rest.len() - rest.trim_start().len();
            start += skip;
            if start >= text.len() {
                break;
            }
        }

        let remaining = &text[start..];
        let mut window_end = remaining.len();
        for (char_count, (byte_idx, _)) in remaining.char_indices().enumerate() {
            if char_count == max_chars {
                window_end = byte_idx;
                break;
            }
        }

        if window_end == remaining.len() {
            let tail = remaining.trim_end();
            if !tail.is_empty() {
                chunks.push(tail.to_string());
            }
            break;
        }

        let abs_window_end = start + window_end;
        let min_sentence_pos = start + window_end / 4;
        let window_slice = &text[start..abs_window_end];

        // 1. Prefer rightmost sentence boundary (`. `, `! `, `? `) inside the window
        let mut best_cut: Option<usize> = None;
        let mut prev_punct = false;
        for (rel_idx, ch) in window_slice.char_indices() {
            let abs_idx = start + rel_idx;
            if prev_punct && ch.is_whitespace() {
                let candidate = snap_out_of_placeholder(abs_idx, start, &spans);
                if candidate >= min_sentence_pos && candidate <= abs_window_end {
                    best_cut = Some(candidate);
                }
            }
            prev_punct = matches!(ch, '.' | '!' | '?');
        }
        if prev_punct
            && text[abs_window_end..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
        {
            let candidate = snap_out_of_placeholder(abs_window_end, start, &spans);
            if candidate >= min_sentence_pos && candidate <= abs_window_end {
                best_cut = Some(candidate);
            }
        }

        // 2. Fallback to rightmost whitespace inside the window
        if best_cut.is_none() {
            for (rel_idx, ch) in window_slice.char_indices() {
                if ch.is_whitespace() && rel_idx > 0 {
                    let abs_idx = start + rel_idx;
                    let candidate = snap_out_of_placeholder(abs_idx, start, &spans);
                    if candidate > start && candidate <= abs_window_end {
                        best_cut = Some(candidate);
                    }
                }
            }
        }

        // 3. Hard char-boundary cut, still never slicing inside `XPH<id>X`
        let mut cut =
            best_cut.unwrap_or_else(|| snap_out_of_placeholder(abs_window_end, start, &spans));

        if cut <= start {
            if let Some((next_rel, _)) = remaining.char_indices().nth(1) {
                cut = start + next_rel;
            } else {
                cut = text.len();
            }
        }

        let piece = text[start..cut].trim();
        if !piece.is_empty() {
            chunks.push(piece.to_string());
        }
        start = cut;
    }

    if chunks.is_empty() {
        vec![text.to_string()]
    } else {
        chunks
    }
}

async fn fetch_google_translation(
    http: &HttpClient,
    base_url: &str,
    text: &str,
) -> std::result::Result<String, String> {
    let url = format!(
        "{}/translate_a/single?client=gtx&sl=auto&tl=ru&dt=t&q={}",
        base_url.trim_end_matches('/'),
        percent_encode(text)
    );
    let raw = http
        .get_text_with_timeout(&url, TRANSLATE_TIMEOUT)
        .await
        .map_err(|e| e.to_string())?;
    parse_google_translate_response(&raw)
}

/// Parses Google Translate `translate_a/single` JSON array:
/// `[[["translated part", "orig part", ...], ...], ...]`
pub fn parse_google_translate_response(raw_json: &str) -> std::result::Result<String, String> {
    let val: Value = serde_json::from_str(raw_json).map_err(|e| e.to_string())?;
    let segments = val
        .get(0)
        .and_then(Value::as_array)
        .ok_or_else(|| "Unexpected Google Translate JSON structure".to_string())?;

    let mut out = String::new();
    for seg in segments {
        if let Some(part) = seg.get(0).and_then(Value::as_str) {
            out.push_str(part);
        }
    }
    Ok(out)
}

fn should_skip_markdown_line(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return true;
    }
    // Horizontal rules
    if trimmed.len() >= 3
        && (trimmed.chars().all(|c| c == '-' || c == ' ')
            || trimmed.chars().all(|c| c == '*' || c == ' ')
            || trimmed.chars().all(|c| c == '_' || c == ' '))
    {
        return true;
    }
    // Markdown table delimiter rows (e.g. | --- | :---: |)
    if trimmed.starts_with('|')
        && trimmed
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
    {
        return true;
    }
    // Bare URLs
    if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        && !trimmed.contains(' ')
    {
        return true;
    }
    // Pure image or linked-image badge lines (![...](...) or [![...](...)](...))
    if (trimmed.starts_with("![") || trimmed.starts_with("[![")) && trimmed.ends_with(')') {
        return true;
    }
    // Raw HTML-only lines
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        return true;
    }
    false
}

fn split_markdown_prefix(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut pos = 0;

    // Leading indentation
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }

    // Optional blockquote `> `
    while pos < bytes.len() && bytes[pos] == b'>' {
        pos += 1;
        while pos < bytes.len() && bytes[pos] == b' ' {
            pos += 1;
        }
    }

    // Heading `# `..`###### `
    let hash_start = pos;
    while pos < bytes.len() && bytes[pos] == b'#' {
        pos += 1;
    }
    if pos > hash_start && pos - hash_start <= 6 && pos < bytes.len() && bytes[pos] == b' ' {
        pos += 1;
        return (&line[..pos], &line[pos..]);
    }
    pos = hash_start;

    // Unordered list `- `, `* `, `+ `
    if pos + 1 < bytes.len()
        && matches!(bytes[pos], b'-' | b'*' | b'+')
        && bytes[pos + 1] == b' '
    {
        pos += 2;
        return (&line[..pos], &line[pos..]);
    }

    // Ordered list `1. `, `23. `
    let num_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos > num_start
        && pos + 1 < bytes.len()
        && bytes[pos] == b'.'
        && bytes[pos + 1] == b' '
    {
        pos += 2;
        return (&line[..pos], &line[pos..]);
    }

    (&line[..num_start], &line[num_start..])
}

fn protect_inline_markdown(input: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(input.len());
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        // Inline code: `...`
        if chars[i] == '`'
            && let Some(end) = chars[i + 1..].iter().position(|&c| c == '`')
        {
            let slice: String = chars[i..=i + 1 + end].iter().collect();
            let id = tokens.len();
            tokens.push(slice);
            out.push_str(&format!("XPH{id}X"));
            i = i + end + 2;
            continue;
        }

        // Inline image ![alt](url) or inline link [label](url)
        let is_img = chars[i] == '!' && i + 1 < len && chars[i + 1] == '[';
        let is_link = chars[i] == '[';
        if is_img || is_link {
            let bracket_start = if is_img { i + 1 } else { i };
            if let Some(rel_close) = chars[bracket_start + 1..].iter().position(|&c| c == ']') {
                let close_bracket = bracket_start + 1 + rel_close;
                if close_bracket + 1 < len
                    && chars[close_bracket + 1] == '('
                    && let Some(rel_paren) =
                        chars[close_bracket + 2..].iter().position(|&c| c == ')')
                {
                    let close_paren = close_bracket + 2 + rel_paren;
                    let slice: String = chars[i..=close_paren].iter().collect();
                    let id = tokens.len();
                    tokens.push(slice);
                    out.push_str(&format!("XPH{id}X"));
                    i = close_paren + 1;
                    continue;
                }
            }
        }

        // Bare inline http:// or https:// URL
        if chars[i] == 'h' {
            let rest: String = chars[i..].iter().take(8).collect();
            if rest.starts_with("https://") || rest.starts_with("http://") {
                let mut end = i;
                while end < len && !chars[end].is_whitespace() && chars[end] != ')' {
                    end += 1;
                }
                let slice: String = chars[i..end].iter().collect();
                let id = tokens.len();
                tokens.push(slice);
                out.push_str(&format!("XPH{id}X"));
                i = end;
                continue;
            }
        }

        out.push(chars[i]);
        i += 1;
    }

    (out, tokens)
}

fn restore_inline_markdown(translated: &str, tokens: &[String]) -> String {
    if tokens.is_empty() {
        return translated.to_string();
    }

    let mut out = translated.to_string();
    for (id, original) in tokens.iter().enumerate() {
        let exact = format!("XPH{id}X");
        if out.contains(&exact) {
            out = out.replace(&exact, original);
            continue;
        }
        // Case-insensitive fallback if translator changed capitalization (e.g. "xph0x" or "Xph0x")
        let lower_out = out.to_ascii_lowercase();
        let needle = format!("xph{id}x");
        if let Some(pos) = lower_out.find(&needle) {
            out.replace_range(pos..pos + needle.len(), original);
        }
    }
    out
}

fn has_translatable_words(protected: &str) -> bool {
    protected.split_whitespace().any(|w| {
        let upper = w.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_uppercase();
        if upper.starts_with("XPH") && upper.ends_with('X') {
            return false;
        }
        w.chars().any(|c| c.is_ascii_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::tempdir;

    use crate::config::{MirrorConfig, ProxyConfig};

    #[test]
    fn is_predominantly_cyrillic_detects_russian_vs_english() {
        assert!(is_predominantly_cyrillic("Быстрый движок рендеринга для Minecraft"));
        assert!(is_predominantly_cyrillic("Мод добавляет FPS и оптимизацию"));
        assert!(is_predominantly_cyrillic("12345 !!! ---"));
        assert!(!is_predominantly_cyrillic("Fast chunk rendering engine for Minecraft"));
        assert!(!is_predominantly_cyrillic("Sodium improves frame rates dramatically"));
    }

    #[tokio::test]
    async fn translate_markdown_preserves_code_links_structure_and_uses_disk_cache() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let request_count = Arc::new(AtomicUsize::new(0));
        let count_srv = Arc::clone(&request_count);

        let server = std::thread::spawn(move || {
            // Only 1 HTTP request should ever reach the server (Russian skipped, second MD call cached!)
            for _ in 0..1 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                count_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0_u8; 8192];
                let _ = stream.read(&mut buf);

                let translated = "Особенности\nБыстрые чанки с XPH0X и XPH1X";
                let json = serde_json::json!([[[translated, "orig", null, null]]]).to_string();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    json.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(json.as_bytes());
                let _ = stream.flush();
            }
        });

        let client = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();

        // 1. Russian text must skip network completely
        let ru = translate_text_to_ru_with_base(&client, &base, &paths, "Уже на русском языке")
            .await
            .unwrap();
        assert_eq!(ru, "Уже на русском языке");
        assert_eq!(request_count.load(Ordering::SeqCst), 0);

        // 2. Markdown with heading, list, inline code, inline link, and fenced code block
        let sample_md = "\
## Features
- Fast chunks with `Sodium` and [Wiki](https://example.org/wiki)

```java
int fps = 999;
```
![Banner](https://cdn.modrinth.com/banner.png)";

        let translated_first =
            translate_markdown_to_ru_with_base(&client, &base, &paths, sample_md)
                .await
                .unwrap();

        assert_eq!(request_count.load(Ordering::SeqCst), 1);
        assert!(translated_first.contains("## Особенности"));
        assert!(
            translated_first
                .contains("- Быстрые чанки с `Sodium` и [Wiki](https://example.org/wiki)")
        );
        assert!(translated_first.contains("```java\nint fps = 999;\n```"));
        assert!(translated_first.contains("![Banner](https://cdn.modrinth.com/banner.png)"));

        // 3. Second call with the same Markdown reads from disk cache without hitting the server
        let translated_second =
            translate_markdown_to_ru_with_base(&client, &base, &paths, sample_md)
                .await
                .unwrap();
        assert_eq!(translated_second, translated_first);
        assert_eq!(request_count.load(Ordering::SeqCst), 1);

        server.join().unwrap();
    }

    #[test]
    fn split_overlong_text_respects_chunk_limit_utf8_and_placeholders() {
        // Place XPH0X right across the MAX_CHUNK_CHARS boundary and include multi-byte UTF-8 chars
        let filler = "Fast rendering engine with smooth frame pacing — café ✨. ";
        let mut long_para = String::new();
        while long_para.chars().count() < MAX_CHUNK_CHARS - 2 {
            long_para.push_str(filler);
        }
        // Trim back cleanly so XPH0X sits directly over MAX_CHUNK_CHARS
        let prefix: String = long_para.chars().take(MAX_CHUNK_CHARS - 2).collect();
        let long_with_placeholder = format!(
            "{prefix}XPH0X and another sentence describing Minecraft optimization in detail! And final words with XPH12X."
        );
        assert!(long_with_placeholder.chars().count() > MAX_CHUNK_CHARS);

        let chunks = split_overlong_text(&long_with_placeholder, MAX_CHUNK_CHARS);
        assert!(chunks.len() >= 2, "Expected at least 2 chunks");
        for chunk in &chunks {
            assert!(
                chunk.chars().count() <= MAX_CHUNK_CHARS,
                "Chunk exceeded MAX_CHUNK_CHARS: {}",
                chunk.chars().count()
            );
        }

        let joined = chunks.join(" ");
        assert!(
            joined.contains("XPH0X"),
            "Placeholder XPH0X must remain intact without being split"
        );
        assert!(
            joined.contains("XPH12X"),
            "Placeholder XPH12X must remain intact without being split"
        );

        // Also test a spaceless giant token containing XPH0X right at the boundary
        let spaceless_prefix: String = "é".repeat(MAX_CHUNK_CHARS - 2);
        let spaceless = format!("{spaceless_prefix}XPH0X{}", "ü".repeat(200));
        let spaceless_chunks = split_overlong_text(&spaceless, MAX_CHUNK_CHARS);
        assert!(spaceless_chunks.len() >= 2);
        assert!(
            spaceless_chunks.iter().any(|c| c.contains("XPH0X")),
            "XPH0X must stay intact in a single chunk even without spaces"
        );
    }

    #[test]
    fn normalize_translated_markdown_fixes_bold_artifacts_and_preserves_lists_and_code() {
        let input = [
            "Рекомендуется ** 8 ГБ+ ** ОЗУ и** быстрый SSD **.",
            "Память:** **8 ГБ+",
            "* Обычный пункт списка с ** жирным текстом **",
            "- **Ключ:** **Значение**",
            "Код `** не трогать **` должен остаться прежним",
            "```",
            "Память:** **8 ГБ+ и ** внутри кода **",
            "```",
        ]
        .join("\n");

        let out = normalize_translated_markdown(&input);
        let lines: Vec<&str> = out.lines().collect();

        assert_eq!(lines[0], "Рекомендуется **8 ГБ+** ОЗУ и **быстрый SSD**.");
        assert_eq!(lines[1], "Память: **8 ГБ+**");
        assert_eq!(lines[2], "* Обычный пункт списка с **жирным текстом**");
        assert_eq!(lines[3], "- **Ключ:** **Значение**");
        assert_eq!(lines[4], "Код `** не трогать **` должен остаться прежним");
        assert_eq!(lines[6], "Память:** **8 ГБ+ и ** внутри кода **");
    }
}
