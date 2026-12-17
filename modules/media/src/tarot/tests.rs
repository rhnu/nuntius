use rand::{SeedableRng, rngs::StdRng};

use super::*;

#[test]
fn draw_preserves_position_order_and_never_repeats_a_card() {
    let layout = Layout {
        id: "three-card".to_owned(),
        canvas: Canvas {
            width: 900,
            height: 550,
            background: [255; 4],
        },
        positions: ["past", "present", "future"]
            .into_iter()
            .enumerate()
            .map(|(i, id)| Position {
                id: id.to_owned(),
                x: u32::try_from(i).unwrap() * 300,
                y: 50,
                width: 300,
                height: 500,
                z_index: 0,
            })
            .collect(),
    };
    let mut rng = StdRng::seed_from_u64(17);
    let cards = layout
        .deal(Spread::ThreeCard, Locale::En, &mut rng)
        .unwrap();
    assert_eq!(
        cards
            .iter()
            .map(|card| card.position.as_str())
            .collect::<Vec<_>>(),
        ["Past", "Present", "Future"]
    );
    assert_eq!(
        cards
            .iter()
            .map(|card| card.name)
            .collect::<HashSet<_>>()
            .len(),
        3
    );
}
