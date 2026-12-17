use std::{collections::HashSet, io::Cursor};

use anyhow::{Context, ensure};
use image::{ImageFormat, ImageReader};

pub(super) const FACE_SIZE: (u32, u32) = (324, 540);

pub(super) struct Card {
    pub name: &'static str,
    pub file: &'static str,
    pub bytes: &'static [u8],
}

macro_rules! card {
    ($name:literal, $file:literal) => {
        Card {
            name: $name,
            file: $file,
            bytes: include_bytes!(concat!("../../../../assets/tarot/waite/", $file)),
        }
    };
}

pub(super) static CARDS: [Card; 78] = [
    card!("The Fool", "00_Fool.png"),
    card!("The Magician", "01_Magician.png"),
    card!("The High Priestess", "02_High_Priestess.png"),
    card!("The Empress", "03_Empress.png"),
    card!("The Emperor", "04_Emperor.png"),
    card!("The Hierophant", "05_Hierophant.png"),
    card!("The Lovers", "06_Lovers.png"),
    card!("The Chariot", "07_Chariot.png"),
    card!("Strength", "08_Strength.png"),
    card!("The Hermit", "09_Hermit.png"),
    card!("Wheel of Fortune", "10_Wheel_of_Fortune.png"),
    card!("Justice", "11_Justice.png"),
    card!("The Hanged Man", "12_Hanged_Man.png"),
    card!("Death", "13_Death.png"),
    card!("Temperance", "14_Temperance.png"),
    card!("The Devil", "15_Devil.png"),
    card!("The Tower", "16_Tower.png"),
    card!("The Star", "17_Star.png"),
    card!("The Moon", "18_Moon.png"),
    card!("The Sun", "19_Sun.png"),
    card!("Judgement", "20_Judgement.png"),
    card!("The World", "21_World.png"),
    card!("Ace of Cups", "Cups01.png"),
    card!("Two of Cups", "Cups02.png"),
    card!("Three of Cups", "Cups03.png"),
    card!("Four of Cups", "Cups04.png"),
    card!("Five of Cups", "Cups05.png"),
    card!("Six of Cups", "Cups06.png"),
    card!("Seven of Cups", "Cups07.png"),
    card!("Eight of Cups", "Cups08.png"),
    card!("Nine of Cups", "Cups09.png"),
    card!("Ten of Cups", "Cups10.png"),
    card!("Page of Cups", "Cups11.png"),
    card!("Knight of Cups", "Cups12.png"),
    card!("Queen of Cups", "Cups13.png"),
    card!("King of Cups", "Cups14.png"),
    card!("Ace of Pentacles", "Pents01.png"),
    card!("Two of Pentacles", "Pents02.png"),
    card!("Three of Pentacles", "Pents03.png"),
    card!("Four of Pentacles", "Pents04.png"),
    card!("Five of Pentacles", "Pents05.png"),
    card!("Six of Pentacles", "Pents06.png"),
    card!("Seven of Pentacles", "Pents07.png"),
    card!("Eight of Pentacles", "Pents08.png"),
    card!("Nine of Pentacles", "Pents09.png"),
    card!("Ten of Pentacles", "Pents10.png"),
    card!("Page of Pentacles", "Pents11.png"),
    card!("Knight of Pentacles", "Pents12.png"),
    card!("Queen of Pentacles", "Pents13.png"),
    card!("King of Pentacles", "Pents14.png"),
    card!("Ace of Swords", "Swords01.png"),
    card!("Two of Swords", "Swords02.png"),
    card!("Three of Swords", "Swords03.png"),
    card!("Four of Swords", "Swords04.png"),
    card!("Five of Swords", "Swords05.png"),
    card!("Six of Swords", "Swords06.png"),
    card!("Seven of Swords", "Swords07.png"),
    card!("Eight of Swords", "Swords08.png"),
    card!("Nine of Swords", "Swords09.png"),
    card!("Ten of Swords", "Swords10.png"),
    card!("Page of Swords", "Swords11.png"),
    card!("Knight of Swords", "Swords12.png"),
    card!("Queen of Swords", "Swords13.png"),
    card!("King of Swords", "Swords14.png"),
    card!("Ace of Wands", "Wands01.png"),
    card!("Two of Wands", "Wands02.png"),
    card!("Three of Wands", "Wands03.png"),
    card!("Four of Wands", "Wands04.png"),
    card!("Five of Wands", "Wands05.png"),
    card!("Six of Wands", "Wands06.png"),
    card!("Seven of Wands", "Wands07.png"),
    card!("Eight of Wands", "Wands08.png"),
    card!("Nine of Wands", "Wands09.png"),
    card!("Ten of Wands", "Wands10.png"),
    card!("Page of Wands", "Wands11.png"),
    card!("Knight of Wands", "Wands12.png"),
    card!("Queen of Wands", "Wands13.png"),
    card!("King of Wands", "Wands14.png"),
];

/// Read only PNG metadata at startup. Rasterize the selected cards on demand.
pub(super) fn validate() -> anyhow::Result<()> {
    let mut files = HashSet::new();
    for card in &CARDS {
        ensure!(
            files.insert(card.file),
            "duplicate tarot face {}",
            card.file
        );
        let size = ImageReader::with_format(Cursor::new(card.bytes), ImageFormat::Png)
            .into_dimensions()
            .with_context(|| format!("reading tarot face {}", card.file))?;
        ensure!(size == FACE_SIZE, "unexpected dimensions of {}", card.file);
    }
    Ok(())
}
