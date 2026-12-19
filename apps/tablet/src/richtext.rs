//! Renders a portal info page: a Tiptap JSON document, as the portal's editor saves it.
//!
//! Blocks: paragraph, heading 1–4, bullet and ordered lists, blockquote, horizontal rule.
//! Inline: hard break, bold, italic, strike, underline, link, highlight, text colour.
//! Text alignment on paragraphs and headings. A node of any other type renders its text.
//! A link is text: the desk tablet opens no browser, so its address is written out.

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, Sense, Stroke, Ui, pos2, vec2};
use serde_json::Value;

use crate::theme::{self, color, regular, semibold};

/// Draws `doc` top to bottom across the available width, with content font `16·s`.
pub fn rich_text(ui: &mut Ui, doc: &Value, s: f32) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let cx = Cx {
            s,
            indent: 0.0,
            ink: color::INK_900,
        };
        blocks(ui, children(doc), &cx);
    });
}

#[derive(Clone, Copy)]
struct Cx {
    s: f32,
    indent: f32,
    ink: Color32,
}

fn children(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn kind(node: &Value) -> &str {
    node.get("type").and_then(Value::as_str).unwrap_or("")
}

fn is_inline(node: &Value) -> bool {
    node.get("text").is_some() || kind(node) == "hardBreak"
}

fn blocks(ui: &mut Ui, nodes: &[Value], cx: &Cx) {
    for node in nodes {
        block(ui, node, cx);
    }
}

fn block(ui: &mut Ui, node: &Value, cx: &Cx) {
    let f = theme::content_size(cx.s);
    match kind(node) {
        "paragraph" => {
            text_block(ui, node, cx, f, false);
            ui.add_space(0.5 * f);
        }
        "heading" => {
            let level = node
                .pointer("/attrs/level")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 4);
            let size = f * [1.75, 1.45, 1.2, 1.0][level as usize - 1];
            ui.add_space(0.35 * f);
            text_block(ui, node, cx, size, true);
            ui.add_space(0.4 * f);
        }
        list @ ("bulletList" | "orderedList") => {
            let first = node
                .pointer("/attrs/start")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let items = children(node);
            let marker = |index: usize| {
                if list == "bulletList" {
                    "•".to_owned()
                } else {
                    format!("{}.", first.saturating_add(index as u64))
                }
            };
            // Same line height as the paragraphs, so marker and first line share a baseline.
            let format = TextFormat {
                font_id: regular(f),
                color: cx.ink,
                line_height: Some((f * 1.4).round()),
                ..Default::default()
            };
            let layout = |ui: &Ui, label: String| {
                ui.painter()
                    .layout_job(LayoutJob::single_section(label, format.clone()))
            };
            // The gutter fits the widest number, so the text of items 9 and 10 lines up.
            let gutter = layout(ui, marker(items.len().saturating_sub(1)))
                .size()
                .x
                .max(0.9 * f)
                + 0.5 * f;
            for (index, item) in items.iter().enumerate() {
                let label = layout(ui, marker(index));
                let top = ui.cursor().top();
                let line = label.size().y;
                let x = ui.max_rect().left() + cx.indent + gutter - 0.5 * f - label.size().x;
                ui.painter().galley(pos2(x, top), label, cx.ink);
                blocks(
                    ui,
                    children(item),
                    &Cx {
                        indent: cx.indent + gutter,
                        ..*cx
                    },
                );
                // An item that drew nothing still takes the line of its marker.
                if ui.cursor().top() <= top {
                    ui.add_space(line + 0.5 * f);
                }
            }
        }
        "blockquote" => {
            let top = ui.cursor().top();
            blocks(
                ui,
                children(node),
                &Cx {
                    indent: cx.indent + f,
                    ink: color::INK_700,
                    ..*cx
                },
            );
            let bottom = ui.cursor().top() - 0.5 * f;
            let x = ui.max_rect().left() + cx.indent + 2.0;
            ui.painter().vline(
                x,
                top..=bottom.max(top),
                Stroke::new(4.0, color::LINE_STRONG),
            );
        }
        "horizontalRule" => {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), f), Sense::hover());
            ui.painter().hline(
                rect.x_range(),
                rect.center().y - 0.25 * f,
                Stroke::new(1.0, color::LINE_STRONG),
            );
        }
        _ => {
            // Unknown node: keep its text. A container goes on as blocks, anything else as one paragraph.
            let content = children(node);
            if !content.is_empty() && !content.iter().any(is_inline) {
                blocks(ui, content, cx);
            } else if is_inline(node) || !content.is_empty() {
                text_block(ui, node, cx, f, false);
                ui.add_space(0.5 * f);
            }
        }
    }
}

