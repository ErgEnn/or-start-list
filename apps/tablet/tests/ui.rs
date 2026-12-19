//! Headless UI tests (egui_kittest, wgpu). The screenshots land in
//! `target/ui/shots/` for a human to look at; nothing compares them.

use std::path::PathBuf;

use egui::{
    Event, Modifiers, PointerButton, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase, Vec2, pos2,
    vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use or_tablet::gallery::{Gallery, Page, sample_info_page};
use or_tablet::keyboard::{self, KeyAction, KeyLayout, KeyboardState, Query};
use or_tablet::layout::{self, LayoutInput};
use or_tablet::richtext::rich_text;
use or_tablet::{strings, theme};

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
    h.event(touch(2, TouchPhase::Start, letter('Š')));
    h.event(touch(1, TouchPhase::End, letter('Õ')));
    h.event(touch(2, TouchPhase::End, letter('Š')));
    h.step();
    assert_eq!(h.state().text, "ÕŠ");
    // A↓ B↓ B↑ A↑.
    h.event(touch(1, TouchPhase::Start, letter('A')));
    h.event(touch(2, TouchPhase::Start, letter('B')));
    h.event(touch(2, TouchPhase::End, letter('B')));
    h.event(touch(1, TouchPhase::End, letter('A')));
    h.step();
    assert_eq!(h.state().text, "ÕŠAB");
}

#[test]
fn first_finger_is_not_typed_again_by_its_mouse_echo() {
    // A real touch screen reports the first finger twice: as a touch, then as a mouse press.
    let mut h = typing_harness(0.25, "");
    let (a, b) = (letter('Ä'), letter('Ž'));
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
    assert_eq!(h.state().text, "ÄŽ");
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
// Gallery

/// Held by every test that renders: several wgpu devices drawing at once from
/// parallel test threads crashed the Vulkan driver now and then.
fn gpu() -> std::sync::MutexGuard<'static, ()> {
    static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
    GPU.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn gallery(size: Vec2, setup: impl FnOnce(&mut Gallery)) -> Harness<'static, Gallery> {
    let mut state = Gallery::default();
    setup(&mut state);
    let mut h = Harness::builder()
        .with_size(size)
        .wgpu()
        .with_context_setup(theme::apply)
        .build_ui_state(
            |ui, gallery: &mut Gallery| {
                // The harness insets its ui by 8 px; the app gets the whole window, as under eframe.
                let window = ui.ctx().content_rect();
                let mut full = ui.new_child(egui::UiBuilder::new().max_rect(window));
                full.set_clip_rect(window);
                gallery.ui(&mut full);
            },
            state,
        );
    h.run();
    h
}

fn shot<S>(h: &mut Harness<'_, S>, name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/ui/shots");
    std::fs::create_dir_all(&dir).expect("create shots dir");
    h.render()
        .expect("render")
        .save(dir.join(name))
        .expect("save png");
}

fn searching(gallery: &mut Gallery) {
    gallery.query = Query {
        text: "TAM".to_owned(),
        stale: false,
    };
    gallery.keyboard_open = true;
}

#[test]
fn shots_main_screen() {
    let _gpu = gpu();
    shot(&mut gallery(LANDSCAPE, |_| {}), "main_landscape.png");
    shot(&mut gallery(PORTRAIT, |_| {}), "main_portrait.png");
    shot(&mut gallery(LANDSCAPE, searching), "keyboard_landscape.png");
    shot(&mut gallery(PORTRAIT, searching), "keyboard_portrait.png");
}

#[test]
fn shots_text_scales() {
    let _gpu = gpu();
    for (scale, name) in [(1.0, "1_0"), (2.0, "2_0")] {
        shot(
            &mut gallery(LANDSCAPE, |g| g.text_scale = scale),
            &format!("scale_{name}_landscape.png"),
        );
        let mut h = gallery(PORTRAIT, |g| {
            g.text_scale = scale;
            searching(g);
        });
        shot(&mut h, &format!("scale_{name}_portrait_keyboard.png"));
    }
}

