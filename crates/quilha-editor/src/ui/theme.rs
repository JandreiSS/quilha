//! Colors, fonts and spacing: one place, so that every panel agrees.
//!
//! Depth comes from the surfaces, each a little lighter than the one below it:
//! [`DEEP`], [`PANEL`], [`RAISED`], [`BUTTON`]. Lines are only for what floats.
//! One color, [`ACCENT`], tells what is chosen, focused or the main thing to do.

use std::path::Path;
use std::sync::Arc;

use egui::epaint::Shadow;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Frame, Margin, RichText, Stroke, TextStyle, Theme, Vec2, Visuals, vec2,
};

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Between the panels, and behind the picture.
pub const BACK: Color32 = rgb(0x0f1114);
/// Inside of fields.
pub const DEEP: Color32 = rgb(0x121418);
pub const PANEL: Color32 = rgb(0x1b1d22);
/// Cards, menus and dialogs, above the panels.
pub const RAISED: Color32 = rgb(0x24272d);
pub const BUTTON: Color32 = rgb(0x2e323a);
pub const HOVERED: Color32 = rgb(0x393e48);
pub const PRESSED: Color32 = rgb(0x464c58);
/// Around what floats, and between groups.
pub const EDGE: Color32 = rgb(0x3a3f49);

pub const TEXT: Color32 = rgb(0xd6dae1);
pub const BRIGHT: Color32 = rgb(0xf6f7f9);
pub const WEAK: Color32 = rgb(0x9ca4b1);
/// For signs and guides. Not for text.
pub const FAINT: Color32 = rgb(0x6b7280);

/// Lines and signs of what is chosen.
pub const ACCENT: Color32 = rgb(0x45c4d4);
/// Under the text of the main button.
pub const MAIN: Color32 = rgb(0x14707f);
pub const MAIN_HOVERED: Color32 = rgb(0x177b8b);
/// Under what is selected, with bright text.
pub const SELECTED: Color32 = rgb(0x1c4a55);
pub const WARNING: Color32 = rgb(0xecbd5f);
/// Behind the strip that asks about a conflict.
pub const WARNING_BACK: Color32 = rgb(0x3a2f17);
pub const ERROR: Color32 = rgb(0xf58a80);
pub const GOOD: Color32 = rgb(0x7bcf98);

/// X, Y and Z, everywhere.
pub const AXES: [Color32; 3] = [rgb(0xec6a6a), rgb(0x7bc85c), rgb(0x619bf2)];

/// The distances between things: one of these, everywhere.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S5: f32 = 24.0;

/// Of buttons and fields.
pub const ROW: f32 = 28.0;
pub const RADIUS: CornerRadius = CornerRadius::same(5);
/// Of panels, cards and dialogs.
pub const LARGE_RADIUS: CornerRadius = CornerRadius::same(8);
/// Between the panels.
pub const GAP: i8 = 3;

pub const SMALL: f32 = 12.5;
pub const BODY: f32 = 14.0;
pub const TITLE: f32 = 14.0;
pub const LARGE: f32 = 18.0;
pub const HUGE: f32 = 32.0;

/// The one of titles and of the main button.
const STRONG: &str = "strong";

/// Where the letters come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fonts {
    /// The same in every computer.
    Embedded,
    /// Read from the system each time, and the embedded ones for what is missing.
    System,
}

pub fn apply(ctx: &Context) {
    set_fonts(ctx, Fonts::Embedded);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|style| {
        let font = |size| FontId::new(size, FontFamily::Proportional);
        style.text_styles = [
            (TextStyle::Small, font(SMALL)),
            (TextStyle::Body, font(BODY)),
            (TextStyle::Button, font(BODY)),
            (TextStyle::Monospace, font(BODY)),
            (TextStyle::Heading, strong(LARGE)),
        ]
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(S2, 6.0);
        spacing.button_padding = vec2(10.0, 4.0);
        spacing.interact_size = vec2(ROW, ROW);
        spacing.window_margin = Margin::same(S4 as i8);
        spacing.menu_margin = Margin::same(S1 as i8);
        spacing.icon_width = 16.0;
        spacing.icon_width_inner = 10.0;
        spacing.tooltip_width = 340.0;
        spacing.combo_height = 420.0;
        // Over the contents, and only while they are being looked at.
        spacing.scroll = egui::style::ScrollStyle::floating();
        spacing.scroll.bar_width = 8.0;
        spacing.scroll.floating_width = 4.0;
        spacing.scroll.floating_allocated_width = 0.0;
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.4;
        // What moves by itself would keep the window awake.
        style.animation_time = 0.0;
        style.visuals = visuals();
    });
}

