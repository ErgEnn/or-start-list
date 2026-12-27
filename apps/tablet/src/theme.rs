//! Visual tokens (docs/rewrite/research/06-ux.md §6) and their application to egui.
//! Light theme only.

use std::sync::Arc;

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke,
    TextStyle, Vec2,
};

pub mod color {
    use egui::Color32;

    // Plain Material: white and grey surfaces, grey 900 for the main action
    // and whatever is selected, green only for "registered / saved".
    pub const SURFACE: Color32 = Color32::WHITE;
    pub const SURFACE_ALT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF5);
    pub const INK_900: Color32 = Color32::from_rgb(0x21, 0x21, 0x21);
    pub const INK_700: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
    pub const INK_500: Color32 = Color32::from_rgb(0x75, 0x75, 0x75);
    pub const LINE: Color32 = Color32::from_rgb(0xE0, 0xE0, 0xE0);
    pub const LINE_STRONG: Color32 = Color32::from_rgb(0xBD, 0xBD, 0xBD);
    /// The header bars are white, with a divider under them.
    pub const HEADER: Color32 = SURFACE;
    pub const ON_HEADER: Color32 = INK_900;
    /// Toasts: Material's snackbar grey.
    pub const TOAST: Color32 = Color32::from_rgb(0x32, 0x32, 0x32);
    /// Grey text and outlines on a toast.
    pub const ON_TOAST_DIM: Color32 = Color32::from_rgb(0xBD, 0xBD, 0xBD);
    pub const PRIMARY: Color32 = INK_900;
    pub const PRIMARY_PRESSED: Color32 = Color32::from_rgb(0x42, 0x42, 0x42);
    /// Registered, saved.
    pub const SUCCESS: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
    pub const SUCCESS_TINT: Color32 = Color32::from_rgb(0xE8, 0xF5, 0xE9);
    /// Focus outlines, cursors and links: the primary grey, no second hue.
    pub const ACCENT: Color32 = INK_900;
    pub const ACCENT_TINT: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xEE);
    /// Highlighted text on the info pages.
    pub const MARKER: Color32 = Color32::from_rgb(0xFF, 0xE0, 0x66);
    pub const WARN: Color32 = Color32::from_rgb(0xFF, 0xC5, 0x3D);
    pub const WARN_INK: Color32 = Color32::from_rgb(0x3D, 0x2A, 0x00);
    pub const OFFLINE: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);
    /// The waterproof-map block: the one loud colour of the registration screen.
    pub const WATERPROOF: Color32 = Color32::from_rgb(0x15, 0x65, 0xC0);
    pub const DANGER: Color32 = Color32::from_rgb(0xC6, 0x28, 0x28);
    /// Fill of the keyboard's function keys (Peida, Tühjenda, backspace).
    pub const KEY_ALT: Color32 = Color32::from_rgb(0xE0, 0xE0, 0xE0);
}

pub const RADIUS: CornerRadius = CornerRadius::same(4);
pub const RADIUS_PANEL: CornerRadius = CornerRadius::same(4);
pub const RADIUS_BADGE: CornerRadius = CornerRadius::same(4);

/// The outline of an idle control.
pub fn outline() -> Stroke {
    Stroke::new(1.0, color::LINE_STRONG)
}

/// A quiet divider.
pub fn divider() -> Stroke {
    Stroke::new(1.0, color::LINE)
}

pub const GAP: f32 = 8.0;
pub const PAD: f32 = 16.0;
pub const SECTION_GAP: f32 = 28.0;

/// Nothing tappable is smaller than this in either direction.
pub const TOUCH_MIN: f32 = 48.0;
pub const SAVE_HEIGHT: f32 = 64.0;

/// Chrome (header, chips, search row) does not follow the text-scale setting.
/// Widgets that take a scale draw chrome when given this one: 16 × 1.25 = 20 px.
pub const CHROME_SCALE: f32 = 1.25;
pub const CHROME_FONT: f32 = 20.0;
pub const CAPTION_FONT: f32 = 16.0;
pub const LABEL_FONT: f32 = 14.0;
pub const KEY_FONT: f32 = 26.0;

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// For numbers: EOL codes, years, card numbers, times, amounts in tables.
/// Inter with its tabular digits: every digit as wide as the next, same look as the text.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Content font size `f` for text scale `s` (1.0–2.5).
pub fn content_size(s: f32) -> f32 {
    16.0 * s
}

pub fn secondary_size(s: f32) -> f32 {
    (0.8 * content_size(s)).max(14.0)
}

pub fn title_size(s: f32) -> f32 {
    1.25 * content_size(s)
}

/// Default height of a control whose text follows the text scale.
pub fn control_height(s: f32) -> f32 {
    (2.2 * content_size(s)).max(56.0)
}

