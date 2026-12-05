//! OMEN AT-30 on the game path: a world fact does not become audience knowledge without acknowledgment.
//! The session's `report_outcome` must route by the outstanding request's adapter, as the studio's own trial
//! runner answers them (scribe `src/narrative.rs`): a completed request on the disclosure adapter is answered
//! with `core:acknowledge_disclosure` and no status — the answer is the acknowledgment — while world and host
//! adapter requests keep `core:record_task_result` with the status.
//!
//! Fixture: the baseline alife export, its narrative material replaced by a minimal pack with a disclose node
//! whose request the session must acknowledge, a node that may only occur once the audience has been shown the
//! fact (the AT-30 gate), and a host task whose request keeps traveling as the task result.

#![cfg(all(feature = "edict", feature = "omen"))]

use blackaxiom_host::Session;
use nexus::{json, Value};

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";

fn pack() -> Value {
    json::parse(
        r#"{
        "pack_id": "example:alife",
        "version": "0.1.0",
        "required_capabilities": ["history.read", "state.query"],
        "graphs": {
          "example:at30_disclose": {
            "arcs": ["main"], "edges": [], "obligations": [], "roles": [], "version": 1,
            "completion_condition": {"node": "example:at30_known", "op": "outcome_is", "outcome": "known"},
            "nodes": [
              {"arc_id": "main", "id": "example:at30_tell", "kind": "disclose", "priority": 10, "roles": [],
               "eligibility": {"op": "lit", "value": "true"},
               "start_effects": [{"type": "request_disclosure", "audience": "audience:at30", "content": "example:at30_fact", "parameters": {}}],
               "outcomes": [{"id": "shown", "order": 1, "when": {"op": "request_result_is", "value": "completed"}, "effects": []}]},
              {"arc_id": "main", "id": "example:at30_known", "kind": "narrative", "priority": 5, "roles": [],
               "eligibility": {"op": "disclosed", "audience": "audience:at30", "content": "example:at30_fact"},
               "start_effects": [],
               "outcomes": [{"id": "known", "order": 1, "when": {"op": "lit", "value": "true"}, "effects": []}]}
            ]
          },
          "example:at30_task": {
            "arcs": ["main"], "edges": [], "obligations": [], "roles": [], "version": 1,
            "completion_condition": {"node": "example:at30_work", "op": "outcome_is", "outcome": "done"},
            "nodes": [
              {"arc_id": "main", "id": "example:at30_work", "kind": "host_task", "priority": 10, "roles": [],
               "eligibility": {"op": "lit", "value": "true"},
               "start_effects": [{"type": "request_host_task", "task": "example:at30_work", "parameters": {}}],
               "outcomes": [{"id": "done", "order": 1, "when": {"op": "request_result_is", "value": "completed"}, "effects": []}]}
            ]
          }
        }
      }"#,
    )
    .unwrap()
}