pub fn set_fonts(ctx: &Context, wanted: Fonts) {
    let mut fonts = FontDefinitions::empty();
    let light = FontData::from_static(epaint_default_fonts::UBUNTU_LIGHT);
    fonts.font_data.insert("light".to_owned(), Arc::new(light));
    let (mut normal, mut bold) = (vec!["light".to_owned()], vec!["light".to_owned()]);
    if wanted == Fonts::System {
        for (name, file, family) in [
            ("normal", "segoeui.ttf", &mut normal),
            ("bold", "seguisb.ttf", &mut bold),
        ] {
            if let Some(data) = system_font(file) {
                // Its letters sit low in their lines, below the signs beside them.
                let tweak = FontTweak {
                    y_offset_factor: -0.1,
                    ..FontTweak::default()
                };
                let data = Arc::new(FontData::from_owned(data).tweak(tweak));
                fonts.font_data.insert(name.to_owned(), data);
                family.insert(0, name.to_owned());
            }
        }
    }
    let families = &mut fonts.families;
    families.insert(FontFamily::Proportional, normal.clone());
    families.insert(FontFamily::Monospace, normal);
    families.insert(FontFamily::Name(STRONG.into()), bold);
    ctx.set_fonts(fonts);
}

/// `None` if it is not there, or is not what it should be.
fn system_font(file: &str) -> Option<Vec<u8>> {
    let folder = std::env::var_os("SystemRoot")?;
    let data = std::fs::read(Path::new(&folder).join("Fonts").join(file)).ok()?;
    // egui does not forgive a file that is not a font.
    (data.starts_with(&[0, 1, 0, 0]) && data.len() > 10_000).then_some(data)
}

/// The font of titles.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Under what floats.
const SHADOW: Shadow = Shadow {
    offset: [0, 8],
    blur: 24,
    spread: 0,
    color: Color32::from_black_alpha(120),
};

fn visuals() -> Visuals {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = RAISED;
    visuals.window_stroke = Stroke::new(1.0, EDGE);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = LARGE_RADIUS;
    visuals.extreme_bg_color = DEEP;
    visuals.faint_bg_color = RAISED;
    visuals.weak_text_color = Some(WEAK);
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = ERROR;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = MAIN;
    visuals.selection.stroke = Stroke::new(1.0, BRIGHT);
    visuals.disabled_alpha = 0.45;
    visuals.window_shadow = SHADOW;
    visuals.popup_shadow = SHADOW;

    let widgets = &mut visuals.widgets;
    for (state, fill, edge, text) in [
        (&mut widgets.noninteractive, PANEL, EDGE, TEXT),
        (&mut widgets.inactive, BUTTON, Color32::TRANSPARENT, TEXT),
        (&mut widgets.hovered, HOVERED, Color32::TRANSPARENT, BRIGHT),
        // Also what has the focus.
        (&mut widgets.active, PRESSED, ACCENT, BRIGHT),
        (&mut widgets.open, HOVERED, Color32::TRANSPARENT, BRIGHT),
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
pub fn dialog(ctx: &Context) -> Frame {
    Frame::window(&ctx.global_style()).inner_margin(Margin::same(20))
}

/// Around the contents of a panel, which leaves a gap to the others.
pub fn panel() -> Frame {
    Frame::new()
        .fill(PANEL)
        .corner_radius(LARGE_RADIUS)
        .inner_margin(Margin::same(S2 as i8))
        .outer_margin(Margin::same(GAP))
}

/// A block inside of a panel.
pub fn card() -> Frame {
    Frame::new()
        .fill(RAISED)
        .corner_radius(LARGE_RADIUS)
        .inner_margin(Margin::symmetric(10, 8))
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(SMALL).color(WEAK)
}

/// Of a panel or of a card.
pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).font(strong(TITLE)).color(BRIGHT)
}

/// Of a dialog.
pub fn heading(text: impl Into<String>) -> RichText {
    RichText::new(text).font(strong(LARGE)).color(BRIGHT)
}

/// The size of a field that takes `width`.
pub fn field(width: f32) -> Vec2 {
    vec2(width, ROW)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(color: Color32) -> f32 {
        let [r, g, b, _] = egui::Rgba::from(color).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// As in the WCAG, from 1 to 21.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_text_can_be_read_where_it_is() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        let surfaces = [BACK, DEEP, PANEL, RAISED];
        for back in surfaces {
            for text in [TEXT, BRIGHT, WEAK, ACCENT, WARNING, ERROR, GOOD] {
                let found = contrast(text, back);
                assert!(found >= 4.5, "{text:?} on {back:?}: {found}");
            }
            // Signs need less.
            for sign in AXES {
                assert!(contrast(sign, back) >= 3.0, "{sign:?} on {back:?}");
            }
        }
        for (text, back) in [
            (TEXT, BUTTON),
            (WEAK, BUTTON),
            (BRIGHT, HOVERED),
            (TEXT, HOVERED),
            (BRIGHT, PRESSED),
            (BRIGHT, MAIN),
            (BRIGHT, MAIN_HOVERED),
            (BRIGHT, SELECTED),
            (TEXT, SELECTED),
            (BRIGHT, WARNING_BACK),
            (WARNING, WARNING_BACK),
        ] {
            let found = contrast(text, back);
            assert!(found >= 4.5, "{text:?} on {back:?}: {found}");
        }
    }
}
