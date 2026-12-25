//! What a tick costs, held where every run of the suite sees it. The release budgets time a session, and so are run by
//! hand; this counts the blocks of memory a tick asks for, which is the same on every machine and in every build, and
//! which a tick's time follows. A copy made for each actor, or for each pair of them, shows here the day it is written.
//!
//! The fixtures are villages of ten who sleep, work and talk: one of them, and four in one world.

#![cfg(all(feature = "edict", feature = "animus"))]

use blackaxiom_host::Session;
use nexus::Value;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// The blocks this thread has asked for.
    static MADE: Cell<u64> = const { Cell::new(0) };
}

struct Counted;

fn count() {
    let _ = MADE.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call goes to the system's allocator as it came; only a number of this thread is changed beside it.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        System.dealloc(block, layout)
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        System.realloc(block, layout, size)
    }
}

#[global_allocator]
static HEAP: Counted = Counted;

const DAY: i64 = 24;

/// The blocks asked for in each tick of days two and three, and what the actors did in the three days.
fn run(export: &str) -> (Vec<u64>, usize) {
    let mut s = Session::open(export, "life", 1, None, &[]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    let mut made = Vec::new();
    while s.tick() < 3 * DAY {
        let t = s.tick() + 1;
        let before = MADE.get();
        s.step_tick(t, 1_000_000).unwrap();
        if t > DAY {
            made.push(MADE.get() - before);
        }
    }
    let events = s.provider_events("world", 0, 1_000_000).unwrap();
    let did = events.get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("type").and_then(Value::as_str).is_some_and(|t| ["life:sleep", "life:work", "life:talk"].contains(&t)));
    (made, did.count())
}

#[test]
fn a_tick_asks_for_no_more_memory_than_its_budget_and_for_four_villages_four_times_as_much() {
    let (one, did) = run("tests/fixtures/village/dist");
    let (four, did_by_four) = run("tests/fixtures/villages/dist");
    // Each sleeps and talks once a day, and all but the loafers (two in ten, ten in forty) work.
    assert_eq!((did, did_by_four), (3 * (10 + 10 + 8), 3 * (40 + 40 + 30)), "the villagers live, or a cheap tick proves nothing");

    let busiest = |made: &[u64]| *made.iter().max().unwrap();
    let total = |made: &[u64]| made.iter().sum::<u64>();
    println!("one village: busiest tick {}, two days {}; four: {}, {}", busiest(&one), total(&one), busiest(&four), total(&four));
    assert!(busiest(&one) <= BUSIEST, "the busiest tick of ten actors asked for {} blocks, of {BUSIEST}", busiest(&one));
    assert!(total(&one) <= TWO_DAYS, "two days of ten actors asked for {} blocks, of {TWO_DAYS}", total(&one));
    assert!(total(&four) * 10 <= total(&one) * 4 * 11, "four villages cost more than four times one: {} and {}", total(&four), total(&one));
}

/// A quarter above what was measured on 2026-12-17. Raise one only for something the suite is meant to do more of.
const BUSIEST: u64 = 25_000;
const TWO_DAYS: u64 = 570_000;
