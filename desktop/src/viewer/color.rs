//! Match the prototype's shared, lightweight rules. Only style spans change:
//! the text buffer, newlines and offsets stay under TextEdit's control.
use crate::theme::TEXT;
use eframe::egui::{Color32, FontId, TextFormat, text::LayoutJob};

const NOTE: Color32 = Color32::from_rgb(135, 154, 175);
const STRING: Color32 = Color32::from_rgb(158, 220, 183);
const KEYWORD: Color32 = Color32::from_rgb(115, 189, 255);
const NUMBER: Color32 = Color32::from_rgb(242, 197, 131);
const CALL: Color32 = Color32::from_rgb(219, 189, 255);

pub(super) fn layout(text: &str, font: &FontId) -> LayoutJob {
    let plain = || LayoutJob::simple(text.into(), font.clone(), TEXT, f32::INFINITY);
    if text.is_empty() || text.len() > 96 * 1024 {
        return plain();
    }
    let mut job = LayoutJob::default();
    let mut chars = text.char_indices().peekable();
    let mut pending = 0;
    while let Some((start, ch)) = chars.next() {
        let color = match ch {
            '#' | '/' if ch == '#' || text[start..].starts_with("//") => {
                while chars.next_if(|(_, c)| !matches!(c, '\r' | '\n')).is_some() {}
                NOTE
            }
            '"' | '\'' => {
                let mut closed = false;
                while let Some((_, c)) = chars.next_if(|(_, c)| !matches!(c, '\r' | '\n')) {
                    if c == ch {
                        closed = true;
                        break;
                    }
                    if c == '\\' && ch == '"' {
                        chars.next_if(|(_, c)| !matches!(c, '\r' | '\n'));
                    }
                }
                if !closed {
                    continue;
                }
                STRING
            }
            c if c.is_ascii_alphanumeric() || c == '_' => {
                while chars
                    .next_if(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
                    .is_some()
                {}
                let end = chars.peek().map_or(text.len(), |(i, _)| *i);
                let word = &text[start..end];
                match word {
                    "fn" | "pub" | "mod" | "mut" | "struct" | "impl" | "const" | "let" | "use"
                    | "if" | "else" | "match" | "return" | "for" | "in" | "true" | "false"
                    | "self" | "as" | "enum" | "type" | "async" | "await" => KEYWORD,
                    _ if word.bytes().all(|b| b.is_ascii_digit()) => {
                        if text[end..].starts_with('.')
                            && text.as_bytes().get(end + 1).is_some_and(u8::is_ascii_digit)
                        {
                            chars.next();
                            while chars.next_if(|(_, c)| c.is_ascii_digit()).is_some() {}
                        }
                        NUMBER
                    }
                    _ if !c.is_ascii_digit() && text[end..].starts_with('(') => CALL,
                    _ => continue,
                }
            }
            _ => continue,
        };
        let end = chars.peek().map_or(text.len(), |(i, _)| *i);
        if pending < start {
            job.append(
                &text[pending..start],
                0.0,
                TextFormat::simple(font.clone(), TEXT),
            );
        }
        job.append(
            &text[start..end],
            0.0,
            TextFormat::simple(font.clone(), color),
        );
        pending = end;
        // A short, token-dense file can still generate an expensive layout.
        if job.sections.len() >= 4096 {
            return plain();
        }
    }
    if pending < text.len() {
        job.append(
            &text[pending..],
            0.0,
            TextFormat::simple(font.clone(), TEXT),
        );
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn styles_preserve_multibyte_text_and_line_endings() {
        let source = "pub fn call() {\n  let α = 12.5; // Café\n  \"#\\\"雪\" '🦀' # note\r\n}\n";
        let job = layout(source, &FontId::monospace(14.0));
        assert_eq!(job.text, source);
        assert!(job.break_on_newline && job.wrap.max_width.is_infinite());
        let styles: Vec<_> = job
            .sections
            .iter()
            .filter(|s| s.format.color != TEXT)
            .map(|s| (&source[s.byte_range.clone()], s.format.color))
            .collect();
        assert_eq!(
            styles,
            [
                ("pub", KEYWORD),
                ("fn", KEYWORD),
                ("call", CALL),
                ("let", KEYWORD),
                ("12.5", NUMBER),
                ("// Café", NOTE),
                ("\"#\\\"雪\"", STRING),
                ("'🦀'", STRING),
                ("# note", NOTE)
            ]
        );
    }

    #[test]
    fn large_or_dense_drafts_use_a_single_untruncated_section() {
        for source in ["fn ".repeat(5000), "α".repeat(60000)] {
            let job = layout(&source, &FontId::monospace(14.0));
            assert_eq!(job.text, source);
            assert_eq!(job.sections.len(), 1);
        }
    }
}
