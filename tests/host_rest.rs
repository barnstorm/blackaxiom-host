//! Sleeping actors in a composed session (ANIMUS-WP2 3.5 point 4): the session writes an actor only through the
//! kernel's wake-aware doors, so an actor with nothing to do rests between its turns, a host write wakes it, and
//! the settled view of its needs is what both the host and the save read.
//!
//! Run on the needs export the host keeps as a fixture, with one change: Ida decides every four ticks (a fidelity
//! profile), so between her turns there is nothing for her to do. The export is built in a temp dir, as the replay
//! tests build theirs; nothing of the fixture on disk changes.

#![cfg(all(feature = "edict", feature = "animus"))]

use blackaxiom_host::Session;
use nexus::{json, Value};

const EXPORT: &str = "tests/fixtures/needs/dist";

/// The needs export with Ida deciding every four ticks.
fn export() -> String {
    let dir = std::env::temp_dir().join(format!("host-rest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["needs.symbols.json", "needs.edictpack.json", "needs.actorbindings.json", "cng.lock"] {
        std::fs::copy(format!("{EXPORT}/{name}"), dir.join(name)).unwrap();
    }
    let pack = json::parse(&std::fs::read_to_string(format!("{EXPORT}/needs.animuspack.json")).unwrap()).unwrap();
    let mut package = animus::AgentPackage::from_value(&pack).unwrap();
    // The package hashes itself, so it is read, changed and written as a package (as the replay tests do).
    package.fidelity = Some(
        animus::FidelityPolicy::from_value(
            &json::parse(
                r#"{"default": "individual", "hysteresis": 0, "min_residence_ticks": 0,
                    "profiles": {"individual": {"decision_interval": 4, "observes": "all", "executor": "executor:default", "max_agents": 0}},
                    "rules": []}"#,
            )
            .unwrap(),
        )
        .unwrap(),
    );
    std::fs::write(dir.join("needs.animuspack.json"), json::encode(&package.to_value())).unwrap();
    dir.to_str().unwrap().to_string()
}

fn open() -> Session {
    let mut s = Session::open(&export(), "needs", 1, None, &[]).unwrap();
    s.set_action_route("performs").unwrap();
    s
}

/// Ida's hunger as it stands now: the kernel's settled view, the door a host that does not write the actors
/// directly reads (ANIMUS-WP2 3.5 point 3).
fn hunger(s: &Session) -> i64 {
    s.animus_kernel().unwrap().need("agent:ida", "need:hunger").unwrap()
}

/// The ticks at which the world committed a meal.
fn meals(s: &Session) -> Vec<i64> {
    let events = s.provider_events("world", 0, 100_000).unwrap();
    let events = events.get("events").and_then(Value::as_list).unwrap().to_vec();
    events.iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("example:meal")).map(|e| e.get("tick").and_then(Value::as_int).unwrap()).collect()
}

fn step(s: &mut Session, ticks: i64) {
    for _ in 0..ticks {
        let t = s.tick() + 1;
        s.step_tick(t, 1000).unwrap();
    }
}

#[test]
fn an_actor_with_nothing_to_do_rests_between_its_turns() {
    let mut s = open();
    // Past her first meal: her need rises linearly between her turns and nothing else happens to her.
    step(&mut s, 8);
    let kernel = s.animus_kernel().unwrap();
    assert_eq!(kernel.agents.len(), 1, "the fixture holds Ida alone");
    assert!(kernel.asleep() >= 1, "Ida rests when she has nothing to do (asleep: {})", kernel.asleep());
    let h = hunger(&s);
    assert!((300..=900).contains(&h), "her settled hunger is a real one: {h}");
}

#[test]
fn a_host_write_wakes_a_resting_actor_without_moving_its_needs() {
    let mut s = open();
    step(&mut s, 8);
    {
        let kernel = s.animus_kernel().unwrap();
        assert!(kernel.asleep() >= 1, "Ida rests before the claim (asleep: {})", kernel.asleep());
    }
    let settled = hunger(&s);
    // A host write: the claim pins her fidelity through the kernel's wake-aware door.
    s.claim("agent:ida", "host:view").unwrap();
    let kernel = s.animus_kernel().unwrap();
    assert_eq!(kernel.asleep(), 0, "the claim woke her");
    assert_eq!(hunger(&s), settled, "the wake settled her needs, it did not change them");
}

#[test]
fn a_resting_actor_still_decides_when_its_tick_comes() {
    let mut s = open();
    step(&mut s, 3);
    let before = meals(&s).len();
    step(&mut s, 24);
    let after = meals(&s);
    assert!(after.len() > before, "a resting actor still eats when its tick comes: {after:?}");
    // Her hunger never runs away: a meal comes within her decision interval of the threshold.
    assert!(hunger(&s) <= 900, "{}", hunger(&s));
}

#[test]
fn a_saved_session_of_resting_actors_loads_as_it_was() {
    let mut s = open();
    step(&mut s, 6);
    {
        let kernel = s.animus_kernel().unwrap();
        assert!(kernel.asleep() >= 1, "she rests before the save (asleep: {})", kernel.asleep());
    }
    let h = hunger(&s);
    let (mut loaded, _) = Session::load(&export(), "needs", &s.save().unwrap(), None, false).unwrap();
    // A load rebuilds the resting state with everyone awake, and the settled needs are what both hold.
    assert_eq!(hunger(&loaded), h, "the save held her settled needs");
    // And the loaded session still runs: the sleeping-actor discipline survives the round trip.
    step(&mut loaded, 8);
    step(&mut s, 8);
    assert_eq!(meals(&loaded), meals(&s), "the two runs eat alike");
    assert_eq!(
        nexus::json::encode(&loaded.state_hashes()),
        nexus::json::encode(&s.state_hashes()),
        "the two runs agree on the state"
    );
}
