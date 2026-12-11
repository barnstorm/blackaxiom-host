//! A claim holds until release (the actor's fidelity is pinned while the host holds it), the world accepts an actor's
//! intents after a fidelity change (they carry the decision lease's epoch, not the kernel's execution epoch), and a host
//! intent shows the actor's own parameters beside the filled world command; and with the host's decision point in the
//! agency's choosing stage, the agency's intents are not refused at B3 (NX-01.T2). Run on the alife export the
//! baseline writes; skipped where it is absent.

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

/// What a run of ten ticks submitted at B3: `(tick, operation, action type, actor_ref, status, code, event refs)`.
fn submitted_over_ten(s: &mut Session) -> Vec<(i64, String, String, String, String, String, Vec<String>)> {
    let mut out = Vec::new();
    for _ in 0..10 {
        let r = step(s);
        let t = s.tick();
        for x in r.get("submitted").and_then(Value::as_list).unwrap() {
            let (i, rc) = (x.get("intent").unwrap(), x.get("receipt").unwrap());
            let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let refs = rc.get("event_refs").and_then(Value::as_list).map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            out.push((t, str_of(i, "operation_id"), str_of(i, "action_type"), str_of(i, "actor_ref"), str_of(rc, "status"), str_of(rc, "code"), refs));
        }
    }
    out
}

fn is_decision_write(action_type: &str) -> bool {
    action_type.starts_with("core:set_belief") || action_type == "core:set_goal"
}

fn first_candidate(r: &animus::decision::DecisionRequest) -> animus::decision::DecisionAnswer {
    if r.candidate_count() == 0 {
        animus::decision::DecisionAnswer::Decline
    } else {
        animus::decision::DecisionAnswer::Choose(0)
    }
}

fn opened(route: &str) -> Session {
    let mut s = Session::open(EXPORT, "alife", 1, None, &[]).unwrap();
    s.set_action_route(route).unwrap();
    s.perceive_setup().unwrap();
    s
}

/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome." The
/// other side of the fence: an intent the agency is entitled to send is not refused. When the host fills the agency's
/// choosing stage with a decision point (ANIMUS AN-A002), the point is a stage inside the agency, so the agency stays
/// every actor's decision controller (AUTH-005): under both routes no intent is refused at B3, each reaches the world
/// and gets the world's own answer, exactly the run in which the kernel chooses the same (the point chooses the first
/// candidate, as the kernel does here), and the agency's belief and goal writes and, under `performs`, its actions are
/// committed by the world. Every choice went through the host's point.
#[test]
fn nx01_t2_under_a_host_decision_point_the_agency_s_intents_reach_the_world_and_are_committed() {
    let Some(_) = open() else { return };
    for route in ["actor", "performs"] {
        let control = submitted_over_ten(&mut opened(route));
        let mut s = opened(route);
        s.set_decision_point(Box::new(first_candidate)).unwrap();
        let run = submitted_over_ten(&mut s);
        assert!(!run.iter().any(|x| x.5 == "NOT_AUTHORISED"), "{route}: nothing the agency sent is refused at B3: {:?}", run.iter().filter(|x| x.5 == "NOT_AUTHORISED").collect::<Vec<_>>());
        assert_eq!(run, control, "{route}: each intent reaches the world and is answered as when the kernel chooses");
        let asked = s.decisions().as_list().map_or(0, |l| l.len());
        assert!(asked > 0, "{route}: the host's point made the choices: {asked}");
        let events: BTreeSet<String> = s.provider_events("world", 0, 100_000).unwrap().get("events").and_then(Value::as_list).unwrap().iter().filter_map(|e| e.get("event_id").and_then(Value::as_str).map(str::to_string)).collect();
        let writes: Vec<_> = run.iter().filter(|x| is_decision_write(&x.2)).collect();
        for kind in ["core:set_beliefs", "core:set_belief", "core:set_goal"] {
            assert!(writes.iter().any(|x| x.2 == kind), "{route}: the agency wrote {kind}: {writes:?}");
        }
        for x in &writes {
            assert_eq!(x.4, "completed", "{route}: the world committed {} {} for {}", x.1, x.2, x.3);
            assert!(!x.6.is_empty() && x.6.iter().all(|e| events.contains(e)), "{route}: and its events are in the world's journal: {x:?}");
        }
        let actions: Vec<_> = run.iter().filter(|x| !is_decision_write(&x.2)).collect();
        assert!(!actions.is_empty(), "{route}: the agency acted");
        if route == "performs" {
            let done: Vec<_> = actions.iter().filter(|x| x.4 == "completed").collect();
            assert!(!done.is_empty(), "{route}: its actions are committed: {actions:?}");
            for x in done {
                assert!(!x.6.is_empty() && x.6.iter().all(|e| events.contains(e)), "{route}: {x:?}");
            }
        }
    }
}


/// NX-01.T2, the claimed actor: gil is carried out by the host's executor (`host:view`), and the agency still decides
/// for him. His actions are held for the host and none reaches the world; the kernel's writes of his beliefs and goals
/// to the world that holds them are not actions and need decision authority only (NEXUS 7: "Persistent beliefs and
/// goals: PWSE, with authorized A-Life updates"; AUTH-004), so under both routes his `core:set_beliefs`,
/// `core:set_belief` and `core:set_goal` are committed by the world, with their events in its journal, and no intent of
/// the run is refused at B3.
#[test]
fn nx01_t2_a_claimed_actor_s_belief_and_goal_writes_are_committed_and_his_actions_held_for_the_host() {
    assert!(open().is_some(), "the alife export is absent: {EXPORT} (the baseline writes it)");
    for route in ["actor", "performs"] {
        let mut s = opened(route);
        s.claim("agent:gil", "host:view").unwrap();
        let run = submitted_over_ten(&mut s);
        assert!(!run.iter().any(|x| x.5 == "NOT_AUTHORISED"), "{route}: nothing is refused at B3: {:?}", run.iter().filter(|x| x.5 == "NOT_AUTHORISED").collect::<Vec<_>>());
        let events: BTreeSet<String> = s.provider_events("world", 0, 100_000).unwrap().get("events").and_then(Value::as_list).unwrap().iter().filter_map(|e| e.get("event_id").and_then(Value::as_str).map(str::to_string)).collect();
        let gil: Vec<_> = run.iter().filter(|x| x.3 == "agent:gil" || x.3 == "individual:gil").collect();
        for kind in ["core:set_beliefs", "core:set_belief", "core:set_goal"] {
            assert!(gil.iter().any(|x| x.2 == kind), "{route}: gil's {kind} went to the world: {gil:?}");
        }
        for x in &gil {
            assert!(is_decision_write(&x.2), "{route}: none of gil's actions went to the world: {x:?}");
            assert_eq!(x.4, "completed", "{route}: the world committed gil's {} {}", x.1, x.2);
            assert!(!x.6.is_empty() && x.6.iter().all(|e| events.contains(e)), "{route}: with its events in the journal: {x:?}");
        }
        let held = s.host_intents();
        let held: Vec<&Value> = held.as_list().unwrap().iter().filter(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil")).collect();
        assert!(!held.is_empty(), "{route}: gil's actions are held for the host");
        assert!(held.iter().all(|i| i.get("executor").and_then(Value::as_str) == Some("host:view")), "{route}: under the host's executor: {held:?}");
    }
}
