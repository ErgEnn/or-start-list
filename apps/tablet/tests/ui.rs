//! Headless UI tests (egui_kittest, wgpu). The screenshots land in
//! `target/ui/shots/` for a human to look at; nothing compares them.

use std::path::PathBuf;

use egui::{
    Event, Modifiers, PointerButton, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase, Vec2, pos2,
    vec2,
};
use egui_kittest::Harness;
use or_tablet::keyboard::{self, KeyAction, KeyLayout, KeyboardState};
use or_tablet::layout;
use or_tablet::richtext::rich_text;
use or_tablet::theme;

mod app;

const LANDSCAPE: Vec2 = vec2(1280.0, 800.0);
const PORTRAIT: Vec2 = vec2(800.0, 1280.0);

fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(id),
        phase,
        pos,
        force: None,
    }
}

fn mouse(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

// ---------------------------------------------------------------------------
// Keyboard

#[derive(Default)]
struct Typing {
    text: String,
    keys: KeyboardState,
}

const KEYBOARD_RECT: Rect = Rect::from_min_max(pos2(0.0, 60.0), pos2(800.0, 400.0));

fn typing_harness(step_dt: f32, text: &str) -> Harness<'static, Typing> {
    Harness::builder()
        .with_size(vec2(800.0, 400.0))
        .with_step_dt(step_dt)
        .with_context_setup(theme::apply)
        .build_ui_state(
            |ui, state: &mut Typing| {
                for action in
                    keyboard::keyboard(ui, KEYBOARD_RECT, KeyLayout::Search, &mut state.keys)
                {
                    action.apply(&mut state.text);
                }
            },
            Typing {
                text: text.to_owned(),
                keys: KeyboardState::default(),
            },
        )
}

fn key(action: KeyAction) -> Pos2 {
    let keys = keyboard::key_rects(KEYBOARD_RECT, KeyLayout::Search);
    keys.iter()
        .find(|&&(_, k)| k == action)
        .expect("key exists")
        .0
        .center()
}

fn letter(c: char) -> Pos2 {
    key(KeyAction::Char(c))
}

#[test]
fn rollover_types_each_letter_once() {
    let mut h = typing_harness(0.25, "");
    // A↓ B↓ A↑ B↑, all inside one frame's worth of events each.
    h.event(touch(1, TouchPhase::Start, letter('Õ')));
    h.event(touch(2, TouchPhase::Start, letter('Ü')));
    h.event(touch(1, TouchPhase::End, letter('Õ')));
    h.event(touch(2, TouchPhase::End, letter('Ü')));
    h.step();
    assert_eq!(h.state().text, "ÕÜ");
    // A↓ B↓ B↑ A↑.
    h.event(touch(1, TouchPhase::Start, letter('A')));
    h.event(touch(2, TouchPhase::Start, letter('B')));
    h.event(touch(2, TouchPhase::End, letter('B')));
    h.event(touch(1, TouchPhase::End, letter('A')));
    h.step();
    assert_eq!(h.state().text, "ÕÜAB");
}

#[test]
fn first_finger_is_not_typed_again_by_its_mouse_echo() {
    // A real touch screen reports the first finger twice: as a touch, then as a mouse press.
    let mut h = typing_harness(0.25, "");
    let (a, b) = (letter('Ä'), letter('Ö'));
    for event in [
        touch(7, TouchPhase::Start, a),
        Event::PointerMoved(a),
        mouse(a, true),
        touch(8, TouchPhase::Start, b),
        touch(7, TouchPhase::End, a),
        mouse(a, false),
        Event::PointerGone,
        touch(8, TouchPhase::End, b),
    ] {
        h.event(event);
    }
    h.step();
    assert_eq!(h.state().text, "ÄÖ");
}

#[test]
fn keyboard_works_with_a_mouse() {
    let mut h = typing_harness(0.25, "");
    for c in ['Ö', '5'] {
        h.event(Event::PointerMoved(letter(c)));
        h.event(mouse(letter(c), true));
        h.event(mouse(letter(c), false));
    }
    h.event(mouse(key(KeyAction::Char(' ')), true));
    h.event(mouse(key(KeyAction::Char(' ')), false));
    h.step();
    assert_eq!(h.state().text, "Ö5 ");
    h.event(mouse(key(KeyAction::Clear), true));
    h.step();
    assert_eq!(h.state().text, "");
}

#[test]
fn backspace_repeats_while_held_and_nothing_else_does() {
    let mut h = typing_harness(0.05, "ABCDEFGHIJKLMNOPQRST");
    h.event(touch(1, TouchPhase::Start, key(KeyAction::Backspace)));
    h.step();
    assert_eq!(h.state().text.len(), 19, "one on touch-down");
    h.run_steps(7); // held 0.35 s
    assert_eq!(h.state().text.len(), 19, "no repeat before 400 ms");
    h.run_steps(3); // held 0.50 s: repeats at 0.40 and 0.47
    assert_eq!(h.state().text.len(), 17);
    h.run_steps(10); // held 1.00 s: 9 repeats in all
    assert_eq!(h.state().text.len(), 10);
    h.event(touch(1, TouchPhase::End, key(KeyAction::Backspace)));
    h.step();
    h.run_steps(10);
    assert_eq!(h.state().text.len(), 10, "stops on release");

    h.event(touch(2, TouchPhase::Start, letter('Õ')));
    h.step();
    h.run_steps(20);
    assert_eq!(h.state().text, "ABCDEFGHIJÕ", "letters do not repeat");
}