/// The course buttons are the biggest targets of the registration screen.
pub fn course_button_height(s: f32) -> f32 {
    (3.5 * content_size(s)).clamp(80.0, 120.0)
}

/// `color` at `alpha` over white, as an opaque colour (payment-group row tint is 12 %).
pub fn tint(color: Color32, alpha: f32) -> Color32 {
    let mix = |c: u8| (255.0 + (f32::from(c) - 255.0) * alpha).round() as u8;
    Color32::from_rgb(mix(color.r()), mix(color.g()), mix(color.b()))
}

/// The pressed look: 8 % black over `color`.
pub fn pressed(color: Color32) -> Color32 {
    let mix = |c: u8| (f32::from(c) * 0.92).round() as u8;
    Color32::from_rgb(mix(color.r()), mix(color.g()), mix(color.b()))
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let regular = include_bytes!("../assets/fonts/Inter-Regular.ttf");
    let semibold = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
    fonts.font_data.insert(
        "Inter-Regular".into(),
        Arc::new(FontData::from_static(regular)),
    );
    fonts.font_data.insert(
        "Inter-SemiBold".into(),
        Arc::new(FontData::from_static(semibold)),
    );
    fonts
        .families
        .insert(FontFamily::Proportional, vec!["Inter-Regular".into()]);
    // Inter-Regular with the digits swapped for its own tabular ones (the `tnum` feature,
    // which egui cannot switch on), so that numbers line up in columns.
    // Made with fontTools: every cmap entry whose glyph the `tnum` lookup maps is pointed
    // at the mapped glyph. Repeat that when Inter-Regular.ttf is replaced.
    let mono = include_bytes!("../assets/fonts/Inter-Tabular.ttf");
    fonts
        .font_data
        .insert("Inter-Tabular".into(), Arc::new(FontData::from_static(mono)));
    fonts.families.insert(
        FontFamily::Monospace,
        vec!["Inter-Tabular".into(), "Inter-Regular".into()],
    );
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        vec!["Inter-SemiBold".into()],
    );
    fonts
}

/// Install fonts and the light theme. Call once at start-up.
pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Light);
    ctx.options_mut(|options| {
        // A slow, deliberate press with a gloved finger is still a tap.
        options.input_options.max_click_duration = 5.0;
    });
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, regular(CAPTION_FONT)),
            (TextStyle::Body, regular(CHROME_FONT)),
            (TextStyle::Monospace, mono(CHROME_FONT)),
            (TextStyle::Button, semibold(CHROME_FONT)),
            (TextStyle::Heading, semibold(KEY_FONT)),
        ]
        .into();
        style.animation_time = 0.12;
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = f32::INFINITY;

        let spacing = &mut style.spacing;
        spacing.item_spacing = Vec2::splat(GAP);
        spacing.button_padding = Vec2::new(PAD, GAP);
        spacing.interact_size = Vec2::splat(TOUCH_MIN);
        spacing.scroll.floating = true;
        spacing.scroll.bar_width = 6.0;
        spacing.scroll.active_handle_opacity = 0.3;

        let visuals = &mut style.visuals;
        visuals.dark_mode = false;
        visuals.override_text_color = Some(color::INK_900);
        visuals.panel_fill = color::SURFACE_ALT;
        visuals.window_fill = color::SURFACE;
        visuals.extreme_bg_color = color::SURFACE;
        visuals.faint_bg_color = color::SURFACE_ALT;
        visuals.hyperlink_color = color::ACCENT;
        visuals.warn_fg_color = color::OFFLINE;
        visuals.error_fg_color = color::DANGER;
        visuals.selection.bg_fill = color::ACCENT_TINT;
        visuals.selection.stroke = Stroke::new(2.0, color::ACCENT);
        visuals.window_corner_radius = RADIUS_PANEL;
        visuals.menu_corner_radius = RADIUS_PANEL;
        visuals.window_stroke = Stroke::new(1.0, color::LINE);
        visuals.window_shadow = egui::Shadow::NONE;
        visuals.popup_shadow = egui::Shadow::NONE;

        // No hover states: hovered looks like idle, only a press darkens.
        let widgets = &mut visuals.widgets;
        for w in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
        ] {
            w.bg_fill = color::SURFACE;
            w.weak_bg_fill = color::SURFACE;
            w.bg_stroke = outline();
            w.fg_stroke = Stroke::new(2.0, color::INK_900);
            w.corner_radius = RADIUS;
            w.expansion = 0.0;
        }
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, color::LINE);
        for w in [&mut widgets.active, &mut widgets.open] {
            w.bg_fill = pressed(color::SURFACE);
            w.weak_bg_fill = pressed(color::SURFACE);
            w.bg_stroke = outline();
            w.fg_stroke = Stroke::new(2.0, color::INK_900);
            w.corner_radius = RADIUS;
            w.expansion = 0.0;
        }
    });
}
