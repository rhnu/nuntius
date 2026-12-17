//! Each draw has one set of localized positions, shared by the image and its accompanying list.
mod deck;
mod render;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use ab_glyph::{Font, FontArc, FontRef, VariableFont};
use anyhow::{Context, ensure};
use nuntius_core::{BotError, Spread};
use nuntius_i18n::Locale;
use rand::{Rng, RngExt, seq::IndexedRandom};
use serde::Deserialize;
use strum::VariantArray;
use tokio::sync::Semaphore;
use tracing::instrument;

use crate::{Media, MediaPool};

pub const FONT_LICENSE: &str = include_str!("../../../assets/fonts/NotoSansSC-OFL.txt");
const FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansSC.ttf");
const LAYOUTS: &str = include_str!("../../../assets/tarot/spreads.json");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orientation {
    Upright,
    Reversed,
}

pub struct DrawnCard {
    pub name: &'static str,
    pub position: String,
    pub orientation: Orientation,
    face: &'static [u8],
}

pub struct TarotDraw {
    pub png: Media,
    pub deck_name: String,
    pub spread_name: String,
    pub cards: Vec<DrawnCard>,
}

pub struct TarotService {
    layouts: HashMap<Spread, Arc<Layout>>,
    font: FontArc,
    pool: MediaPool,
    slots: Arc<Semaphore>,
}

impl TarotService {
    /// # Errors
    /// Reports an invalid deck, geometry, label, or embedded font.
    pub fn new(pool: MediaPool, concurrency: usize) -> anyhow::Result<Self> {
        deck::validate()?;
        let mut font = FontRef::try_from_slice(FONT).context("reading tarot label font")?;
        font.set_variation(b"wght", 600.0);
        let mut layouts = HashMap::new();
        for layout in
            serde_json::from_str::<Vec<Layout>>(LAYOUTS).context("reading tarot layouts")?
        {
            let id = layout
                .id
                .parse::<Spread>()
                .context("unknown tarot layout ID")?;
            layout.validate(id, &font)?;
            ensure!(
                layouts.insert(id, Arc::new(layout)).is_none(),
                "duplicate tarot layout {id:?}"
            );
        }
        ensure!(
            layouts.len() == Spread::VARIANTS.len(),
            "missing tarot layouts"
        );
        Ok(Self {
            layouts,
            font: font.into(),
            pool,
            slots: Arc::new(Semaphore::new(concurrency)),
        })
    }

    /// Render outside the Gateway runtime with a slot owned by the blocking task.
    ///
    /// # Errors
    /// Reports overload, cancellation, or a rendering or upload limit failure.
    #[instrument(skip_all, fields(?spread, locale = locale.tag()))]
    pub async fn draw(
        &self,
        spread: Spread,
        locale: Locale,
        upload_limit: u64,
    ) -> Result<TarotDraw, BotError> {
        let slot = Arc::clone(&self.slots)
            .try_acquire_owned()
            .map_err(|_busy| BotError::TarotBusy)?;
        let layout = Arc::clone(self.layouts.get(&spread).ok_or(BotError::InvalidTarot)?);
        let font = self.font.clone();
        let budget = self.pool.budget.clone();
        // A dropped caller or host shutdown cancels the same child token.
        let stop = self.pool.stop.child_token();
        let _guard = stop.clone().drop_guard();
        let span = tracing::Span::current();
        self.pool
            .tasks
            .spawn_blocking(move || {
                let _entered = span.enter();
                let _slot = slot;
                let cards = layout.deal(spread, locale, &mut rand::rng())?;
                let png = render::compose(&layout, &cards, &font, &stop, upload_limit, &budget)?;
                tracing::debug!(
                    cards = cards.len(),
                    png_bytes = png.len(),
                    "tarot spread rendered"
                );
                Ok(TarotDraw {
                    png,
                    deck_name: locale.messages().tarot_decks_waite().to_string(),
                    spread_name: locale.spread(spread),
                    cards,
                })
            })
            .await
            .map_err(|source| {
                BotError::TarotRender
                    .context("joining tarot renderer", std::io::Error::from(source))
            })?
    }
}

#[derive(Deserialize)]
struct Canvas {
    width: u32,
    height: u32,
    background: [u8; 4],
}

#[derive(Deserialize)]
struct Position {
    id: String,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    #[serde(default)]
    z_index: i32,
}

#[derive(Deserialize)]
struct Layout {
    id: String,
    canvas: Canvas,
    positions: Vec<Position>,
}

impl Layout {
    fn validate(&self, spread: Spread, font: &impl Font) -> anyhow::Result<()> {
        let canvas = &self.canvas;
        ensure!(
            (1..=4096).contains(&canvas.width)
                && (1..=4096).contains(&canvas.height)
                && canvas.width * canvas.height <= 4_000_000,
            "invalid dimensions in {spread:?}"
        );
        ensure!(
            (1..=deck::CARDS.len()).contains(&self.positions.len()),
            "invalid number of cards in {spread:?}"
        );
        let mut ids = HashSet::new();
        for p in &self.positions {
            ensure!(
                ids.insert(&p.id),
                "duplicate position {} in {spread:?}",
                p.id
            );
            ensure!(
                p.width > 0
                    && p.height > 0
                    && p.x
                        .checked_add(p.width)
                        .is_some_and(|end| end <= canvas.width)
                    && p.y
                        .checked_add(p.height)
                        .is_some_and(|end| end <= canvas.height),
                "invalid position {} in {spread:?}",
                p.id
            );
            for locale in Locale::ALL {
                let label = locale
                    .position(&p.id, spread)
                    .with_context(|| format!("missing tarot label {}", p.id))?;
                ensure!(
                    !label.is_empty()
                        && label
                            .chars()
                            .all(|ch| ch.is_whitespace() || font.glyph_id(ch).0 != 0),
                    "missing glyph in tarot label {} ({locale:?})",
                    p.id
                );
            }
        }
        Ok(())
    }

    fn deal(
        &self,
        spread: Spread,
        locale: Locale,
        rng: &mut impl Rng,
    ) -> Result<Vec<DrawnCard>, BotError> {
        deck::CARDS
            .sample(rng, self.positions.len())
            .zip(&self.positions)
            .map(|(card, p)| {
                Ok(DrawnCard {
                    name: card.name,
                    face: card.bytes,
                    position: locale
                        .position(&p.id, spread)
                        .ok_or(BotError::InvalidTarot)?,
                    orientation: if rng.random() {
                        Orientation::Reversed
                    } else {
                        Orientation::Upright
                    },
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