/// One wrapped run of inline content: a paragraph or a heading.
fn text_block(ui: &mut Ui, node: &Value, cx: &Cx, size: f32, heading: bool) {
    let base = TextFormat {
        font_id: if heading {
            semibold(size)
        } else {
            regular(size)
        },
        color: cx.ink,
        line_height: Some((size * 1.4).round()),
        ..Default::default()
    };
    let mut job = LayoutJob::default();
    if is_inline(node) {
        inline(&mut job, std::slice::from_ref(node), &base);
    } else {
        inline(&mut job, children(node), &base);
    }
    if job.text.is_empty() {
        // An empty paragraph is a blank line.
        job.append(" ", 0.0, base);
    }
    let width = (ui.available_width() - cx.indent).max(1.0);
    job.wrap.max_width = width;
    match node.pointer("/attrs/textAlign").and_then(Value::as_str) {
        Some("center") => job.halign = Align::Center,
        Some("right") => job.halign = Align::RIGHT,
        Some("justify") => job.justify = true,
        _ => {}
    }

    let galley = ui.painter().layout_job(job);
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::hover());
    let left = rect.left() + cx.indent;
    let origin = match galley.job.halign {
        Align::Center => pos2(left + width / 2.0, rect.top()),
        Align::RIGHT => pos2(left + width, rect.top()),
        _ => pos2(left, rect.top()),
    };
    ui.painter().galley(origin, galley, cx.ink);
}

/// Where a text node's link mark points.
fn link(node: &Value) -> Option<&str> {
    let marks = node.get("marks")?.as_array()?;
    let mark = marks.iter().find(|mark| kind(mark) == "link")?;
    mark.pointer("/attrs/href")?.as_str()
}

/// An address without what a reader does not type: `https://example.org/` is `example.org`.
fn bare(address: &str) -> &str {
    let address = address.trim().trim_end_matches('/');
    ["https://", "http://", "mailto:", "tel:"]
        .iter()
        .find_map(|scheme| address.strip_prefix(scheme))
        .unwrap_or(address)
}

/// Appends inline nodes to `job`.
fn inline(job: &mut LayoutJob, nodes: &[Value], base: &TextFormat) {
    // Where the link being appended began: bold inside a link splits it into several nodes.
    let mut link_start = 0;
    for (index, node) in nodes.iter().enumerate() {
        let Some(text) = node.get("text").and_then(Value::as_str) else {
            if kind(node) == "hardBreak" {
                job.append("\n", 0.0, base.clone());
            } else {
                inline(job, children(node), base);
            }
            continue;
        };
        let mut format = base.clone();
        let line = Stroke::new((base.font_id.size / 14.0).max(1.0), base.color);
        for mark in node
            .get("marks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let css = |attr: &str| {
                mark.pointer(attr)
                    .and_then(Value::as_str)
                    .and_then(css_color)
            };
            match kind(mark) {
                "bold" => format.font_id = semibold(format.font_id.size),
                "italic" => format.italics = true,
                "strike" => format.strikethrough = line,
                "underline" => format.underline = line,
                "link" => format.underline = line,
                "highlight" => {
                    format.background = css("/attrs/color").unwrap_or(color::MARKER);
                    format.background_corner_radius = theme::RADIUS_BADGE;
                }
                "textStyle" => format.color = css("/attrs/color").unwrap_or(format.color),
                _ => {}
            }
        }
        let href = link(node);
        if index == 0 || nodes.get(index - 1).and_then(link) != href {
            link_start = job.text.len();
        }
        job.append(text, 0.0, format);
        // The address follows the link's last piece, unless the text already is it.
        if let Some(href) = href
            && nodes.get(index + 1).and_then(link) != Some(href)
            && job.text.get(link_start..).map(bare) != Some(bare(href))
        {
            job.append(&format!(" ({href})"), 0.0, base.clone());
        }
    }
}

