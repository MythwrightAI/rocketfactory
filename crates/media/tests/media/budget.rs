//! The budget: exact charges, blocks with their rounding, and charges given back.

use rocketfactory_core::BLOCK;
use rocketfactory_media::{Budget, BudgetError};

#[test]
fn a_charge_is_exactly_the_bytes_asked_and_a_block_adds_the_allocators_rounding() {
    let mut budget = Budget::new(1_000);
    budget.charge(10).unwrap();
    assert_eq!(budget.charged(), 10);
    budget.block(10).unwrap();
    assert_eq!(budget.charged(), 20 + BLOCK as u64);
    budget.list::<u64>(3).unwrap();
    assert_eq!(budget.charged(), 20 + 24 + 2 * BLOCK as u64);
    budget.keeps::<u32>(5).unwrap();
    assert_eq!(budget.charged(), 20 + 24 + 9 + 3 * BLOCK as u64);
    assert_eq!(budget.left(), 1_000 - budget.charged());
}

#[test]
fn a_charge_past_the_most_is_refused_and_charges_nothing() {
    let mut budget = Budget::new(100);
    budget.charge(60).unwrap();
    assert_eq!(budget.charge(41), Err(BudgetError::Past { asked: 41, left: 40, most: 100 }));
    assert_eq!(budget.charged(), 60);
    budget.charge(40).unwrap();
    assert_eq!(budget.left(), 0);
    assert_eq!(budget.charge(1), Err(BudgetError::Past { asked: 1, left: 0, most: 100 }));
}

#[test]
fn a_list_is_counted_in_64_bits_on_every_target_so_one_past_any_address_space_is_refused() {
    let mut budget = Budget::new(1 << 40);
    assert_eq!(budget.list::<u64>(u64::MAX), Err(BudgetError::Past { asked: u64::MAX, left: 1 << 40, most: 1 << 40 }));
    // Past 32 bits of bytes, which a WebAssembly target's own count would have wrapped or capped at 4 GiB.
    let len = 1u64 << 30;
    assert_eq!(budget.list::<u64>(len), Ok(()));
    assert_eq!(budget.charged(), (len << 3) + BLOCK as u64);
    let mut budget = Budget::new(u64::MAX);
    assert_eq!(budget.block(usize::MAX), Ok(()));
    assert_eq!(budget.charged(), u64::try_from(usize::MAX).unwrap());
}

#[test]
fn what_is_given_back_is_what_was_charged_and_no_more() {
    let mut budget = Budget::new(100);
    budget.charge(30).unwrap();
    budget.release(10).unwrap();
    assert_eq!(budget.charged(), 20);
    assert_eq!(budget.release(21), Err(BudgetError::Unheld { released: 21, charged: 20 }));
    assert_eq!(budget.charged(), 20);
    budget.release(20).unwrap();
    assert_eq!(budget.left(), 100);
}

#[test]
fn a_charge_measured_by_the_difference_across_a_read_gives_back_its_whole_peak() {
    // A join reads one movie after another: what a read charged, temporary charges let go before it ended included, is
    // what it holds, measured by what is left before and after.
    let mut budget = Budget::new(1_000);
    let before = budget.charged();
    budget.block(100).unwrap();
    budget.charge(50).unwrap();
    let held = budget.charged() - before;
    budget.release(held).unwrap();
    assert_eq!(budget.charged(), before);
}

#[test]
fn each_refusal_is_a_sentence() {
    assert_eq!(
        BudgetError::Past { asked: 41, left: 40, most: 100 }.to_string(),
        "It would keep 41 bytes more, and only 40 of the 100 it may keep are left."
    );
    assert_eq!(
        BudgetError::Unheld { released: 21, charged: 20 }.to_string(),
        "21 bytes were given back, and only 20 were charged: the code that charged them is wrong."
    );
}
