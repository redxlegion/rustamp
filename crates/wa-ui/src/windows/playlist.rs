//! The playlist window: a scrollable list of the tracks in the current playlist.

use wa_core::time::format_mmss;

use super::draw_backdrop;
use crate::active::ActiveSkin;
use crate::canvas::{Canvas, Rect};
use crate::model::{HitTarget, UiAction, UiModel};
use crate::scale::ScaledCanvas;
use crate::skin::Skin;
use crate::strings::{StringId, current, current_format};
use crate::widgets::{draw_centred_text, glyph_width, text_width};

/// Height of one playlist row, in logical pixels.
pub const PLAYLIST_ROW_HEIGHT: i32 = 16;

/// Size of the playlist window in logical pixels.
pub const PLAYLIST_WINDOW_SIZE: (u32, u32) = (275, 232);

/// Geometry of every part of the playlist window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaylistLayout {
    /// Title bar.
    pub title_bar: Rect,
    /// The title bar's minimize, shade and close buttons.
    pub buttons: crate::windows::chrome::TitleButtons,
    /// The track list.
    pub list: Rect,
    /// Footer showing how many tracks are in the playlist.
    pub footer: Rect,
}

/// Returns the geometry of the playlist window.
#[must_use]
pub fn playlist_layout(skin: &Skin) -> PlaylistLayout {
    let title_bar = Rect::new(0, 0, 275, skin.title_bar_height);
    let list = Rect::new(
        0,
        title_bar.bottom(),
        275,
        PLAYLIST_WINDOW_SIZE.1.cast_signed() - 14 - title_bar.height,
    );
    let footer = Rect::new(0, list.bottom(), 275, 14);

    PlaylistLayout {
        title_bar,
        buttons: crate::windows::chrome::title_buttons(),
        list,
        footer,
    }
}

/// Renders the playlist window into `canvas`, which must be [`PLAYLIST_WINDOW_SIZE`] times
/// `scale`.
pub fn render_playlist(
    canvas: &mut impl Canvas,
    model: &UiModel,
    skin: &ActiveSkin,
    scale: u32,
    shaded: bool,
) {
    let scale = scale.max(1);
    if scale == 1 {
        draw_playlist(canvas, model, skin, shaded);
        return;
    }

    let mut scaled = ScaledCanvas::new(canvas, scale);
    draw_playlist(&mut scaled, model, skin, shaded);
}

/// Draws the window at logical scale.
fn draw_playlist(canvas: &mut impl Canvas, model: &UiModel, skin: &ActiveSkin, shaded: bool) {
    let layout = playlist_layout(skin.palette);
    canvas.clear(skin.palette.background);
    draw_backdrop(canvas, skin);
    if let Some(background) = skin.sprite("plext.bmp") {
        canvas.blit(
            &background,
            Rect::new(
                0,
                0,
                i32::try_from(background.width).unwrap_or(i32::MAX),
                i32::try_from(background.height).unwrap_or(i32::MAX),
            ),
        );
    }

    canvas.fill_rect(layout.title_bar, skin.palette.title_bar);
    // The classic draws the playlist's text with the skin's own font, the
    // title and the rows alike.
    let font = skin.sprite_font(wa_skin::FontKind::Text);
    if let Some(font) = &font {
        crate::sprite_font::draw_centred_sprite_text(
            canvas,
            font,
            layout.title_bar,
            current(StringId::PlaylistTitle),
        );
    } else {
        draw_centred_text(
            canvas,
            layout.title_bar,
            current(StringId::PlaylistTitle),
            skin.palette.title_text,
        );
    }

    crate::windows::chrome::draw_title_buttons(canvas, skin, &layout.buttons, shaded, None);

    canvas.fill_rect(layout.list, skin.palette.panel);

    let start = clamped_scroll(model, &layout);
    let visible = visible_rows(&layout);
    let mut y = layout.list.y;

    for offset in 0..visible {
        let Some(row) = model.playlist.get(start + offset) else {
            break;
        };

        let selected = model.selected.contains(&row.index);
        let fill = if selected {
            skin.palette.button_active
        } else if row.playing {
            skin.palette.toggle_on
        } else {
            skin.palette.panel
        };
        canvas.fill_rect(
            Rect::new(layout.list.x, y, layout.list.width, PLAYLIST_ROW_HEIGHT),
            fill,
        );

        let marker = if row.playing { "> " } else { "  " };
        let label = format!("{marker}{}  {}", row.index + 1, row.title);
        let text = truncate_to_width(&label, layout.list.width - 4);
        let color = if selected || row.playing {
            skin.palette.button_text
        } else {
            skin.palette.text
        };
        if let Some(font) = &font {
            crate::sprite_font::draw_sprite_text(canvas, font, layout.list.x + 2, y + 4, &text);
        } else {
            canvas.draw_text(layout.list.x + 2, y + 4, &text, color, 1);
        }

        if let Some(length) = row.length {
            let length_text = format_mmss(length);
            if let Some(font) = &font {
                crate::sprite_font::draw_right_sprite_text(
                    canvas,
                    font,
                    layout.list.right() - 4,
                    y + 4,
                    &length_text,
                );
            } else {
                let x = layout.list.right() - 4 - text_width(&length_text);
                if x > layout.list.x {
                    canvas.draw_text(x, y + 4, &length_text, skin.palette.dim_text, 1);
                }
            }
        }

        y += PLAYLIST_ROW_HEIGHT;
    }

    // The classic draws the buttons over the bottom left of the track list.
    crate::windows::playlist_buttons::draw_playlist_buttons(canvas, skin, None);

    canvas.fill_rect(layout.footer, skin.palette.title_bar);
    let count = model.playlist.len().to_string();
    let footer_text = current_format(StringId::PlaylistTrackCount, &[("count", count.as_str())]);
    if let Some(font) = &font {
        crate::sprite_font::draw_centred_sprite_text(canvas, font, layout.footer, &footer_text);
    } else {
        draw_centred_text(canvas, layout.footer, &footer_text, skin.palette.title_text);
    }

    if let Some(shape) = skin.mask("ple") {
        canvas.apply_shape(&shape);
    }
}