#[test]
fn shots_registration_panel() {
    let _gpu = gpu();
    let open = |g: &mut Gallery| {
        g.panel = Some(2);
        g.payment = Some(3);
    };
    shot(&mut gallery(LANDSCAPE, open), "panel_landscape.png");
    shot(&mut gallery(PORTRAIT, open), "panel_portrait.png");
    // Five payment methods at the largest common text size: they wrap rather than shrink.
    let large = |g: &mut Gallery| {
        open(g);
        g.text_scale = 2.0;
        g.payment = Some(4);
    };
    shot(
        &mut gallery(PORTRAIT, large),
        "panel_portrait_scale_2_0.png",
    );
    shot(
        &mut gallery(LANDSCAPE, large),
        "panel_landscape_scale_2_0.png",
    );
    let wrong_date = |g: &mut Gallery| {
        open(g);
        searching(g);
        g.keyboard_open = true;
        g.wrong_date = true;
        g.sync = 2;
        g.toast = Some(strings::toast_saved("Tamm Mari", "3", &strings::eur(500)));
    };
    shot(
        &mut gallery(LANDSCAPE, wrong_date),
        "wrong_date_landscape.png",
    );
}

#[test]
fn shots_widget_catalogue() {
    let _gpu = gpu();
    shot(
        &mut gallery(vec2(1280.0, 1500.0), |g| g.page = Page::Widgets),
        "widgets.png",
    );
    let large = |g: &mut Gallery| {
        g.page = Page::Widgets;
        g.text_scale = 2.0;
    };
    shot(
        &mut gallery(vec2(800.0, 3000.0), large),
        "widgets_scale_2_0.png",
    );
}

#[test]
fn shots_info_page() {
    let _gpu = gpu();
    shot(
        &mut gallery(PORTRAIT, |g| g.page = Page::Info),
        "info_portrait.png",
    );
    shot(
        &mut gallery(LANDSCAPE, |g| g.page = Page::Info),
        "info_landscape.png",
    );
}

#[test]
fn the_list_is_virtualised() {
    let _gpu = gpu();
    let h = gallery(LANDSCAPE, |_| {});
    // 50,000 competitors, a screenful of row widgets.
    let rows = h.query_all_by_role(egui::Role::Button).count();
    assert!((11..80).contains(&rows), "{rows} buttons on screen");
}

#[test]
fn typing_on_the_mock_searches_and_marks_matches() {
    let _gpu = gpu();
    let mut h = gallery(LANDSCAPE, |_| {});
    h.get_by_label(strings::SEARCH_PLACEHOLDER).click();
    h.run();
    assert!(h.state().keyboard_open);

    let regions = layout::regions(&LayoutInput {
        screen: Rect::from_min_size(Pos2::ZERO, LANDSCAPE),
        keyboard_open: true,
        query_empty: true,
        recents_expanded: true,
        sheet_height: None,
    });
    let keys = keyboard::key_rects(regions.keyboard.expect("keyboard open"), KeyLayout::Search);
    let center = |c: char| {
        keys.iter()
            .find(|&&(_, k)| k == KeyAction::Char(c))
            .expect("key")
            .0
            .center()
    };
    for (id, c) in "ÕUN".chars().enumerate() {
        h.event(touch(id as u64, TouchPhase::Start, center(c)));
        h.event(touch(id as u64, TouchPhase::End, center(c)));
    }
    h.run();
    assert_eq!(h.state().query.text, "ÕUN");
    h.get_by_label("Õunaaed Aino");
    assert!(
        h.query_by_label("Aas Aino").is_none(),
        "only matches are listed"
    );

    // Tapping a row opens the panel and puts the keyboard away.
    h.get_by_label("Õunaaed Aino").click();
    h.run();
    assert!(h.state().panel.is_some() && !h.state().keyboard_open);
}

// ---------------------------------------------------------------------------
// Rich text

#[test]
fn rich_text_renders_every_node_and_opens_links() {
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
    let opened = h.output().platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::OpenUrl(open) if open.url == "https://example.org/juhend")
    });
    assert!(
        opened,
        "tapping the link asks the system browser to open it"
    );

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