/// The colour formats the portal's editor stores: its named highlight variables, `#hex` and `rgb()`.
fn css_color(value: &str) -> Option<Color32> {
    let value = value.trim();
    if let Some(name) = value
        .strip_prefix("var(--tt-color-highlight-")
        .and_then(|v| v.strip_suffix(')'))
    {
        let (r, g, b) = match name {
            "yellow" => (0xfe, 0xf9, 0xc3),
            "green" => (0xdc, 0xfc, 0xe7),
            "blue" => (0xe0, 0xf2, 0xfe),
            "purple" => (0xf3, 0xe8, 0xff),
            "red" => (0xff, 0xe4, 0xe6),
            "gray" => (248, 248, 247),
            "brown" => (244, 238, 238),
            "orange" => (251, 236, 221),
            "pink" => (252, 241, 246),
            _ => return None,
        };
        return Some(Color32::from_rgb(r, g, b));
    }
    if let Some(args) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let mut parts = args.split(',').map(|part| part.trim().parse::<u8>());
        let (Some(Ok(r)), Some(Ok(g)), Some(Ok(b)), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        return Some(Color32::from_rgb(r, g, b));
    }
    Color32::from_hex(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_portal_colour_formats() {
        assert_eq!(
            css_color("var(--tt-color-highlight-green)"),
            Some(Color32::from_rgb(0xdc, 0xfc, 0xe7))
        );
        assert_eq!(
            css_color("#FFE066"),
            Some(Color32::from_rgb(0xff, 0xe0, 0x66))
        );
        assert_eq!(
            css_color("rgb(251, 236, 221)"),
            Some(Color32::from_rgb(251, 236, 221))
        );
        assert_eq!(css_color("var(--unknown)"), None);
        assert_eq!(css_color("rgb(1, 2)"), None);
        assert_eq!(css_color("tomato"), None);
    }

    #[test]
    fn inline_marks_and_links() {
        let link = |href: &str| serde_json::json!({ "type": "link", "attrs": { "href": href } });
        let nodes = serde_json::json!([
            { "type": "text", "text": "Õie " },
            { "type": "text", "text": "le", "marks": [link("https://example.org"), { "type": "bold" }] },
            { "type": "text", "text": "ht", "marks": [link("https://example.org")] },
            { "type": "hardBreak" },
            { "type": "mention", "content": [{ "type": "text", "text": "tundmatu" }] },
            { "type": "text", "text": " example.org/kaart", "marks": [link("https://example.org/kaart/")] },
            { "type": "text", "text": "x", "marks": [{ "type": "link" }, { "type": "link", "attrs": { "href": 7 } }] }
        ]);
        let base = TextFormat {
            font_id: regular(16.0),
            ..Default::default()
        };
        let mut job = LayoutJob::default();
        inline(&mut job, nodes.as_array().unwrap(), &base);
        // The address once, after the whole link; none where the text is the address.
        assert_eq!(
            job.text,
            "Õie leht (https://example.org)\ntundmatu example.org/kaartx"
        );
        assert_eq!(job.sections[1].format.font_id, semibold(16.0));
        assert_ne!(job.sections[1].format.underline, Stroke::NONE);
        assert_eq!(job.sections[1].format.color, base.color);
    }
}
