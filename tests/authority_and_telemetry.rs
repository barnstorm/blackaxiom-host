//! Who decides for an actor is registered with the world too (ED-A020), and the telemetry holds every action outcome,
//! whoever carried the action out (NEXUS §19). Run on the alife export the baseline writes; skipped where it is absent.

#![cfg(all(feature = "edict", feature = "animus"))]

use blackaxiom_host::Session;
use nexus::{Provider, Value};

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";

fn open() -> Option<Session> {
    if !std::path::Path::new(&format!("{EXPORT}/alife.symbols.json")).exists() {
        return None;
    }
    Some(Session::open(EXPORT, "alife", 1, None, &[]).unwrap())
}

fn step(s: &mut Session) -> Value {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap()
}

/// A session joining a world that has run its setup does not replay it (spec 6.3): the first tick delivers what that
/// tick commits. `perceive_setup` is the host's word that the setup is to be perceived, and it works only before the
/// first tick.
#[test]
fn a_session_reads_the_world_s_journal_from_its_frontier_unless_the_host_asks_for_the_setup() {
    let Some(mut s) = open() else { return };
    let r = step(&mut s);
    let types: Vec<String> = r.get("world_events").and_then(Value::as_list).unwrap().iter().filter_map(|e| e.get("type").and_then(Value::as_str).map(str::to_string)).collect();
    assert!(!types.iter().any(|t| t == "individual.created" || t == "place.created"), "the setup journal is not replayed at the first tick: {types:?}");
    assert_eq!(s.perceive_setup().unwrap_err().code, nexus::ErrorCode::InvalidTransition, "only before the first tick");
    let Some(mut fresh) = open() else { return };
    fresh.perceive_setup().unwrap();
    step(&mut fresh);
    let k = fresh.animus_kernel().unwrap();
    assert!(k.beliefs["agent:ada"].get("offer:stall", "available").clone() == Value::Bool(true), "with perceive_setup the actors learn what the setup offered: {:?}", k.beliefs["agent:ada"].beliefs.iter().take(5).collect::<Vec<_>>());
}

#[test]
fn each_actor_s_decision_authority_is_registered_with_the_world_at_open() {
    let Some(mut s) = open() else { return };
    let agency = Provider::describe(s.animus_kernel().unwrap()).instance_id;
    let _ = step(&mut s);
    let actors = s.actors();
    let actors: Vec<Value> = actors.as_list().unwrap().to_vec();
    assert_eq!(actors.len(), 5, "alife's five actors: {actors:?}");
    let w = s.edict_world().unwrap();
    for a in &actors {
        let entity = a.get("entity").and_then(Value::as_str).unwrap().to_string();
        w.validate_decision_epoch(&entity, &agency, 1).unwrap_or_else(|e| panic!("{} is decided by the agency at epoch 1: {e}", a.get("actor").and_then(Value::as_str).unwrap()));
    }
}

#[test]
fn the_telemetry_holds_the_world_s_answers_to_the_agency_s_actions() {
    let Some(mut s) = open() else { return };
    // alife's project flag: the actors see the world's setup, so ada knows the stall is open.
    s.perceive_setup().unwrap();
    for _ in 0..3 {
        step(&mut s);
    }
    let telemetry = s.telemetry();
    let records = telemetry.get("records").and_then(Value::as_list).unwrap().clone();
    assert!(!records.is_empty(), "the actors acted and the world answered: {:?}", s.telemetry());
    for r in records {
        assert!(r.get("action").and_then(Value::as_str).map_or(false, |a| a.starts_with("action:")), "an actor's action, in the kernel's own name: {r:?}");
        assert_eq!(r.get("executor").and_then(Value::as_str), Some("executor:default"), "carried out by the world: {r:?}");
        assert!(r.get("ok").map_or(false, |v| v == &Value::Bool(true) || v == &Value::Bool(false)), "{r:?}");
        assert!(r.get("completed_tick").and_then(Value::as_int).unwrap_or(0) >= r.get("requested_tick").and_then(Value::as_int).unwrap_or(0), "{r:?}");
    }
    assert!(records.iter().any(|r| r.get("action").and_then(Value::as_str) == Some("action:take_work")), "ada took the work on offer once it knew where it was: {records:?}");
}
