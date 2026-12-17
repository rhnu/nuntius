use std::io::{Read, Write};

use nuntius_core::{BotError, diagnostics::LatexDiagnostic};
use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_render::{RenderOptions, render_to_png};
use ratex_types::{color::Color, display_item::DisplayList, math_style::MathStyle};

use super::{MAX_PNG_BYTES, MAX_SOURCE_UNITS, diagnostics, validate_source};

pub(super) const INVALID: u8 = 2;
pub(super) const TOO_LARGE: u8 = 3;
pub(super) const IO_FAILURE: u8 = 4;
pub(super) const RENDER_FAILURE: u8 = 5;

const FONT_SIZE: f32 = 32.0;
const PADDING: f32 = 16.0;
const PIXEL_RATIO: f32 = 2.0;

/// Read one bounded formula. Only the parent receives the PNG or private diagnostic.
#[must_use]
pub fn run_worker() -> u8 {
    let mut source = String::new();
    if std::io::stdin()
        .take((MAX_SOURCE_UNITS * 4 + 1) as u64)
        .read_to_string(&mut source)
        .is_err()
    {
        return IO_FAILURE;
    }
    let (bytes, status) = match render(&source) {
        Ok(png) => (png, 0),
        Err(BotError::LatexDiagnostic(diagnostic)) => {
            let Some(bytes) = diagnostics::encode(&diagnostic) else {
                return IO_FAILURE;
            };
            (bytes, INVALID)
        },
        Err(BotError::LatexSize) => return TOO_LARGE,
        Err(_) => return RENDER_FAILURE,
    };
    let mut output = std::io::stdout().lock();
    if output
        .write_all(&bytes)
        .and_then(|()| output.flush())
        .is_err()
    {
        return IO_FAILURE;
    }
    status
}

fn render(source: &str) -> Result<Vec<u8>, BotError> {
    validate_source(source)?;
    let ast = diagnostics::parse_source(source).map_err(BotError::LatexDiagnostic)?;
    let options = LayoutOptions::default()
        .with_style(MathStyle::Display)
        .with_color(Color::BLACK);
    let display = to_display_list(&layout(&ast, &options));
    if display.items.is_empty() {
        return Err(BotError::LatexDiagnostic(LatexDiagnostic::invisible()));
    }
    validate_dimensions(&display)?;
    let png = render_to_png(
        &display,
        &RenderOptions {
            font_size: FONT_SIZE,
            padding: PADDING,
            device_pixel_ratio: PIXEL_RATIO,
            // The opaque background preserves contrast under both Discord themes.
            background_color: Color::rgb(244.0 / 255.0, 244.0 / 255.0, 245.0 / 255.0),
            ..RenderOptions::default()
        },
    )
    .map_err(|_private_detail| BotError::LatexRender)?;
    if png.len() > MAX_PNG_BYTES {
        return Err(BotError::LatexSize);
    }
    Ok(png)
}

/// Bound the raster before allocating the pixel buffer inside `RaTeX`.
fn validate_dimensions(display: &DisplayList) -> Result<(), BotError> {
    let pixels = |em: f64| {
        ((em * f64::from(FONT_SIZE) + 2.0 * f64::from(PADDING)) * f64::from(PIXEL_RATIO)).ceil()
    };
    let width = pixels(display.width);
    let height = pixels(display.height + display.depth);
    if !(1.0..=4096.0).contains(&width)
        || !(1.0..=2048.0).contains(&height)
        || width * height > 8_000_000.0
    {
        return Err(BotError::LatexSize);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
