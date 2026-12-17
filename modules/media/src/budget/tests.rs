use tokio_util::{sync::CancellationToken, task::TaskTracker};

use super::*;
use crate::MediaPool;

#[test]
fn admission_is_shared_and_closes_on_shutdown_even_after_slot_release() {
    let stop = CancellationToken::new();
    let pool = MediaPool::new(1, 4, stop.clone(), TaskTracker::new());
    let other = pool.clone();
    let slot = pool.admit().unwrap();
    assert!(matches!(other.admit(), Err(BotError::Busy)));
    drop(slot);
    assert!(other.admit().is_ok());
    stop.cancel();
    assert!(matches!(pool.admit(), Err(BotError::Busy)));
}

#[test]
fn copies_share_the_charge_and_release_it_only_after_the_last_owner() {
    let budget = ByteBudget::new(10);
    let first = budget.try_reserve(10).unwrap().finish(vec![42; 6]).unwrap();
    let preview = first.clone();
    drop(first);
    let remaining = budget.try_reserve(4).unwrap();
    assert!(budget.try_reserve(1).is_err());
    drop(preview);
    assert!(budget.try_reserve(6).is_ok());
    drop(remaining);
    assert!(budget.try_reserve(10).is_ok());
}

#[test]
fn oversized_allocations_and_chunks_cannot_partially_replace_the_buffer() {
    let budget = ByteBudget::new(9);
    assert!(matches!(
        budget.try_reserve(2).unwrap().finish(vec![0; 3]),
        Err(BotError::ImageSize)
    ));
    let mut buffer = budget.buffer(6).unwrap();
    buffer.extend_from_slice(b"abc").unwrap();
    let hold = budget.try_reserve(1).unwrap();
    assert!(matches!(
        buffer.extend_from_slice(b"def"),
        Err(BotError::Busy)
    ));
    drop(hold);
    buffer.extend_from_slice(b"def").unwrap();
    assert!(matches!(
        buffer.extend_from_slice(b"!"),
        Err(BotError::ImageSize)
    ));
    assert_eq!(buffer.finish().unwrap().as_ref(), b"abcdef");
}

#[test]
fn handing_an_owned_file_to_the_sdk_does_not_require_a_second_allocation() {
    let budget = ByteBudget::new(4);
    let png = budget.try_reserve(4).unwrap().finish(vec![1; 4]).unwrap();
    let shared = png.clone();
    assert!(shared.into_upload(&budget).is_err());
    let (bytes, _charge) = png.into_upload(&budget).unwrap();
    assert_eq!(bytes, vec![1; 4]);
    assert!(budget.try_reserve(1).is_err());
}
