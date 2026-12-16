/// Converts HTML project descriptions and changelogs (e.g. from CurseForge) into clean Markdown.
///
/// Handles headings (`h1`..`h6`), paragraphs, line breaks, bold/italic, inline code & `<pre>`,
/// list items, links (`<a href="...">text</a>`), common HTML entities, and strips `<script>`/`<style>`.
pub fn html_to_markdown(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();

    let mut skip_tag: Option<&'static str> = None;
    let mut in_pre = false;
    let mut active_link: Option<(String, String)> = None; // (href, text_buffer)

    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut raw_tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                raw_tag.push(tc);
            }

            let trimmed = raw_tag.trim();
            if trimmed.is_empty() || trimmed.starts_with('!') {
                continue;
            }

            let is_closing = trimmed.starts_with('/');
            let tag_body = trimmed.trim_start_matches('/').trim_end_matches('/').trim();
            let tag_name = tag_body
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            if let Some(skipping) = skip_tag {
                if is_closing && tag_name == skipping {
                    skip_tag = None;
                }
                continue;
            }

            if !is_closing {
                match tag_name.as_str() {
                    "script" => {
                        skip_tag = Some("script");
                        continue;
                    }
                    "style" => {
                        skip_tag = Some("style");
                        continue;
                    }
                    "h1" => push_block(&mut out, "# "),
                    "h2" => push_block(&mut out, "## "),
                    "h3" => push_block(&mut out, "### "),
                    "h4" => push_block(&mut out, "#### "),
                    "h5" => push_block(&mut out, "##### "),
                    "h6" => push_block(&mut out, "###### "),
                    "p" | "div" => push_blank_line(&mut out),
                    "blockquote" => push_block(&mut out, "> "),
                    "br" => push_to_target(&mut out, &mut active_link, "\n"),
                    "hr" => push_block(&mut out, "---\n\n"),
                    "strong" | "b" => push_to_target(&mut out, &mut active_link, "**"),
                    "em" | "i" => push_to_target(&mut out, &mut active_link, "*"),
                    "code" if !in_pre => push_to_target(&mut out, &mut active_link, "`"),
                    "pre" => {
                        in_pre = true;
                        push_block(&mut out, "```\n");
                    }
                    "ul" | "ol" => {
                        if !out.ends_with('\n') && !out.is_empty() {
                            out.push('\n');
                        }
                    }
                    "li" => {
                        if !out.ends_with('\n') && !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str("- ");
                    }
                    "a" => {
                        let href = extract_attr_value(tag_body, "href").unwrap_or_default();
                        active_link = Some((decode_html_entities(&href), String::new()));
                    }
                    _ => {}
                }
            } else {
                match tag_name.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "blockquote"
                    | "ul" | "ol" => {
                        push_blank_line(&mut out);
                    }
                    "strong" | "b" => push_to_target(&mut out, &mut active_link, "**"),
                    "em" | "i" => push_to_target(&mut out, &mut active_link, "*"),
                    "code" if !in_pre => push_to_target(&mut out, &mut active_link, "`"),
                    "pre" => {
                        in_pre = false;
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("```\n\n");
                    }
                    "a" => {
                        if let Some((href, label)) = active_link.take() {
                            let label_trimmed = label.trim();
                            let href_trimmed = href.trim();
                            if !href_trimmed.is_empty() && !label_trimmed.is_empty() {
                                out.push_str(&format!("[{label_trimmed}]({href_trimmed})"));
                            } else if !label_trimmed.is_empty() {
                                out.push_str(label_trimmed);
                            } else if !href_trimmed.is_empty() {
                                out.push_str(href_trimmed);
                            }
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        if skip_tag.is_some() {
            continue;
        }

        if ch == '&' {
            let mut entity = String::new();
            let mut terminated = false;
            while let Some(&next_ch) = chars.peek() {
                if next_ch == ';' {
                    chars.next();
                    terminated = true;
                    break;
                }
                if next_ch.is_ascii_whitespace() || next_ch == '<' || entity.len() > 12 {
                    break;
                }
                entity.push(next_ch);
                chars.next();
            }

            if terminated {
                let decoded = decode_single_entity(&entity);
                push_to_target(&mut out, &mut active_link, &decoded);
            } else {
                let literal = format!("&{entity}");
                push_to_target(&mut out, &mut active_link, &literal);
            }
            continue;
        }

        if !in_pre && (ch == '\r' || ch == '\n') {
            // Collapse raw HTML source newlines into a single space unless right after a newline
            let target = match &mut active_link {
                Some((_, buf)) => buf,
                None => &mut out,
            };
            if !target.is_empty() && !target.ends_with('\n') && !target.ends_with(' ') {
                target.push(' ');
            }
        } else {
            let mut buf = [0_u8; 4];
            let s = ch.encode_utf8(&mut buf);
            push_to_target(&mut out, &mut active_link, s);
        }
    }

    // Flush unclosed link gracefully if HTML was truncated
    if let Some((href, label)) = active_link.take() {
        let label_trimmed = label.trim();
        let href_trimmed = href.trim();
        if !href_trimmed.is_empty() && !label_trimmed.is_empty() {
            out.push_str(&format!("[{label_trimmed}]({href_trimmed})"));
        } else {
            out.push_str(label_trimmed);
        }
    }

    normalize_markdown_whitespace(&out)
}

fn push_to_target(out: &mut String, active_link: &mut Option<(String, String)>, text: &str) {
    match active_link {
        Some((_, buf)) => buf.push_str(text),
        None => out.push_str(text),
    }
}

fn push_blank_line(out: &mut String) {
    if out.is_empty() {
        return;
    }
    if out.ends_with("\n\n") {
        return;
    }
    if out.ends_with('\n') {
        out.push('\n');
    } else {
        out.push_str("\n\n");
    }
}

fn push_block(out: &mut String, prefix: &str) {
    push_blank_line(out);
    out.push_str(prefix);
}

fn extract_attr_value(tag_body: &str, attr_name: &str) -> Option<String> {
    let lower = tag_body.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let pos = lower.find(&needle)?;
    let after = tag_body[pos + needle.len()..].trim_start();

    if let Some(rest) = after.strip_prefix('"') {
        let end = rest.find('"')?;
        Some(rest[..end].to_string())
    } else if let Some(rest) = after.strip_prefix('\'') {
        let end = rest.find('\'')?;
        Some(rest[..end].to_string())
    } else {
        let val = after.split_whitespace().next()?;
        Some(val.to_string())
    }
}

fn decode_single_entity(entity: &str) -> String {
    match entity {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" | "#39" | "#x27" => "'".to_string(),
        "nbsp" => " ".to_string(),
        "mdash" => "—".to_string(),
        "ndash" => "–".to_string(),
        other => {
            if let Some(hex_str) = other.strip_prefix("#x").or_else(|| other.strip_prefix("#X"))
                && let Ok(code) = u32::from_str_radix(hex_str, 16)
                && let Some(c) = char::from_u32(code)
            {
                return c.to_string();
            }
            if let Some(dec_str) = other.strip_prefix('#')
                && let Ok(code) = dec_str.parse::<u32>()
                && let Some(c) = char::from_u32(code)
            {
                return c.to_string();
            }
            format!("&{other};")
        }
    }
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            let mut entity = String::new();
            let mut terminated = false;
            while let Some(&next_ch) = chars.peek() {
                if next_ch == ';' {
                    chars.next();
                    terminated = true;
                    break;
                }
                if next_ch.is_ascii_whitespace() || entity.len() > 12 {
                    break;
                }
                entity.push(next_ch);
                chars.next();
            }
            if terminated {
                out.push_str(&decode_single_entity(&entity));
            } else {
                out.push('&');
                out.push_str(&entity);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn normalize_markdown_whitespace(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut blank_run = 0_usize;

    for line in raw.lines() {
        let trimmed_end = line.trim_end();
        if trimmed_end.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !lines.is_empty() {
                lines.push(String::new());
            }
        } else {
            blank_run = 0;
            lines.push(trimmed_end.to_string());
        }
    }

    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_markdown_converts_rich_markup_and_strips_scripts() {
        let html = r#"
            <script>alert('xss');</script>
            <style>.hidden { display: none; }</style>
            <h2>About &amp; Features</h2>
            <p>Install <strong>Sodium</strong> &amp; <em>Lithium</em> for &gt;2x FPS!</p>
            <ul>
                <li>Supports <code>1.21.4</code> &nbsp; Fabric</li>
                <li>Download at <a href="https://modrinth.com/mod/sodium">Modrinth&#39;s page</a></li>
            </ul>
        "#;

        let md = html_to_markdown(html);
        assert!(!md.contains("alert("));
        assert!(!md.contains(".hidden"));
        assert!(md.contains("## About & Features"));
        assert!(md.contains("**Sodium** & *Lithium* for >2x FPS!"));
        assert!(md.contains("- Supports `1.21.4`"));
        assert!(md.contains("[Modrinth's page](https://modrinth.com/mod/sodium)"));
    }
}