/// Number of rows that fit in the list.
fn visible_rows(layout: &PlaylistLayout) -> usize {
    usize::try_from((layout.list.height / PLAYLIST_ROW_HEIGHT).max(0)).unwrap_or(0)
}

/// The first row that can be shown without scrolling past the end.
fn clamped_scroll(model: &UiModel, layout: &PlaylistLayout) -> usize {
    let visible = visible_rows(layout);
    if model.playlist.len() <= visible {
        return 0;
    }

    model.scroll.min(model.playlist.len() - visible)
}

/// Truncates `text` to fit in `width` logical pixels.
fn truncate_to_width(text: &str, width: i32) -> String {
    if text_width(text) <= width {
        return text.to_owned();
    }

    let usable = width.max(0);
    let chars: Vec<char> = text.chars().collect();
    let capacity = usable / glyph_width();
    if capacity < 2 {
        return String::new();
    }

    let keep = capacity - 1;
    let mut truncated: String = chars
        .into_iter()
        .take(usize::try_from(keep).unwrap_or(0))
        .collect();
    truncated.push('~');
    truncated
}

/// Returns the playlist row at `(x, y)`, in logical pixels.
///
/// The row is reported by its position in the playlist, resolved through the model's
/// scroll offset.
#[must_use]
pub fn playlist_hit_test(x: i32, y: i32, model: &UiModel, skin: &Skin) -> Option<HitTarget> {
    let layout = playlist_layout(skin);

    if let Some(button) = crate::windows::chrome::title_button_at(&layout.buttons, x, y) {
        return Some(button);
    }
    if let Some(button) = crate::windows::playlist_buttons::playlist_button_at(x, y) {
        return Some(HitTarget::PlaylistButton(button));
    }
    if layout.title_bar.contains(x, y) {
        return Some(HitTarget::TitleBar);
    }
    if !layout.list.contains(x, y) {
        return None;
    }

    let relative = y - layout.list.y;
    let offset = usize::try_from(relative / PLAYLIST_ROW_HEIGHT).unwrap_or(0);
    let start = clamped_scroll(model, &layout);
    let index = start + offset;

    if index < model.playlist.len() {
        Some(HitTarget::PlaylistRow(index))
    } else {
        None
    }
}

/// Returns the action a click on `target` produces.
#[must_use]
pub fn playlist_action(target: HitTarget, _x: i32, _y: i32, _skin: &Skin) -> Option<UiAction> {
    match target {
        HitTarget::PlaylistRow(index) => Some(UiAction::PlayIndex(index)),
        _ => None,
    }
}