#[test]
fn estonian_letters_have_glyphs_in_both_weights() {
    // The harness panics on any character the fonts cannot draw.
    let mut h = Harness::builder()
        .with_context_setup(theme::apply)
        .build_ui(|ui| {
            for font in [theme::regular(20.0), theme::semibold(20.0)] {
                ui.label(egui::RichText::new("õ ä ö ü š ž Õ Ä Ö Ü Š Ž · – … € ‹ • −").font(font));
            }
        });
    h.run();
}

// ---------------------------------------------------------------------------
// Rendering

/// Held by every test that renders: several wgpu devices drawing at once from
/// parallel test threads crashed the Vulkan driver now and then.
fn gpu() -> std::sync::MutexGuard<'static, ()> {
    static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
    GPU.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn shot<S>(h: &mut Harness<'_, S>, name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/ui/shots");
    std::fs::create_dir_all(&dir).expect("create shots dir");
    h.render()
        .expect("render")
        .save(dir.join(name))
        .expect("save png");
}

#[test]
fn the_longest_name_is_shown_in_full_in_columns_sized_for_it() {
    use or_tablet::widgets;
    let last = ["Elavhõbe-Termomeeter".to_owned(), "Tamm".to_owned()];
    let first = ["Peeter Eeter".to_owned(), "Mari".to_owned()];
    let mut h = Harness::builder()
        .with_size(LANDSCAPE)
        .with_context_setup(theme::apply)
        .build_ui(move |ui| {
            for width in [1280.0, 800.0] {
                for s in [1.0, 1.25, 1.5, 2.0, 2.5] {
                    let courses = &mut ["1", "12", "?"].into_iter();
                    let columns = widgets::list_columns(ui, width, s, &last, &first, courses);
                    let at = format!("{width} wide at {s}: {columns:?}");
                    // In order, apart, and clear of the registered mark.
                    assert!(columns.eol_right < columns.last, "{at}");
                    assert!(columns.last + columns.last_width < columns.first, "{at}");
                    // The mark comes straight after the first names and stays on the row.
                    assert!(columns.first + columns.first_width < columns.status, "{at}");
                    assert!(
                        columns.status - (columns.first + columns.first_width) <= f32::max(24.0, 16.0 * s),
                        "{at}"
                    );
                    assert!(
                        columns.status + columns.status_width <= width - 12.0 + 0.01,
                        "{at}"
                    );
                    // Every letter of every name is laid out inside its column and row.
                    let f = theme::content_size(s);
                    for (names, font, room) in [
                        (&last, theme::semibold(f), columns.last_width),
                        (&first, theme::regular(f), columns.first_width),
                    ] {
                        for name in names {
                            let galley = ui.painter().layout(
                                name.clone(),
                                font.clone(),
                                theme::color::INK_900,
                                room,
                            );
                            let letters: usize =
                                galley.rows.iter().map(|row| row.glyphs.len()).sum();
                            let breaks = galley.rows.len() - 1;
                            assert!(!galley.elided, "{name} is cut, {at}");
                            assert!(letters + breaks >= name.chars().count(), "{name}, {at}");
                            assert!(galley.size().x <= room + 0.5, "{name}, {at}");
                            assert!(galley.size().y <= columns.row_height, "{name}, {at}");
                        }
                    }
                    // At the normal size nothing needs to wrap; the largest text in portrait does.
                    if s <= 1.5 {
                        assert_eq!(columns.row_height, layout::row_height(s), "{at}");
                    } else if (width, s) == (800.0, 2.5) {
                        assert!(columns.row_height > layout::row_height(s), "{at}");
                    }
                }
            }
        });
    h.run();
}

// ---------------------------------------------------------------------------
// Rich text

#[test]
fn rich_text_renders_every_node_and_opens_no_links() {
    let _gpu = gpu();
    let doc = serde_json::json!({ "type": "doc", "content": [
        { "type": "paragraph", "content": [
            { "type": "text", "text": "Juhend", "marks": [{ "type": "link", "attrs": { "href": "https://example.org/juhend" } }] },
            { "type": "text", "text": " ja muu tekst" }
        ] }
    ] });
    let mut h = Harness::builder()
        .with_size(vec2(600.0, 200.0))
        .with_context_setup(theme::apply)
        .build_ui(move |ui| {
            rich_text(ui, &doc, 1.5);
        });
    h.run();
    let on_link = pos2(30.0, 16.0);
    h.event(Event::PointerMoved(on_link));
    h.event(mouse(on_link, true));
    h.event(mouse(on_link, false));
    h.step();
    let opened = h
        .output()
        .platform_output
        .commands
        .iter()
        .any(|command| matches!(command, egui::OutputCommand::OpenUrl(_)));
    assert!(!opened, "a link is text: the desk tablet opens no browser");

    // The fixture page from the protocol and the full sample: no panic, every glyph present.
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../protocol/fixtures/changes.core.json"))
            .expect("fixture parses");
    let page = find_info_page(&fixture)
        .expect("fixture has an infoPage")
        .clone();
    let sample = sample_info_page();
    let mut h = Harness::builder()
        .with_size(vec2(800.0, 1400.0))
        .wgpu()
        .with_context_setup(theme::apply)
        .build_ui(move |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), 0, theme::color::SURFACE);
            rich_text(ui, &page, 1.5);
            rich_text(ui, &sample, 1.5);
        });
    h.run();
    shot(&mut h, "rich_text.png");
}