/// The alife export copied to a temp dir, its narrative material replaced by the disclose pack above.
fn open(tag: &str, graphs: &[&str]) -> Option<Session> {
    if !std::path::Path::new(&format!("{EXPORT}/alife.symbols.json")).exists() {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("at30-disclosure-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["alife.symbols.json", "alife.edictpack.json", "alife.animuspack.json", "alife.actorbindings.json"] {
        let src = format!("{EXPORT}/{name}");
        if std::path::Path::new(&src).exists() {
            std::fs::copy(&src, dir.join(name)).unwrap();
        }
    }
    std::fs::write(dir.join("alife.cngpack.json"), json::encode(&pack())).unwrap();
    let dir = dir.to_str().unwrap().to_string();
    let graphs: Vec<String> = graphs.iter().map(|g| g.to_string()).collect();
    Some(Session::open(&dir, "alife", 1, None, &graphs).unwrap())
}

fn step(s: &mut Session) {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap();
}

/// The narrative journal's events, through the contract.
fn events(s: &Session) -> Vec<Value> {
    s.provider_events("narrative", 0, 500)
        .unwrap()
        .get("events")
        .and_then(Value::as_list)
        .unwrap()
        .iter()
        .cloned()
        .collect()
}

fn types(evs: &[Value]) -> Vec<String> {
    evs.iter().filter_map(|e| e.get("type").and_then(Value::as_str).map(str::to_string)).collect()
}

fn request_of(s: &Session, adapter: &str) -> String {
    s.narrative_requests()
        .into_iter()
        .find(|r| r.get("target_adapter").and_then(Value::as_str) == Some(adapter))
        .unwrap_or_else(|| panic!("no outstanding {adapter} request in {:?}", s.narrative_requests()))
        .get("request_id")
        .and_then(Value::as_str)
        .unwrap()
        .to_string()
}

/// (a) After the session records the disclosure request's completion, OMEN acknowledged it: the
/// `disclosure.acknowledged` journal event exists, the audience-gated node may now occur and the graph
/// resolves — the fact became audience knowledge only through the acknowledgment. Evidence used: the
/// narrative journal (`provider_events("narrative")`) and the narrative state hash.
#[test]
fn a_completed_disclosure_request_is_acknowledged_and_becomes_audience_knowledge() {
    let Some(mut s) = open("done", &["example:at30_disclose"]) else { return };
    step(&mut s);
    let id = request_of(&s, "disclosure");
    let hash_before = s.state_hashes().get("narrative").cloned().unwrap_or(Value::Null);

    let r = s.report_outcome(&id, true, "OK").unwrap();
    assert_eq!(r.get("route").and_then(Value::as_str), Some("narrative_request"));
    assert_eq!(r.get("input").and_then(Value::as_str), Some("core:acknowledge_disclosure"), "a disclosure completion is acknowledged, not recorded: {r:?}");
    assert_ne!(s.state_hashes().get("narrative"), Some(&hash_before), "the acknowledgment moved the narrative state");
    assert!(s.narrative_requests().iter().all(|r| r.get("request_id").and_then(Value::as_str) != Some(id.as_str())), "the request is answered");

    step(&mut s);
    let evs = events(&s);
    let ts = types(&evs);
    assert!(ts.iter().any(|t| t == "disclosure.acknowledged"), "the DisclosureRecord was acknowledged: {ts:?}");
    assert!(ts.iter().any(|t| t == "graph.resolved"), "the audience-gated node occurred and the graph resolved — the fact is audience knowledge: {ts:?}");
}

/// (b) A FAILED disclosure outcome leaves the fact not known: no acknowledgment, no audience gate
/// opened, no graph resolution. A disclosure that did not happen is never acknowledged.
#[test]
fn a_failed_disclosure_outcome_is_never_acknowledged() {
    let Some(mut s) = open("failed", &["example:at30_disclose"]) else { return };
    step(&mut s);
    let id = request_of(&s, "disclosure");

    let r = s.report_outcome(&id, false, "core:refused").unwrap();
    assert_eq!(r.get("route").and_then(Value::as_str), Some("narrative_request"));
    assert_eq!(r.get("input").and_then(Value::as_str), Some("core:record_task_result"), "a non-completion travels as the task result it is: {r:?}");

    step(&mut s);
    let ts = types(&events(&s));
    assert!(!ts.iter().any(|t| t == "disclosure.acknowledged"), "no acknowledged record: {ts:?}");
    assert!(!ts.iter().any(|t| t == "graph.resolved"), "the audience-gated node never occurred: {ts:?}");
}

/// (c) A non-disclosure request still travels as `core:record_task_result` with its status, and no
/// acknowledgment is recorded for it.
#[test]
fn a_non_disclosure_request_still_travels_as_the_task_result() {
    let Some(mut s) = open("task", &["example:at30_task"]) else { return };
    step(&mut s);
    let id = request_of(&s, "host");

    let r = s.report_outcome(&id, true, "OK").unwrap();
    assert_eq!(r.get("input").and_then(Value::as_str), Some("core:record_task_result"), "host-adapter requests keep the task result: {r:?}");

    step(&mut s);
    let ts = types(&events(&s));
    assert!(!ts.iter().any(|t| t == "disclosure.acknowledged"), "no acknowledgment for a task result: {ts:?}");
    assert!(ts.iter().any(|t| t == "graph.resolved"), "the recorded completion resolved the task: {ts:?}");
}
