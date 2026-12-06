//! A save restores to the same frontier (NEXUS §18: "On restore, validate the complete manifest, restore all
//! components without executing decisions, reconcile pending operations, restore cursors and barriers, then enable
//! dispatch"), so the next tick from the restored session moves the world as the original's did. Run on the alife
//! export the baseline writes (baseline/runs-phase9c/alife-export/dist); the test fails where it is absent.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::Session;
use nexus::{json, Value};
use std::collections::BTreeMap;

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";

/// The export folder. The other tests of this package return early where the fixture is absent; these fail.
fn export() -> String {
    let symbols = format!("{EXPORT}/alife.symbols.json");
    assert!(std::path::Path::new(&symbols).exists(), "the alife export is absent: {symbols} (the baseline writes it)");
    EXPORT.to_string()
}

fn open(graphs: &[&str]) -> Session {
    let graphs: Vec<String> = graphs.iter().map(|g| g.to_string()).collect();
    Session::open(&export(), "alife", 1, None, &graphs).unwrap()
}

fn step(s: &mut Session) -> Value {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap()
}

/// A brawl at the market, which the world commits in its next tick: it opens the hearing graph, whose host task
/// becomes a request outstanding at the host.
fn brawl(s: &mut Session) {
    s.submit(&json::parse(r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:cal","record":"place:market"}}}"#).unwrap()).unwrap();
}

/// A session at tick 2 with the hearing graph open (its host task a request outstanding at the host), gil claimed
/// and holding an intent for the host, and a host command the world has taken and not yet answered.
fn at_the_frontier() -> Session {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.claim("agent:gil", "host:view").unwrap();
    brawl(&mut s);
    step(&mut s);
    step(&mut s);
    let queued = s.submit(&json::parse(r#"{"id":"host:queued:1","type":"core:set_attr","params":{"entity":"site:north","key":"note","value":"saved while queued"}}"#).unwrap()).unwrap();
    assert_eq!(queued.get("status").and_then(Value::as_str), Some("queued"), "the world takes the command and answers it in its next tick: {queued:?}");
    assert_eq!(s.tick(), 3, "opened at tick 1 (the world's setup), then two ticks");
    s
}

fn hashes(s: &Session) -> BTreeMap<String, String> {
    s.state_hashes().as_map().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    v.get(key).and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// A save made with an open graph (the hearing, its host task outstanding), a queued intent (a host command the
/// world has taken and not answered) and a claim (gil, holding an intent for the host) loads to the same frontier:
/// the tick, the three state hashes, the narrative's requests, the held intents and the open intents are the saved
/// ones, and the next tick on both moves the world to the same hash (NEXUS §18: "restore all components"; I-17).
#[test]
fn a_save_with_an_open_graph_a_queued_intent_and_a_claim_loads_to_the_same_frontier() {
    let mut s = at_the_frontier();
    let requests = s.narrative_requests();
    assert!(requests.iter().any(|r| r.get("target_adapter").and_then(Value::as_str) == Some("host") && r.get("graph_id").and_then(Value::as_str) == Some("example:hearing") && r.get("status").and_then(Value::as_str) == Some("pending")), "the hearing's host task is outstanding: {requests:?}");
    let held = s.host_intents();
    assert!(held.as_list().map_or(false, |l| l.iter().any(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil"))), "the claimed actor holds an intent for the host: {held:?}");
    let open = s.open_intents("action:").unwrap();
    assert_eq!(open.as_list().map(|l| l.len()), Some(1), "one action intent open, gil's: {open:?}");
    let save = s.save().unwrap();
    assert_eq!(save.get("unsaved"), Some(&Value::List(Vec::new())), "every present slot is in the checkpoint: {:?}", save.get("unsaved"));
    let slots = s.slots();
    let mut components: Vec<String> = ["world", "agency", "narrative"].iter().filter_map(|k| slots.get(k).and_then(Value::as_str).map(str::to_string)).collect();
    components.push(s.session_id.clone());
    assert_eq!(sorted(strs(&save, "components")), sorted(components), "the components by instance id, the composition's record beside them");

    let (mut b, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert_eq!(sorted(strs(&loaded, "restored")), ["agency", "coordinator", "narrative", "world"], "{loaded:?}");
    assert_eq!(strs(&loaded, "restarted"), Vec::<String>::new(), "{loaded:?}");
    assert_eq!(strs(&loaded, "mismatched"), Vec::<String>::new(), "each slot restored to the state hash it saved: {loaded:?}");
    assert_eq!(loaded.get("unsaved"), Some(&Value::List(Vec::new())), "{loaded:?}");
    assert_eq!(b.tick(), s.tick(), "at the saved tick");
    assert_eq!(hashes(&b), hashes(&s), "the world's, the agency's and the narrative's state hashes are the saved ones");
    assert_eq!(b.narrative_requests(), requests, "the narrative's outstanding requests");
    assert_eq!(b.host_intents(), held, "the host's held intents");
    assert_eq!(b.open_intents("action:").unwrap(), open, "the agency's open intents");
    assert_eq!(b.actors(), s.actors(), "the identity map");
    assert_eq!(json::encode(&b.telemetry()), json::encode(&s.telemetry()), "the outcome telemetry");

    // One more tick on both: the world answers the queued command, and the two worlds move to the same hash.
    let (ra, rb) = (step(&mut s), step(&mut b));
    assert_eq!(b.world_hash(), s.world_hash(), "the next tick from the restored session moves the world as the original's did");
    assert_eq!(hashes(&b), hashes(&s));
    assert_eq!(ra.get("world_events"), rb.get("world_events"), "the same world events");
    for (name, r) in [("the original", &ra), ("the restored", &rb)] {
        let receipts = r.get("host_receipts").and_then(Value::as_list).unwrap();
        let answered: Vec<&Value> = receipts.iter().filter(|x| x.get("operation_id").and_then(Value::as_str) == Some("host:queued:1")).collect();
        assert_eq!(answered.len(), 1, "{name}: the queued command is answered once: {}", json::encode(r.get("host_receipts").unwrap()));
        assert_eq!(answered[0].get("status").and_then(Value::as_str), Some("completed"), "{answered:?}");
    }
}