fn find_info_page(value: &serde_json::Value) -> Option<&serde_json::Value> {
    match value {
        serde_json::Value::Object(map)
            if map.get("c").and_then(|c| c.as_str()) == Some("infoPage") =>
        {
            map.get("body").and_then(|body| body.get("doc"))
        }
        serde_json::Value::Object(map) => map.values().find_map(find_info_page),
        serde_json::Value::Array(items) => items.iter().find_map(find_info_page),
        _ => None,
    }
}

/// A document in the shape the portal's Tiptap editor saves.
fn sample_info_page() -> serde_json::Value {
    use serde_json::{Value, json};
    let text = |t: &str| json!({ "type": "text", "text": t });
    let marked = |t: &str, marks: Value| json!({ "type": "text", "text": t, "marks": marks });
    let paragraph = |content: Value| json!({ "type": "paragraph", "attrs": { "textAlign": null }, "content": content });
    let item = |content: Value| json!({ "type": "listItem", "content": [paragraph(content)] });
    json!({
        "type": "doc",
        "content": [
            { "type": "heading", "attrs": { "level": 1, "textAlign": null }, "content": [text("Neljapäevak 12 · Vooremäe")] },
            paragraph(json!([
                text("Start on avatud "),
                marked("16.00–18.30", json!([{ "type": "bold" }])),
                text(". Finiš suletakse kell "),
                marked("19.30", json!([{ "type": "bold" }])),
                text(". Täpsem juhend on "),
                marked("korraldaja kodulehel", json!([{ "type": "link", "attrs": { "href": "https://example.org/juhend" } }])),
                text("."),
            ])),
            { "type": "heading", "attrs": { "level": 2, "textAlign": null }, "content": [text("Hinnad")] },
            { "type": "bulletList", "content": [
                item(json!([text("Täiskasvanu "), marked("8 €", json!([{ "type": "bold" }]))])),
                item(json!([text("Õpilane, üliõpilane, pensionär "), marked("5 €", json!([{ "type": "bold" }]))])),
                item(json!([text("SI-pulga rent "), marked("1 €", json!([{ "type": "bold" }])), text(" – "), marked("kaotamisel 40 €", json!([{ "type": "highlight", "attrs": { "color": "var(--tt-color-highlight-yellow)" } }]))])),
            ] },
            { "type": "heading", "attrs": { "level": 2, "textAlign": null }, "content": [text("Registreerimise järjekord")] },
            { "type": "orderedList", "attrs": { "start": 1 }, "content": [
                item(json!([text("Küsi nime või EOL koodi ja leia võistleja nimekirjast.")])),
                item(json!([text("Vali rada. "), marked("Eelistatud rada", json!([{ "type": "italic" }])), text(" on tähisega märgitud.")])),
                item(json!([text("Ütle summa valjusti ja vajuta "), marked("Salvesta", json!([{ "type": "bold" }])), text(".")])),
            ] },
            { "type": "blockquote", "content": [paragraph(json!([
                text("Stebby kaudu tasunud võistlejale vali makseviisiks "),
                marked("Stebby", json!([{ "type": "bold" }])),
                text(": tasuda jääb 0 €."),
            ]))] },
            { "type": "heading", "attrs": { "level": 3, "textAlign": null }, "content": [text("Muudatused")] },
            paragraph(json!([
                marked("Rada 6 jääb ära", json!([{ "type": "strike" }])),
                { "type": "hardBreak" },
                marked("Rada 5 on pikendatud 8,9 kilomeetrini", json!([{ "type": "underline" }])),
                text(" ja selle start on "),
                marked("eraldi stardikoridoris", json!([{ "type": "highlight", "attrs": { "color": "var(--tt-color-highlight-green)" } }])),
                text("."),
            ])),
            { "type": "horizontalRule" },
            { "type": "heading", "attrs": { "level": 4, "textAlign": "center" }, "content": [text("Korraldaja")] },
            { "type": "paragraph", "attrs": { "textAlign": "center" }, "content": [text("OK Võru · Õie Šmidt-Žukov · 5555 1234")] },
            { "type": "paragraph", "attrs": { "textAlign": "right" }, "content": [marked("Uuendatud 19.12.2026 kell 14.05", json!([{ "type": "italic" }]))] },
            { "type": "callout", "content": [text("Tundmatu plokk näitab oma teksti.")] },
        ]
    })
}
