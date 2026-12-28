//! Colors, font and spacing: one place, so that every panel agrees.

use std::sync::Arc;

use egui::epaint::Shadow;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Theme, Vec2, Visuals, vec2,
};

/// Behind the picture and inside of fields.
pub const DEEP: Color32 = Color32::from_rgb(0x15, 0x17, 0x1b);
pub const PANEL: Color32 = Color32::from_rgb(0x20, 0x23, 0x28);
/// Menus, dialogs and headers, above the panels.
pub const RAISED: Color32 = Color32::from_rgb(0x29, 0x2d, 0x34);
pub const BUTTON: Color32 = Color32::from_rgb(0x33, 0x38, 0x40);
pub const HOVERED: Color32 = Color32::from_rgb(0x40, 0x47, 0x51);
pub const PRESSED: Color32 = Color32::from_rgb(0x4b, 0x53, 0x5f);
pub const EDGE: Color32 = Color32::from_rgb(0x3a, 0x3f, 0x48);

pub const TEXT: Color32 = Color32::from_rgb(0xdc, 0xe0, 0xe6);
pub const BRIGHT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const WEAK: Color32 = Color32::from_rgb(0xa3, 0xab, 0xb7);

pub const ACCENT: Color32 = Color32::from_rgb(0x6d, 0xb3, 0xf2);
/// Under what is selected, with bright text.
pub const SELECTED: Color32 = Color32::from_rgb(0x2b, 0x5a, 0x86);
pub const WARNING: Color32 = Color32::from_rgb(0xe9, 0xb9, 0x5a);
pub const ERROR: Color32 = Color32::from_rgb(0xf5, 0x85, 0x7c);

/// X, Y and Z, everywhere.
pub const AXES: [Color32; 3] = [
    Color32::from_rgb(0xe8, 0x5d, 0x5d),
    Color32::from_rgb(0x74, 0xc2, 0x55),
    Color32::from_rgb(0x55, 0x92, 0xee),
];

/// Of buttons, fields and rows.
pub const ROW: f32 = 28.0;
pub const RADIUS: CornerRadius = CornerRadius::same(4);

pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    let light = FontData::from_static(epaint_default_fonts::UBUNTU_LIGHT);
    fonts.font_data.insert("light".to_owned(), Arc::new(light));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec!["light".to_owned()]);
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|style| {
        let font = |size| FontId::new(size, FontFamily::Proportional);
        style.text_styles = [
            (TextStyle::Small, font(13.0)),
            (TextStyle::Body, font(15.0)),
            (TextStyle::Button, font(15.0)),
            (TextStyle::Monospace, font(15.0)),
            (TextStyle::Heading, font(17.0)),
        ]
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(8.0, 6.0);
        spacing.button_padding = vec2(10.0, 4.0);
        spacing.interact_size = vec2(28.0, ROW);
        spacing.window_margin = Margin::same(16);
        spacing.menu_margin = Margin::same(6);
        spacing.icon_width = 18.0;
        spacing.icon_width_inner = 11.0;
        spacing.tooltip_width = 380.0;
        spacing.combo_height = 420.0;
        spacing.scroll.floating = false;
        spacing.scroll.foreground_color = false;
        spacing.scroll.bar_width = 8.0;
        spacing.scroll.bar_outer_margin = 2.0;
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.4;
        style.animation_time = 0.0;
        style.visuals = visuals();
    });
}

fn visuals() -> Visuals {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = RAISED;
    visuals.window_stroke = Stroke::new(1.0, EDGE);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.extreme_bg_color = DEEP;
    visuals.faint_bg_color = RAISED;
    visuals.weak_text_color = Some(WEAK);
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = ERROR;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke = Stroke::new(1.0, BRIGHT);
    visuals.disabled_alpha = 0.6;
    let shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.window_shadow = shadow;
    visuals.popup_shadow = shadow;

    let widgets = &mut visuals.widgets;
    for (state, fill, edge, text) in [
        (&mut widgets.noninteractive, PANEL, EDGE, TEXT),
        (&mut widgets.inactive, BUTTON, BUTTON, TEXT),
        (&mut widgets.hovered, HOVERED, PRESSED, BRIGHT),
        (&mut widgets.active, PRESSED, ACCENT, BRIGHT),
        (&mut widgets.open, HOVERED, PRESSED, BRIGHT),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, edge);
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = RADIUS;
        // What grows under the mouse moves the text next to it.
        state.expansion = 0.0;
    }
    visuals
}

/// Around the contents of a dialog.
pub fn dialog(ctx: &Context) -> egui::Frame {
    egui::Frame::window(&ctx.global_style()).inner_margin(Margin::same(20))
}

/// Around the contents of a panel.
pub fn panel() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .inner_margin(Margin::symmetric(12, 10))
}

pub fn small(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(13.0).color(WEAK)
}

pub fn title(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(17.0).color(BRIGHT)
}

/// The size of a field that takes `width`.
pub fn field(width: f32) -> Vec2 {
    vec2(width, ROW)
}
