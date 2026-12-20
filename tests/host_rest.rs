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
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const EXPORT: &str = "tests/fixtures/needs/dist";

struct TempExport(PathBuf);

impl TempExport {
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempExport {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The needs export with Ida deciding every four ticks.
fn export() -> TempExport {
    // Each open or load owns its directory. Skip stale directories left by a previous run.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let export = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("host-rest-{}-{id}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => break TempExport(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("cannot create {}: {e}", dir.display()),
        }
    };
    let dir = &export.0;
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
    export
}

fn open() -> Session {
    let mut s = Session::open(export().path(), "needs", 1, None, &[]).unwrap();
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
fn concurrent_readers_have_independent_exports() {
    let first = export();
    let second = export();
    assert_ne!(first.path(), second.path());
    let path = second.0.clone();
    drop(second);
    assert!(!path.exists());
    assert!(first.0.join("needs.animuspack.json").is_file());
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
    let (mut loaded, _) = Session::load(export().path(), "needs", &s.save().unwrap(), None, false).unwrap();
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
