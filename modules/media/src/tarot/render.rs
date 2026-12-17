use std::io::{self, Write};

use ab_glyph::FontArc;
use image::{
    ExtendedColorType, ImageEncoder, ImageFormat, Rgba, RgbaImage,
    codecs::png::PngEncoder,
    imageops::{FilterType, overlay, resize, rotate180_in_place},
};
use imageproc::{
    drawing::{draw_filled_circle_mut, draw_filled_rect_mut, draw_text_mut, text_size},
    rect::Rect,
};
use nuntius_core::BotError;
use tokio_util::sync::CancellationToken;

use super::{DrawnCard, Layout, Orientation, Position};
use crate::{ByteBudget, MAX_PNG_BYTES, Media, budget::MediaBuffer};

fn check(stop: &CancellationToken) -> Result<(), BotError> {
    if stop.is_cancelled() {
        Err(BotError::Busy)
    } else {
        Ok(())
    }
}

pub(super) fn compose(
    layout: &Layout,
    cards: &[DrawnCard],
    font: &FontArc,
    stop: &CancellationToken,
    upload_limit: u64,
    budget: &ByteBudget,
) -> Result<Media, BotError> {
    check(stop)?;
    let canvas = &layout.canvas;
    let _pixels = budget.try_reserve((canvas.width * canvas.height) as usize * 4)?;
    let mut image = RgbaImage::from_pixel(canvas.width, canvas.height, Rgba(canvas.background));
    let mut layers: Vec<_> = layout.positions.iter().zip(cards).collect();
    layers.sort_by_key(|(position, _)| position.z_index);

    for (position, card) in &layers {
        check(stop)?;
        // Decode one face at a time. Resizing uses an intermediate RGBA f32
        // image at the original width, followed by the u8 destination.
        let (width, height) = super::deck::FACE_SIZE;
        let source = width * height * 4;
        let extra = if (position.width, position.height) == (width, height) {
            0
        } else {
            width * position.height * 16 + position.width * position.height * 4
        };
        let _face = budget.try_reserve((source + source.max(extra)) as usize)?;
        let decoded = image::load_from_memory_with_format(card.face, ImageFormat::Png)
            .map_err(|source| BotError::TarotRender.context("decoding tarot face", source))?
            .into_rgba8();
        check(stop)?;
        let mut face = if decoded.dimensions() == (position.width, position.height) {
            decoded
        } else {
            resize(
                &decoded,
                position.width,
                position.height,
                FilterType::Lanczos3,
            )
        };
        check(stop)?;
        if card.orientation == Orientation::Reversed {
            rotate180_in_place(&mut face);
        }
        overlay(
            &mut image,
            &face,
            i64::from(position.x),
            i64::from(position.y),
        );
    }
    // Overlapping positions must not obscure the labels of other cards.
    for (position, card) in layers {
        check(stop)?;
        label(&mut image, position, &card.position, font);
    }

    check(stop)?;
    let limit = usize::try_from(upload_limit)
        .unwrap_or(usize::MAX)
        .min(MAX_PNG_BYTES);
    let mut output = PngOutput {
        buffer: budget.buffer(limit)?,
        failure: None,
        stop,
    };
    let result = PngEncoder::new(&mut output).write_image(
        image.as_raw(),
        canvas.width,
        canvas.height,
        ExtendedColorType::Rgba8,
    );
    check(stop)?;
    // Some PNG trailers are written while the encoder is dropped. Check the sink as well.
    if let Some(error) = output.failure {
        return Err(error);
    }
    result.map_err(|source| BotError::TarotRender.context("encoding tarot PNG", source))?;
    output.buffer.finish()
}

struct PngOutput<'a> {
    buffer: MediaBuffer,
    failure: Option<BotError>,
    stop: &'a CancellationToken,
}

impl Write for PngOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.failure.is_none() {
            self.failure = check(self.stop)
                .and_then(|()| self.buffer.extend_from_slice(bytes))
                .err();
        }
        if self.failure.is_some() {
            return Err(io::Error::other("tarot PNG output stopped"));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

fn coord(value: u32) -> i32 {
    i32::try_from(value).expect("layout dimensions are validated up to 4096 pixels")
}

fn label(image: &mut RgbaImage, p: &Position, text: &str, font: &FontArc) {
    let mut scale = 20.0;
    let (mut width, mut height) = text_size(scale, font, text);
    while width + 32 > p.width && scale > 12.0 {
        scale -= 1.0;
        (width, height) = text_size(scale, font, text);
    }
    let label_width = (width + 30).max(72);
    let x = coord(p.x + p.width.saturating_sub(label_width) / 2);
    let y = coord(p.y) - 46;
    let area = Rect::at(x, y).of_size(label_width, 34);
    let color = Rgba([52, 46, 42, 255]);
    draw_filled_rect_mut(
        image,
        Rect::at(x + 8, y).of_size(label_width - 16, 34),
        color,
    );
    draw_filled_rect_mut(image, Rect::at(x, y + 8).of_size(label_width, 18), color);
    for cx in [x + 8, area.right() - 8] {
        for cy in [y + 8, area.bottom() - 8] {
            draw_filled_circle_mut(image, (cx, cy), 8, color);
        }
    }
    draw_text_mut(
        image,
        Rgba([250, 245, 237, 255]),
        x + coord(label_width - width) / 2,
        y + (34 - coord(height)) / 2,
        scale,
        font,
        text,
    );
}
