//! What an action satisfies, in a session (ANIMUS §9.1: a need is changed by "elapsed logical time and relevant
//! events"; SCRIBE's actor bindings: "The kernel does not hold these; a host does"). Run on the needs export the host
//! keeps as a fixture: Ida starts at hunger 300, gains 100 a tick, eats from 500 on, and a meal takes 600 away.

#![cfg(all(feature = "edict", feature = "animus"))]

use blackaxiom_host::Session;
use nexus::{json, Value};

const EXPORT: &str = "tests/fixtures/needs/dist";

fn open() -> Session {
    let mut s = Session::open(EXPORT, "needs", 1, None, &[]).unwrap();
    s.set_action_route("performs").unwrap();
    s
}

fn hunger(s: &Session) -> i64 {
    // The settled view: the door a host that does not write the actors directly reads (ANIMUS-WP2 3.5 point 3).
    s.animus_kernel().unwrap().need("agent:ida", "need:hunger").unwrap()
}

/// The ticks at which the world committed a meal.
fn meals(s: &Session) -> Vec<i64> {
    let events = s.provider_events("world", 0, 100_000).unwrap();
    let events = events.get("events").and_then(Value::as_list).unwrap().to_vec();
    events.iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("example:meal")).map(|e| e.get("tick").and_then(Value::as_int).unwrap()).collect()
}

fn run_to(s: &mut Session, last: i64) -> Vec<i64> {
    let mut after = Vec::new();
    while s.tick() < last {
        let t = s.tick() + 1;
        s.step_tick(t, 1000).unwrap();
        after.push(hunger(s));
    }
    after
}

#[test]
fn a_need_falls_when_the_world_has_carried_out_the_action_that_satisfies_it() {
    let mut s = open();
    let hungry = run_to(&mut s, 20);
    let meals = meals(&s);
    assert!(meals.len() >= 2, "Ida eats more than once in twenty ticks: {meals:?}, hunger {hungry:?}");
    assert!(meals.windows(2).all(|w| w[1] - w[0] >= 4), "and not again until she is hungry: {meals:?}, hunger {hungry:?}");
    assert!(hungry.iter().all(|h| *h <= 700), "her hunger never runs away: {hungry:?}");
    assert!(hungry.windows(2).any(|w| w[1] < w[0]), "{hungry:?}");
}

#[test]
fn a_need_falls_once_for_an_outcome_whoever_carried_the_action_out() {
    // The host carries Ida's actions out: it reports the meal done, under its name or not, and reports it again.
    for named in [true, false] {
        let mut s = open();
        let epoch = s.claim("agent:ida", "host:view").unwrap().get("epoch").and_then(Value::as_int).unwrap() as u64;
        let held = loop {
            let t = s.tick() + 1;
            assert!(t < 10, "Ida wants to eat");
            s.step_tick(t, 1000).unwrap();
            if let Some(i) = s.host_intents().as_list().and_then(|l| l.first().cloned()) {
                break i.get("id").and_then(Value::as_str).unwrap().to_string();
            }
        };
        let before = hunger(&s);
        for _ in 0..2 {
            match named {
                true => s.report_outcome_as(&held, "host:view", epoch, true, "OK", Value::Null).unwrap(),
                false => s.report_outcome(&held, true, "OK").unwrap(),
            };
        }
        assert_eq!(hunger(&s), (before - 600).max(0), "named {named}: once");
        assert!(meals(&s).is_empty(), "the world was sent nothing");
    }
}

#[test]
fn an_action_that_failed_satisfies_nothing() {
    let mut s = open();
    let epoch = s.claim("agent:ida", "host:view").unwrap().get("epoch").and_then(Value::as_int).unwrap() as u64;
    run_to(&mut s, 4);
    let held = s.host_intents().as_list().and_then(|l| l.first().cloned()).expect("Ida wants to eat").get("id").and_then(Value::as_str).unwrap().to_string();
    let before = hunger(&s);
    s.report_outcome_as(&held, "host:view", epoch, false, "FAILED", Value::Null).unwrap();
    assert_eq!(hunger(&s), before);
}

#[test]
fn a_saved_session_goes_on_eating_as_the_one_that_was_not_saved() {
    let mut s = open();
    run_to(&mut s, 5);
    let (mut loaded, _) = Session::load(EXPORT, "needs", &s.save().unwrap(), None, false).unwrap();
    assert_eq!(run_to(&mut loaded, 20), run_to(&mut s, 20));
    assert_eq!(meals(&loaded), meals(&s));
    assert_eq!(json::encode(&loaded.state_hashes()), json::encode(&s.state_hashes()));
}
