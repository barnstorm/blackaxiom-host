//! A claim holds until release (the actor's fidelity is pinned while the host holds it), the world accepts an actor's
//! intents after a fidelity change (they carry the decision lease's epoch, not the kernel's execution epoch), and a host
//! intent shows the actor's own parameters beside the filled world command. Run on the alife export the baseline
//! writes; skipped where it is absent.

#![cfg(all(feature = "edict", feature = "animus"))]

use blackaxiom_host::Session;
use nexus::{json, Value};
use std::collections::BTreeSet;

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

#[test]
fn a_claim_holds_until_release_and_the_host_intent_shows_the_actor_s_own_parameters() {
    let Some(mut s) = open() else { return };
    s.set_action_route("performs").unwrap();
    // Claimed before his first decision, so his first action is the host's to carry out.
    let claimed = s.claim("agent:gil", "host:view").unwrap();
    assert_eq!(claimed.get("executor").and_then(Value::as_str), Some("host:view"));
    let r = step(&mut s);
    let k = s.animus_kernel().unwrap();
    let lease = k.fidelity.leases.current("agent:gil").cloned().expect("gil holds a lease");
    assert_eq!(lease.holder, "host:view", "the kernel's level-of-detail policy did not take gil back (fidelity events this tick: {:?})", r.get("world_events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("type").and_then(Value::as_str).map_or(false, |t| t.starts_with("fidelity"))).collect::<Vec<_>>());
    assert!(k.agents["agent:gil"].fidelity_pinned, "pinned while the host holds it");
    let held = s.host_intents();
    let Value::List(held) = held else { unreachable!() };
    let gil = held.into_iter().find(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil")).expect("gil's first action is held for the host");
    assert_eq!(s.animus_kernel().unwrap().fidelity.leases.current("agent:gil").unwrap().holder, "host:view", "and the host still holds him");
    assert_eq!(gil.get("parameters"), Some(&json::parse(r#"{"target":"site:north"}"#).unwrap()), "the actor's own parameters: {gil:?}");
    assert_eq!(gil.get("params").and_then(|p| p.get("target")).and_then(Value::as_str), Some("site:north"), "the world command's filled mapping: {gil:?}");
    // Given back: unpinned.
    s.report_outcome(gil.get("id").and_then(Value::as_str).unwrap(), true, "OK").unwrap();
    s.release("agent:gil").unwrap();
    assert!(!s.animus_kernel().unwrap().agents["agent:gil"].fidelity_pinned, "unpinned on release");
}

#[test]
fn an_actor_s_intents_carry_the_decision_lease_epoch_so_the_world_accepts_them_after_a_fidelity_change() {
    let Some(mut s) = open() else { return };
    s.set_action_route("performs").unwrap();
    // alife's flag: the actors see the setup, so ada knows the stall is open and acts.
    s.perceive_setup().unwrap();
    step(&mut s);
    // High observation demand moves ada to a finer profile: her execution epoch moves with it.
    s.set_observation_demand("agent:ada", 900).unwrap();
    let (mut ada_intents, mut refused, mut epochs, mut moved) = (0, 0, BTreeSet::new(), false);
    for _ in 0..3 {
        let r = step(&mut s);
        if s.animus_kernel().unwrap().fidelity.leases.current("agent:ada").map(|l| l.epoch) != Some(1) {
            moved = true;
        }
        for x in r.get("submitted").and_then(Value::as_list).unwrap() {
            let (intent, receipt) = (x.get("intent").unwrap(), x.get("receipt").unwrap());
            if receipt.get("message").and_then(Value::as_str).map_or(false, |m| m.contains("stale or revoked lease")) {
                refused += 1;
            }
            if intent.get("actor_ref").and_then(Value::as_str) == Some("individual:ada") && intent.get("action_type").and_then(Value::as_str).map_or(false, |a| a.starts_with("example:")) {
                ada_intents += 1;
                epochs.insert(intent.get("execution_epoch").and_then(Value::as_int));
            }
        }
    }
    assert!(moved, "ada's execution epoch moved with the fidelity change");
    assert!(ada_intents > 0, "ada acted: her intents as routed");
    assert_eq!(refused, 0, "none refused for a stale lease");
    assert!(epochs.iter().all(|e| *e == Some(1)), "her intents carry the decision lease's epoch: {epochs:?}");
}
