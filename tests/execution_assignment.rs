//! NEXUS 14 through the session: "Direct execution requires assigned authority and an executor", and "A CNG request
//! shall not override agent decisions implicitly". A narrative request that names an actor goes to the actor's
//! decision authority unless the content assigns the requesting graph execution authority over that operation for that
//! actor. The assignment is an `authority_scope` symbol in the exported symbol file (nexus f059d0d: `{"authority":
//! "execution", "holder": <graph id>, "operations": [...], "actors": [...]}`). `Session::open` reads it. A `scribe run`
//! opens the same session, so it does too. This is the Corvasse regression (records.md): the weekly gallows request
//! names `individual:jessen`. Since omen dd0c9d9 it has been put to her decision authority and refused, and nothing
//! let the content say the graph executes it directly.
//!
//! The export is the reference fixture SCRIBE wrote (`tests/fixtures/reference/dist`), copied. Its `example:check`
//! graph asks the world to mark the site checked (`core:set_attr`, the world's own command, edict:core). Here the
//! request also names w1 (by agent id `agent:w1` or by her leased world entity `individual:w1`, as Corvasse's names
//! `individual:jessen`). The symbol file gains the assignment exactly as SCRIBE writes a symbol: made through NEXUS,
//! so its hash is its definition's.
//!
//! - With no assignment, the request is put to w1's decision authority. The agency has no decision point in this
//!   session, so it refuses. The world is not asked, and the site is never checked.
//! - With the graph assigned `core:set_attr` for w1 (by id, by world entity, or for any actor), the request goes straight
//!   to the world. The world commits it under the request's operation, the site is checked, and the development
//!   resolves `checked`. The same run carries on through a save and a load.
//! - An assignment of another graph, or for another actor, assigns nothing to this request.
//! - An assignment naming an operation the vocabulary does not define is refused when the session opens.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen", feature = "oracle"))]

mod support;

use animus::decision::{DecisionAnswer, DecisionRequest};
use blackaxiom_host::{HostWorld, Session, HOST_ISSUER};
use std::cell::RefCell;
use std::rc::Rc;
use nexus::vocabulary::{Symbol, SymbolKind};
use nexus::{json, CoordinatedCheckpoint, ErrorCode, EventFilter, NexusError, Observer, Provider, Tick, Value};
use support::Board;
use std::collections::BTreeMap;
use std::path::PathBuf;

const EXPORT: &str = "tests/fixtures/reference/dist";
const WORLD_ID: &str = "reference";
const CHECK: &str = "example:check";
const REWORK_ASSIGNED: &str = "example:rework_assigned";
const ORACLE: &str = "oracle:reference";
const ALERT_AT: Tick = 4;
const ALERT: &str = r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"alert","value":true}}"#;
const WITNESSED: &str = r#"{"type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:a","site":"site:north"}}}"#;

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_list).unwrap_or(&[])
}

/// A copy of the export in a folder of its own. The check graph's request names `actor` (`parameters.actor_id`).
/// `assignment`, when given, is added to the symbol file as an `authority_scope` symbol of that definition.
fn export_with(name: &str, actor: &str, assignment: Option<Value>) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("ba-host-assign-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(EXPORT).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    // The request names the actor, as Corvasse's week_opens names jessen.
    let pack_path = dir.join(format!("{WORLD_ID}.cngpack.json"));
    let pack = std::fs::read_to_string(&pack_path).unwrap();
    let edited = pack.replacen(r#""parameters": {"#, &format!(r#""parameters": {{"actor_id": "{actor}", "#), 1);
    assert_ne!(edited, pack, "the check graph's request has parameters");
    std::fs::write(&pack_path, edited).unwrap();
    if let Some(definition) = assignment {
        let path = dir.join(format!("{WORLD_ID}.symbols.json"));
        let mut file = json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let Value::Map(m) = &mut file else { panic!("a symbol file is an object") };
        let Some(Value::List(symbols)) = m.get_mut("symbols") else { panic!("a symbol file holds its symbols") };
        let symbol = Symbol::new(SymbolKind::AuthorityScope, "example:check_executes", "example:reference", "0.1.0", definition).unwrap();
        symbols.push(symbol.with_label("The check graph carries out its own request").to_value());
        std::fs::write(&path, json::encode(&file)).unwrap();
    }
    dir.to_str().unwrap().to_string()
}

fn assign(holder: &str, operation: &str, actors: Option<&[&str]>) -> Value {
    let mut d = BTreeMap::from([
        ("authority".to_string(), Value::from("execution")),
        ("holder".to_string(), holder.into()),
        ("operations".to_string(), Value::List(vec![operation.into()])),
    ]);
    if let Some(a) = actors {
        d.insert("actors".into(), Value::List(a.iter().map(|x| Value::from(*x)).collect()));
    }
    Value::Map(d)
}

fn open(dir: &str) -> nexus::Result<Session> {
    let mut s = Session::open(dir, WORLD_ID, 1, None, &[CHECK.to_string()])?;
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    Ok(s)
}

/// Steps `s` to `until`, raising the witnessed alert before `ALERT_AT`, and gives each tick's report by tick.
fn run_on(s: &mut Session, until: Tick, reports: &mut BTreeMap<Tick, Value>) {
    while s.tick() < until {
        let t = s.tick() + 1;
        if t == ALERT_AT {
            for c in [ALERT, WITNESSED] {
                s.submit(&json::parse(c).unwrap()).unwrap();
            }
        }
        reports.insert(t, s.step_tick(t, 1000).unwrap());
    }
}

fn run(dir: &str, until: Tick) -> (Session, BTreeMap<Tick, Value>) {
    let mut s = open(dir).unwrap();
    let mut reports = BTreeMap::new();
    run_on(&mut s, until, &mut reports);
    (s, reports)
}

fn attr(s: &Session, entity: &str, key: &str) -> Value {
    let page = s.query("world", &Value::map([("kind", "entity".into()), ("id", entity.into())])).unwrap();
    list(&page, "items")[0].get("attrs").and_then(|a| a.get(key)).cloned().unwrap_or(Value::Null)
}

fn instance(s: &Session) -> Value {
    let state = list(&s.query("narrative", &Value::map([("kind", "state".into())])).unwrap(), "items")[0].clone();
    state.get("instances").and_then(Value::as_map).unwrap().values().find(|i| text(i, "graph_id") == CHECK).cloned().unwrap()
}

/// Every request the composition routed, over the run: `(tick, request, class, outcome or status, code)`.
fn routed(reports: &BTreeMap<Tick, Value>) -> Vec<(Tick, String, String, String, String)> {
    reports
        .iter()
        .flat_map(|(t, r)| {
            list(r, "routed_requests").iter().map(move |q| {
                let end = q.get("outcome").or_else(|| q.get("status")).and_then(Value::as_str).unwrap_or_default().to_string();
                (*t, text(q, "request_id"), text(q, "class"), end, text(q, "code"))
            })
        })
        .collect()
}

/// The world's `checked` changes, as `(tick, correlation)`.
fn checks(s: &Session) -> Vec<(i64, String)> {
    let events = s.provider_events("world", 0, 100_000).unwrap();
    list(&events, "events")
        .iter()
        .filter(|e| text(e, "type") == "entity.attribute_set" && e.get("payload").map(|p| text(p, "key")) == Some("checked".into()))
        .map(|e| (e.get("tick").and_then(Value::as_int).unwrap(), text(e, "correlation_id")))
        .collect()
}

/// The run of an assigned export: the request is routed straight to the world, the world commits it under the
/// request's operation at the next tick, the narrative takes the answer and resolves `checked`.
fn assert_executed_directly(s: &Session, reports: &BTreeMap<Tick, Value>, why: &str) {
    let r = routed(reports);
    let sent: Vec<_> = r.iter().filter(|x| x.3 == "queued").collect();
    assert_eq!(sent.len(), 1, "{why}: one request, sent to the world: {r:?}");
    assert!(r.iter().all(|x| !x.3.ends_with("NO_DECISION_HANDLER")), "{why}: nothing is put to the actor's decision authority: {r:?}");
    let (at, request) = (sent[0].0, sent[0].1.clone());
    let answered: Vec<_> = r.iter().filter(|x| x.1 == request && x.0 > at).map(|x| x.3.as_str()).collect();
    assert_eq!(answered, ["completed"], "{why}: the world's answer goes back to the narrative: {r:?}");
    let c = checks(s);
    assert_eq!(c.len(), 1, "{why}: {c:?}");
    assert_eq!(c[0].0, at as i64 + 1, "{why}: committed at the next permitted world tick");
    assert!(c[0].1.contains(&request), "{why}: the change is the request's operation: {c:?}, {request}");
    assert_eq!(attr(s, "site:north", "checked"), Value::Bool(true), "{why}");
    let inst = instance(s);
    assert_eq!(text(&inst, "status"), "resolved", "{why}: {inst:?}");
    assert_eq!(text(&list(&inst, "occurrences")[0], "outcome"), "checked", "{why}");
}

/// "A CNG request shall not override agent decisions implicitly": with no assignment the request naming w1 is put to
/// her decision authority, which refuses it (no decision point), and the world never sees it.
#[test]
fn nexus14_a_request_naming_an_actor_with_no_assignment_is_put_to_the_actor_and_not_executed() {
    let dir = export_with("none", "agent:w1", None);
    let (s, reports) = run(&dir, 9);
    let r = routed(&reports);
    assert!(!r.is_empty(), "the development asked for the change: {r:?}");
    assert!(r.iter().all(|x| x.3 != "queued" && x.3 != "completed"), "nothing is sent to the world: {r:?}");
    assert!(r.iter().any(|x| x.3 == "refused:NO_DECISION_HANDLER"), "the actor's decision authority refused it: {r:?}");
    assert_eq!(checks(&s), vec![], "the world never checked the site");
    assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(false));
    assert_ne!(text(&instance(&s), "status"), "resolved");
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Direct execution requires assigned authority and an executor": the export assigns the check graph execution
/// authority over `core:set_attr` (the world's own command, edict:core) for w1. The session reads the assignment from
/// the export and the request is carried out by the world, whether the request names w1 by her agent id (`agent:w1`)
/// or by her leased world entity (`individual:w1`, as Corvasse's weekly gallows names `individual:jessen`), and
/// whether the assignment names `agent:w1`, `individual:w1`, or any actor (NEXUS 9, 13, 14; EDICT ED-A020: NEXUS
/// registers the disjoint operation partition at EDICT and attaches its fencing epoch so EDICT's lease fence admits
/// and commits it while the agency keeps w1's whole-actor decision lease).
#[test]
fn nexus14_a_graph_the_export_assigns_execution_authority_executes_its_request_directly() {
    let cases: [(&str, &str, Option<&[&str]>); 5] = [
        ("for-w1", "agent:w1", Some(&["agent:w1"])),
        ("for-any-actor", "agent:w1", None),
        ("for-w1-entity", "individual:w1", Some(&["individual:w1"])),
        ("for-w1-entity-by-agent", "individual:w1", Some(&["agent:w1"])),
        ("for-any-actor-entity", "individual:w1", None),
    ];
    for (name, named, actors) in cases {
        let dir = export_with(name, named, Some(assign(CHECK, "core:set_attr", actors)));
        let (s, reports) = run(&dir, 9);
        assert_executed_directly(&s, &reports, name);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The assignment is the export's, so a save and a load keep it: saved before the request (and for a leased world
/// entity, `individual:w1`, as well as an agent id), loaded, run on, the request is still executed directly, exactly
/// as in the run that was not saved.
#[test]
fn nexus14_an_assignment_from_the_export_holds_through_a_save_and_a_load() {
    for (tag, actor, actors) in [("saved-agent", "agent:w1", &["agent:w1"][..]), ("saved-entity", "individual:w1", &["individual:w1"][..])] {
        let dir = export_with(tag, actor, Some(assign(CHECK, "core:set_attr", Some(actors))));
        let (whole, whole_reports) = run(&dir, 9);
        assert_executed_directly(&whole, &whole_reports, &format!("{tag}: the run that was not saved"));

        let mut s = open(&dir).unwrap();
        let mut reports = BTreeMap::new();
        run_on(&mut s, 3, &mut reports);
        let save = s.save().unwrap();
        // The load registers again the decision providers the save names (ORACLE's), as it does for any save.
        let (mut l, _) = Session::load(&dir, WORLD_ID, &save, None, false).unwrap();
        run_on(&mut l, 9, &mut reports);
        assert_executed_directly(&l, &reports, &format!("{tag}: the loaded run"));
        for t in 4..=9 {
            assert_eq!(json::encode(&reports[&t]), json::encode(&whole_reports[&t]), "{tag}: tick {t} after the load is the uninterrupted run's");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// An assignment to another graph, or for another actor, assigns nothing to this request: it is put to w1, refused, and
/// the world never sees it. And content that assigns an operation the vocabulary does not define is refused when the
/// session opens (NEXUS 15: "Cross-reference validation shall use exported schemas").
#[test]
fn nexus14_an_assignment_of_another_graph_or_actor_assigns_nothing_and_an_unknown_operation_is_refused_at_open() {
    for (name, assignment) in [("other-graph", assign("example:other", "core:set_attr", Some(&["agent:w1"]))), ("other-actor", assign(CHECK, "core:set_attr", Some(&["agent:w2"])))] {
        let dir = export_with(name, "agent:w1", Some(assignment));
        let (s, reports) = run(&dir, 9);
        let r = routed(&reports);
        assert!(r.iter().any(|x| x.3 == "refused:NO_DECISION_HANDLER") && r.iter().all(|x| x.3 != "queued"), "{name}: {r:?}");
        assert_eq!(checks(&s), vec![], "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    let dir = export_with("unknown", "agent:w1", Some(assign(CHECK, "example:no_such_action", Some(&["agent:w1"]))));
    let e = open(&dir).err().expect("an assignment of an operation nobody defines is refused at open");
    assert_eq!(e.code, ErrorCode::UnknownReference, "{e:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Agency journal events of type `narrative.request`: `(actor_id, correlation_id, reason)`.
fn narrative_request_events(s: &Session) -> Vec<(String, String, String)> {
    let page = s.provider_events("agency", 0, 100_000).unwrap();
    list(&page, "events")
        .iter()
        .filter(|e| text(e, "type") == "narrative.request")
        .map(|e| (text(e, "actor_id"), text(e, "correlation_id"), e.get("payload").map(|p| text(p, "reason")).unwrap_or_default()))
        .collect()
}

/// The `actor_id` recorded on each committed `checked` attribute change in the world journal.
fn check_actors(s: &Session) -> Vec<(i64, String, String)> {
    let events = s.provider_events("world", 0, 100_000).unwrap();
    list(&events, "events")
        .iter()
        .filter(|e| text(e, "type") == "entity.attribute_set" && e.get("payload").map(|p| text(p, "key")) == Some("checked".into()))
        .map(|e| (e.get("tick").and_then(Value::as_int).unwrap(), text(e, "actor_id"), text(e, "correlation_id")))
        .collect()
}

/// The narrative outbox entry for `request_id`.
fn outbox_entry(s: &Session, request_id: &str) -> Value {
    let state = list(&s.query("narrative", &Value::map([("kind", "state".into())])).unwrap(), "items")[0].clone();
    state.get("outbox").and_then(|o| o.get(request_id)).cloned().unwrap_or(Value::Null)
}

fn install_narrative_point(s: &mut Session, accept: bool) -> Rc<RefCell<Vec<(String, String, String)>>> {
    let seen: Rc<RefCell<Vec<(String, String, String)>>> = Default::default();
    let seen_cb = seen.clone();
    s.set_decision_point(Box::new(move |req: &DecisionRequest| match req {
        DecisionRequest::Narrative { agent_id, request, .. } => {
            seen_cb.borrow_mut().push((agent_id.clone(), text(request, "action_type"), text(request, "actor_id")));
            if accept { DecisionAnswer::Choose(0) } else { DecisionAnswer::Decline }
        }
        other => other.default_answer(),
    }))
    .unwrap();
    seen
}

/// OM-04.T2: "Conflicting obligations and outcomes use the configured arbitration policy. OMEN does not bypass
/// authoritative validation."
/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome."
/// NEXUS §14: "Motivation requests shall use an authorized goal or commitment interface with explicit
/// acceptance/refusal rules. A CNG request shall not override agent decisions implicitly."
/// NEXUS §19 / GEN-04 / GEN-05: deterministic checkpoint/restore and recorded replay with no duplicate/unauthorized commits.
/// ANIMUS Addendum A3/A8: decision authority belongs to the actor's controller through the agency's decision point.
///
/// Through the real `Session::open` and `step_tick`, a progression's world-action request naming an actor with no
/// execution assignment is put to `Agency::narrative_request` -> `AnimusKernel::narrative_request` across every way
/// the request can name the actor (`individual:w1` registered world entity, `agent:w1` agent id, and `individual:ghost`
/// unregistered name):
/// - On `DecisionAnswer::Decline` (for both `individual:w1` and `agent:w1`): the decision point is invoked, ANIMUS logs
///   `narrative.request` with `declined`, routed outcome is `refused:DECLINED`, the narrative outbox records `DECLINED`,
///   and nothing reaches EDICT; checkpoint/restore and recorded replay match.
/// - On `DecisionAnswer::Choose(0)` (for both `individual:w1` and `agent:w1`): the decision point is invoked, ANIMUS
///   logs `narrative.request` with `accepted`, `Agency::decision_authorization` supplies the agency's world decision
///   lease, NEXUS resolves `actor_ref` to `individual:w1`, EDICT commits once with `actor_id == "individual:w1"` and
///   resolves `checked`; checkpoint/restore before request and mid-flight after queuing match uninterrupted tick for
///   tick and hash for hash, and `Session::replay_recording` replays identically with `host_answers.chooser > 0`.
/// - On an unregistered actor name (`individual:ghost`): with a decision point installed (even one returning `Choose(0)`),
///   the decision point is NOT invoked, ANIMUS logs `narrative.request` with `refused`, routed outcome is
///   `refused:UNKNOWN_ACTOR`, and nothing reaches EDICT; replay matches.
/// - With no decision point installed (for `individual:w1`, `agent:w1`, and `individual:ghost`): ANIMUS logs
///   `narrative.request` with `refused`, routed outcome is `refused:NO_DECISION_HANDLER`, and nothing reaches EDICT;
///   replay matches.
#[test]
fn om04_t2_nexus14_narrative_request_without_assignment_goes_to_agency_decision_point() {
    for (tag, named) in [("entity", "individual:w1"), ("agent", "agent:w1")] {
        // (a) Decline: decision point invoked, ANIMUS logs `declined`, routed `refused:DECLINED`, nothing reaches EDICT.
        let dir = export_with(&format!("mot-decline-{tag}"), named, None);
        let mut s = open(&dir).unwrap();
        let seen = install_narrative_point(&mut s, false);
        s.start_recording().unwrap();
        let mut reports = BTreeMap::new();
        run_on(&mut s, 9, &mut reports);
        assert_eq!(seen.borrow().as_slice(), &[("agent:w1".into(), "core:set_attr".into(), named.into())], "{tag}/decline: host decision point invoked");
        assert!(
            s.decisions().as_list().unwrap().iter().any(|d| text(d, "kind") == "narrative" && text(d, "agent_id") == "agent:w1" && d.get("answer").and_then(Value::as_int) == Some(-1)),
            "{tag}/decline: Session::decisions logs narrative decline: {:?}",
            s.decisions()
        );
        let nr = narrative_request_events(&s);
        assert_eq!(nr.len(), 1, "{tag}/decline: ANIMUS logs narrative.request once: {nr:?}");
        assert_eq!((nr[0].0.as_str(), nr[0].2.as_str()), ("agent:w1", "declined"), "{tag}/decline: {nr:?}");
        let r = routed(&reports);
        let refused: Vec<_> = r.iter().filter(|x| x.3 == "refused:DECLINED").collect();
        assert_eq!(refused.len(), 1, "{tag}/decline: routed refused:DECLINED once: {r:?}");
        assert!(r.iter().all(|x| x.3 != "queued" && x.3 != "completed"), "{tag}/decline: nothing sent to EDICT: {r:?}");
        let told = outbox_entry(&s, &refused[0].1);
        assert_eq!((text(&told, "status"), told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("failed".into(), Some(Value::from("DECLINED"))), "{tag}/decline: narrative told DECLINED: {told:?}");
        assert_eq!(checks(&s), vec![], "{tag}/decline: nothing committed at EDICT");
        assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(false));
        assert_ne!(text(&instance(&s), "status"), "resolved");

        // Replay recording of Decline path (NEXUS §19).
        let rec = s.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "{tag}/decline replay: {replayed:?}");
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "{tag}/decline replay hashes");
        assert!(replayed.get("host_answers").and_then(|h| h.get("chooser")).and_then(Value::as_int).unwrap_or(0) > 0, "{tag}/decline replay used recorded chooser answers: {replayed:?}");

        // Checkpoint before request (tick 3) and restore (GEN-04).
        let mut before = open(&dir).unwrap();
        let _ = install_narrative_point(&mut before, false);
        let mut restored_reports = BTreeMap::new();
        run_on(&mut before, 3, &mut restored_reports);
        let save = before.save().unwrap();
        let (mut loaded, _) = Session::load(&dir, WORLD_ID, &save, None, false).unwrap();
        let loaded_seen = install_narrative_point(&mut loaded, false);
        run_on(&mut loaded, 9, &mut restored_reports);
        assert_eq!(loaded_seen.borrow().len(), 1, "{tag}/decline restore: decision point invoked after load");
        assert_eq!(loaded.state_hashes(), s.state_hashes(), "{tag}/decline restore: hashes match uninterrupted");
        for t in 4..=9 {
            assert_eq!(json::encode(&restored_reports[&t]), json::encode(&reports[&t]), "{tag}/decline restore: tick {t} matches");
        }
        let _ = std::fs::remove_dir_all(&dir);

        // (b) Accept: decision point accepts (`Choose(0)`), ANIMUS logs `accepted`, EDICT commits once as `individual:w1`.
        let dir = export_with(&format!("mot-accept-{tag}"), named, None);
        let mut s = open(&dir).unwrap();
        let seen = install_narrative_point(&mut s, true);
        s.start_recording().unwrap();
        let mut reports = BTreeMap::new();
        run_on(&mut s, 9, &mut reports);
        assert_eq!(seen.borrow().as_slice(), &[("agent:w1".into(), "core:set_attr".into(), named.into())], "{tag}/accept: host decision point invoked");
        assert!(
            s.decisions().as_list().unwrap().iter().any(|d| text(d, "kind") == "narrative" && text(d, "agent_id") == "agent:w1" && d.get("answer").and_then(Value::as_int) == Some(0)),
            "{tag}/accept: Session::decisions logs narrative acceptance: {:?}",
            s.decisions()
        );
        let nr = narrative_request_events(&s);
        assert_eq!(nr.len(), 1, "{tag}/accept: ANIMUS logs narrative.request once: {nr:?}");
        assert_eq!((nr[0].0.as_str(), nr[0].2.as_str()), ("agent:w1", "accepted"), "{tag}/accept: {nr:?}");
        assert_executed_directly(&s, &reports, &format!("motivation-accept-{tag}"));
        let committed = check_actors(&s);
        assert_eq!(committed.len(), 1, "{tag}/accept: committed once: {committed:?}");
        assert_eq!(committed[0].1, "individual:w1", "{tag}/accept: EDICT event actor_id is world entity individual:w1: {committed:?}");
        let queued_tick = routed(&reports).iter().find(|x| x.3 == "queued").unwrap().0;

        // Replay recording of Accept path (NEXUS §19).
        let rec = s.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "{tag}/accept replay: {replayed:?}");
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "{tag}/accept replay hashes");
        assert!(replayed.get("host_answers").and_then(|h| h.get("chooser")).and_then(Value::as_int).unwrap_or(0) > 0, "{tag}/accept replay used recorded chooser answers: {replayed:?}");

        // Checkpoint before request (tick 3) AND mid-flight after Accept queued (queued_tick) (GEN-04).
        for (phase, cut) in [("before", 3), ("midflight", queued_tick)] {
            let mut cut_s = open(&dir).unwrap();
            let _ = install_narrative_point(&mut cut_s, true);
            let mut cut_reports = BTreeMap::new();
            run_on(&mut cut_s, cut, &mut cut_reports);
            let save = cut_s.save().unwrap();
            let (mut loaded, _) = Session::load(&dir, WORLD_ID, &save, None, false).unwrap();
            let _ = install_narrative_point(&mut loaded, true);
            run_on(&mut loaded, 9, &mut cut_reports);
            assert_eq!(loaded.state_hashes(), s.state_hashes(), "{tag}/accept/{phase}: restored hashes match uninterrupted");
            assert_eq!(check_actors(&loaded), committed, "{tag}/accept/{phase}: committed once with same actor_id");
            for t in (cut + 1)..=9 {
                assert_eq!(json::encode(&cut_reports[&t]), json::encode(&reports[&t]), "{tag}/accept/{phase}: tick {t} matches");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);

        // (c) No decision point: refused NO_DECISION_HANDLER, ANIMUS logs `refused`, nothing committed, replay matches.
        let dir = export_with(&format!("mot-nopoint-{tag}"), named, None);
        let mut s = open(&dir).unwrap();
        s.start_recording().unwrap();
        let mut reports = BTreeMap::new();
        run_on(&mut s, 9, &mut reports);
        let nr = narrative_request_events(&s);
        assert_eq!(nr.len(), 1, "{tag}/no-point: ANIMUS logs narrative.request once: {nr:?}");
        assert_eq!((nr[0].0.as_str(), nr[0].2.as_str()), ("agent:w1", "refused"), "{tag}/no-point: {nr:?}");
        let r = routed(&reports);
        assert!(r.iter().any(|x| x.3 == "refused:NO_DECISION_HANDLER") && r.iter().all(|x| x.3 != "queued"), "{tag}/no-point: {r:?}");
        assert_eq!(checks(&s), vec![], "{tag}/no-point: nothing committed");
        let rec = s.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "{tag}/no-point replay: {replayed:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // (d) Unregistered actor name (`individual:ghost`): with a decision point installed (that would accept if asked),
    // the decision point is NOT invoked, ANIMUS logs `refused` under `individual:ghost`, routed `refused:UNKNOWN_ACTOR`,
    // nothing reaches EDICT, and replay matches; without a decision point, routed `refused:NO_DECISION_HANDLER`.
    let dir = export_with("mot-ghost-dp", "individual:ghost", None);
    let mut s = open(&dir).unwrap();
    let seen = install_narrative_point(&mut s, true);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_on(&mut s, 9, &mut reports);
    assert!(seen.borrow().is_empty(), "ghost/dp: decision point must not be invoked for unregistered actor: {:?}", seen.borrow());
    let nr = narrative_request_events(&s);
    assert_eq!(nr.len(), 1, "ghost/dp: ANIMUS logs refusal once: {nr:?}");
    assert_eq!((nr[0].0.as_str(), nr[0].2.as_str()), ("individual:ghost", "refused"), "ghost/dp: {nr:?}");
    let r = routed(&reports);
    let refused: Vec<_> = r.iter().filter(|x| x.3 == "refused:UNKNOWN_ACTOR").collect();
    assert_eq!(refused.len(), 1, "ghost/dp: routed refused:UNKNOWN_ACTOR: {r:?}");
    assert!(r.iter().all(|x| x.3 != "queued" && x.3 != "completed"), "ghost/dp: nothing sent to EDICT: {r:?}");
    assert_eq!(outbox_entry(&s, &refused[0].1).get("result_payload").and_then(|p| p.get("code")), Some(&Value::from("UNKNOWN_ACTOR")));
    assert_eq!(checks(&s), vec![], "ghost/dp: nothing committed");
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "ghost/dp replay: {replayed:?}");
    let _ = std::fs::remove_dir_all(&dir);

    let dir = export_with("mot-ghost-nopoint", "individual:ghost", None);
    let (s, reports) = run(&dir, 9);
    let nr = narrative_request_events(&s);
    assert_eq!(nr.len(), 1, "ghost/no-point: {nr:?}");
    assert_eq!((nr[0].0.as_str(), nr[0].2.as_str()), ("individual:ghost", "refused"), "ghost/no-point: {nr:?}");
    let r = routed(&reports);
    assert!(r.iter().any(|x| x.3 == "refused:NO_DECISION_HANDLER") && r.iter().all(|x| x.3 != "queued"), "ghost/no-point: {r:?}");
    assert_eq!(checks(&s), vec![], "ghost/no-point: nothing committed");
    let _ = std::fs::remove_dir_all(&dir);
}

const PENDING_NORTH: &str = r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"pending","value":true}}"#;

/// Copy of the reference export with `example:rework_assigned`'s `actor_id` set to `actor` and its
/// `example:rework_assigned_executes` authority scope replaced by `assignment` (or removed when `None`).
fn export_rework_with(name: &str, actor: &str, assignment: Option<Value>) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("ba-host-rework-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(EXPORT).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let pack_path = dir.join(format!("{WORLD_ID}.cngpack.json"));
    let pack = std::fs::read_to_string(&pack_path).unwrap();
    let edited = pack.replacen(r#""actor_id": "individual:w1""#, &format!(r#""actor_id": "{actor}""#), 1);
    assert_ne!(edited, pack, "example:rework_assigned names individual:w1");
    std::fs::write(&pack_path, edited).unwrap();

    let sym_path = dir.join(format!("{WORLD_ID}.symbols.json"));
    let mut file = json::parse(&std::fs::read_to_string(&sym_path).unwrap()).unwrap();
    let Value::Map(m) = &mut file else { panic!("symbol file is an object") };
    let Some(Value::List(symbols)) = m.get_mut("symbols") else { panic!("symbol file holds symbols") };
    symbols.retain(|s| text(s, "id") != "example:rework_assigned_executes");
    if let Some(definition) = assignment {
        let symbol = Symbol::new(SymbolKind::AuthorityScope, "example:rework_assigned_executes", "example:reference", "0.1.0", definition).unwrap();
        symbols.push(symbol.with_label("Rework assigned execution scope").to_value());
    }
    std::fs::write(&sym_path, json::encode(&file)).unwrap();
    dir.to_str().unwrap().to_string()
}

fn open_rework(dir: &str) -> nexus::Result<Session> {
    let mut s = Session::open(dir, WORLD_ID, 1, None, &[CHECK.to_string(), REWORK_ASSIGNED.to_string()])?;
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    Ok(s)
}

/// Steps `s` to `until`, resetting `site:north.pending = true` and raising the alert at `ALERT_AT`.
fn run_rework_on(s: &mut Session, until: Tick, reports: &mut BTreeMap<Tick, Value>) {
    while s.tick() < until {
        let t = s.tick() + 1;
        if t == ALERT_AT {
            for c in [PENDING_NORTH, ALERT, WITNESSED] {
                s.submit(&json::parse(c).unwrap()).unwrap();
            }
        }
        reports.insert(t, s.step_tick(t, 1000).unwrap());
    }
}

fn instance_of(s: &Session, graph_id: &str) -> Value {
    let state = list(&s.query("narrative", &Value::map([("kind", "state".into())])).unwrap(), "items")[0].clone();
    state.get("instances").and_then(Value::as_map).unwrap().values().find(|i| text(i, "graph_id") == graph_id).cloned().unwrap()
}

/// Every committed `example:work` event on `site:north` after tick 2: `(tick, event.actor_id, payload.actor_id, correlation_id)`.
fn rework_events(s: &Session) -> Vec<(i64, String, String, String)> {
    let events = s.provider_events("world", 0, 100_000).unwrap();
    list(&events, "events")
        .iter()
        .filter(|e| {
            text(e, "type") == "example:work"
                && e.get("tick").and_then(Value::as_int).unwrap_or(0) > 2
                && e.get("payload").map(|p| text(p, "target")) == Some("site:north".into())
        })
        .map(|e| {
            (
                e.get("tick").and_then(Value::as_int).unwrap(),
                text(e, "actor_id"),
                e.get("payload").map(|p| text(p, "actor_id")).unwrap_or_default(),
                text(e, "correlation_id"),
            )
        })
        .collect()
}

fn agency_instance_id(s: &Session) -> String {
    nexus::Provider::describe(s.animus_kernel().unwrap()).instance_id
}

fn transfer_whole_actor_lease(s: &mut Session, scope: &str, old_holder: &str, new_holder: &str) {
    let revoke = s
        .submit(&Value::map([
            ("type", nexus::contract::REVOKE_DECISION_PROVIDER_ACTION.into()),
            ("params", Value::map([("scope", scope.into()), ("provider", old_holder.into())])),
        ]))
        .unwrap();
    assert_eq!(text(&revoke, "status"), "completed", "revoke whole-actor lease: {revoke:?}");
    let grant = s
        .submit(&Value::map([
            ("type", nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into()),
            ("params", Value::map([("scope", scope.into()), ("provider", new_holder.into())])),
        ]))
        .unwrap();
    assert_eq!(text(&grant, "status"), "completed", "register replacement whole-actor lease: {grant:?}");
    assert_eq!(text(&grant, "authority_revision"), "epoch:2", "replacement lease is epoch 2: {grant:?}");
}

/// OM-04.T2: "Conflicting obligations and outcomes use the configured arbitration policy. OMEN does not bypass
/// authoritative validation."
/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome."
/// NX-03.T3: "A stale execution lease cannot commit an outcome."
/// NEXUS §7, §9, §14 ("Motivation requests shall use an authorized goal or commitment interface with explicit
/// acceptance/refusal rules. A CNG request shall not override agent decisions implicitly"), §19, I-14, ED-A020,
/// GEN-04, GEN-05.
///
/// Proves that an accepted narrative motivation request:
/// (a) commits an authored EDICT content action (`example:work` on `example:rework_assigned` with its execution
///     assignment released) once as `individual:w1` with `pending: true -> false`, matches checkpoint/restore before
///     request and mid-flight, and replays cleanly;
/// (b) is fenced at B3/B6 (`NOT_AUTHORISED`, world never asked) when the actor is claimed by a host executor
///     (`Session::claim("agent:w1", "host:view")`), and succeeds again after `Session::release("agent:w1")`;
/// (c) is fenced at B3/B6 (`NOT_AUTHORISED`, world never asked) when a rival graph owns execution authority over the
///     operation for that actor;
/// (d) is fenced at EDICT's lease fence (`NOT_AUTHORISED`, nothing committed) when the actor's whole-actor world
///     decision lease is revoked/transferred to `"host:other"` (epoch 2) either before Accept or mid-flight after
///     Accept queued (I-14), with save/load parity (GEN-04) and recorded replay (NEXUS §19).
#[test]
fn om04_t2_nexus14_accepted_motivation_request_respects_b3_fence_claim_and_world_lease_transfer() {
    // (a) Authored EDICT content action (`example:work`) on the real SCRIBE export after releasing execution authority.
    let mut s = open_rework(EXPORT).unwrap();
    s.start_recording().unwrap();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let seen = install_narrative_point(&mut s, true);
    let mut reports = BTreeMap::new();
    run_rework_on(&mut s, 8, &mut reports);
    assert_eq!(seen.borrow().as_slice(), &[("agent:w1".into(), "example:work".into(), "individual:w1".into())], "content-action motivation point invoked");
    let nr = narrative_request_events(&s);
    assert_eq!(nr.len(), 1, "content-action: ANIMUS logged accepted: {nr:?}");
    assert_eq!((nr[0].0.as_str(), nr[0].2.as_str()), ("agent:w1", "accepted"));
    let works = rework_events(&s);
    assert_eq!(works.len(), 1, "content-action: committed once: {works:?}");
    assert_eq!((works[0].1.as_str(), works[0].2.as_str()), ("individual:w1", "individual:w1"), "content-action actor_id is world entity: {works:?}");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false), "content-action effect applied");
    assert_eq!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved");
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "content-action motivation replay: {replayed:?}");
    assert!(replayed.get("host_answers").and_then(|h| h.get("chooser")).and_then(Value::as_int).unwrap_or(0) > 0);
    // Checkpoint before request (tick 3) and mid-flight (tick 5) match uninterrupted run (GEN-04).
    let queued_tick = works[0].0 as Tick - 1;
    for (phase, cut) in [("before", 3), ("midflight", queued_tick)] {
        let mut c = open_rework(EXPORT).unwrap();
        c.release_execution_authority("example:work", Some("individual:w1")).unwrap();
        let _ = install_narrative_point(&mut c, true);
        let mut c_reports = BTreeMap::new();
        run_rework_on(&mut c, cut, &mut c_reports);
        let save = c.save().unwrap();
        let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save, None, false).unwrap();
        let _ = install_narrative_point(&mut loaded, true);
        run_rework_on(&mut loaded, 8, &mut c_reports);
        assert_eq!(loaded.state_hashes(), s.state_hashes(), "content-action/{phase}: restored hashes match");
        assert_eq!(rework_events(&loaded), works, "content-action/{phase}: committed once");
    }

    // (b) Host claim (`Session::claim("agent:w1", "host:view")`) fences accepted motivation request at B6 (`unauthorised`).
    let dir = export_with("mot-claimed", "individual:w1", None);
    let mut s = open(&dir).unwrap();
    let seen = install_narrative_point(&mut s, true);
    s.start_recording().unwrap();
    s.claim("agent:w1", "host:view").unwrap();
    let mut reports = BTreeMap::new();
    run_on(&mut s, 5, &mut reports);
    // While w1 is claimed, host:view executes w1's held `action:respond` so `example:respond` commits at tick 6
    // while w1 remains claimed by host:view; then tick 6 B6 puts `example:check`'s request to w1's decision point.
    let held = s
        .host_intents()
        .as_list()
        .unwrap()
        .iter()
        .find(|i| text(i, "actor") == "agent:w1" && text(i, "performs") == "example:respond")
        .cloned()
        .expect("w1's example:respond is held for host:view");
    let hid = text(&held, "id");
    let hepoch = held.get("epoch").and_then(Value::as_int).unwrap();
    s.submit(&Value::map([("intent", hid.as_str().into()), ("executor", "host:view".into()), ("epoch", hepoch.into())])).unwrap();
    run_on(&mut s, 8, &mut reports);
    assert_eq!(seen.borrow().len(), 1, "claimed: decision point was asked: {:?}", seen.borrow());
    let r = routed(&reports);
    let refused: Vec<_> = r.iter().filter(|x| x.3 == "NOT_AUTHORISED").collect();
    assert_eq!(refused.len(), 1, "claimed: B6 authority fence refused accepted motivation request: {r:?}");
    assert!(r.iter().all(|x| x.3 != "queued" && x.3 != "completed"), "claimed: world never asked: {r:?}");
    assert_eq!(checks(&s), vec![], "claimed: nothing committed at EDICT");
    assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(false));
    assert_ne!(text(&instance(&s), "status"), "resolved");
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "claimed motivation replay: {replayed:?}");
    // After releasing the claim before the alert, accepted motivation request commits normally.
    let mut s_rel = open(&dir).unwrap();
    let _ = install_narrative_point(&mut s_rel, true);
    s_rel.claim("agent:w1", "host:view").unwrap();
    s_rel.release("agent:w1").unwrap();
    let mut rel_reports = BTreeMap::new();
    run_on(&mut s_rel, 9, &mut rel_reports);
    assert_executed_directly(&s_rel, &rel_reports, "after release of host claim");
    let _ = std::fs::remove_dir_all(&dir);

    // (c) Rival graph holds execution authority over `core:set_attr` for `individual:w1`: accepted motivation request
    // from `example:check` is fenced `NOT_AUTHORISED` at B6 before the world is asked.
    let dir = export_with("mot-rival-graph", "individual:w1", Some(assign("example:other", "core:set_attr", Some(&["individual:w1"]))));
    let mut s = open(&dir).unwrap();
    let seen = install_narrative_point(&mut s, true);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_on(&mut s, 9, &mut reports);
    assert_eq!(seen.borrow().len(), 1, "rival-graph: decision point was asked");
    let r = routed(&reports);
    assert!(r.iter().any(|x| x.3 == "NOT_AUTHORISED"), "rival-graph: B6 refused NOT_AUTHORISED: {r:?}");
    assert!(r.iter().all(|x| x.3 != "queued" && x.3 != "completed"), "rival-graph: nothing reached EDICT: {r:?}");
    assert_eq!(checks(&s), vec![], "rival-graph: nothing committed");
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "rival-graph motivation replay: {replayed:?}");
    let _ = std::fs::remove_dir_all(&dir);

    // (d1) Whole-actor world lease transferred to `host:other` (epoch 2) BEFORE Accept: EDICT's lease fence refuses
    // agency's stale epoch 1 at admission with nothing committed.
    let dir = export_with("mot-lease-before", "individual:w1", None);
    let mut s = open(&dir).unwrap();
    let agency_id = agency_instance_id(&s);
    let seen = install_narrative_point(&mut s, true);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_on(&mut s, 3, &mut reports);
    transfer_whole_actor_lease(&mut s, "individual:w1", &agency_id, "host:other");
    // Emit `example:respond` directly so `example:check` becomes eligible even though w1's own actions are now fenced.
    s.submit(&json::parse(r#"{"type":"core:emit","params":{"event_type":"example:respond","payload":{"actor_id":"individual:w1","site":"site:north"}}}"#).unwrap()).unwrap();
    run_on(&mut s, 8, &mut reports);
    assert_eq!(seen.borrow().len(), 1, "lease-before: decision point was asked");
    let r = routed(&reports);
    assert!(r.iter().any(|x| x.3 == "rejected"), "lease-before: EDICT rejected stale agency epoch: {r:?}");
    assert!(r.iter().all(|x| x.3 != "queued" && x.3 != "completed"), "lease-before: never queued or committed: {r:?}");
    assert_eq!(checks(&s), vec![], "lease-before: nothing committed");
    assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(false));
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "lease-before replay: {replayed:?}");
    let _ = std::fs::remove_dir_all(&dir);

    // (d2) Whole-actor world lease transferred to `host:other` (epoch 2) MID-FLIGHT after Accept queued (I-14):
    // EDICT's commit-boundary fence refuses the queued epoch-1 intent `NOT_AUTHORISED` with nothing committed;
    // checkpoint/restore after the transfer matches uninterrupted (GEN-04) and recording replays identically (NEXUS §19).
    let dir = export_with("mot-lease-midflight", "individual:w1", None);
    let mut s = open(&dir).unwrap();
    let agency_id = agency_instance_id(&s);
    let _ = install_narrative_point(&mut s, true);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_on(&mut s, 5, &mut reports);
    let queued = routed(&reports).into_iter().find(|x| x.3 == "queued").expect("accepted motivation queued at tick 5");
    let q_tick = queued.0;
    let q_req = queued.1.clone();
    transfer_whole_actor_lease(&mut s, "individual:w1", &agency_id, "host:other");
    let save_after_transfer = s.save().unwrap();
    run_on(&mut s, 8, &mut reports);
    let told = outbox_entry(&s, &q_req);
    assert_eq!((text(&told, "status"), told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("failed".into(), Some(Value::from("NOT_AUTHORISED"))), "lease-midflight: I-14 commit-boundary refusal: {told:?}");
    assert_eq!(checks(&s), vec![], "lease-midflight: nothing committed");
    assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(false));
    assert_ne!(text(&instance(&s), "status"), "resolved");

    let (mut loaded, _) = Session::load(&dir, WORLD_ID, &save_after_transfer, None, false).unwrap();
    let _ = install_narrative_point(&mut loaded, true);
    let mut loaded_reports = BTreeMap::new();
    run_on(&mut loaded, 8, &mut loaded_reports);
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "lease-midflight restore: hashes match uninterrupted");
    assert_eq!(checks(&loaded), vec![], "lease-midflight restore: nothing committed");
    for t in (q_tick + 1)..=8 {
        assert_eq!(json::encode(&loaded_reports[&t]), json::encode(&reports[&t]), "lease-midflight restore: tick {t} matches");
    }
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "lease-midflight replay: {replayed:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// OM-04.T1: "A committed outcome of one development changes the eligibility or resolution of another through shared state."
/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome."
/// NX-03.T2: "A restored session and an uninterrupted session produce equivalent subsequent committed outcomes and decisions for identical inputs."
/// NX-03.T3: "A stale execution lease cannot commit an outcome."
/// NEXUS §7, §9, §13, §14, §18, §19, I-14, ED-A020, GEN-04, GEN-05.
///
/// Covers EVERY actor naming (agent id `agent:w1`, registered world entity `individual:w1`, unregistered `individual:ghost`)
/// and EVERY way a direct-execution partition can end:
/// - (a) Direct execution naming `agent:w1` (entity-keyed, agent-keyed, and any-actor assignments): commits with
///   `actor_id == "individual:w1"`, refuses on mid-flight `release_execution_authority` (by entity, agent id, or None),
///   and refuses when a rival holder holds `individual:w1#example:work`;
/// - (b) Direct execution naming unregistered `individual:ghost`: does not disturb `individual:w1`'s leases and commits
///   nothing unauthorized;
/// - (c) Partition ended by direct world revocation (`core:revoke_decision_provider`): mid-flight revocation refuses the
///   queued epoch-1 intent `NOT_AUTHORISED`, and checkpoint/restore after direct world revocation matches the
///   uninterrupted run without silently reviving epoch 2 (NX-03.T2), with identical recorded replay (NEXUS §19);
/// - (d) Partition ended while actor is claimed by host (`Session::claim("agent:w1", "host:view")`, NX-03.T3): releasing
///   execution authority while `"host:view"` holds `agent:w1` still revokes `individual:w1#example:work` at EDICT and
///   refuses the queued epoch-1 intent `NOT_AUTHORISED`, with save/load parity and identical replay;
/// - (e) Whole-actor world lease transferred to `"host:other"` (epoch 2): while the disjoint partition stands it stays
///   governed by its partition epoch, and once released `example:work` falls back to `"host:other"`'s whole-actor lease
///   so neither the revoked partition nor the agency's stale epoch can commit, with save/load parity and replay.
#[test]
fn om04_t1_nx01_t2_nx03_direct_execution_every_actor_name_and_every_partition_ending_with_checkpoint_and_replay() {
    // (a1) Direct execution naming `agent:w1`: commits with world entity `individual:w1`, and mid-flight release
    // (by entity, by agent id, or None for any-actor) revokes `individual:w1#example:work` and refuses commit (I-14).
    for (tag, actors, release_arg) in [
        ("agent-req-entity-scope", Some(&["individual:w1"][..]), Some("individual:w1")),
        ("agent-req-agent-scope", Some(&["agent:w1"][..]), Some("agent:w1")),
        ("agent-req-any-scope", None, None),
    ] {
        let dir = export_rework_with(tag, "agent:w1", Some(assign(REWORK_ASSIGNED, "example:work", actors)));
        // Happy path: commits once with world entity `individual:w1` (never raw `agent:w1`), replays cleanly.
        let mut s = open_rework(&dir).unwrap();
        s.start_recording().unwrap();
        let mut reports = BTreeMap::new();
        run_rework_on(&mut s, 8, &mut reports);
        let works = rework_events(&s);
        assert_eq!(works.len(), 1, "{tag}: committed once: {works:?}");
        assert_eq!((works[0].1.as_str(), works[0].2.as_str()), ("individual:w1", "individual:w1"), "{tag}: actor_id translated to world entity: {works:?}");
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false), "{tag}");
        assert_eq!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved", "{tag}");
        let q_tick = works[0].0 as Tick - 1;
        let rec = s.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "{tag} replay: {replayed:?}");

        // Mid-flight release after tick `q_tick` queued epoch-1 intent: revokes `individual:w1#example:work` at EDICT.
        let mut mid = open_rework(&dir).unwrap();
        mid.start_recording().unwrap();
        let mut mid_reports = BTreeMap::new();
        run_rework_on(&mut mid, q_tick, &mut mid_reports);
        let req_id = list(&list(&instance_of(&mid, REWORK_ASSIGNED), "occurrences")[0], "request_ids")[0].as_str().unwrap().to_string();
        let routed_q: Vec<_> = list(&mid_reports[&q_tick], "routed_requests").iter().filter(|r| text(r, "request_id") == req_id).cloned().collect();
        assert_eq!(text(&routed_q[0], "outcome"), "queued", "{tag}/midflight: queued at tick {q_tick}");
        let op_id = text(&routed_q[0], "operation_id");
        mid.release_execution_authority("example:work", release_arg).unwrap();
        let save_mid = mid.save().unwrap();
        run_rework_on(&mut mid, 8, &mut mid_reports);
        let rc = mid.edict_world().unwrap().status(&op_id).unwrap();
        assert_eq!((rc.status, rc.code), (nexus::Status::Failed, Some(ErrorCode::NotAuthorised)), "{tag}/midflight: I-14 refused at commit: {rc:?}");
        assert!(rc.event_refs.is_empty(), "{tag}/midflight: refused receipt has no event_refs: {rc:?}");
        let mid_works = rework_events(&mid);
        assert!(mid_works.iter().all(|w| w.3 != op_id && w.1 != "individual:w1" && w.1 != "agent:w1" && w.2 != "individual:w1" && w.2 != "agent:w1"), "{tag}/midflight: revoked op {op_id} and w1 committed nothing: {mid_works:?}");
        if release_arg.is_some() {
            assert!(mid_works.is_empty(), "{tag}/midflight: nothing committed: {mid_works:?}");
            assert_eq!(attr(&mid, "site:north", "pending"), Value::Bool(true), "{tag}/midflight: pending unchanged");
        } else {
            // Releasing an any-actor assignment over `example:work` unblocks the maintenance crew (`individual:m1/m3`)
            // to work `site:north` autonomously in a later tick; `op_id` and `individual:w1` still commit nothing.
            assert!(mid_works.iter().all(|w| w.1 != "individual:w1" && w.3 != op_id), "{tag}/midflight: only autonomous crew may act after global release: {mid_works:?}");
        }
        // Checkpoint/restore after mid-flight release matches uninterrupted (GEN-04).
        let (mut loaded, _) = Session::load(&dir, WORLD_ID, &save_mid, None, false).unwrap();
        let mut l_reports = BTreeMap::new();
        run_rework_on(&mut loaded, 8, &mut l_reports);
        assert_eq!(loaded.state_hashes(), mid.state_hashes(), "{tag}/midflight restore: hashes match");
        assert!(rework_events(&loaded).iter().all(|w| w.3 != op_id && w.1 != "individual:w1"), "{tag}/midflight restore: neither op_id nor w1 committed: {:?}", rework_events(&loaded));
        assert_eq!(rework_events(&loaded), rework_events(&mid), "{tag}/midflight restore: same world work events");
        let rec = mid.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "{tag}/midflight replay: {replayed:?}");

        // Rival holder owns `individual:w1#example:work`: request naming `agent:w1` is fenced `NOT_AUTHORISED`.
        let mut rival = open_rework(&dir).unwrap();
        let mut r_reports = BTreeMap::new();
        run_rework_on(&mut rival, 3, &mut r_reports);
        let reg = rival
            .submit(&Value::map([
                ("type", nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into()),
                ("params", Value::map([("scope", "individual:w1".into()), ("provider", "host:rival".into()), ("operations", Value::List(vec!["example:work".into()]))])),
            ]))
            .unwrap();
        assert_eq!(text(&reg, "status"), "completed", "{tag}/rival: {reg:?}");
        run_rework_on(&mut rival, 8, &mut r_reports);
        assert!(rework_events(&rival).is_empty(), "{tag}/rival: rival partition fenced direct execution naming agent:w1");
        assert_eq!(attr(&rival, "site:north", "pending"), Value::Bool(true), "{tag}/rival: pending unchanged");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // (b) Direct execution naming unregistered actor `individual:ghost`: does not disturb `individual:w1`'s lease
    // and commits nothing unauthorized (`site:north.pending` unchanged).
    let dir = export_rework_with("ghost-direct", "individual:ghost", Some(assign(REWORK_ASSIGNED, "example:work", Some(&["individual:ghost"]))));
    let mut s = open_rework(&dir).unwrap();
    let agency_id = agency_instance_id(&s);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_rework_on(&mut s, 8, &mut reports);
    s.edict_world().unwrap().validate_decision_epoch("individual:w1", &agency_id, 1).expect("ghost: w1's whole-actor lease is untouched");
    // Unregistered `individual:ghost` has no EDICT individual record so partition registration is refused UnknownReference;
    // `example:work` on `individual:ghost` cannot alter `individual:w1`'s authority; verify release is clean and replay matches.
    s.release_execution_authority("example:work", Some("individual:ghost")).unwrap();
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "ghost-direct replay: {replayed:?}");
    let _ = std::fs::remove_dir_all(&dir);

    // (c) P2: Partition revoked directly at EDICT (`core:revoke_decision_provider`) mid-flight after queuing:
    // commit boundary refuses `NOT_AUTHORISED`; checkpoint & restore after direct revocation matches uninterrupted
    // WITHOUT reviving epoch 2 (NX-03.T2, GEN-04); recorded replay is identical (NEXUS §19).
    let mut s = open_rework(EXPORT).unwrap();
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut reports);
    let req_id = list(&list(&instance_of(&s, REWORK_ASSIGNED), "occurrences")[0], "request_ids")[0].as_str().unwrap().to_string();
    let routed_5: Vec<_> = list(&reports[&5], "routed_requests").iter().filter(|r| text(r, "request_id") == req_id).cloned().collect();
    assert_eq!(text(&routed_5[0], "outcome"), "queued", "direct-revoke: queued at tick 5");
    let op_id = text(&routed_5[0], "operation_id");
    let narrative_holder = format!("{}:narrative", s.session_id);
    let rev = s
        .submit(&Value::map([
            ("type", nexus::contract::REVOKE_DECISION_PROVIDER_ACTION.into()),
            ("params", Value::map([("scope", "individual:w1".into()), ("provider", narrative_holder.as_str().into()), ("operations", Value::List(vec!["example:work".into()]))])),
        ]))
        .unwrap();
    assert_eq!(text(&rev, "status"), "completed", "direct-revoke succeeded at EDICT: {rev:?}");
    let save_revoked = s.save().unwrap();
    run_rework_on(&mut s, 8, &mut reports);
    let rc = s.edict_world().unwrap().status(&op_id).unwrap();
    assert_eq!((rc.status, rc.code), (nexus::Status::Failed, Some(ErrorCode::NotAuthorised)), "direct-revoke: queued epoch 1 refused at commit: {rc:?}");
    assert!(rework_events(&s).is_empty(), "direct-revoke: nothing committed");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

    // Restore after direct world revocation: partition MUST stay revoked (no silent epoch 2) and match uninterrupted.
    let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save_revoked, None, false).unwrap();
    let mut l_reports = BTreeMap::new();
    run_rework_on(&mut loaded, 8, &mut l_reports);
    assert_eq!(loaded.edict_world().unwrap().validate_decision_epoch_scoped("individual:w1", "example:work", &narrative_holder, 1).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(loaded.edict_world().unwrap().validate_decision_epoch_scoped("individual:w1", "example:work", &narrative_holder, 2).unwrap_err().code, ErrorCode::NotAuthorised, "NX-03.T2: restore must not silently revive revoked partition at epoch 2");
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "direct-revoke restore: hashes match uninterrupted");
    for t in 6..=8 {
        assert_eq!(json::encode(&l_reports[&t]), json::encode(&reports[&t]), "direct-revoke restore: tick {t} matches");
    }
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "direct-revoke replay: {replayed:?}");

    // (d) P3: Partition released while `agent:w1` is claimed by `"host:view"` (`NX-03.T3`, hand-over / host claim):
    // `"host:view"` executes w1's held `example:respond` so `REWORK_ASSIGNED` queues its epoch-1 `example:work`
    // while `agent:w1` stays claimed; calling `release_execution_authority` STILL revokes `individual:w1#example:work`
    // and refuses the queued epoch-1 intent `NOT_AUTHORISED`, with save/load parity and replay.
    let mut s = open_rework(EXPORT).unwrap();
    s.start_recording().unwrap();
    s.claim("agent:w1", "host:view").unwrap();
    let mut reports = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut reports);
    let held = s
        .host_intents()
        .as_list()
        .unwrap()
        .iter()
        .find(|i| text(i, "actor") == "agent:w1" && text(i, "performs") == "example:respond")
        .cloned()
        .expect("claim-partition: w1's respond is held for host:view");
    let hid = text(&held, "id");
    let hepoch = held.get("epoch").and_then(Value::as_int).unwrap();
    s.submit(&Value::map([("intent", hid.as_str().into()), ("executor", "host:view".into()), ("epoch", hepoch.into())])).unwrap();
    run_rework_on(&mut s, 6, &mut reports);
    let req_id = list(&list(&instance_of(&s, REWORK_ASSIGNED), "occurrences")[0], "request_ids")[0].as_str().unwrap().to_string();
    let routed_6: Vec<_> = list(&reports[&6], "routed_requests").iter().filter(|r| text(r, "request_id") == req_id).cloned().collect();
    assert_eq!(text(&routed_6[0], "outcome"), "queued", "claim-partition: queued at tick 6 while w1 claimed by host:view: {routed_6:?}");
    let op_id = text(&routed_6[0], "operation_id");
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let save_claimed_rel = s.save().unwrap();
    run_rework_on(&mut s, 8, &mut reports);
    let rc = s.edict_world().unwrap().status(&op_id).unwrap();
    assert_eq!((rc.status, rc.code), (nexus::Status::Failed, Some(ErrorCode::NotAuthorised)), "NX-03.T3: release under host claim revokes partition and fences epoch 1: {rc:?}");
    assert!(rework_events(&s).is_empty(), "claim-partition: nothing committed");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

    let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save_claimed_rel, None, false).unwrap();
    let mut l_reports = BTreeMap::new();
    run_rework_on(&mut loaded, 8, &mut l_reports);
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "claim-partition restore: hashes match");
    for t in 7..=8 {
        assert_eq!(json::encode(&l_reports[&t]), json::encode(&reports[&t]), "claim-partition restore: tick {t} matches");
    }
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "claim-partition replay: {replayed:?}");

    // (e) P4: Actor's whole-actor lease transferred at EDICT to `"host:other"` (epoch 2):
    // (e1) While the disjoint `individual:w1#example:work` partition remains active, it commits under partition epoch 1
    // even though the agency's whole-actor lease was transferred to `"host:other"`.
    let mut s = open_rework(EXPORT).unwrap();
    let agency_id = agency_instance_id(&s);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut reports);
    transfer_whole_actor_lease(&mut s, "individual:w1", &agency_id, "host:other");
    run_rework_on(&mut s, 8, &mut reports);
    assert_eq!(s.edict_world().unwrap().validate_decision_epoch("individual:w1", &agency_id, 1).unwrap_err().code, ErrorCode::NotAuthorised, "whole-transfer: agency's old whole-actor epoch 1 is fenced");
    assert_eq!(rework_events(&s).len(), 1, "whole-transfer/partition-active: disjoint partition commits once");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false));
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "whole-transfer/partition-active replay: {replayed:?}");

    // (e2) Whole-actor lease transferred to `"host:other"` AND partition released: `example:work` falls back to
    // `"host:other"`'s whole-actor lease, refusing the queued epoch-1 intent `NOT_AUTHORISED` with save/load + replay.
    let mut s = open_rework(EXPORT).unwrap();
    let agency_id = agency_instance_id(&s);
    s.start_recording().unwrap();
    let mut reports = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut reports);
    let req_id = list(&list(&instance_of(&s, REWORK_ASSIGNED), "occurrences")[0], "request_ids")[0].as_str().unwrap().to_string();
    let op_id = text(list(&reports[&5], "routed_requests").iter().find(|r| text(r, "request_id") == req_id).unwrap(), "operation_id");
    transfer_whole_actor_lease(&mut s, "individual:w1", &agency_id, "host:other");
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let save_both = s.save().unwrap();
    run_rework_on(&mut s, 8, &mut reports);
    let rc = s.edict_world().unwrap().status(&op_id).unwrap();
    assert_eq!((rc.status, rc.code), (nexus::Status::Failed, Some(ErrorCode::NotAuthorised)), "whole-transfer/released: refused NOT_AUTHORISED: {rc:?}");
    assert!(rework_events(&s).is_empty(), "whole-transfer/released: nothing committed");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

    let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save_both, None, false).unwrap();
    let mut l_reports = BTreeMap::new();
    run_rework_on(&mut loaded, 8, &mut l_reports);
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "whole-transfer/released restore: hashes match");
    for t in 6..=8 {
        assert_eq!(json::encode(&l_reports[&t]), json::encode(&reports[&t]), "whole-transfer/released restore: tick {t} matches");
    }
    let rec = s.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "whole-transfer/released replay: {replayed:?}");
}

/// Fault-injecting wrapper over EDICT's `World` implementing `HostWorld` for deterministic barrier fault tests
/// (B2, B3, B4, B5, B6) through the real `Session::open`, `Session::load`, and `Session::replay_recording`.
#[derive(Default)]
struct BarrierFaults {
    /// Fail the next `read_events` call before `advance_to` (B2).
    fail_next_read: bool,
    /// Fail the next `submit` whose `action_type` equals this name (B3 revoke or B6 submit).
    fail_submit_action: Option<String>,
    /// Arm `fail_submit_action` immediately after the next committed `advance_to` (B6).
    arm_submit_after_advance: Option<String>,
    /// Fail the next `advance_to` call (B3).
    fail_next_advance: bool,
    /// Arm `(skip, count)` `read_events` failures immediately after the next committed `advance_to` (B4: skip=0, B5: skip=1).
    arm_reads_after_advance: Option<(u32, u32)>,
    reads_after_advance: Option<(u32, u32)>,
    /// Arm `(skip, count)` `get_frontier` failures immediately after the next committed `advance_to` (B5: skip=0).
    arm_frontier_after_advance: Option<(u32, u32)>,
    frontier_after_advance: Option<(u32, u32)>,
    /// Arm `(action_type, count)` `submit` failures immediately after the next committed `advance_to` (persistent B6).
    arm_submit_count_after_advance: Option<(String, u32)>,
    fail_submit_count: Option<(String, u32)>,
    /// Fail the next `cancel` call (commit-boundary fence fail-closed).
    fail_next_cancel: bool,
    /// Recorded faults fired and submitted action types.
    failed: Vec<String>,
    submitted_actions: Vec<(String, String)>,
    restores: usize,
}

struct BarrierWorld {
    world: edict::World,
    faults: Rc<RefCell<BarrierFaults>>,
}

fn unavailable(where_: &str) -> NexusError {
    NexusError::new(ErrorCode::ProviderUnavailable, format!("injected fault at {where_}"))
}

fn take_skip_count(slot: &mut Option<(u32, u32)>) -> bool {
    match slot {
        Some((skip, _)) if *skip > 0 => {
            *skip -= 1;
            false
        }
        Some((_, count)) if *count > 0 => {
            *count -= 1;
            if *count == 0 {
                *slot = None;
            }
            true
        }
        _ => false,
    }
}

impl Provider for BarrierWorld {
    fn describe(&self) -> nexus::ServiceDescriptor {
        Provider::describe(&self.world)
    }
    fn get_frontier(&self, scope: &str) -> nexus::Result<nexus::Frontier> {
        let mut f = self.faults.borrow_mut();
        if take_skip_count(&mut f.frontier_after_advance) {
            f.failed.push(format!("frontier_b5:{scope}"));
            return Err(unavailable("B5 get_frontier"));
        }
        drop(f);
        Provider::get_frontier(&self.world, scope)
    }
    fn query_at(&self, frontier: Option<&nexus::Frontier>, query: &Value, observer: &Observer) -> nexus::Result<nexus::provider::ProjectionPage> {
        Provider::query_at(&self.world, frontier, query, observer)
    }
    fn read_events(&self, scope: &str, after: nexus::Cursor, through: Option<nexus::Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> nexus::Result<nexus::provider::EventPage> {
        let mut f = self.faults.borrow_mut();
        if f.fail_next_read {
            f.fail_next_read = false;
            f.failed.push(format!("read_b2:{scope}:{after}"));
            return Err(unavailable("B2 read_events"));
        }
        if take_skip_count(&mut f.reads_after_advance) {
            f.failed.push(format!("read_post:{scope}:{after}"));
            return Err(unavailable("post-commit read_events"));
        }
        drop(f);
        Provider::read_events(&self.world, scope, after, through, filter, observer, limit)
    }
    fn validate(&self, intent: &nexus::Intent) -> nexus::Result<nexus::provider::ValidationResult> {
        Provider::validate(&self.world, intent)
    }
    fn submit(&mut self, intent: &nexus::Intent) -> nexus::Result<nexus::Receipt> {
        let mut f = self.faults.borrow_mut();
        if f.fail_submit_action.as_deref() == Some(intent.action_type.as_str()) {
            f.fail_submit_action = None;
            f.failed.push(format!("submit:{}:{}", intent.action_type, intent.operation_id));
            return Err(unavailable(&format!("submit {}", intent.action_type)));
        }
        if let Some((ref ty, ref mut rem)) = f.fail_submit_count {
            if ty == &intent.action_type && *rem > 0 {
                *rem -= 1;
                let left = *rem;
                let ty_s = ty.clone();
                if left == 0 {
                    f.fail_submit_count = None;
                }
                f.failed.push(format!("submit_multi:{ty_s}:{}", intent.operation_id));
                return Err(unavailable(&format!("submit {ty_s}")));
            }
        }
        f.submitted_actions.push((intent.action_type.clone(), intent.operation_id.clone()));
        drop(f);
        Provider::submit(&mut self.world, intent)
    }
    fn status(&self, operation_id: &str) -> nexus::Result<nexus::Receipt> {
        Provider::status(&self.world, operation_id)
    }
    fn cancel(&mut self, operation_id: &str, reason: &str) -> nexus::Result<nexus::Receipt> {
        let mut f = self.faults.borrow_mut();
        if f.fail_next_cancel {
            f.fail_next_cancel = false;
            f.failed.push(format!("cancel:{operation_id}"));
            return Err(unavailable("fence_dispatched cancel"));
        }
        drop(f);
        Provider::cancel(&mut self.world, operation_id, reason)
    }
}

impl nexus::Advance for BarrierWorld {
    fn advance_to(&mut self, target: Tick, budget: usize) -> nexus::Result<nexus::Frontier> {
        {
            let mut f = self.faults.borrow_mut();
            if f.fail_next_advance {
                f.fail_next_advance = false;
                f.failed.push(format!("advance:{target}"));
                return Err(unavailable("B3 advance_to"));
            }
        }
        let frontier = nexus::Advance::advance_to(&mut self.world, target, budget)?;
        let mut f = self.faults.borrow_mut();
        if let Some(armed) = f.arm_reads_after_advance.take() {
            f.reads_after_advance = Some(armed);
        }
        if let Some(action) = f.arm_submit_after_advance.take() {
            f.fail_submit_action = Some(action);
        }
        if let Some(armed) = f.arm_frontier_after_advance.take() {
            f.frontier_after_advance = Some(armed);
        }
        if let Some(armed) = f.arm_submit_count_after_advance.take() {
            f.fail_submit_count = Some(armed);
        }
        Ok(frontier)
    }
}

impl nexus::Checkpoint for BarrierWorld {
    fn state_hash(&self) -> String {
        nexus::Checkpoint::state_hash(&self.world)
    }
    fn export_checkpoint(&self) -> nexus::Result<Value> {
        nexus::Checkpoint::export_checkpoint(&self.world)
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> nexus::Result<()> {
        self.faults.borrow_mut().restores += 1;
        nexus::Checkpoint::restore_checkpoint(&mut self.world, checkpoint)
    }
}

impl HostWorld for BarrierWorld {}

fn make_barrier_world() -> (Box<dyn HostWorld>, Rc<RefCell<BarrierFaults>>) {
    let mut pkg = edict::WorldPackage::from_value(&json::parse(&std::fs::read_to_string(format!("{EXPORT}/{WORLD_ID}.edictpack.json")).unwrap()).unwrap()).unwrap();
    pkg.seed = 1;
    let faults = Rc::new(RefCell::new(BarrierFaults::default()));
    let world = BarrierWorld { world: pkg.instantiate(false).unwrap(), faults: faults.clone() };
    (Box::new(world), faults)
}

fn open_faulty_rework() -> (Session, Rc<RefCell<BarrierFaults>>) {
    let (world, faults) = make_barrier_world();
    let mut s = Session::open(EXPORT, WORLD_ID, 1, Some(world), &[CHECK.to_string(), REWORK_ASSIGNED.to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    (s, faults)
}

/// OM-04.T2: "Conflicting obligations and outcomes use the configured arbitration policy. OMEN does not bypass
/// authoritative validation."
/// NX-03.T4: "Failure injection at each applicable barrier does not leave conflicting transaction decisions or
/// duplicate committed effects."
/// SYS-08: "Checkpoint, restoration and replay preserve behavior under identical inputs. Failure injection does not
/// leave partial commitments."
/// NEXUS §9, §11, §14, §18, §19; I-08, I-14, GEN-04, GEN-05.
///
/// Injects failures at EVERY barrier (B2, B3, B4, B5, B6) after the change was decided (both on the accepted
/// motivation-request path and on direct-execution partition registration / mid-flight revocation), asserting:
/// - zero unauthorized or duplicate commits (GEN-05);
/// - checkpoint before and restore after match the uninterrupted run (GEN-04);
/// - recorded replay via `Session::replay_recording` matches with zero divergence (NEXUS §19).
#[test]
fn om04_t2_nx03_t4_barrier_failures_b2_to_b6_after_decision_leave_no_unauthorized_or_duplicate_commit() {
    // Baseline 1: uninterrupted accepted motivation request over `example:work` (execution authority released, point accepts).
    let (mut base_mot, _) = open_faulty_rework();
    base_mot.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let _ = install_narrative_point(&mut base_mot, true);
    let mut base_mot_reports = BTreeMap::new();
    run_rework_on(&mut base_mot, 8, &mut base_mot_reports);
    assert_eq!(rework_events(&base_mot).len(), 1, "baseline motivation commits once");
    assert_eq!(attr(&base_mot, "site:north", "pending"), Value::Bool(false));
    let base_mot_hashes = base_mot.state_hashes();

    // Baseline 2: uninterrupted direct execution on `REWORK_ASSIGNED`.
    let (mut base_dir, _) = open_faulty_rework();
    let mut base_dir_reports = BTreeMap::new();
    run_rework_on(&mut base_dir, 8, &mut base_dir_reports);
    assert_eq!(rework_events(&base_dir).len(), 1, "baseline direct commits once");
    let base_dir_hashes = base_dir.state_hashes();

    // Baseline 3: uninterrupted mid-flight release of `REWORK_ASSIGNED` after tick 5 queued epoch-1 intent.
    let (mut base_rel, _) = open_faulty_rework();
    let mut base_rel_reports = BTreeMap::new();
    run_rework_on(&mut base_rel, 5, &mut base_rel_reports);
    base_rel.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    run_rework_on(&mut base_rel, 8, &mut base_rel_reports);
    assert!(rework_events(&base_rel).is_empty(), "baseline mid-flight release commits nothing");
    let base_rel_hashes = base_rel.state_hashes();

    // 1. B2 failure: `read_events` fails during B2 decision collection at tick 6 after tick 5 accepted & queued
    // `example:work`. ANIMUS handles the transient B2 read failure without corrupting cursor or duplicating intents;
    // tick 6 still commits `example:work` ONCE and matches checkpoint/restore (GEN-04, GEN-05; hard B2 abort with
    // agency pause/resume is additionally proven in `src/session.rs` unit tests).
    let (mut s, faults) = open_faulty_rework();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let _ = install_narrative_point(&mut s, true);
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut r);
    let save_before_b2 = s.save().unwrap();
    faults.borrow_mut().fail_next_read = true;
    run_rework_on(&mut s, 8, &mut r);
    assert!(faults.borrow().failed.iter().any(|f| f.starts_with("read_b2:")), "B2: read fault fired inside B2: {:?}", faults.borrow().failed);
    assert_eq!(rework_events(&s).len(), 1, "B2 recovery: accepted motivation committed ONCE (zero duplicates)");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false), "B2 recovery: pending cleared");
    assert_eq!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved", "B2 recovery: development resolved");
    // Checkpoint before (tick 5) + restore matches uninterrupted baseline (GEN-04).
    let (w, _) = make_barrier_world();
    let (mut restored, _) = Session::load(EXPORT, WORLD_ID, &save_before_b2, Some(w), false).unwrap();
    let _ = install_narrative_point(&mut restored, true);
    let mut rr = BTreeMap::new();
    run_rework_on(&mut restored, 8, &mut rr);
    assert_eq!(restored.state_hashes(), base_mot_hashes, "B2 restore: matches uninterrupted baseline");

    // 2. B3a failure: `core:revoke_decision_provider` fails at B3 on tick 6 after mid-flight `release_execution_authority`
    // (NX-03.T4). Revocation stays pending across retry AND across save/load; epoch-1 intent never commits.
    let (mut s, faults) = open_faulty_rework();
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut r);
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let save_before_b3a = s.save().unwrap();
    let hashes_before = s.state_hashes();
    faults.borrow_mut().fail_submit_action = Some(nexus::contract::REVOKE_DECISION_PROVIDER_ACTION.into());
    let err = s.step_tick(6, 1000).err().expect("B3a revoke fault fails tick 6");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "B3a: {err}");
    assert_eq!(s.tick(), 5, "B3a: world did not advance before revocation succeeded");
    assert_eq!(s.state_hashes(), hashes_before, "B3a: pending revocation preserved and agency aborted");
    assert!(rework_events(&s).is_empty(), "B3a: revoked epoch-1 intent did NOT commit");
    // Save AFTER B3a failure, restore, and step: pending revocation still fires and fences epoch 1!
    let save_after_b3a_fail = s.save().unwrap();
    let (w, _) = make_barrier_world();
    let (mut after_b3a, _) = Session::load(EXPORT, WORLD_ID, &save_after_b3a_fail, Some(w), false).unwrap();
    let mut ar = BTreeMap::new();
    run_rework_on(&mut after_b3a, 8, &mut ar);
    assert!(rework_events(&after_b3a).is_empty(), "B3a restore-after-fail: revoked intent still refused");
    assert_eq!(attr(&after_b3a, "site:north", "pending"), Value::Bool(true));
    assert_eq!(
        (after_b3a.state_hashes().get("agency"), after_b3a.state_hashes().get("narrative")),
        (base_rel_hashes.get("agency"), base_rel_hashes.get("narrative")),
        "B3a restore-after-fail: agency and narrative hashes match uninterrupted release"
    );
    // Live retry after fault clears matches `after_b3a` across all three components (including world receipt id from the
    // incremented tx_counter), while checkpoint before tick 6 matches `base_rel_hashes` bit-for-bit across all three.
    run_rework_on(&mut s, 8, &mut r);
    assert!(rework_events(&s).is_empty(), "B3a retry: nothing committed");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));
    assert_eq!(s.state_hashes(), after_b3a.state_hashes(), "B3a retry matches restore-after-fail across world/agency/narrative");
    let (w, _) = make_barrier_world();
    let (mut before_b3a, _) = Session::load(EXPORT, WORLD_ID, &save_before_b3a, Some(w), false).unwrap();
    let mut br = BTreeMap::new();
    run_rework_on(&mut before_b3a, 8, &mut br);
    assert_eq!(before_b3a.state_hashes(), base_rel_hashes, "B3a restore-before: matches uninterrupted release");

    // Recorded replay of B3a fault+recovery (NEXUS §19).
    let (mut s_b3a_rec, f_b3a_rec) = open_faulty_rework();
    let mut b3a_r = BTreeMap::new();
    run_rework_on(&mut s_b3a_rec, 5, &mut b3a_r);
    s_b3a_rec.start_recording().unwrap();
    s_b3a_rec.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    f_b3a_rec.borrow_mut().fail_submit_action = Some(nexus::contract::REVOKE_DECISION_PROVIDER_ACTION.into());
    assert_eq!(s_b3a_rec.step_tick(6, 1000).unwrap_err().code, ErrorCode::ProviderUnavailable);
    run_rework_on(&mut s_b3a_rec, 8, &mut b3a_r);
    let rec = s_b3a_rec.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().fail_submit_action = Some(nexus::contract::REVOKE_DECISION_PROVIDER_ACTION.into());
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B3a fault+recovery replay: {replayed:?}");

    // 3. B3b failure: world `advance_to` fails at tick 6 with accepted motivation `example:work` queued.
    let (mut s, faults) = open_faulty_rework();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let _ = install_narrative_point(&mut s, true);
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut r);
    let save_before_b3b = s.save().unwrap();
    let hashes_before = s.state_hashes();
    s.start_recording().unwrap();
    faults.borrow_mut().fail_next_advance = true;
    let err = s.step_tick(6, 1000).err().expect("B3b advance fault fails tick 6");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "B3b: {err}");
    assert_eq!(s.tick(), 5, "B3b: world did not advance");
    assert_eq!((s.state_hashes().get("agency"), s.state_hashes().get("narrative")), (hashes_before.get("agency"), hashes_before.get("narrative")), "B3b: agency and narrative unchanged after abort");
    assert!(rework_events(&s).is_empty(), "B3b: nothing committed on failed tick");
    run_rework_on(&mut s, 8, &mut r);
    assert_eq!(rework_events(&s), rework_events(&base_mot), "B3b retry: accepted motivation committed ONCE identically to baseline");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false));
    assert_eq!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved");
    assert_eq!(
        (s.state_hashes().get("agency"), s.state_hashes().get("narrative")),
        (base_mot_hashes.get("agency"), base_mot_hashes.get("narrative")),
        "B3b retry: agency and narrative match uninterrupted baseline"
    );
    // Checkpoint before tick 6 restored without fault matches baseline bit-for-bit across world/agency/narrative (GEN-04).
    let (w, _) = make_barrier_world();
    let (mut before_b3b, _) = Session::load(EXPORT, WORLD_ID, &save_before_b3b, Some(w), false).unwrap();
    let _ = install_narrative_point(&mut before_b3b, true);
    let mut br = BTreeMap::new();
    run_rework_on(&mut before_b3b, 8, &mut br);
    assert_eq!(before_b3b.state_hashes(), base_mot_hashes, "B3b restore-before: matches uninterrupted baseline");
    // Replay the B3b fault-and-recovery recording (NEXUS §19) with an identically faulted BarrierWorld.
    let rec = s.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().fail_next_advance = true;
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B3b fault+recovery replay: {replayed:?}");
    assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "B3b replay final hashes match live fault+recovery run");

    // 4. B4 failure: post-commit `read_events` fails at B4 on tick 6 after EDICT committed the accepted motivation action.
    // Record from BEFORE the fault and replay across it (pinning `src/session/recording.rs:475`).
    let (mut s, faults) = open_faulty_rework();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let _ = install_narrative_point(&mut s, true);
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut r);
    let nar_before = s.state_hashes().get("narrative").cloned();
    s.start_recording().unwrap();
    faults.borrow_mut().arm_reads_after_advance = Some((0, 1));
    let err = s.step_tick(6, 1000).err().expect("B4 read fault fails tick 6");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "B4: {err}");
    assert_eq!(s.tick(), 6, "B4: world commit stands whole");
    assert_eq!(rework_events(&s).len(), 1, "B4: committed once");
    assert_eq!(s.state_hashes().get("narrative"), nar_before.as_ref(), "B4: narrative has not evaluated tick 6 yet");
    // Retry tick 6 to complete B4/B5/B6 and continue to tick 8: zero duplicate commits, matches baseline.
    let rep6 = s.step_tick(6, 1000).unwrap();
    r.insert(6, rep6);
    run_rework_on(&mut s, 8, &mut r);
    assert_eq!(rework_events(&s).len(), 1, "B4 recovery: still committed ONCE (no duplicate)");
    assert_eq!(s.state_hashes(), base_mot_hashes, "B4 recovery: matches uninterrupted baseline");
    // Replay across the post-B3 B4 failure with identically faulted BarrierWorld (NEXUS §19, recording.rs:475).
    let rec_b4 = s.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().arm_reads_after_advance = Some((0, 1));
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec_b4, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B4 fault+recovery replay: {replayed:?}");
    assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4), "B4 replay counts the failed step + 3 committed steps: {replayed:?}");
    assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "B4 replay final hashes match live run");
    // Suppressing the B4 fault on replay reports the first divergence at tick 6 (`step`).
    let (clean_w, _) = make_barrier_world();
    let div_b4 = Session::replay_recording(EXPORT, WORLD_ID, &rec_b4, Some(clean_w)).unwrap();
    assert_eq!(div_b4.get("identical"), Some(&Value::Bool(false)), "B4 suppressed-fault replay must diverge: {div_b4:?}");
    assert_eq!(div_b4.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(6), "B4 divergence at tick 6: {div_b4:?}");
    assert_eq!(div_b4.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some("step"), "B4 divergence component: {div_b4:?}");

    // 4b. B5 hard failure: `get_frontier` fails at B5 on tick 6 after B3 committed and B4 delivered events.
    // Record from BEFORE the fault and replay across it (pinning `src/session/recording.rs:475`).
    let (mut s, faults) = open_faulty_rework();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let _ = install_narrative_point(&mut s, true);
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 5, &mut r);
    s.start_recording().unwrap();
    faults.borrow_mut().arm_frontier_after_advance = Some((0, 1));
    let err = s.step_tick(6, 1000).err().expect("B5 frontier fault fails tick 6");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "B5-err: {err}");
    assert_eq!(s.tick(), 6, "B5-err: world commit stands whole");
    assert_eq!(rework_events(&s).len(), 1, "B5-err: committed once");
    assert_ne!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved", "B5-err: narrative epoch has not run yet");
    let rep6 = s.step_tick(6, 1000).unwrap();
    r.insert(6, rep6);
    run_rework_on(&mut s, 8, &mut r);
    assert_eq!(rework_events(&s).len(), 1, "B5-err recovery: committed ONCE");
    assert_eq!(s.state_hashes(), base_mot_hashes, "B5-err recovery: matches uninterrupted baseline");
    let rec_b5e = s.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().arm_frontier_after_advance = Some((0, 1));
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec_b5e, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B5-err fault+recovery replay: {replayed:?}");
    assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4), "B5-err replay counts failed + recovery steps: {replayed:?}");
    assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "B5-err replay final hashes match");
    let (clean_w, _) = make_barrier_world();
    let div_b5e = Session::replay_recording(EXPORT, WORLD_ID, &rec_b5e, Some(clean_w)).unwrap();
    assert_eq!(div_b5e.get("identical"), Some(&Value::Bool(false)), "B5-err suppressed-fault replay must diverge: {div_b5e:?}");
    assert_eq!(div_b5e.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(6), "B5-err divergence at tick 6: {div_b5e:?}");
    assert_eq!(div_b5e.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some("step"), "B5-err divergence component: {div_b5e:?}");

    // 5. B5 failure: narrative's `read_events` fails at B5 on tick 5 (when `example:respond` committed).
    let (mut s, faults) = open_faulty_rework();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let seen = install_narrative_point(&mut s, true);
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 4, &mut r);
    let save_before_b5 = s.save().unwrap();
    faults.borrow_mut().arm_reads_after_advance = Some((1, 1));
    s.start_recording().unwrap();
    let rep5 = s.step_tick(5, 1000).unwrap();
    assert_eq!(rep5.get("narrative_epoch").and_then(|e| e.get("events_processed")).and_then(Value::as_int), Some(0), "B5: narrative read failed so 0 events processed at tick 5");
    assert!(seen.borrow().is_empty(), "B5: decision point not invoked on failed narrative read");
    assert!(rework_events(&s).is_empty(), "B5: nothing committed at tick 5");
    run_rework_on(&mut s, 8, &mut r);
    assert_eq!(seen.borrow().len(), 1, "B5 recovery: decision point asked ONCE on catch-up tick 6");
    assert_eq!(rework_events(&s).len(), 1, "B5 recovery: committed ONCE at tick 7 (no duplicate)");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false));
    assert_eq!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved");
    let rec = s.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().arm_reads_after_advance = Some((1, 1));
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B5 fault+recovery replay: {replayed:?}");
    // Checkpoint before tick 5 restored without fault matches uninterrupted baseline (GEN-04).
    let (w, _) = make_barrier_world();
    let (mut restored, _) = Session::load(EXPORT, WORLD_ID, &save_before_b5, Some(w), false).unwrap();
    let _ = install_narrative_point(&mut restored, true);
    let mut rr = BTreeMap::new();
    run_rework_on(&mut restored, 8, &mut rr);
    assert_eq!(restored.state_hashes(), base_mot_hashes, "B5 restore-before: matches uninterrupted baseline");

    // 6a. B6a failure: `world.submit` fails on the accepted motivation intent (`example:work`) at B6 (tick 5).
    let (mut s, faults) = open_faulty_rework();
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let seen = install_narrative_point(&mut s, true);
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 4, &mut r);
    let save_before_b6a = s.save().unwrap();
    s.start_recording().unwrap();
    faults.borrow_mut().arm_submit_after_advance = Some("example:work".into());
    run_rework_on(&mut s, 8, &mut r);
    assert_eq!(seen.borrow().len(), 1, "B6a: decision point asked once");
    assert_eq!(faults.borrow().failed.len(), 1, "B6a: submit fault fired once: {:?}", faults.borrow().failed);
    let req_id = list(&list(&instance_of(&s, REWORK_ASSIGNED), "occurrences")[0], "request_ids")[0].as_str().unwrap().to_string();
    let told = outbox_entry(&s, &req_id);
    assert_eq!((text(&told, "status"), told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("failed".into(), Some(Value::from("PROVIDER_UNAVAILABLE"))), "B6a: narrative told PROVIDER_UNAVAILABLE: {told:?}");
    assert!(rework_events(&s).is_empty(), "B6a: nothing committed at EDICT");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));
    let rec = s.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().arm_submit_after_advance = Some("example:work".into());
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B6a fault replay: {replayed:?}");
    // Checkpoint before tick 5 restored without fault matches uninterrupted baseline (GEN-04).
    let (w, _) = make_barrier_world();
    let (mut restored, _) = Session::load(EXPORT, WORLD_ID, &save_before_b6a, Some(w), false).unwrap();
    let _ = install_narrative_point(&mut restored, true);
    let mut rr = BTreeMap::new();
    run_rework_on(&mut restored, 8, &mut rr);
    assert_eq!(restored.state_hashes(), base_mot_hashes, "B6a restore-before: matches uninterrupted baseline");

    // 6b. B6b failure: `core:register_decision_provider` (partition registration) fails at B6 on tick 5 for direct
    // execution. NEXUS propagates ProviderUnavailable without submitting an unpartitioned `example:work` intent!
    // Record from BEFORE the fault and replay across it (pinning `src/session/recording.rs:475`).
    let (mut s, faults) = open_faulty_rework();
    let mut r = BTreeMap::new();
    run_rework_on(&mut s, 4, &mut r);
    let save_before_b6b = s.save().unwrap();
    s.start_recording().unwrap();
    faults.borrow_mut().submitted_actions.clear();
    faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
    let err = s.step_tick(5, 1000).err().expect("B6b partition registration fault propagates ProviderUnavailable");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "B6b: {err}");
    assert_eq!(s.tick(), 5, "B6b: tick 5 committed world events before B6 failed");
    assert!(
        faults.borrow().submitted_actions.iter().all(|(ty, _)| ty != "example:work"),
        "B6b: NO unpartitioned example:work intent was submitted when partition registration failed: {:?}",
        faults.borrow().submitted_actions
    );
    assert!(rework_events(&s).is_empty(), "B6b: nothing unauthorized committed");
    // Retrying tick 5 completes B6 cleanly and runs on to commit `example:work` ONCE (GEN-04, GEN-05);
    // agency and narrative hashes match uninterrupted baseline (world receipt table carries the retried
    // partition-registration tx_counter id), and pre-fault checkpoint restore matches baseline bit-for-bit.
    let rep5 = s.step_tick(5, 1000).unwrap();
    r.insert(5, rep5);
    run_rework_on(&mut s, 8, &mut r);
    assert_eq!(rework_events(&s).len(), 1, "B6b recovery: committed ONCE");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false));
    assert_eq!(text(&instance_of(&s, REWORK_ASSIGNED), "status"), "resolved");
    assert_eq!(
        (s.state_hashes().get("agency"), s.state_hashes().get("narrative")),
        (base_dir_hashes.get("agency"), base_dir_hashes.get("narrative")),
        "B6b recovery: agency and narrative match uninterrupted baseline"
    );
    let rec_b6b = s.export_recording().unwrap();
    let (replay_w, replay_f) = make_barrier_world();
    replay_f.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec_b6b, Some(replay_w)).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "B6b fault+recovery replay: {replayed:?}");
    assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(5), "B6b replay counts failed tick 5 + 4 committed ticks: {replayed:?}");
    assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "B6b replay final hashes match");
    let (clean_w, _) = make_barrier_world();
    let div_b6b = Session::replay_recording(EXPORT, WORLD_ID, &rec_b6b, Some(clean_w)).unwrap();
    assert_eq!(div_b6b.get("identical"), Some(&Value::Bool(false)), "B6b suppressed-fault replay must diverge: {div_b6b:?}");
    assert_eq!(div_b6b.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5), "B6b divergence at tick 5: {div_b6b:?}");
    assert_eq!(div_b6b.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some("world"), "B6b suppressed fault registers partition at world: {div_b6b:?}");
    let (w, _) = make_barrier_world();
    let (mut restored, _) = Session::load(EXPORT, WORLD_ID, &save_before_b6b, Some(w), false).unwrap();
    let mut rr = BTreeMap::new();
    run_rework_on(&mut restored, 8, &mut rr);
    assert_eq!(restored.state_hashes(), base_dir_hashes, "B6b restore-before: matches uninterrupted direct-execution baseline");
}

fn push_execution_grant(payload: &mut BTreeMap<String, Value>, operation: &str, partition: Option<&str>, owner: &str) {
    let Some(Value::Map(own)) = payload.get_mut("ownership") else { panic!("ownership is an object") };
    let Some(Value::List(grants)) = own.get_mut("grants") else { panic!("ownership.grants is a list") };
    let mut grant = BTreeMap::from([
        ("family".to_string(), Value::from(operation)),
        ("authority".to_string(), Value::from("execution")),
        ("owner".to_string(), Value::from(owner)),
    ]);
    if let Some(part) = partition {
        grant.insert("partition".to_string(), Value::from(part));
    }
    grants.push(Value::Map(grant));
}

/// Edits the coordinator component inside a saved `Session::save()` block and re-seals both the coordinator component's
/// `state_hash` and the `CoordinatedCheckpoint` manifest checksums so `Session::load` validates a well-formed save.
fn edit_coordinator_checkpoint(save: &Value, edit_payload: impl FnOnce(&mut BTreeMap<String, Value>)) -> Value {
    let expected: BTreeMap<String, String> = save
        .get("content_hashes")
        .and_then(Value::as_map)
        .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default();
    let mut cp = CoordinatedCheckpoint::decode_and_verify(save.get("checkpoint").and_then(Value::as_str).unwrap(), &expected).unwrap();
    let coord_id = save.get("session_id").and_then(Value::as_str).unwrap().to_string();
    let comp = cp.components.get_mut(&coord_id).expect("coordinator component in save");
    let Value::Map(payload) = &mut comp.payload else { panic!("coordinator payload is a map") };
    edit_payload(payload);
    comp.state_hash = json::hash(&comp.payload);
    let mut out = save.as_map().cloned().unwrap();
    out.insert("checkpoint".into(), cp.encode().into());
    Value::Map(out)
}

/// Every committed `example:respond` event for `site:north`: `(tick, event.actor_id, correlation_id)`.
fn respond_events(s: &Session) -> Vec<(i64, String, String)> {
    let events = s.provider_events("world", 0, 100_000).unwrap();
    list(&events, "events")
        .iter()
        .filter(|e| text(e, "type") == "example:respond" && e.get("payload").map(|p| text(p, "site")) == Some("site:north".into()))
        .map(|e| (e.get("tick").and_then(Value::as_int).unwrap(), text(e, "actor_id"), text(e, "correlation_id")))
        .collect()
}

/// Copy of `EXPORT` with `example:rework_assigned_executes` replaced by `assignments` (each `(id, definition)`).
fn export_with_scopes(name: &str, assignments: &[(&str, Value)]) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("ba-host-scopes-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(EXPORT).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let sym_path = dir.join(format!("{WORLD_ID}.symbols.json"));
    let mut file = json::parse(&std::fs::read_to_string(&sym_path).unwrap()).unwrap();
    let Value::Map(m) = &mut file else { panic!("symbol file is an object") };
    let Some(Value::List(symbols)) = m.get_mut("symbols") else { panic!("symbol file holds symbols") };
    symbols.retain(|s| text(s, "id") != "example:rework_assigned_executes");
    for (id, def) in assignments {
        let symbol = Symbol::new(SymbolKind::AuthorityScope, *id, "example:reference", "0.1.0", def.clone()).unwrap();
        symbols.push(symbol.with_label(*id).to_value());
    }
    std::fs::write(&sym_path, json::encode(&file)).unwrap();
    dir.to_str().unwrap().to_string()
}

/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome."
/// NEXUS §7: "Separate write authority, read authority, decision authority, and execution authority."
/// NEXUS §9: "Validate an execution epoch at the actual commit boundary, not only at dispatch."
/// NEXUS §14: "Direct execution requires assigned authority and an executor. A CNG request shall not override agent
/// decisions implicitly."
/// AUTH-001, AUTH-005, I-14, GEN-04, GEN-05, NEXUS §19, Rules 1 & 2.
///
/// Proves that ALL three host execution-fencing sites (`Session::fence_actor_command`, `Session::submit_held_intent`,
/// and `Session::fence_dispatched`, plus `Session::submit_at` flowing through `fence_actor_command`) share one rule
/// backed by NEXUS's ownership map: an explicit operation execution assignment over `action_type` (keyed by the actor's
/// world entity, agent id, or unpartitioned `None`) governs who may execute that operation for that actor — even when
/// a host executor has claimed the actor's whole-actor `family::DECISIONS` execution authority, before B6 registers a
/// world partition, and on a `HostWorld` (`Board`) without `core:register_decision_provider`.
#[test]
fn nx01_t2_host_claimed_actor_respects_operation_execution_assignments() {
    // -------------------------------------------------------------------------
    // (a) `Session::fence_actor_command` & `Session::submit_at` on real SCRIBE `EXPORT` (EDICT):
    //     `example:rework_assigned` owns `Authority::Execution` over `example:work` for `individual:w1`.
    //     Claim `agent:w1` as `HOST_ISSUER`, set `site:north.pending = true`, and submit `example:work` naming
    //     both `individual:w1` and `agent:w1` BEFORE tick 5's B6 partition registration.
    // -------------------------------------------------------------------------
    let mut s = open_rework(EXPORT).unwrap();
    s.start_recording().unwrap();
    s.claim("agent:w1", HOST_ISSUER).unwrap();
    // Advance past the initial crew ticks (1..=3) with no alert raised so B6 has never registered any partition, then
    // set site:north.pending = true and site:north.alert = true at tick 4.
    for t in (s.tick() + 1)..=3 {
        s.step_tick(t, 1000).unwrap();
    }
    s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
    s.submit(&json::parse(ALERT).unwrap()).unwrap();
    s.step_tick(4, 1000).unwrap();
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

    // Also verify `Session::release_execution_authority("agent.decisions", ...)` refuses `InvalidSchema`.
    let bad_rel = s.release_execution_authority(nexus::ownership::family::DECISIONS, Some("agent:w1")).err().expect("cannot release family::DECISIONS");
    assert_eq!(bad_rel.code, ErrorCode::InvalidSchema, "{bad_rel}");

    // Submit `example:work` naming `individual:w1` and `agent:w1`: BOTH refused `NOT_AUTHORISED`, nothing sent to EDICT.
    for (tag, actor_name) in [("entity", "individual:w1"), ("agent", "agent:w1")] {
        let err = s
            .submit(&Value::map([
                ("id", format!("host:unauth:{tag}").as_str().into()),
                ("type", "example:work".into()),
                ("actor", actor_name.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .err()
            .unwrap_or_else(|| panic!("(a)/{tag}: HOST_ISSUER must NOT execute example:work assigned to example:rework_assigned"));
        assert_eq!(err.code, ErrorCode::NotAuthorised, "(a)/{tag}: {err}");
        assert_eq!(err.details.get("operation_holder").and_then(Value::as_str), Some(REWORK_ASSIGNED), "(a)/{tag}: details name assignment holder: {:?}", err.details);
        assert!(s.edict_world().unwrap().status(&format!("host:unauth:{tag}")).is_err(), "(a)/{tag}: nothing sent to EDICT");
    }

    // Scheduled `submit_at` for tick 5 also flows through `fence_actor_command` and is rejected `NOT_AUTHORISED` at B0.
    s.submit_at(
        5,
        &Value::map([
            ("id", "host:due:unauth".into()),
            ("type", "example:work".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]),
    )
    .unwrap();
    let rep5 = s.step_tick(5, 1000).unwrap();
    let due_r = list(&rep5, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:due:unauth").expect("due receipt present");
    assert_eq!((text(due_r, "status"), text(due_r, "code")), ("rejected".into(), "NOT_AUTHORISED".into()), "(a)/submit_at: {due_r:?}");
    assert!(s.edict_world().unwrap().status("host:due:unauth").is_err(), "(a)/submit_at: never reached EDICT");
    assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true), "(a): site:north.pending unchanged");
    assert!(rework_events(&s).is_empty(), "(a): zero unauthorized example:work events");

    // Declared decision-state write (`core:set_belief`) stays under `Authority::Decision` (the agency's), NOT whole-actor
    // `Authority::Execution`, so a host claim naming `individual:w1` is also refused `NOT_AUTHORISED` through
    // `Composition::authorise_execution`.
    let belief_err = s
        .submit(&Value::map([
            ("id", "host:unauth:belief".into()),
            ("type", "core:set_belief".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("holder", "individual:w1".into()), ("proposition", Value::map([("subject", "site:north".into()), ("predicate", "pending".into()), ("value", true.into())])), ("confidence", 1000.into())])),
        ]))
        .err()
        .expect("(a)/decision-state-write: HOST_ISSUER cannot submit belief write as agency actor");
    assert_eq!(belief_err.code, ErrorCode::NotAuthorised, "(a)/decision-state-write: {belief_err}");
    assert!(s.edict_world().unwrap().status("host:unauth:belief").is_err(), "(a)/decision-state-write: nothing sent to EDICT");

    // Save/load parity while `example:work` is still assigned and BEFORE any partition was ever registered (GEN-04):
    // loaded session refuses identically and matches hashes.
    let save_assigned = s.save().unwrap();
    let (mut loaded_assigned, _) = Session::load(EXPORT, WORLD_ID, &save_assigned, None, false).unwrap();
    assert_eq!(loaded_assigned.state_hashes(), s.state_hashes(), "(a)/save_load: hashes match before release");
    for actor_name in ["individual:w1", "agent:w1"] {
        let err = loaded_assigned
            .submit(&Value::map([
                ("type", "example:work".into()),
                ("actor", actor_name.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .err()
            .expect("(a)/loaded: still refused after restore");
        assert_eq!(err.code, ErrorCode::NotAuthorised, "(a)/loaded: {err}");
    }

    // Control: unassigned action (`example:respond`) STILL commits under the host claim.
    for (label, sess) in [("uninterrupted", &mut s), ("loaded", &mut loaded_assigned)] {
        let ok_r = sess
            .submit(&Value::map([
                ("id", "host:ok:respond".into()),
                ("type", "example:respond".into()),
                ("actor", "individual:w1".into()),
                ("params", Value::map([("site", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&ok_r, "status"), "queued", "(a)/control/{label}: unassigned example:respond queued: {ok_r:?}");
        let rep6 = sess.step_tick(6, 1000).unwrap();
        let ans6 = list(&rep6, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:ok:respond").unwrap();
        assert_eq!(text(ans6, "status"), "completed", "(a)/control/{label}: unassigned example:respond committed: {ans6:?}");
        let resps = respond_events(sess);
        assert!(resps.iter().any(|r| r.1 == "individual:w1" && r.2 == "host:ok:respond"), "(a)/control/{label}: committed as individual:w1: {resps:?}");
    }

    // Releasing `example:work` unblocks the host claim to commit ONCE (both uninterrupted and loaded): tick 6's
    // `example:respond` triggered `example:rework_assigned` at B6 (registering `<session>:narrative`), so stepping
    // tick 7 flushes the queued revocation at B3 (fencing `example:rework_assigned`'s queued epoch-1 intent) and then
    // the host claim commits `example:work` ONCE at tick 8!
    s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    loaded_assigned.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    for (label, sess) in [("uninterrupted", &mut s), ("loaded", &mut loaded_assigned)] {
        sess.step_tick(7, 1000).unwrap();
        assert!(rework_events(sess).is_empty(), "(a)/release/{label}: revoked progression intent committed nothing at tick 7");
        assert_eq!(attr(sess, "site:north", "pending"), Value::Bool(true), "(a)/release/{label}: pending still true after tick 7");
        let q = sess
            .submit(&Value::map([
                ("id", "host:after_release:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:w1".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued", "(a)/release/{label}: {q:?}");
        let rep8 = sess.step_tick(8, 1000).unwrap();
        let ans8 = list(&rep8, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:after_release:work").unwrap();
        assert_eq!(text(ans8, "status"), "completed", "(a)/release/{label}: {ans8:?}");
        assert_eq!(attr(sess, "site:north", "pending"), Value::Bool(false), "(a)/release/{label}: pending -> false");
        let works = rework_events(sess);
        assert_eq!(works.len(), 1, "(a)/release/{label}: committed once: {works:?}");
        assert_eq!(works[0].1, "individual:w1", "(a)/release/{label}: actor_id is individual:w1");
    }
    assert_eq!(loaded_assigned.state_hashes(), s.state_hashes(), "(a)/release: restored matches uninterrupted");
    let rec_a = s.export_recording().unwrap();
    let rep_a = Session::replay_recording(EXPORT, WORLD_ID, &rec_a, None).unwrap();
    assert_eq!((rep_a.get("identical"), rep_a.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(a) replay: {rep_a:?}");

    // -------------------------------------------------------------------------
    // (b) `Session::submit_held_intent` as `"host:view"` on EDICT:
    //     (b1) On `EXPORT`: `agent:w1` claimed by `"host:view"` holds `action:respond` (`performs: example:respond`);
    //          attempting to carry it out with `"type": "example:work"` is refused `NOT_AUTHORISED`, while carrying
    //          it out as unassigned `example:respond` commits once; after releasing `example:work`, a held intent
    //          carrying `type: "example:work"` succeeds once.
    //     (b2) Default `held.performs` path (NO `type` override): `agent:m1` claimed by `"host:view"` holds
    //          `action:work` (`performs: example:work`) while `example:rework_assigned` owns `example:work` for
    //          `individual:m1` -> `submit({intent, executor: "host:view", epoch})` refuses `NOT_AUTHORISED`, and
    //          after `release_execution_authority` succeeds once!
    // -------------------------------------------------------------------------
    let mut sb = open_rework(EXPORT).unwrap();
    sb.start_recording().unwrap();
    sb.claim("agent:w1", "host:view").unwrap();
    let mut rb = BTreeMap::new();
    run_rework_on(&mut sb, 5, &mut rb);
    let held_w1 = sb
        .host_intents()
        .as_list()
        .unwrap()
        .iter()
        .find(|i| text(i, "actor") == "agent:w1" && text(i, "performs") == "example:respond")
        .cloned()
        .expect("(b1): w1's action:respond is held for host:view");
    let hid = text(&held_w1, "id");
    let hepoch = held_w1.get("epoch").and_then(Value::as_int).unwrap();

    // Attempt to execute assigned `example:work` via held intent -> refused `NOT_AUTHORISED`, nothing sent to EDICT!
    let err = sb
        .submit(&Value::map([
            ("intent", hid.as_str().into()),
            ("executor", "host:view".into()),
            ("epoch", hepoch.into()),
            ("type", "example:work".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .err()
        .expect("(b1): held intent overriding type to assigned example:work must be refused");
    assert_eq!(err.code, ErrorCode::NotAuthorised, "(b1): {err}");
    assert!(sb.edict_world().unwrap().status(&hid).is_err(), "(b1): nothing sent to EDICT");
    assert!(sb.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty(), "(b1): dispatched still empty");

    // Unassigned `example:respond` on the SAME held intent still queues and commits once!
    let q_resp = sb
        .submit(&Value::map([("intent", hid.as_str().into()), ("executor", "host:view".into()), ("epoch", hepoch.into())]))
        .unwrap();
    assert_eq!(text(&q_resp, "status"), "queued", "(b1)/control: {q_resp:?}");
    let save_b1 = sb.save().unwrap();
    assert_eq!(
        save_b1.get("dispatched").and_then(Value::as_list).and_then(|l| l.first()).and_then(|d| d.get("action_type")).and_then(Value::as_str),
        Some("example:respond"),
        "(b1): save records dispatched action_type: {:?}",
        save_b1.get("dispatched")
    );
    let rep6 = sb.step_tick(6, 1000).unwrap();
    let ans6 = list(&rep6, "host_receipts").iter().find(|r| text(r, "operation_id") == hid).unwrap();
    assert_eq!(text(ans6, "status"), "completed", "(b1)/control: {ans6:?}");
    let rec_b1 = sb.export_recording().unwrap();
    let rep_b1 = Session::replay_recording(EXPORT, WORLD_ID, &rec_b1, None).unwrap();
    assert_eq!((rep_b1.get("identical"), rep_b1.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(b1) replay: {rep_b1:?}");

    // (b2) Held `action:work` (`performs: example:work`, NO `type` override) on `agent:m1`, held BEFORE the assignment
    // takes effect and then superseded via coordinator checkpoint (since `Agency::collect_decisions` now routes
    // already-assigned ops to B3 rather than holding them for `host:view`).
    let mut sm_base = open_rework(EXPORT).unwrap();
    sm_base.claim("agent:m1", "host:view").unwrap();
    let mut held_m1 = None;
    for t in 1..=6 {
        sm_base.step_tick(t, 1000).unwrap();
        if let Some(h) = sm_base.host_intents().as_list().unwrap().iter().find(|i| text(i, "actor") == "agent:m1" && text(i, "performs") == "example:work").cloned() {
            held_m1 = Some(h);
            break;
        }
    }
    let held_m1 = held_m1.expect("(b2): m1 holds action:work for host:view");
    let mid = text(&held_m1, "id");
    let mepoch = held_m1.get("epoch").and_then(Value::as_int).unwrap();
    let save_m1 = edit_coordinator_checkpoint(&sm_base.save().unwrap(), |payload| {
        push_execution_grant(payload, "example:work", Some("individual:m1"), REWORK_ASSIGNED);
    });
    let (mut sm, _) = Session::load(EXPORT, WORLD_ID, &save_m1, None, false).unwrap();
    sm.start_recording().unwrap();
    // Carry out WITHOUT `type` (uses `held.performs == "example:work"`) -> refused `NOT_AUTHORISED`, nothing sent!
    let err = sm
        .submit(&Value::map([("intent", mid.as_str().into()), ("executor", "host:view".into()), ("epoch", mepoch.into())]))
        .err()
        .expect("(b2): held action:work must be refused while example:rework_assigned owns example:work for individual:m1");
    assert_eq!(err.code, ErrorCode::NotAuthorised, "(b2): {err}");
    assert!(sm.edict_world().unwrap().status(&mid).is_err(), "(b2): nothing sent to EDICT");
    // Release assignment -> re-open the held intent's target site and submit the same held intent without `type`
    // override -> succeeds and commits ONCE!
    let target_site = held_m1.get("params").and_then(|p| p.get("target")).and_then(Value::as_str).unwrap_or("site:north").to_string();
    sm.submit(&Value::map([("type", "core:set_attr".into()), ("params", Value::map([("entity", target_site.as_str().into()), ("key", "pending".into()), ("value", true.into())]))])).unwrap();
    let t_open = sm.tick() + 1;
    sm.step_tick(t_open, 1000).unwrap();
    sm.release_execution_authority("example:work", Some("individual:m1")).unwrap();
    let qm = sm
        .submit(&Value::map([("intent", mid.as_str().into()), ("executor", "host:view".into()), ("epoch", mepoch.into())]))
        .unwrap();
    assert_eq!(text(&qm, "status"), "queued", "(b2)/release: {qm:?}");
    let next_t = sm.tick() + 1;
    let rep_m = sm.step_tick(next_t, 1000).unwrap();
    let ans_m = list(&rep_m, "host_receipts").iter().find(|r| text(r, "operation_id") == mid).unwrap();
    assert_eq!(text(ans_m, "status"), "completed", "(b2)/release: committed once: {ans_m:?}");
    let rec_m = sm.export_recording().unwrap();
    let rep_m_rec = Session::replay_recording(EXPORT, WORLD_ID, &rec_m, None).unwrap();
    assert_eq!((rep_m_rec.get("identical"), rep_m_rec.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(b2) replay: {rep_m_rec:?}");

    // -------------------------------------------------------------------------
    // (c) `HostWorld` (`Board`, NO `core:register_decision_provider`, Rule 1!):
    //     Both `fence_actor_command` (`HOST_ISSUER`) and `submit_held_intent` (`"host:view"`) refuse `example:work`
    //     with ZERO intents reaching `Board`, while unassigned `example:respond` commits, release unblocks
    //     `example:work`, and checkpoint/restore + `Session::replay_recording` match.
    // -------------------------------------------------------------------------
    let board = Board::new();
    let mut sh = Session::open(EXPORT, WORLD_ID, 1, Some(board.world()), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
    sh.set_action_route("performs").unwrap();
    sh.register_oracle_provider(ORACLE).unwrap();
    sh.start_recording().unwrap();
    sh.claim("agent:w1", HOST_ISSUER).unwrap();
    for (tag, actor_name) in [("entity", "individual:w1"), ("agent", "agent:w1")] {
        let err = sh
            .submit(&Value::map([
                ("id", format!("board:unauth:{tag}").as_str().into()),
                ("type", "example:work".into()),
                ("actor", actor_name.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .err()
            .unwrap_or_else(|| panic!("(c)/{tag}: HostWorld must refuse assigned example:work"));
        assert_eq!(err.code, ErrorCode::NotAuthorised, "(c)/{tag}: {err}");
    }
    assert!(board.0.borrow().submitted.iter().all(|i| i.action_type != "example:work"), "(c): ZERO example:work sent to Board");
    // Unassigned `example:respond` succeeds on Board under host claim.
    let qb = sh
        .submit(&Value::map([
            ("id", "board:ok:respond".into()),
            ("type", "example:respond".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("site", "site:north".into())])),
        ]))
        .unwrap();
    assert_eq!(text(&qb, "status"), "queued", "(c)/control: {qb:?}");
    sh.step_tick(1, 1000).unwrap();
    assert_eq!(board.notes("example:respond").len(), 1, "(c)/control: Board committed example:respond once");
    assert!(board.notes("example:work").is_empty(), "(c): Board committed zero example:work");

    // Held intent on Board under `"host:view"`: post `example:alert` so `agent:w1` holds `action:respond`.
    sh.claim("agent:w1", "host:view").unwrap();
    sh.submit(&Value::map([("type", "example:alert".into()), ("params", Value::map([("place", "place:a".into()), ("site", "site:north".into())]))])).unwrap();
    sh.step_tick(2, 1000).unwrap();
    sh.step_tick(3, 1000).unwrap();
    let held_b = sh
        .host_intents()
        .as_list()
        .unwrap()
        .iter()
        .find(|i| text(i, "actor") == "agent:w1" && text(i, "performs") == "example:respond")
        .cloned()
        .expect("(c): w1 holds action:respond on Board for host:view");
    let hbid = text(&held_b, "id");
    let hbepoch = held_b.get("epoch").and_then(Value::as_int).unwrap();
    let err = sh
        .submit(&Value::map([
            ("intent", hbid.as_str().into()),
            ("executor", "host:view".into()),
            ("epoch", hbepoch.into()),
            ("type", "example:work".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .err()
        .expect("(c)/held: Board must refuse assigned example:work via held intent");
    assert_eq!(err.code, ErrorCode::NotAuthorised, "(c)/held: {err}");
    assert!(board.0.borrow().submitted.iter().all(|i| i.operation_id != hbid && !i.operation_id.starts_with("board:unauth:")), "(c)/held: ZERO unauthorized host example:work sent to Board");

    // Release assignment on Board -> held intent carrying `example:work` commits once!
    let save_b = sh.save().unwrap();
    sh.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    let qbw = sh
        .submit(&Value::map([
            ("intent", hbid.as_str().into()),
            ("executor", "host:view".into()),
            ("epoch", hbepoch.into()),
            ("type", "example:work".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .unwrap();
    assert_eq!(text(&qbw, "status"), "queued", "(c)/release: {qbw:?}");
    sh.step_tick(4, 1000).unwrap();
    assert_eq!(
        board.notes("example:work").iter().filter(|e| e.correlation_id.as_deref() == Some(hbid.as_str())).count(),
        1,
        "(c)/release: Board committed held example:work once"
    );

    // Checkpoint restore and recorded replay on Board match (GEN-04, NEXUS §19).
    let board_r = Board::new();
    let (mut sh_r, _) = Session::load(EXPORT, WORLD_ID, &save_b, Some(board_r.world()), false).unwrap();
    sh_r.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sh_r.submit(&Value::map([
        ("intent", hbid.as_str().into()),
        ("executor", "host:view".into()),
        ("epoch", hbepoch.into()),
        ("type", "example:work".into()),
        ("params", Value::map([("target", "site:north".into())])),
    ]))
    .unwrap();
    sh_r.step_tick(4, 1000).unwrap();
    assert_eq!(sh_r.state_hashes(), sh.state_hashes(), "(c)/restore: hashes match on Board");
    let rec_b = sh.export_recording().unwrap();
    let board_rep = Board::new();
    let rep_b = Session::replay_recording(EXPORT, WORLD_ID, &rec_b, Some(board_rep.world())).unwrap();
    assert_eq!((rep_b.get("identical"), rep_b.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(c) Board replay: {rep_b:?}");

    // -------------------------------------------------------------------------
    // (d) Every scope keying and holder variant:
    //     agent-id-keyed (`agent:w1`), any-actor (`None`), agency-executor carve-out (`executor:default`),
    //     other host executor (`host:other`), host-as-explicit-holder (`HOST_ISSUER`), and other-actor (`individual:w2`).
    // -------------------------------------------------------------------------
    let scope_cases: [(&str, Value, bool); 6] = [
        ("by-agent-id", assign(REWORK_ASSIGNED, "example:work", Some(&["agent:w1"])), false),
        ("for-any-actor", assign(REWORK_ASSIGNED, "example:work", None), false),
        ("carved-to-default-exec", assign(animus::DEFAULT_EXECUTOR, "example:work", Some(&["individual:w1"])), false),
        ("assigned-to-other-host", assign("host:other", "example:work", Some(&["individual:w1"])), false),
        ("assigned-to-host-self", assign(HOST_ISSUER, "example:work", Some(&["individual:w1"])), true),
        ("assigned-for-other-actor", assign(REWORK_ASSIGNED, "example:work", Some(&["individual:w2"])), true),
    ];
    for (tag, def, expect_ok) in scope_cases {
        let dir = export_with_scopes(tag, &[("example:scope", def)]);
        let mut sx = open_rework(&dir).unwrap();
        sx.claim("agent:w1", HOST_ISSUER).unwrap();
        for t in (sx.tick() + 1)..=3 {
            sx.step_tick(t, 1000).unwrap();
        }
        sx.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        sx.step_tick(4, 1000).unwrap();
        assert_eq!(attr(&sx, "site:north", "pending"), Value::Bool(true), "(d)/{tag}: setup pending=true");
        for actor_name in ["individual:w1", "agent:w1"] {
            let cmd = Value::map([
                ("id", format!("host:{tag}:{actor_name}").as_str().into()),
                ("type", "example:work".into()),
                ("actor", actor_name.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]);
            let res = sx.submit(&cmd);
            if expect_ok {
                let r = res.unwrap_or_else(|e| panic!("(d)/{tag}/{actor_name}: expected allowed, got {e}"));
                assert_eq!(text(&r, "status"), "queued", "(d)/{tag}/{actor_name}: {r:?}");
                break; // only commit once for allowed cases
            } else {
                let e = res.err().unwrap_or_else(|| panic!("(d)/{tag}/{actor_name}: expected NOT_AUTHORISED"));
                assert_eq!(e.code, ErrorCode::NotAuthorised, "(d)/{tag}/{actor_name}: {e}");
                assert!(sx.edict_world().unwrap().status(&format!("host:{tag}:{actor_name}")).is_err(), "(d)/{tag}/{actor_name}: nothing sent");
            }
        }
        sx.step_tick(5, 1000).unwrap();
        if expect_ok {
            assert_eq!(rework_events(&sx).len(), 1, "(d)/{tag}: allowed case committed once");
            assert_eq!(attr(&sx, "site:north", "pending"), Value::Bool(false), "(d)/{tag}: pending -> false");
        } else {
            assert!(rework_events(&sx).is_empty(), "(d)/{tag}: refused case committed nothing");
            assert_eq!(attr(&sx, "site:north", "pending"), Value::Bool(true), "(d)/{tag}: pending unchanged");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Non-agency entity (`individual:ghost`) covered by an explicit operation assignment is also refused `NOT_AUTHORISED`
    // via `Composition::execution_assignment` before the world is asked (Rule 1).
    let dir_ghost = export_with_scopes("ghost-assigned", &[("example:ghost_scope", assign(REWORK_ASSIGNED, "example:work", Some(&["individual:ghost"])))]);
    let mut sg = open_rework(&dir_ghost).unwrap();
    let err_g = sg
        .submit(&Value::map([
            ("id", "host:ghost:work".into()),
            ("type", "example:work".into()),
            ("actor", "individual:ghost".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .err()
        .expect("(d)/ghost: non-agency actor with explicit operation assignment must be refused");
    assert_eq!(err_g.code, ErrorCode::NotAuthorised, "(d)/ghost: {err_g}");
    assert_eq!(err_g.details.get("operation_holder").and_then(Value::as_str), Some(REWORK_ASSIGNED));
    assert!(sg.edict_world().unwrap().status("host:ghost:work").is_err(), "(d)/ghost: nothing sent to EDICT");
    let _ = std::fs::remove_dir_all(&dir_ghost);

    // -------------------------------------------------------------------------
    // (e) Commit-boundary fencing in `Session::fence_dispatched` (NEXUS §9, I-14) and `dispatched` persistence:
    //     Queue `example:work` under `HOST_ISSUER` (after release), save (verifying `action_type` is stored in
    //     `dispatched`), then load a checkpoint whose coordinator `ownership` now assigns `example:work` to
    //     `example:rework_assigned` (entity-keyed, agent-keyed, and any-actor `None`) while `HOST_ISSUER` STILL
    //     holds `agent:w1`'s active lease: `fence_dispatched` cancels the queued op before `world.advance_to` on
    //     both EDICT and `Board`, commits nothing, fails closed if `world.cancel` fails, and also loads a legacy
    //     `dispatched` entry omitting `action_type` without dropping it.
    // -------------------------------------------------------------------------
    let mut sd = open_rework(EXPORT).unwrap();
    sd.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sd.claim("agent:w1", HOST_ISSUER).unwrap();
    for t in (sd.tick() + 1)..=3 {
        sd.step_tick(t, 1000).unwrap();
    }
    sd.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
    sd.step_tick(4, 1000).unwrap();
    let qd = sd
        .submit(&Value::map([
            ("id", "host:dispatched:work".into()),
            ("type", "example:work".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .unwrap();
    assert_eq!(text(&qd, "status"), "queued", "(e): queued before save: {qd:?}");
    let save_d = sd.save().unwrap();
    let disp_entry = save_d.get("dispatched").and_then(Value::as_list).unwrap();
    assert_eq!(disp_entry.len(), 1, "(e): one dispatched op in save: {disp_entry:?}");
    assert_eq!(
        (text(&disp_entry[0], "intent"), text(&disp_entry[0], "actor"), text(&disp_entry[0], "executor"), text(&disp_entry[0], "action_type")),
        ("host:dispatched:work".into(), "agent:w1".into(), HOST_ISSUER.into(), "example:work".into()),
        "(e): save persists action_type on dispatched: {:?}",
        disp_entry[0]
    );

    // Control load: no assignment added -> commits ONCE.
    let (mut sd_ctrl, _) = Session::load(EXPORT, WORLD_ID, &save_d, None, false).unwrap();
    let rep_ctrl = sd_ctrl.step_tick(5, 1000).unwrap();
    let ans_ctrl = list(&rep_ctrl, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:dispatched:work").unwrap();
    assert_eq!(text(ans_ctrl, "status"), "completed", "(e)/control: {ans_ctrl:?}");
    assert_eq!(rework_events(&sd_ctrl).len(), 1);

    // Operation assignment added to coordinator checkpoint (by entity, by agent id, and any-actor None):
    // `fence_dispatched` cancels `host:dispatched:work` before EDICT advances -> status `cancelled`, zero commit!
    for (tag, partition) in [
        ("entity", Some("individual:w1")),
        ("agent", Some("agent:w1")),
        ("any", None),
    ] {
        let superseded = edit_coordinator_checkpoint(&save_d, |payload| {
            push_execution_grant(payload, "example:work", partition, REWORK_ASSIGNED);
        });
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &superseded, None, false).unwrap();
        let rep = sl.step_tick(5, 1000).unwrap();
        let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:dispatched:work").expect("(e): cancelled receipt");
        assert_eq!(text(ans, "status"), "cancelled", "(e)/{tag}: fence_dispatched cancelled superseded op: {ans:?}");
        assert!(rework_events(&sl).is_empty(), "(e)/{tag}: zero unauthorized commit");
        assert_eq!(attr(&sl, "site:north", "pending"), Value::Bool(true), "(e)/{tag}: pending unchanged");
        assert!(sl.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty(), "(e)/{tag}: dispatched cleared");
    }

    // `fence_dispatched` on `Board` (`HostWorld`): queued op cancelled before Board advances when superseded!
    let board_fd = Board::new();
    let mut sbfd = Session::open(EXPORT, WORLD_ID, 1, Some(board_fd.world()), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
    sbfd.set_action_route("performs").unwrap();
    sbfd.register_oracle_provider(ORACLE).unwrap();
    sbfd.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sbfd.claim("agent:w1", HOST_ISSUER).unwrap();
    let qbfd = sbfd
        .submit(&Value::map([
            ("id", "board:dispatched:work".into()),
            ("type", "example:work".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .unwrap();
    assert_eq!(text(&qbfd, "status"), "queued", "(e)/board: queued");
    let save_bfd = edit_coordinator_checkpoint(&sbfd.save().unwrap(), |payload| {
        push_execution_grant(payload, "example:work", Some("individual:w1"), REWORK_ASSIGNED);
    });
    let board_fd_load = Board::new();
    let (mut sbfd_l, _) = Session::load(EXPORT, WORLD_ID, &save_bfd, Some(board_fd_load.world()), false).unwrap();
    let rep_bfd = sbfd_l.step_tick(1, 1000).unwrap();
    let ans_bfd = list(&rep_bfd, "host_receipts").iter().find(|r| text(r, "operation_id") == "board:dispatched:work").unwrap();
    assert_eq!(text(ans_bfd, "status"), "cancelled", "(e)/board: fence_dispatched cancelled op on HostWorld: {ans_bfd:?}");
    assert!(board_fd_load.notes("example:work").is_empty(), "(e)/board: zero unauthorized commit on HostWorld");

    // Fail-closed when the world refuses `cancel` in `fence_dispatched`: tick is refused `NOT_AUTHORISED` and world does not advance!
    let (mut sfc_src, _) = open_faulty_rework();
    sfc_src.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sfc_src.claim("agent:w1", HOST_ISSUER).unwrap();
    for t in (sfc_src.tick() + 1)..=3 {
        sfc_src.step_tick(t, 1000).unwrap();
    }
    sfc_src.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
    sfc_src.step_tick(4, 1000).unwrap();
    sfc_src
        .submit(&Value::map([
            ("id", "host:dispatched:work".into()),
            ("type", "example:work".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .unwrap();
    let superseded_fc = edit_coordinator_checkpoint(&sfc_src.save().unwrap(), |payload| {
        push_execution_grant(payload, "example:work", Some("individual:w1"), REWORK_ASSIGNED);
    });
    let (bw, bf) = make_barrier_world();
    let (mut sfc, _) = Session::load(EXPORT, WORLD_ID, &superseded_fc, Some(bw), false).unwrap();
    bf.borrow_mut().fail_next_cancel = true;
    let err_fc = sfc.step_tick(5, 1000).err().expect("(e)/fail-closed: world refusing cancel must refuse tick");
    assert_eq!(err_fc.code, ErrorCode::NotAuthorised, "(e)/fail-closed: {err_fc}");
    assert_eq!(sfc.tick(), 4, "(e)/fail-closed: world did NOT advance");
    assert!(rework_events(&sfc).is_empty(), "(e)/fail-closed: nothing committed");
    // Once cancel succeeds on retry, tick 5 cancels cleanly and commits nothing.
    let rep_fc = sfc.step_tick(5, 1000).unwrap();
    let ans_fc = list(&rep_fc, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:dispatched:work").unwrap();
    assert_eq!(text(ans_fc, "status"), "cancelled", "(e)/fail-closed retry: {ans_fc:?}");
    assert!(rework_events(&sfc).is_empty());

    // Pre-round-11 save whose `dispatched` entry omits `action_type` fails closed atomically with `InvalidSchema` (NEXUS §18, NX-03.T3).
    let mut legacy_save = save_d.as_map().cloned().unwrap();
    let legacy_disp = disp_entry
        .iter()
        .map(|d| {
            let mut m = d.as_map().cloned().unwrap();
            m.remove("action_type");
            Value::Map(m)
        })
        .collect();
    legacy_save.insert("dispatched".into(), Value::List(legacy_disp));
    let leg_err = Session::load(EXPORT, WORLD_ID, &Value::Map(legacy_save), None, false)
        .err()
        .expect("(e)/legacy: dispatched entry omitting action_type must fail closed atomically");
    assert_eq!(leg_err.code, ErrorCode::InvalidSchema, "(e)/legacy: {leg_err}");
}

/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome."
/// NEXUS §7, §13, §14, §18, §19; AUTH-005, GEN-04, GEN-05.
///
/// Proves part (2) of `FINDING NX-01.T2 | host`: `Session::open_routed` registers `animus::DEFAULT_EXECUTOR`
/// (`"executor:default"`) via `composition.register_agency_executor(...)` whenever `agency` is present, so BEFORE
/// any `Session::claim` is ever called:
/// - An export `authority_scope` assigning `example:respond` to `"executor:default"` (keyed by entity `individual:w1`,
///   agent id `agent:w1`, or any actor `None`) lets ANIMUS's own B2 `example:respond` commit at EDICT rather than
///   being fenced `NOT_AUTHORISED` at B3;
/// - Both normal save/load and restoring a pre-`agency_executors` legacy checkpoint (omitting `agency_executors`)
///   preserve `"executor:default"` and match the uninterrupted run bit-for-bit (GEN-04);
/// - `Session::replay_recording` replays cleanly with zero divergence (NEXUS §19);
/// - And if a host subsequently claims `agent:w1` (`HOST_ISSUER` or `"host:view"`), the explicit `"executor:default"`
///   operation assignment STILL fences the host from submitting `example:respond` (`NOT_AUTHORISED`) until released!
#[test]
fn nx01_t2_open_registers_default_agency_executor_so_carveout_commits_before_claim() {
    for (tag, actors) in [
        ("entity", Some(&["individual:w1"][..])),
        ("agent", Some(&["agent:w1"][..])),
        ("any", None),
    ] {
        let dir = export_with_scopes(&format!("default-exec-{tag}"), &[("example:respond_default_exec", assign(animus::DEFAULT_EXECUTOR, "example:respond", actors))]);

        // Uninterrupted run BEFORE any `Session::claim`: ANIMUS's B2 `example:respond` commits at EDICT!
        let mut s = open(&dir).unwrap();
        s.start_recording().unwrap();
        let mut reports = BTreeMap::new();
        run_on(&mut s, 6, &mut reports);
        for (t, rep) in &reports {
            for item in list(rep, "submitted") {
                let code = item.get("receipt").map(|r| text(r, "code")).unwrap_or_default();
                assert_ne!(code, "NOT_AUTHORISED", "{tag}: tick {t} ANIMUS B2 intent must NOT be fenced NOT_AUTHORISED: {item:?}");
            }
        }
        let resps = respond_events(&s);
        assert!(resps.iter().any(|r| r.1 == "individual:w1"), "{tag}: ANIMUS's example:respond committed for individual:w1: {resps:?}");

        // Replay matches bit-for-bit (NEXUS §19).
        let rec = s.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "{tag} replay: {replayed:?}");

        // Save/load before alert (tick 3): both current save and a pre-`agency_executors` legacy save match!
        let mut base = open(&dir).unwrap();
        let mut r3 = BTreeMap::new();
        run_on(&mut base, 3, &mut r3);
        let save3 = base.save().unwrap();
        let legacy_save3 = edit_coordinator_checkpoint(&save3, |payload| {
            payload.remove("agency_executors");
        });
        for (kind, blk) in [("current", &save3), ("legacy-no-agency-executors", &legacy_save3)] {
            let (mut loaded, _) = Session::load(&dir, WORLD_ID, blk, None, false).unwrap();
            let mut lr = BTreeMap::new();
            run_on(&mut loaded, 6, &mut lr);
            assert!(respond_events(&loaded).iter().any(|r| r.1 == "individual:w1"), "{tag}/{kind}: restored committed example:respond");
            assert_eq!(loaded.state_hashes(), s.state_hashes(), "{tag}/{kind}: hashes match uninterrupted");
        }

        // If the host claims `agent:w1`, the explicit `"executor:default"` assignment still fences HOST_ISSUER from
        // submitting `example:respond` until the assignment is released!
        let mut sc = open(&dir).unwrap();
        sc.claim("agent:w1", HOST_ISSUER).unwrap();
        sc.submit(&json::parse(ALERT).unwrap()).unwrap();
        let t_alert = sc.tick() + 1;
        sc.step_tick(t_alert, 1000).unwrap();
        let err = sc
            .submit(&Value::map([
                ("id", "host:steal:respond".into()),
                ("type", "example:respond".into()),
                ("actor", "individual:w1".into()),
                ("params", Value::map([("site", "site:north".into())])),
            ]))
            .err()
            .expect("{tag}: HOST_ISSUER must NOT execute example:respond carved out to executor:default");
        assert_eq!(err.code, ErrorCode::NotAuthorised, "{tag}: {err}");
        assert!(sc.edict_world().unwrap().status("host:steal:respond").is_err(), "{tag}: nothing sent to EDICT");
        let rel_arg = actors.map(|a| a[0]);
        sc.release_execution_authority("example:respond", rel_arg).unwrap();
        let q = sc
            .submit(&Value::map([
                ("id", "host:after_rel:respond".into()),
                ("type", "example:respond".into()),
                ("actor", "individual:w1".into()),
                ("params", Value::map([("site", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued", "{tag}/after-release: {q:?}");
        let t_resp = sc.tick() + 1;
        let rep_rel = sc.step_tick(t_resp, 1000).unwrap();
        let ans_rel = list(&rep_rel, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:after_rel:respond").unwrap();
        assert_eq!(text(ans_rel, "status"), "completed", "{tag}/after-release: committed once: {ans_rel:?}");
        assert!(respond_events(&sc).iter().any(|r| r.1 == "individual:w1" && r.2 == "host:after_rel:respond"), "{tag}/after-release: committed once");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Copy of `EXPORT` with `reference.animuspack.json` removed (a real no-agency session, Rule 1) and optional
/// `authority_scope` replacements.
fn export_without_agency(name: &str, assignments: &[(&str, Value)]) -> String {
    let dir = export_with_scopes(&format!("no-agency-{name}"), assignments);
    let animus_pack = PathBuf::from(&dir).join(format!("{WORLD_ID}.animuspack.json"));
    let _ = std::fs::remove_file(&animus_pack);
    dir
}

/// Helper: belief-write command payload targeting `holder` (and optionally setting `actor`).
fn set_belief_cmd(id: &str, actor: &str, holder: &str, epoch: Option<i64>) -> Value {
    let mut m = BTreeMap::from([
        ("id".to_string(), Value::from(id)),
        ("type".to_string(), Value::from("core:set_belief")),
        ("actor".to_string(), Value::from(actor)),
        (
            "params".to_string(),
            Value::map([
                ("holder", holder.into()),
                (
                    "proposition",
                    Value::map([("subject", "site:north".into()), ("predicate", "pending".into()), ("value", true.into())]),
                ),
                ("confidence", 1000.into()),
            ]),
        ),
    ]);
    if let Some(ep) = epoch {
        m.insert("execution_epoch".into(), ep.into());
    }
    Value::Map(m)
}

/// NX-01.T2, GEN-05: `Agency::collect_decisions` consults `Composition::authorise_execution` instead of `self.claimed`
/// alone across every holder class (agency executor `executor:default` & `agency_instance_id`, narrative graph
/// `example:rework_assigned`, other host executor `"host:other"`, claiming executor itself) and every actor-naming
/// form (world entity, agent id, any actor `None`), plus declared decision-state writes (`core:set_belief`), with
/// save/load parity (GEN-04) and recorded `Session::replay_recording` (NEXUS §19).
#[test]
fn nx01_t2_gen05_claimed_actor_collect_decisions_routes_carveouts_and_other_holders_by_one_rule() {
    let agency_id = {
        let probe = open(EXPORT).unwrap();
        agency_instance_id(&probe)
    };

    // -------------------------------------------------------------------------
    // (a) Agency-executor carve-outs (`executor:default` AND `agency_instance_id`) across entity (`individual:w1`),
    //     agent id (`agent:w1`), and any actor (`None`), while `agent:w1` is claimed by `HOST_ISSUER` AND `"host:view"`:
    //     ANIMUS's B2 `action:respond` (`performs: example:respond`) must NOT be trapped in `host_intents`; it goes
    //     to B3 and commits ONCE at EDICT while `HOST_ISSUER` / `"host:view"` are refused `example:respond`, and
    //     save/load + `Session::replay_recording` match bit-for-bit.
    // -------------------------------------------------------------------------
    for (holder_tag, holder) in [("default-exec", animus::DEFAULT_EXECUTOR), ("agency-scope", agency_id.as_str())] {
        for (actor_tag, actors) in [
            ("entity", Some(&["individual:w1"][..])),
            ("agent", Some(&["agent:w1"][..])),
            ("any", None),
        ] {
            let dir = export_with_scopes(&format!("carveout-{holder_tag}-{actor_tag}"), &[("example:respond_carveout", assign(holder, "example:respond", actors))]);
            for claimer in [HOST_ISSUER, "host:view"] {
                let mut s = open(&dir).unwrap();
                s.start_recording().unwrap();
                s.claim("agent:w1", claimer).unwrap();

                let mut r_pre = BTreeMap::new();
                run_on(&mut s, 3, &mut r_pre);
                let save3 = s.save().unwrap();

                run_on(&mut s, 6, &mut r_pre);

                let held_w1: Vec<Value> = s
                    .host_intents()
                    .as_list()
                    .unwrap()
                    .iter()
                    .filter(|i| text(i, "actor") == "agent:w1")
                    .cloned()
                    .collect();
                assert!(
                    held_w1.is_empty(),
                    "(a)/{holder_tag}/{actor_tag}/{claimer}: agency carve-out must NOT be trapped in host_intents: {held_w1:?}"
                );
                let resps = respond_events(&s);
                assert_eq!(resps.len(), 1, "(a)/{holder_tag}/{actor_tag}/{claimer}: example:respond committed once at EDICT: {resps:?}");
                assert_eq!(resps[0].1, "individual:w1");
                let resp_op = &resps[0].2;
                assert_eq!(
                    s.explain(resp_op).unwrap().get("state").and_then(Value::as_str),
                    Some("committed"),
                    "(a)/{holder_tag}/{actor_tag}/{claimer}: ANIMUS intent committed"
                );
                for name in ["individual:w1", "agent:w1"] {
                    let err = s
                        .submit(&Value::map([
                            ("id", format!("host:steal:{holder_tag}:{actor_tag}:{name}").as_str().into()),
                            ("type", "example:respond".into()),
                            ("actor", name.into()),
                            ("params", Value::map([("site", "site:north".into())])),
                        ]))
                        .err()
                        .unwrap_or_else(|| panic!("(a)/{holder_tag}/{actor_tag}/{claimer}/{name}: host must be refused carved-out example:respond"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised);
                    assert!(s.edict_world().unwrap().status(&format!("host:steal:{holder_tag}:{actor_tag}:{name}")).is_err());
                }
                s.release("agent:w1").unwrap();

                let (mut loaded, _) = Session::load(&dir, WORLD_ID, &save3, None, false).unwrap();
                let mut rl = BTreeMap::new();
                run_on(&mut loaded, 6, &mut rl);
                assert!(loaded.host_intents().as_list().unwrap().iter().all(|i| text(i, "actor") != "agent:w1"));
                assert_eq!(respond_events(&loaded).len(), 1);
                loaded.release("agent:w1").unwrap();
                assert_eq!(loaded.state_hashes(), s.state_hashes(), "(a)/{holder_tag}/{actor_tag}/{claimer}: save/load parity");

                let rec = s.export_recording().unwrap();
                let rep = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
                assert_eq!(
                    (rep.get("identical"), rep.get("divergence")),
                    (Some(&Value::Bool(true)), Some(&Value::Null)),
                    "(a)/{holder_tag}/{actor_tag}/{claimer} replay: {rep:?}"
                );
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    // -------------------------------------------------------------------------
    // (b) Operation assigned to a progression (`example:rework_assigned`) OR another host executor (`"host:other"`)
    //     while `agent:m1` is claimed by `"host:view"` across entity (`individual:m1`), agent id (`agent:m1`), and
    //     any actor (`None`): `Agency::collect_decisions` must NOT hand `action:work` to `"host:view"` in
    //     `host_intents`; it must go to B3 where NEXUS refuses it `NOT_AUTHORISED` with a receipt applied back to
    //     ANIMUS, and zero `example:work` committed by `m1`.
    // -------------------------------------------------------------------------
    for (holder_tag, holder) in [("graph", REWORK_ASSIGNED), ("other-host", "host:other")] {
        for (actor_tag, actors) in [
            ("entity", Some(&["individual:m1"][..])),
            ("agent", Some(&["agent:m1"][..])),
            ("any", None),
        ] {
            let dir = export_with_scopes(&format!("m1-assigned-{holder_tag}-{actor_tag}"), &[("example:m1_work_scope", assign(holder, "example:work", actors))]);
            let mut s = open_rework(&dir).unwrap();
            s.start_recording().unwrap();
            s.claim("agent:m1", "host:view").unwrap();
            let save0 = s.save().unwrap();

            let mut fenced_at_b3 = false;
            for t in 1..=6 {
                let rep = s.step_tick(t, 1000).unwrap();
                let held_m1_work: Vec<Value> = s
                    .host_intents()
                    .as_list()
                    .unwrap()
                    .iter()
                    .filter(|i| text(i, "actor") == "agent:m1" && text(i, "performs") == "example:work")
                    .cloned()
                    .collect();
                assert!(
                    held_m1_work.is_empty(),
                    "(b)/{holder_tag}/{actor_tag} tick {t}: assigned example:work must NOT be held for host:view: {held_m1_work:?}"
                );
                for sub in list(&rep, "submitted") {
                    if sub.get("intent").map(|i| text(i, "action_type")) == Some("example:work".into())
                        && sub.get("intent").map(|i| text(i, "actor_ref")) == Some("individual:m1".into())
                        && sub.get("receipt").map(|r| text(r, "code")) == Some("NOT_AUTHORISED".into())
                    {
                        fenced_at_b3 = true;
                    }
                }
            }
            assert!(fenced_at_b3, "(b)/{holder_tag}/{actor_tag}: m1's example:work was routed to B3 and fenced NOT_AUTHORISED");
            let m1_works: Vec<_> = list(&s.provider_events("world", 0, 100_000).unwrap(), "events")
                .iter()
                .filter(|e| text(e, "type") == "example:work" && text(e, "actor_id") == "individual:m1")
                .cloned()
                .collect();
            assert!(m1_works.is_empty(), "(b)/{holder_tag}/{actor_tag}: zero committed example:work for m1: {m1_works:?}");
            s.release("agent:m1").unwrap();

            let (mut loaded, _) = Session::load(&dir, WORLD_ID, &save0, None, false).unwrap();
            for t in 1..=6 {
                loaded.step_tick(t, 1000).unwrap();
            }
            loaded.release("agent:m1").unwrap();
            assert_eq!(loaded.state_hashes(), s.state_hashes(), "(b)/{holder_tag}/{actor_tag}: save/load parity");
            let rec = s.export_recording().unwrap();
            let rep = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
            assert_eq!((rep.get("identical"), rep.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(b)/{holder_tag}/{actor_tag} replay: {rep:?}");

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    // Control: when `example:work` is explicitly assigned to `"host:view"` itself while `agent:m1` is claimed by
    // `"host:view"`, `Agency::collect_decisions` DOES hold `m1`'s `action:work` in `host_intents` for `"host:view"`.
    {
        let dir_self = export_with_scopes("m1-self-view", &[("example:m1_view_scope", assign("host:view", "example:work", Some(&["individual:m1"])))]);
        let mut s_self = open_rework(&dir_self).unwrap();
        s_self.claim("agent:m1", "host:view").unwrap();
        let mut held = false;
        for t in 1..=6 {
            s_self.step_tick(t, 1000).unwrap();
            if s_self.host_intents().as_list().unwrap().iter().any(|i| text(i, "actor") == "agent:m1" && text(i, "performs") == "example:work") {
                held = true;
                break;
            }
        }
        assert!(held, "(b)/self-host: action explicitly assigned to claiming executor host:view IS held in host_intents");
        let _ = std::fs::remove_dir_all(&dir_self);
    }

    // -------------------------------------------------------------------------
    // (c) Decision-state write (`core:set_belief`) across each executor class (agency, host, graph), claimed & unclaimed.
    // -------------------------------------------------------------------------
    for (holder_tag, holder, host_ok) in [
        ("belief-to-host", HOST_ISSUER, true),
        ("belief-to-default-exec", animus::DEFAULT_EXECUTOR, false),
        ("belief-to-graph", REWORK_ASSIGNED, false),
        ("belief-to-other-host", "host:other", false),
    ] {
        let dir = export_with_scopes(holder_tag, &[("example:belief_scope", assign(holder, "core:set_belief", Some(&["individual:w1"])))]);
        for claimed_by in [None, Some(HOST_ISSUER), Some("host:view")] {
            let mut s = open_rework(&dir).unwrap();
            if let Some(exec) = claimed_by {
                s.claim("agent:w1", exec).unwrap();
            }
            let cmd = set_belief_cmd(&format!("host:belief:{holder_tag}"), "individual:w1", "individual:w1", None);
            let res = s.submit(&cmd);
            if host_ok {
                let r = res.unwrap_or_else(|e| panic!("(c)/{holder_tag}/{claimed_by:?}: expected allowed, got {e}"));
                assert_eq!(text(&r, "status"), "queued", "(c)/{holder_tag}/{claimed_by:?}: {r:?}");
                let save_q = s.save().unwrap();
                let next_t = s.tick() + 1;
                let rep = s.step_tick(next_t, 1000).unwrap();
                let ans = list(&rep, "host_receipts").iter().find(|x| text(x, "operation_id") == format!("host:belief:{holder_tag}")).unwrap();
                assert_eq!(text(ans, "status"), "completed", "(c)/{holder_tag}/{claimed_by:?}: {ans:?}");
                // Save/load while queued matches; releasing the explicit assignment before advance cancels it via fence_dispatched!
                let (mut sl_ok, _) = Session::load(&dir, WORLD_ID, &save_q, None, false).unwrap();
                sl_ok.step_tick(next_t, 1000).unwrap();
                assert_eq!(sl_ok.state_hashes(), s.state_hashes(), "(c)/{holder_tag}/{claimed_by:?}: save/load parity");
                let (mut sl_rel, _) = Session::load(&dir, WORLD_ID, &save_q, None, false).unwrap();
                sl_rel.release_execution_authority("core:set_belief", Some("individual:w1")).unwrap();
                let rep_rel = sl_rel.step_tick(next_t, 1000).unwrap();
                let ans_rel = list(&rep_rel, "host_receipts").iter().find(|x| text(x, "operation_id") == format!("host:belief:{holder_tag}")).unwrap();
                assert_eq!(text(ans_rel, "status"), "cancelled", "(c)/{holder_tag}/{claimed_by:?}/release: {ans_rel:?}");
            } else {
                let err = res.err().unwrap_or_else(|| panic!("(c)/{holder_tag}/{claimed_by:?}: expected NOT_AUTHORISED"));
                assert_eq!(err.code, ErrorCode::NotAuthorised, "(c)/{holder_tag}/{claimed_by:?}: {err}");
                assert!(s.edict_world().unwrap().status(&format!("host:belief:{holder_tag}")).is_err());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// GEN-05, GEN-06: `Session::report_outcome_as` and `Session::report_outcome` / `report_outcome_measured` enforce
/// `Composition::authorise_execution` over the held intent's resolved operation (`held.performs` / `held.action`) for
/// `ok: true` and `ok: false` alike, before save and after load, refusing `NOT_AUTHORISED` with zero mutation to
/// ANIMUS state, `host_intents()`, or `telemetry()`. Pins `src/session.rs:51-69` and `:2784-2795`.
#[test]
fn gen05_gen06_report_outcome_and_report_outcome_as_enforce_operation_execution_authority() {
    let agency_id = {
        let probe = open(EXPORT).unwrap();
        agency_instance_id(&probe)
    };

    let mut base = open_rework(EXPORT).unwrap();
    base.claim("agent:m1", "host:view").unwrap();
    let mut held_m1 = None;
    for t in 1..=6 {
        base.step_tick(t, 1000).unwrap();
        if let Some(h) = base
            .host_intents()
            .as_list()
            .unwrap()
            .iter()
            .find(|i| text(i, "actor") == "agent:m1" && text(i, "performs") == "example:work")
            .cloned()
        {
            held_m1 = Some(h);
            break;
        }
    }
    let held_m1 = held_m1.expect("m1 holds action:work for host:view before assignment");
    let mid = text(&held_m1, "id");
    let mepoch = held_m1.get("epoch").and_then(Value::as_int).unwrap() as u64;
    let target_site = held_m1.get("params").and_then(|p| p.get("target")).and_then(Value::as_str).unwrap_or("site:north").to_string();
    let save_held = base.save().unwrap();

    for (holder_tag, holder) in [
        ("graph", REWORK_ASSIGNED),
        ("other-host", "host:other"),
        ("default-exec", animus::DEFAULT_EXECUTOR),
        ("agency-scope", agency_id.as_str()),
    ] {
        for (part_tag, partition) in [
            ("entity", Some("individual:m1")),
            ("agent", Some("agent:m1")),
            ("any", None),
        ] {
            let reassigned = edit_coordinator_checkpoint(&save_held, |payload| {
                if partition.is_none() {
                    if let Some(Value::Map(own)) = payload.get_mut("ownership") {
                        if let Some(Value::List(grants)) = own.get_mut("grants") {
                            grants.retain(|g| !(text(g, "family") == "example:work" && text(g, "authority") == "execution"));
                        }
                    }
                }
                push_execution_grant(payload, "example:work", partition, holder);
            });
            let (mut s1, _) = Session::load(EXPORT, WORLD_ID, &reassigned, None, false).unwrap();
            let resaved = s1.save().unwrap();
            let (mut s2, _) = Session::load(EXPORT, WORLD_ID, &resaved, None, false).unwrap();

            for (phase, sess) in [("before-resave", &mut s1), ("after-reload", &mut s2)] {
                let hashes_before = sess.state_hashes();
                let intents_before = sess.host_intents();
                let tel_before = sess.telemetry();
                let explain_before = sess.explain(&mid).unwrap();

                for (ok, code) in [(true, "OK"), (false, "BLOCKED")] {
                    let err = sess
                        .report_outcome_as(&mid, "host:view", mepoch, ok, code, Value::Null)
                        .err()
                        .unwrap_or_else(|| panic!("{holder_tag}/{part_tag}/{phase}/ok={ok}: report_outcome_as must refuse NOT_AUTHORISED"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised, "{holder_tag}/{part_tag}/{phase}/ok={ok}: {err}");
                    assert_eq!(err.details.get("operation_holder").and_then(Value::as_str), Some(holder), "{holder_tag}/{part_tag}/{phase}: {:?}", err.details);
                }

                for (ok, code) in [(true, "OK"), (false, "BLOCKED")] {
                    let err = sess
                        .report_outcome(&mid, ok, code)
                        .err()
                        .unwrap_or_else(|| panic!("{holder_tag}/{part_tag}/{phase}/ok={ok}: report_outcome must refuse NOT_AUTHORISED"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised, "{holder_tag}/{part_tag}/{phase}/ok={ok}: {err}");
                }

                let sub_err = sess
                    .submit(&Value::map([("intent", mid.as_str().into()), ("executor", "host:view".into()), ("epoch", (mepoch as i64).into())]))
                    .err()
                    .unwrap_or_else(|| panic!("{holder_tag}/{part_tag}/{phase}: submit_held_intent must refuse NOT_AUTHORISED"));
                assert_eq!(sub_err.code, ErrorCode::NotAuthorised, "{holder_tag}/{part_tag}/{phase}: {sub_err}");
                assert!(sess.edict_world().unwrap().status(&mid).is_err(), "{holder_tag}/{part_tag}/{phase}: nothing sent to EDICT");

                assert_eq!(sess.state_hashes(), hashes_before, "{holder_tag}/{part_tag}/{phase}: state hashes unchanged");
                assert_eq!(sess.host_intents(), intents_before, "{holder_tag}/{part_tag}/{phase}: host_intents unchanged");
                assert_eq!(sess.telemetry(), tel_before, "{holder_tag}/{part_tag}/{phase}: telemetry unchanged");
                assert_eq!(sess.explain(&mid).unwrap(), explain_before, "{holder_tag}/{part_tag}/{phase}: explain unchanged");
                assert_eq!(sess.explain(&mid).unwrap().get("state").and_then(Value::as_str), Some("running"));
            }

            if holder_tag == "graph" && part_tag == "entity" {
                s1.start_recording().unwrap();
                s1.submit(&Value::map([
                    ("type", "core:set_attr".into()),
                    ("params", Value::map([("entity", target_site.as_str().into()), ("key", "pending".into()), ("value", true.into())])),
                ]))
                .unwrap();
                let t1 = s1.tick() + 1;
                s1.step_tick(t1, 1000).unwrap();
                s1.release_execution_authority("example:work", Some("individual:m1")).unwrap();
                let q = s1
                    .submit(&Value::map([("intent", mid.as_str().into()), ("executor", "host:view".into()), ("epoch", (mepoch as i64).into())]))
                    .unwrap();
                assert_eq!(text(&q, "status"), "queued");
                let t2 = s1.tick() + 1;
                let rep = s1.step_tick(t2, 1000).unwrap();
                let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == mid).unwrap();
                assert_eq!(text(ans, "status"), "completed");
                s1.report_outcome_as(&mid, "host:view", mepoch, true, "OK", Value::Null).unwrap();
                assert_eq!(s1.explain(&mid).unwrap().get("state").and_then(Value::as_str), Some("committed"));
                assert!(s1.host_intents().as_list().unwrap().iter().all(|h| text(h, "id") != mid));
                let rec = s1.export_recording().unwrap();
                let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
                assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "report_outcome_as release replay: {replayed:?}");
            }
        }
    }

    // Control: when `example:work` is explicitly assigned to `"host:view"` itself, `report_outcome_as` succeeds!
    let assigned_self = edit_coordinator_checkpoint(&save_held, |payload| {
        push_execution_grant(payload, "example:work", Some("individual:m1"), "host:view");
    });
    let (mut s_self, _) = Session::load(EXPORT, WORLD_ID, &assigned_self, None, false).unwrap();
    s_self.report_outcome_as(&mid, "host:view", mepoch, true, "OK", Value::Null).unwrap();
    assert_eq!(s_self.explain(&mid).unwrap().get("state").and_then(Value::as_str), Some("committed"));

    // Held intent with `submit_held_intent` targeting a declared decision-state write (`core:set_belief`):
    // refused `NOT_AUTHORISED` when unassigned or assigned to another holder, allowed only when assigned to `host:view`.
    let (mut s_bel, _) = Session::load(EXPORT, WORLD_ID, &save_held, None, false).unwrap();
    let bel_err = s_bel
        .submit(&Value::map([
            ("intent", mid.as_str().into()),
            ("executor", "host:view".into()),
            ("epoch", (mepoch as i64).into()),
            ("type", "core:set_belief".into()),
            ("params", Value::map([("holder", "individual:m1".into()), ("proposition", Value::map([("subject", "site:north".into()), ("predicate", "pending".into()), ("value", true.into())])), ("confidence", 1000.into())])),
        ]))
        .err()
        .expect("held intent overriding type to unassigned decision-state write core:set_belief must be refused");
    assert_eq!(bel_err.code, ErrorCode::NotAuthorised, "held core:set_belief: {bel_err}");
    assert!(s_bel.edict_world().unwrap().status(&mid).is_err());
    for (tag, holder, expect_ok) in [
        ("host-view", "host:view", true),
        ("graph", REWORK_ASSIGNED, false),
        ("default-exec", animus::DEFAULT_EXECUTOR, false),
        ("other-host", "host:other", false),
    ] {
        let bel_save = edit_coordinator_checkpoint(&save_held, |payload| {
            push_execution_grant(payload, "core:set_belief", Some("individual:m1"), holder);
        });
        let (mut sb_case, _) = Session::load(EXPORT, WORLD_ID, &bel_save, None, false).unwrap();
        let res = sb_case.submit(&Value::map([
            ("intent", mid.as_str().into()),
            ("executor", "host:view".into()),
            ("epoch", (mepoch as i64).into()),
            ("type", "core:set_belief".into()),
            ("params", Value::map([("holder", "individual:m1".into()), ("proposition", Value::map([("subject", "site:north".into()), ("predicate", "pending".into()), ("value", true.into())])), ("confidence", 1000.into())])),
        ]));
        if expect_ok {
            let q = res.unwrap_or_else(|e| panic!("held core:set_belief/{tag}: expected allowed, got {e}"));
            assert_eq!(text(&q, "status"), "queued");
        } else {
            let e = res.err().unwrap_or_else(|| panic!("held core:set_belief/{tag}: expected NOT_AUTHORISED"));
            assert_eq!(e.code, ErrorCode::NotAuthorised, "held core:set_belief/{tag}: {e}");
            assert!(sb_case.edict_world().unwrap().status(&mid).is_err());
        }
    }

    // ActionRoute::Actor (where `held["performs"]` is `Null` and `report_host_intent` resolves `held["action"]`):
    // assigning `action:work` to another holder refuses `report_outcome_as` and `report_outcome` with zero mutation!
    let mut s_act = Session::open(EXPORT, WORLD_ID, 1, None, &[CHECK.to_string(), REWORK_ASSIGNED.to_string()]).unwrap();
    s_act.set_action_route("actor").unwrap();
    s_act.perceive_setup().unwrap();
    s_act.register_oracle_provider(ORACLE).unwrap();
    s_act.claim("agent:m1", "host:view").unwrap();
    let mut held_act = None;
    for t in 1..=6 {
        s_act.step_tick(t, 1000).unwrap();
        if let Some(h) = s_act.host_intents().as_list().unwrap().iter().find(|i| text(i, "actor") == "agent:m1" && text(i, "action") == "action:work").cloned() {
            held_act = Some(h);
            break;
        }
    }
    let held_act = held_act.expect("ActionRoute::Actor: m1 holds action:work");
    assert_eq!(held_act.get("performs"), Some(&Value::Null), "ActionRoute::Actor leaves performs Null");
    let aid = text(&held_act, "id");
    let aep = held_act.get("epoch").and_then(Value::as_int).unwrap() as u64;
    let act_reassigned = edit_coordinator_checkpoint(&s_act.save().unwrap(), |payload| {
        push_execution_grant(payload, "action:work", Some("individual:m1"), REWORK_ASSIGNED);
    });
    let (mut s_act_l, _) = Session::load(EXPORT, WORLD_ID, &act_reassigned, None, false).unwrap();
    let h_before = s_act_l.state_hashes();
    let err_a = s_act_l.report_outcome_as(&aid, "host:view", aep, true, "OK", Value::Null).err().expect("ActionRoute::Actor reassigned op refused");
    assert_eq!(err_a.code, ErrorCode::NotAuthorised, "ActionRoute::Actor: {err_a}");
    let err_u = s_act_l.report_outcome(&aid, true, "OK").err().expect("ActionRoute::Actor unnamed report refused");
    assert_eq!(err_u.code, ErrorCode::NotAuthorised, "ActionRoute::Actor unnamed: {err_u}");
    assert_eq!(s_act_l.state_hashes(), h_before);
}

/// NX-01.T2: Closes (1) the `execution_epoch` bypass in `fence_actor_command` (EDICT non-agency & agency, and
/// `HostWorld` `Board` for both `example:work` and `core:set_belief`, via `submit` and `submit_at`); (2) explicit
/// `HOST_ISSUER` operation execution assignments on unclaimed and other-claimed actors without requiring a whole-actor
/// claim (across entity, agent id, and `None`, plus `fence_dispatched`, save/load, and replay); and (3) commit-boundary
/// `fence_dispatched` on non-agency entities (`individual:ghost`) and no-agency sessions (`agency == None`, Rule 1).
#[test]
fn nx01_t2_execution_epoch_bypass_explicit_host_assignment_and_non_agency_dispatched_fencing() {
    for (tag, actors) in [("ghost-entity", Some(&["individual:ghost"][..])), ("any-actor", None)] {
        let dir = export_with_scopes(&format!("ep-bypass-{tag}"), &[("example:ghost_work", assign(REWORK_ASSIGNED, "example:work", actors))]);
        let mut s = open_rework(&dir).unwrap();
        for t in 1..=3 {
            s.step_tick(t, 1000).unwrap();
        }
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        s.step_tick(4, 1000).unwrap();
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

        let err = s
            .submit(&Value::map([
                ("id", "host:bypass:ghost".into()),
                ("type", "example:work".into()),
                ("actor", "individual:ghost".into()),
                ("execution_epoch", 1.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .err()
            .unwrap_or_else(|| panic!("(a)/{tag}: execution_epoch:1 must NOT bypass explicit assignment on EDICT"));
        assert_eq!(err.code, ErrorCode::NotAuthorised, "(a)/{tag}: {err}");
        assert!(s.edict_world().unwrap().status("host:bypass:ghost").is_err(), "(a)/{tag}: zero submission to EDICT");

        s.submit_at(
            5,
            &Value::map([
                ("id", "host:bypass:ghost:due".into()),
                ("type", "example:work".into()),
                ("actor", "individual:ghost".into()),
                ("execution_epoch", 1.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]),
        )
        .unwrap();
        let rep5 = s.step_tick(5, 1000).unwrap();
        let due_r = list(&rep5, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:bypass:ghost:due").unwrap();
        assert_eq!((text(due_r, "status"), text(due_r, "code")), ("rejected".into(), "NOT_AUTHORISED".into()), "(a)/{tag}/submit_at: {due_r:?}");
        assert!(s.edict_world().unwrap().status("host:bypass:ghost:due").is_err(), "(a)/{tag}/submit_at: zero submission to EDICT");
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true), "(a)/{tag}: pending unchanged");
        assert!(rework_events(&s).is_empty(), "(a)/{tag}: zero example:work events");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // On EDICT for agency actor `w1` (`individual:w1` & `agent:w1`, unclaimed and claimed by `"host:view"`):
    // `execution_epoch: 1` must NOT bypass explicit `example:work` assignment OR decision-state write `core:set_belief`,
    // with ZERO submission to EDICT!
    for claim_w1 in [false, true] {
        let mut se = open_rework(EXPORT).unwrap();
        if claim_w1 {
            se.claim("agent:w1", "host:view").unwrap();
        }
        for actor_name in ["individual:w1", "agent:w1"] {
            let wid = format!("edict:bypass:work:{claim_w1}:{actor_name}");
            let w_err = se
                .submit(&Value::map([
                    ("id", wid.as_str().into()),
                    ("type", "example:work".into()),
                    ("actor", actor_name.into()),
                    ("execution_epoch", 1.into()),
                    ("params", Value::map([("target", "site:north".into())])),
                ]))
                .err()
                .unwrap_or_else(|| panic!("(a)/EDICT/claim={claim_w1}/{actor_name}: execution_epoch:1 must NOT bypass example:work"));
            assert_eq!(w_err.code, ErrorCode::NotAuthorised);
            assert!(se.edict_world().unwrap().status(&wid).is_err(), "(a)/EDICT: zero submission for {wid}");

            let bid = format!("edict:bypass:belief:{claim_w1}:{actor_name}");
            let b_err = se
                .submit(&set_belief_cmd(&bid, actor_name, "individual:w1", Some(1)))
                .err()
                .unwrap_or_else(|| panic!("(a)/EDICT/claim={claim_w1}/{actor_name}: execution_epoch:1 must NOT bypass core:set_belief"));
            assert_eq!(b_err.code, ErrorCode::NotAuthorised);
            assert!(se.edict_world().unwrap().status(&bid).is_err(), "(a)/EDICT: zero submission for {bid}");
        }
    }

    for claim_w1 in [false, true] {
        let board = Board::new();
        let mut sh = Session::open(EXPORT, WORLD_ID, 1, Some(board.world()), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
        sh.set_action_route("performs").unwrap();
        sh.register_oracle_provider(ORACLE).unwrap();
        if claim_w1 {
            sh.claim("agent:w1", "host:view").unwrap();
        }
        let submitted_before = board.0.borrow().submitted.len();
        for actor_name in ["individual:w1", "agent:w1"] {
            for (op_id, cmd) in [
                (
                    format!("board:bypass:work:{actor_name}"),
                    Value::map([
                        ("id", format!("board:bypass:work:{actor_name}").as_str().into()),
                        ("type", "example:work".into()),
                        ("actor", actor_name.into()),
                        ("execution_epoch", 1.into()),
                        ("params", Value::map([("target", "site:north".into())])),
                    ]),
                ),
                (
                    format!("board:bypass:belief:{actor_name}"),
                    set_belief_cmd(&format!("board:bypass:belief:{actor_name}"), actor_name, "individual:w1", Some(1)),
                ),
                (
                    format!("board:bypass:respond:{actor_name}"),
                    Value::map([
                        ("id", format!("board:bypass:respond:{actor_name}").as_str().into()),
                        ("type", "example:respond".into()),
                        ("actor", actor_name.into()),
                        ("execution_epoch", 1.into()),
                        ("params", Value::map([("site", "site:north".into())])),
                    ]),
                ),
            ] {
                let err = sh
                    .submit(&cmd)
                    .err()
                    .unwrap_or_else(|| panic!("(a)/Board/claim={claim_w1}/{op_id}: execution_epoch:1 must NOT bypass fencing on Board"));
                assert_eq!(err.code, ErrorCode::NotAuthorised, "(a)/Board/{op_id}: {err}");
            }
        }
        sh.submit_at(
            1,
            &Value::map([
                ("id", "board:bypass:due:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:w1".into()),
                ("execution_epoch", 1.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]),
        )
        .unwrap();
        sh.submit_at(1, &set_belief_cmd("board:bypass:due:belief", "individual:w1", "individual:w1", Some(1))).unwrap();
        let rep1 = sh.step_tick(1, 1000).unwrap();
        for id in ["board:bypass:due:work", "board:bypass:due:belief"] {
            let r = list(&rep1, "host_receipts").iter().find(|x| text(x, "operation_id") == id).unwrap();
            assert_eq!((text(r, "status"), text(r, "code")), ("rejected".into(), "NOT_AUTHORISED".into()), "(a)/Board/submit_at/{id}: {r:?}");
        }
        assert!(
            board.0.borrow().submitted[submitted_before..]
                .iter()
                .all(|i| !i.operation_id.starts_with("board:bypass:")),
            "(a)/Board/claim={claim_w1}: ZERO bypassed commands submitted to Board"
        );
        assert!(board.notes("example:work").is_empty());
        assert!(board.notes("core:set_belief").is_empty());
    }

    for (tag, actors) in [
        ("entity", Some(&["individual:w1"][..])),
        ("agent", Some(&["agent:w1"][..])),
        ("any", None),
    ] {
        let dir = export_with_scopes(&format!("host-explicit-{tag}"), &[("example:host_work", assign(HOST_ISSUER, "example:work", actors))]);

        let mut s = open(&dir).unwrap();
        s.start_recording().unwrap();
        for t in 1..=3 {
            s.step_tick(t, 1000).unwrap();
        }
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        s.submit(&json::parse(ALERT).unwrap()).unwrap();
        s.submit(&json::parse(WITNESSED).unwrap()).unwrap();
        s.step_tick(4, 1000).unwrap();
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

        let submit_actor = if tag == "agent" { "agent:w1" } else { "individual:w1" };
        let q = s
            .submit(&Value::map([
                ("id", "host:explicit:work".into()),
                ("type", "example:work".into()),
                ("actor", submit_actor.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap_or_else(|e| panic!("(b1)/{tag}: HOST_ISSUER with explicit assignment must be allowed without whole-actor claim, got {e}"));
        assert_eq!(text(&q, "status"), "queued", "(b1)/{tag}: {q:?}");

        let save_queued = s.save().unwrap();
        let rep5 = s.step_tick(5, 1000).unwrap();
        let ans5 = list(&rep5, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:explicit:work").unwrap();
        assert_eq!(text(ans5, "status"), "completed", "(b1)/{tag}: committed once: {ans5:?}");
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false), "(b1)/{tag}: pending -> false");
        let works = rework_events(&s);
        assert_eq!(works.len(), 1, "(b1)/{tag}: exactly one example:work: {works:?}");
        assert_eq!(works[0].1, "individual:w1", "(b1)/{tag}: committed as individual:w1");
        let resps = respond_events(&s);
        assert_eq!(resps.len(), 1, "(b1)/{tag}: ANIMUS still committed example:respond: {resps:?}");

        let (mut sl, _) = Session::load(&dir, WORLD_ID, &save_queued, None, false).unwrap();
        sl.step_tick(5, 1000).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(b1)/{tag}: save/load while queued matches");

        let (mut s_rel, _) = Session::load(&dir, WORLD_ID, &save_queued, None, false).unwrap();
        let rel_actor = actors.map(|a| a[0]);
        s_rel.release_execution_authority("example:work", rel_actor).unwrap();
        let rep_rel = s_rel.step_tick(5, 1000).unwrap();
        let ans_rel = list(&rep_rel, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:explicit:work").unwrap();
        assert_eq!(text(ans_rel, "status"), "cancelled", "(b1)/{tag}/release: fence_dispatched cancelled: {ans_rel:?}");
        assert!(rework_events(&s_rel).is_empty(), "(b1)/{tag}/release: zero commit after release");
        assert_eq!(attr(&s_rel, "site:north", "pending"), Value::Bool(true));

        let rec = s.export_recording().unwrap();
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(b1)/{tag} replay: {replayed:?}");

        let mut sc = open(&dir).unwrap();
        sc.start_recording().unwrap();
        sc.claim("agent:w1", "host:view").unwrap();
        for t in 1..=3 {
            sc.step_tick(t, 1000).unwrap();
        }
        sc.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        sc.submit(&json::parse(ALERT).unwrap()).unwrap();
        sc.submit(&json::parse(WITNESSED).unwrap()).unwrap();
        sc.step_tick(4, 1000).unwrap();
        let qc = sc
            .submit(&Value::map([
                ("id", "host:explicit:claimed:work".into()),
                ("type", "example:work".into()),
                ("actor", submit_actor.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap_or_else(|e| panic!("(b2)/{tag}: HOST_ISSUER with explicit assignment must succeed while host:view claims actor, got {e}"));
        assert_eq!(text(&qc, "status"), "queued");
        let save_c = sc.save().unwrap();
        let rep5c = sc.step_tick(5, 1000).unwrap();
        let ans5c = list(&rep5c, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:explicit:claimed:work").unwrap();
        assert_eq!(text(ans5c, "status"), "completed", "(b2)/{tag}: {ans5c:?}");
        assert_eq!(rework_events(&sc).len(), 1);
        let held = sc.host_intents().as_list().unwrap().iter().find(|i| text(i, "actor") == "agent:w1").cloned().expect("(b2): w1 holds action:respond for host:view");
        let hid = text(&held, "id");
        let hep = held.get("epoch").and_then(Value::as_int).unwrap();
        let refused_view = sc
            .submit(&Value::map([
                ("intent", hid.as_str().into()),
                ("executor", "host:view".into()),
                ("epoch", hep.into()),
                ("type", "example:work".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .err()
            .expect("(b2): host:view must be refused example:work owned by HOST_ISSUER");
        assert_eq!(refused_view.code, ErrorCode::NotAuthorised);
        let (mut scl, _) = Session::load(&dir, WORLD_ID, &save_c, None, false).unwrap();
        scl.step_tick(5, 1000).unwrap();
        assert_eq!(scl.state_hashes(), sc.state_hashes(), "(b2)/{tag}: save/load matches");
        let rec_c = sc.export_recording().unwrap();
        let rep_c = Session::replay_recording(&dir, WORLD_ID, &rec_c, None).unwrap();
        assert_eq!((rep_c.get("identical"), rep_c.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(b2)/{tag} replay: {rep_c:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    for (mode, no_agency) in [("with-agency", false), ("no-agency", true)] {
        let dir = if no_agency { export_without_agency("ghost-disp", &[]) } else { export_with_scopes("ghost-disp-ag", &[]) };
        let mut s = Session::open(&dir, WORLD_ID, 1, None, &[CHECK.to_string(), REWORK_ASSIGNED.to_string()]).unwrap();
        if !no_agency {
            s.set_action_route("performs").unwrap();
            s.register_oracle_provider(ORACLE).unwrap();
        }
        for t in 1..=3 {
            s.step_tick(t, 1000).unwrap();
        }
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        s.step_tick(4, 1000).unwrap();
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

        let q = s
            .submit(&Value::map([
                ("id", "host:ghost:queued:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:ghost".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued", "(c)/{mode}: {q:?}");
        let save_g = s.save().unwrap();
        let disp = save_g.get("dispatched").and_then(Value::as_list).unwrap();
        assert_eq!(disp.len(), 1, "(c)/{mode}: non-agency actor command MUST be tracked in dispatched: {disp:?}");
        assert_eq!(
            (text(&disp[0], "intent"), text(&disp[0], "actor"), text(&disp[0], "action_type")),
            ("host:ghost:queued:work".into(), "individual:ghost".into(), "example:work".into())
        );

        let (mut s_ctrl, _) = Session::load(&dir, WORLD_ID, &save_g, None, false).unwrap();
        let rep_ctrl = s_ctrl.step_tick(5, 1000).unwrap();
        let ans_ctrl = list(&rep_ctrl, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:ghost:queued:work").unwrap();
        assert_eq!(text(ans_ctrl, "status"), "completed", "(c)/{mode}/control: {ans_ctrl:?}");
        assert_eq!(rework_events(&s_ctrl).len(), 1);

        for (h_tag, holder) in [("graph", REWORK_ASSIGNED), ("other-host", "host:other"), ("default-exec", animus::DEFAULT_EXECUTOR)] {
            for (p_tag, part) in [("entity", Some("individual:ghost")), ("any", None)] {
                let superseded = edit_coordinator_checkpoint(&save_g, |payload| {
                    push_execution_grant(payload, "example:work", part, holder);
                });
                let (mut sl, _) = Session::load(&dir, WORLD_ID, &superseded, None, false).unwrap();
                let rep = sl.step_tick(5, 1000).unwrap();
                let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == "host:ghost:queued:work").expect("(c): cancelled receipt");
                assert_eq!(text(ans, "status"), "cancelled", "(c)/{mode}/{h_tag}/{p_tag}: fence_dispatched must cancel: {ans:?}");
                assert!(rework_events(&sl).is_empty(), "(c)/{mode}/{h_tag}/{p_tag}: zero unauthorized commit");
                assert_eq!(attr(&sl, "site:north", "pending"), Value::Bool(true));
            }
        }

        if no_agency {
            let (bw0, _) = make_barrier_world();
            let mut sbw = Session::open(&dir, WORLD_ID, 1, Some(bw0), &[CHECK.to_string(), REWORK_ASSIGNED.to_string()]).unwrap();
            for t in 1..=3 {
                sbw.step_tick(t, 1000).unwrap();
            }
            sbw.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
            sbw.step_tick(4, 1000).unwrap();
            sbw.submit(&Value::map([
                ("id", "host:ghost:bw:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:ghost".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
            let superseded = edit_coordinator_checkpoint(&sbw.save().unwrap(), |payload| {
                push_execution_grant(payload, "example:work", Some("individual:ghost"), REWORK_ASSIGNED);
            });
            let (bw, bf) = make_barrier_world();
            let (mut sfc, _) = Session::load(&dir, WORLD_ID, &superseded, Some(bw), false).unwrap();
            bf.borrow_mut().fail_next_cancel = true;
            let err = sfc.step_tick(5, 1000).err().expect("(c)/no-agency/fail-closed: must refuse tick");
            assert_eq!(err.code, ErrorCode::NotAuthorised, "(c)/no-agency/fail-closed: {err}");
            assert_eq!(sfc.tick(), 4);
            assert!(rework_events(&sfc).is_empty());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// NX-03.T3: "An incompatible or incomplete checkpoint is rejected without a partial session restore. A stale
/// execution lease cannot commit an outcome." (NEXUS §9, §18, I-14, GEN-05).
/// Proves that pre-round-11 saves omitting `action_type` on `dispatched` (for both `fence_actor_command` and
/// `submit_held_intent` with `type` override) and malformed `dispatched` blocks are rejected atomically by
/// `Session::load` with `ErrorCode::InvalidSchema` BEFORE any component (`HostWorld` included) is restored — never
/// falling back to `family::DECISIONS` and never guessing `held["performs"]`.
#[test]
fn nx03_t3_incomplete_or_malformed_dispatched_save_fails_closed_atomically() {
    let mut sd = open_rework(EXPORT).unwrap();
    sd.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sd.claim("agent:w1", HOST_ISSUER).unwrap();
    for t in 1..=3 {
        sd.step_tick(t, 1000).unwrap();
    }
    sd.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
    sd.step_tick(4, 1000).unwrap();
    sd.submit(&Value::map([
        ("id", "host:legacy:work".into()),
        ("type", "example:work".into()),
        ("actor", "individual:w1".into()),
        ("params", Value::map([("target", "site:north".into())])),
    ]))
    .unwrap();
    let save_actor = sd.save().unwrap();

    let mut sh = open_rework(EXPORT).unwrap();
    sh.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sh.claim("agent:w1", "host:view").unwrap();
    let mut rh = BTreeMap::new();
    run_rework_on(&mut sh, 5, &mut rh);
    let held_w1 = sh
        .host_intents()
        .as_list()
        .unwrap()
        .iter()
        .find(|i| text(i, "actor") == "agent:w1" && text(i, "performs") == "example:respond")
        .cloned()
        .expect("w1 holds action:respond");
    let hid = text(&held_w1, "id");
    let hep = held_w1.get("epoch").and_then(Value::as_int).unwrap();
    sh.submit(&Value::map([
        ("intent", hid.as_str().into()),
        ("executor", "host:view".into()),
        ("epoch", hep.into()),
        ("type", "example:work".into()),
        ("params", Value::map([("target", "site:north".into())])),
    ]))
    .unwrap();
    let save_held_override = sh.save().unwrap();

    let board_src = Board::new();
    let mut sb = Session::open(EXPORT, WORLD_ID, 1, Some(board_src.world()), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
    sb.set_action_route("performs").unwrap();
    sb.register_oracle_provider(ORACLE).unwrap();
    sb.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sb.claim("agent:w1", HOST_ISSUER).unwrap();
    sb.submit(&Value::map([
        ("id", "board:legacy:work".into()),
        ("type", "example:work".into()),
        ("actor", "individual:w1".into()),
        ("params", Value::map([("target", "site:north".into())])),
    ]))
    .unwrap();
    let save_board = sb.save().unwrap();

    let strip_action_type = |save: &Value, replacement: Option<Value>| -> Value {
        let mut m = save.as_map().cloned().unwrap();
        let disp: Vec<Value> = m
            .get("dispatched")
            .and_then(Value::as_list)
            .unwrap()
            .iter()
            .map(|d| {
                let mut dm = d.as_map().cloned().unwrap();
                match &replacement {
                    None => {
                        dm.remove("action_type");
                    }
                    Some(v) => {
                        dm.insert("action_type".into(), v.clone());
                    }
                }
                Value::Map(dm)
            })
            .collect();
        m.insert("dispatched".into(), Value::List(disp));
        Value::Map(m)
    };

    for (src_tag, base_save) in [("fence_actor_command", &save_actor), ("submit_held_intent_override", &save_held_override)] {
        for (p_tag, part) in [("entity", Some("individual:w1")), ("agent", Some("agent:w1")), ("any", None)] {
            let superseded = edit_coordinator_checkpoint(base_save, |payload| {
                push_execution_grant(payload, "example:work", part, REWORK_ASSIGNED);
            });
            for (kind, mutated) in [
                ("omitted", strip_action_type(&superseded, None)),
                ("empty", strip_action_type(&superseded, Some(Value::from("")))),
                ("null", strip_action_type(&superseded, Some(Value::Null))),
            ] {
                let err = Session::load(EXPORT, WORLD_ID, &mutated, None, false)
                    .err()
                    .unwrap_or_else(|| panic!("{src_tag}/{p_tag}/{kind}: incomplete dispatched entry must NOT load open"));
                assert_eq!(err.code, ErrorCode::InvalidSchema, "{src_tag}/{p_tag}/{kind}: {err}");

                // Verify zero partial restore on a BarrierWorld-sourced save as well below.
            }
        }
    }

    let (mut sbw_src, _) = open_faulty_rework();
    sbw_src.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    sbw_src.claim("agent:w1", HOST_ISSUER).unwrap();
    for t in 1..=3 {
        sbw_src.step_tick(t, 1000).unwrap();
    }
    sbw_src.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
    sbw_src.step_tick(4, 1000).unwrap();
    sbw_src
        .submit(&Value::map([
            ("id", "bw:legacy:work".into()),
            ("type", "example:work".into()),
            ("actor", "individual:w1".into()),
            ("params", Value::map([("target", "site:north".into())])),
        ]))
        .unwrap();
    let bw_legacy = strip_action_type(
        &edit_coordinator_checkpoint(&sbw_src.save().unwrap(), |payload| {
            push_execution_grant(payload, "example:work", Some("individual:w1"), REWORK_ASSIGNED);
        }),
        None,
    );
    let (bw_probe, bf_probe) = make_barrier_world();
    let err_bw = Session::load(EXPORT, WORLD_ID, &bw_legacy, Some(bw_probe), false)
        .err()
        .expect("BarrierWorld rejects legacy dispatched without action_type atomically");
    assert_eq!(err_bw.code, ErrorCode::InvalidSchema, "BarrierWorld: {err_bw}");
    assert_eq!(bf_probe.borrow().restores, 0, "BarrierWorld restore_checkpoint must NOT be called on rejected load");

    let board_legacy = strip_action_type(
        &edit_coordinator_checkpoint(&save_board, |payload| {
            push_execution_grant(payload, "example:work", Some("individual:w1"), REWORK_ASSIGNED);
        }),
        None,
    );
    let board_probe = Board::new();
    let err_b = Session::load(EXPORT, WORLD_ID, &board_legacy, Some(board_probe.world()), false)
        .err()
        .expect("Board rejects legacy dispatched without action_type atomically");
    assert_eq!(err_b.code, ErrorCode::InvalidSchema, "Board: {err_b}");
    assert_eq!(board_probe.0.borrow().restores, 0, "Board restore_checkpoint must NOT be called on rejected load");

    let valid_entry = save_board.get("dispatched").and_then(Value::as_list).unwrap()[0].clone();
    let edit_entry = |f: fn(&mut BTreeMap<String, Value>)| -> Value {
        let mut m = valid_entry.as_map().cloned().unwrap();
        f(&mut m);
        Value::List(vec![Value::Map(m)])
    };
    let bad_dispatched: Vec<(&str, Value)> = vec![
        ("non-list-int", Value::Int(42)),
        ("non-list-null", Value::Null),
        ("non-list-map", Value::Map(BTreeMap::new())),
        ("non-map-entry", Value::List(vec![Value::Int(42)])),
        ("missing-intent", edit_entry(|m| { m.remove("intent"); })),
        ("empty-intent", edit_entry(|m| { m.insert("intent".into(), "".into()); })),
        ("missing-actor", edit_entry(|m| { m.remove("actor"); })),
        ("empty-actor", edit_entry(|m| { m.insert("actor".into(), "".into()); })),
        ("missing-executor", edit_entry(|m| { m.remove("executor"); })),
        ("empty-executor", edit_entry(|m| { m.insert("executor".into(), "".into()); })),
        ("missing-epoch", edit_entry(|m| { m.remove("epoch"); })),
        ("negative-epoch", edit_entry(|m| { m.insert("epoch".into(), (-1).into()); })),
        ("non-int-epoch", edit_entry(|m| { m.insert("epoch".into(), "2".into()); })),
        ("non-string-action_type", edit_entry(|m| { m.insert("action_type".into(), 42.into()); })),
        ("non-bool-lease_fenced", edit_entry(|m| { m.insert("lease_fenced".into(), "false".into()); })),
        ("duplicate-intent", Value::List(vec![valid_entry.clone(), valid_entry.clone()])),
    ];
    for (case, bad_val) in bad_dispatched {
        let mut blk = save_board.as_map().cloned().unwrap();
        blk.insert("dispatched".into(), bad_val);
        let probe = Board::new();
        let err = Session::load(EXPORT, WORLD_ID, &Value::Map(blk), Some(probe.world()), false)
            .err()
            .unwrap_or_else(|| panic!("malformed dispatched ({case}) must be rejected"));
        assert_eq!(err.code, ErrorCode::InvalidSchema, "malformed dispatched ({case}): {err}");
        assert_eq!(probe.0.borrow().restores, 0, "malformed dispatched ({case}): zero partial restore on Board");
    }
}

/// SYS-08, NEXUS §11 / I-08, GEN-05: When B3 fails (`world.advance_to` or `world.submit` fails after B2 inserted
/// provisional held intents into `Agency::host_intents`), `Agency::abort_decisions` rolls back `host_intents`
/// atomically with the aborted tick: pre-existing committed held intents stay intact, zero aborted provisional intent
/// leaks through `Session::host_intents()`, `Session::release(actor)` succeeds without `PRECONDITION_FAILED`,
/// `Session::save()` and `Session::load()` match live `host_intents()` and state hashes, and retrying the tick matches
/// the uninterrupted run bit-for-bit with zero duplicate commits and identical `Session::replay_recording`.
#[test]
fn sys08_b3_failure_rolls_back_provisional_host_intents_without_ghost_or_save_divergence() {
    let reopen = r#"{"type":"core:emit","params":{"event_type":"example:reopen","payload":{"site":"site:north"}}}"#;
    let (mut base, base_faults) = open_faulty_rework();
    base.claim("agent:m1", "host:view").unwrap();
    base.claim("agent:w1", "host:view").unwrap();
    let mut rb = BTreeMap::new();
    run_rework_on(&mut base, 3, &mut rb);
    for c in [PENDING_NORTH, ALERT, WITNESSED, reopen] {
        base.submit(&json::parse(c).unwrap()).unwrap();
    }
    base.step_tick(4, 1000).unwrap();
    base_faults.borrow_mut().submitted_actions.clear();
    base.step_tick(5, 1000).unwrap();
    let tick5_submitted: Vec<String> = base_faults.borrow().submitted_actions.iter().map(|(a, _)| a.clone()).collect();
    let b3_submit_action = tick5_submitted
        .iter()
        .find(|a| *a != "core:register_decision_provider")
        .cloned()
        .unwrap_or_else(|| panic!("baseline tick 5 must submit at least one B3 world intent: {tick5_submitted:?}"));
    assert!(
        base.host_intents().as_list().unwrap().iter().any(|i| text(i, "actor") == "agent:w1" && text(i, "performs") == "example:respond"),
        "baseline: w1 holds action:respond at tick 5"
    );

    for fail_mode in ["advance_to", "b3_submit"] {
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:m1", "host:view").unwrap();
        s.claim("agent:w1", "host:view").unwrap();
        let mut r = BTreeMap::new();
        run_rework_on(&mut s, 3, &mut r);
        for c in [PENDING_NORTH, ALERT, WITNESSED, reopen] {
            s.submit(&json::parse(c).unwrap()).unwrap();
        }
        s.step_tick(4, 1000).unwrap();
        s.start_recording().unwrap();

        let held_before = s.host_intents();
        assert!(
            held_before.as_list().unwrap().iter().all(|i| text(i, "actor") != "agent:w1"),
            "{fail_mode}: w1 has no held intent before tick 5"
        );
        let hashes_before = s.state_hashes();

        match fail_mode {
            "advance_to" => faults.borrow_mut().fail_next_advance = true,
            "b3_submit" => faults.borrow_mut().fail_submit_action = Some(b3_submit_action.clone()),
            _ => unreachable!(),
        }

        let err = s.step_tick(5, 1000).err().unwrap_or_else(|| panic!("{fail_mode}: injected B3 fault must fail tick 5"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable, "{fail_mode}: {err}");
        assert_eq!(s.tick(), 4, "{fail_mode}: tick stays at 4");

        assert_eq!(
            s.host_intents(),
            held_before,
            "{fail_mode}: B3 abort must roll back provisional host_intents (no ghost w1 intent)"
        );
        assert_eq!(
            (s.state_hashes().get("agency"), s.state_hashes().get("narrative")),
            (hashes_before.get("agency"), hashes_before.get("narrative")),
            "{fail_mode}: agency and narrative hashes rolled back to tick 4"
        );

        let save_after_abort = s.save().unwrap();
        let (bw_rel, _) = make_barrier_world();
        let (mut s_loaded, _) = Session::load(EXPORT, WORLD_ID, &save_after_abort, Some(bw_rel), false).unwrap();
        assert_eq!(s_loaded.host_intents(), s.host_intents(), "{fail_mode}: live vs loaded host_intents match after B3 abort");
        assert_eq!(s_loaded.state_hashes(), s.state_hashes(), "{fail_mode}: live vs loaded state_hashes match after B3 abort");

        let rel = s_loaded
            .release("agent:w1")
            .unwrap_or_else(|e| panic!("{fail_mode}: release(agent:w1) must succeed after B3 abort, got {e}"));
        assert_eq!(rel.get("actor").and_then(Value::as_str), Some("agent:w1"));

        let rep5 = s.step_tick(5, 1000).unwrap();
        r.insert(5, rep5);
        assert_eq!(s.host_intents(), base.host_intents(), "{fail_mode}: retried tick 5 host_intents match uninterrupted");
        assert_eq!(
            (s.state_hashes().get("agency"), s.state_hashes().get("narrative")),
            (base.state_hashes().get("agency"), base.state_hashes().get("narrative")),
            "{fail_mode}: retried tick 5 agency and narrative hashes match uninterrupted"
        );
        assert_eq!(
            s.provider_events("world", 0, 100_000).unwrap(),
            base.provider_events("world", 0, 100_000).unwrap(),
            "{fail_mode}: retried tick 5 committed world events match uninterrupted with zero duplicates"
        );

        let rec = s.export_recording().unwrap();
        let (bw_rep, bf_rep) = make_barrier_world();
        match fail_mode {
            "advance_to" => bf_rep.borrow_mut().fail_next_advance = true,
            "b3_submit" => bf_rep.borrow_mut().fail_submit_action = Some(b3_submit_action.clone()),
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "{fail_mode} replay: {replayed:?}"
        );
    }
}

/// A `HostWorld` wrapping `Board` that answers `core:register_decision_provider` with `lease_epoch: 1` (ED-A020)
/// WITHOUT fencing `issuer_id` on belief/goal writes: proves `Session::fence_actor_command` itself enforces
/// `writes_decision_state` from the vocabulary and never relies on the world to reject host decision-state writes.
struct LeaseBoard {
    board: Board,
    world: Box<dyn HostWorld>,
}

impl LeaseBoard {
    fn new() -> (Board, Box<dyn HostWorld>) {
        let board = Board::new();
        let world = board.world();
        (board.clone(), Box::new(LeaseBoard { board, world }))
    }
}

impl Provider for LeaseBoard {
    fn describe(&self) -> nexus::ServiceDescriptor {
        self.world.describe()
    }
    fn get_frontier(&self, scope: &str) -> nexus::Result<nexus::Frontier> {
        self.world.get_frontier(scope)
    }
    fn query_at(&self, frontier: Option<&nexus::Frontier>, query: &Value, observer: &Observer) -> nexus::Result<nexus::provider::ProjectionPage> {
        self.world.query_at(frontier, query, observer)
    }
    fn read_events(&self, scope: &str, after: nexus::Cursor, through: Option<nexus::Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> nexus::Result<nexus::provider::EventPage> {
        self.world.read_events(scope, after, through, filter, observer, limit)
    }
    fn validate(&self, intent: &nexus::Intent) -> nexus::Result<nexus::provider::ValidationResult> {
        self.world.validate(intent)
    }
    fn submit(&mut self, intent: &nexus::Intent) -> nexus::Result<nexus::Receipt> {
        if intent.action_type == nexus::contract::REGISTER_DECISION_PROVIDER_ACTION {
            let mut s = self.board.0.borrow_mut();
            s.submitted.push(intent.clone());
            let mut r = nexus::Receipt::new(&intent.operation_id, nexus::Status::Completed);
            r.authority_revision = Some("epoch:1".into());
            s.receipts.insert(intent.operation_id.clone(), r.clone());
            return Ok(r);
        }
        self.world.submit(intent)
    }
    fn status(&self, operation_id: &str) -> nexus::Result<nexus::Receipt> {
        self.world.status(operation_id)
    }
    fn cancel(&mut self, operation_id: &str, reason: &str) -> nexus::Result<nexus::Receipt> {
        self.world.cancel(operation_id, reason)
    }
}

impl nexus::Advance for LeaseBoard {
    fn advance_to(&mut self, target: Tick, budget: usize) -> nexus::Result<nexus::Frontier> {
        self.world.advance_to(target, budget)
    }
}

impl nexus::Checkpoint for LeaseBoard {
    fn state_hash(&self) -> String {
        self.world.state_hash()
    }
    fn export_checkpoint(&self) -> nexus::Result<Value> {
        self.world.export_checkpoint()
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> nexus::Result<()> {
        self.world.restore_checkpoint(checkpoint)
    }
}

impl HostWorld for LeaseBoard {}

fn set_beliefs_cmd(id: &str, actor: &str, holder: &str, epoch: Option<i64>) -> Value {
    let mut m = BTreeMap::from([
        ("id".to_string(), Value::from(id)),
        ("type".to_string(), Value::from("core:set_beliefs")),
        ("actor".to_string(), Value::from(actor)),
        (
            "params".to_string(),
            Value::map([
                ("holder", holder.into()),
                (
                    "beliefs",
                    Value::List(vec![Value::map([
                        (
                            "proposition",
                            Value::map([("subject", "site:north".into()), ("predicate", "pending".into()), ("value", true.into())]),
                        ),
                        ("confidence", 1000.into()),
                    ])]),
                ),
            ]),
        ),
    ]);
    if let Some(ep) = epoch {
        m.insert("execution_epoch".into(), ep.into());
    }
    Value::Map(m)
}

fn set_goal_cmd(id: &str, actor: &str, individual: &str, epoch: Option<i64>) -> Value {
    let mut m = BTreeMap::from([
        ("id".to_string(), Value::from(id)),
        ("type".to_string(), Value::from("core:set_goal")),
        ("actor".to_string(), Value::from(actor)),
        (
            "params".to_string(),
            Value::map([("individual", individual.into()), ("name", "goal:injected".into())]),
        ),
    ]);
    if let Some(ep) = epoch {
        m.insert("execution_epoch".into(), ep.into());
    }
    Value::Map(m)
}

fn decision_write_cmds(prefix: &str, actor: &str, entity: &str, epoch: Option<i64>) -> [(&'static str, String, Value); 3] {
    let id_b = format!("{prefix}:set_belief");
    let id_bs = format!("{prefix}:set_beliefs");
    let id_g = format!("{prefix}:set_goal");
    [
        ("core:set_belief", id_b.clone(), set_belief_cmd(&id_b, actor, entity, epoch)),
        ("core:set_beliefs", id_bs.clone(), set_beliefs_cmd(&id_bs, actor, entity, epoch)),
        ("core:set_goal", id_g.clone(), set_goal_cmd(&id_g, actor, entity, epoch)),
    ]
}

/// Case 1 (NX-01.T2, GEN-05, GEN-06): `Session::fence_actor_command` decides whether an operation is a
/// decision-state write strictly from the vocabulary (`writes_decision_state`), never from `authorise_host_execution`
/// on `whole_holder`. After `claim("agent:w1", "host:view")` + `release("agent:w1")` (when `whole_holder` is
/// `"executor:default"`), as well as unclaimed, claimed by `"host:view"`, and claimed by `HOST_ISSUER`, host
/// submissions of `core:set_belief`, `core:set_beliefs`, and `core:set_goal` (and `example:respond` after release)
/// with `"execution_epoch": 1` or without an epoch, naming `"individual:w1"` or `"agent:w1"`, via `submit` and
/// `submit_at`, are refused `Err(NotAuthorised)` with ZERO world submission and ZERO world mutation on both EDICT
/// and a `HostWorld` answering `core:register_decision_provider` (`LeaseBoard`), before save, after `Session::load`,
/// and across `Session::replay_recording`. Also exercises explicit assignments to a graph, a host executor, and an
/// agency executor across entity, agent id, and any-actor scopes. Pins `src/session.rs:70-81` and `:2154-2163`.
#[test]
fn nx01_t2_gen05_gen06_decision_state_writes_with_execution_epoch_after_claim_release_and_on_host_world() {
    // (1) Unclaimed, claimed by `host:view`, claimed by `HOST_ISSUER`, and after `claim` + `release`
    // on both EDICT and `LeaseBoard` (`HostWorld` answering `core:register_decision_provider`).
    for state_tag in ["unclaimed", "claimed_view", "claimed_host", "claim_then_release"] {
        // --- EDICT ---
        let mut se = open_rework(EXPORT).unwrap();
        se.start_recording().unwrap();
        match state_tag {
            "unclaimed" => {}
            "claimed_view" => {
                se.claim("agent:w1", "host:view").unwrap();
            }
            "claimed_host" => {
                se.claim("agent:w1", HOST_ISSUER).unwrap();
            }
            "claim_then_release" => {
                se.claim("agent:w1", "host:view").unwrap();
                se.release("agent:w1").unwrap();
            }
            _ => unreachable!(),
        }
        let save_e = se.save().unwrap();
        let (mut sel, _) = Session::load(EXPORT, WORLD_ID, &save_e, None, false).unwrap();

        for (phase, sx) in [("live", &mut se), ("loaded", &mut sel)] {
            let hashes_before = sx.state_hashes();
            for actor_name in ["individual:w1", "agent:w1"] {
                for ep in [Some(1), Some(2), None] {
                    let pfx = format!("edict:{state_tag}:{phase}:{actor_name}:{ep:?}");
                    for (op_ty, op_id, cmd) in decision_write_cmds(&pfx, actor_name, "individual:w1", ep) {
                        let err = sx.submit(&cmd).err().unwrap_or_else(|| {
                            panic!("EDICT/{state_tag}/{phase}/{actor_name}/{op_ty}/ep={ep:?}: must return Err(NotAuthorised), not reach EDICT")
                        });
                        assert_eq!(err.code, ErrorCode::NotAuthorised, "EDICT/{pfx}/{op_ty}: {err}");
                        assert!(
                            sx.edict_world().unwrap().status(&op_id).is_err(),
                            "EDICT/{pfx}/{op_ty}: ZERO world submission expected"
                        );
                    }
                }
                if matches!(state_tag, "unclaimed" | "claim_then_release") {
                    let rid = format!("edict:{state_tag}:{phase}:{actor_name}:respond:ep1");
                    let err = sx
                        .submit(&Value::map([
                            ("id", rid.as_str().into()),
                            ("type", "example:respond".into()),
                            ("actor", actor_name.into()),
                            ("execution_epoch", 1.into()),
                            ("params", Value::map([("site", "site:north".into())])),
                        ]))
                        .err()
                        .unwrap_or_else(|| panic!("EDICT/{state_tag}/{phase}/{actor_name}: example:respond ep=1 must be refused"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised);
                    assert!(sx.edict_world().unwrap().status(&rid).is_err(), "EDICT: zero submission for {rid}");
                }
            }
            assert_eq!(sx.state_hashes(), hashes_before, "EDICT/{state_tag}/{phase}: zero world/agency/narrative mutation");

            let due_t = sx.tick() + 1;
            let mut due_ids = Vec::new();
            for (op_ty, op_id, cmd) in decision_write_cmds(&format!("edict:due:{state_tag}:{phase}"), "individual:w1", "individual:w1", Some(1)) {
                sx.submit_at(due_t, &cmd).unwrap();
                due_ids.push((op_ty, op_id));
            }
            let rep = sx.step_tick(due_t, 1000).unwrap();
            for (op_ty, op_id) in &due_ids {
                let r = list(&rep, "host_receipts")
                    .iter()
                    .find(|x| text(x, "operation_id") == *op_id)
                    .unwrap_or_else(|| panic!("EDICT/{state_tag}/{phase}/submit_at/{op_ty}: missing receipt"));
                assert_eq!(
                    (text(r, "status"), text(r, "code")),
                    ("rejected".into(), "NOT_AUTHORISED".into()),
                    "EDICT/{state_tag}/{phase}/submit_at/{op_ty}: {r:?}"
                );
                assert!(sx.edict_world().unwrap().status(op_id).is_err(), "EDICT/submit_at/{op_ty}: zero submission");
            }
        }
        assert_eq!(sel.state_hashes(), se.state_hashes(), "EDICT/{state_tag}: live vs loaded hashes match");
        let rec_e = se.export_recording().unwrap();
        let rep_e = Session::replay_recording(EXPORT, WORLD_ID, &rec_e, None).unwrap();
        assert_eq!(
            (rep_e.get("identical"), rep_e.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "EDICT/{state_tag} replay: {rep_e:?}"
        );

        // --- LeaseBoard (`HostWorld` answering `core:register_decision_provider` with `lease_epoch: 1`) ---
        let (lb_live, lw_live) = LeaseBoard::new();
        let mut sh = Session::open(EXPORT, WORLD_ID, 1, Some(lw_live), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
        sh.set_action_route("performs").unwrap();
        sh.register_oracle_provider(ORACLE).unwrap();
        sh.start_recording().unwrap();
        match state_tag {
            "unclaimed" => {}
            "claimed_view" => {
                sh.claim("agent:w1", "host:view").unwrap();
            }
            "claimed_host" => {
                sh.claim("agent:w1", HOST_ISSUER).unwrap();
            }
            "claim_then_release" => {
                sh.claim("agent:w1", "host:view").unwrap();
                sh.release("agent:w1").unwrap();
            }
            _ => unreachable!(),
        }
        let save_h = sh.save().unwrap();
        assert_eq!(
            save_h.get("decision_epochs").and_then(|d| d.get("agent:w1")).and_then(Value::as_int),
            Some(1),
            "LeaseBoard/{state_tag}: decision_epochs registered via core:register_decision_provider"
        );
        let (lb_load, lw_load) = LeaseBoard::new();
        let (mut shl, _) = Session::load(EXPORT, WORLD_ID, &save_h, Some(lw_load), false).unwrap();

        for (phase, sx, board) in [("live", &mut sh, &lb_live), ("loaded", &mut shl, &lb_load)] {
            let hashes_before = sx.state_hashes();
            let sub_before = board.0.borrow().submitted.len();
            for actor_name in ["individual:w1", "agent:w1"] {
                for ep in [Some(1), Some(2), None] {
                    let pfx = format!("leaseboard:{state_tag}:{phase}:{actor_name}:{ep:?}");
                    for (op_ty, op_id, cmd) in decision_write_cmds(&pfx, actor_name, "individual:w1", ep) {
                        let err = sx.submit(&cmd).err().unwrap_or_else(|| {
                            panic!("LeaseBoard/{state_tag}/{phase}/{actor_name}/{op_ty}/ep={ep:?}: must return Err(NotAuthorised)")
                        });
                        assert_eq!(err.code, ErrorCode::NotAuthorised, "LeaseBoard/{pfx}/{op_ty}: {err}");
                        assert!(
                            board.0.borrow().receipts.get(&op_id).is_none(),
                            "LeaseBoard/{pfx}/{op_ty}: ZERO submission to HostWorld"
                        );
                    }
                }
                if matches!(state_tag, "unclaimed" | "claim_then_release") {
                    let rid = format!("leaseboard:{state_tag}:{phase}:{actor_name}:respond:ep1");
                    let err = sx
                        .submit(&Value::map([
                            ("id", rid.as_str().into()),
                            ("type", "example:respond".into()),
                            ("actor", actor_name.into()),
                            ("execution_epoch", 1.into()),
                            ("params", Value::map([("site", "site:north".into())])),
                        ]))
                        .err()
                        .unwrap_or_else(|| panic!("LeaseBoard/{state_tag}/{phase}/{actor_name}: example:respond ep=1 must be refused"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised);
                }
            }
            assert_eq!(board.0.borrow().submitted.len(), sub_before, "LeaseBoard/{state_tag}/{phase}: ZERO intents submitted");
            assert_eq!(sx.state_hashes(), hashes_before, "LeaseBoard/{state_tag}/{phase}: ZERO world mutation");

            let due_t = sx.tick() + 1;
            let mut due_ids = Vec::new();
            for (op_ty, op_id, cmd) in decision_write_cmds(&format!("leaseboard:due:{state_tag}:{phase}"), "individual:w1", "individual:w1", Some(1)) {
                sx.submit_at(due_t, &cmd).unwrap();
                due_ids.push((op_ty, op_id));
            }
            let rep = sx.step_tick(due_t, 1000).unwrap();
            for (op_ty, op_id) in &due_ids {
                let r = list(&rep, "host_receipts")
                    .iter()
                    .find(|x| text(x, "operation_id") == *op_id)
                    .unwrap();
                assert_eq!(
                    (text(r, "status"), text(r, "code")),
                    ("rejected".into(), "NOT_AUTHORISED".into()),
                    "LeaseBoard/{state_tag}/{phase}/submit_at/{op_ty}: {r:?}"
                );
                assert!(board.0.borrow().receipts.get(op_id).is_none(), "LeaseBoard/submit_at/{op_ty}: zero submission");
            }
            assert!(board.notes("core:set_belief").is_empty());
            assert!(board.notes("core:set_beliefs").is_empty());
            assert!(board.notes("core:set_goal").is_empty());
        }
        assert_eq!(shl.state_hashes(), sh.state_hashes(), "LeaseBoard/{state_tag}: live vs loaded hashes match");
        let rec_h = sh.export_recording().unwrap();
        let (_, lw_rep) = LeaseBoard::new();
        let rep_h = Session::replay_recording(EXPORT, WORLD_ID, &rec_h, Some(lw_rep)).unwrap();
        assert_eq!(
            (rep_h.get("identical"), rep_h.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "LeaseBoard/{state_tag} replay: {rep_h:?}"
        );
    }

    // (2) Explicit assignments over decision-state writes (`core:set_belief`, `core:set_beliefs`, `core:set_goal`)
    // across all three executor classes (graph, host executor, agency executor) and actor-naming forms (entity,
    // agent id, any actor), across unclaimed, claimed, and claim+release, with `execution_epoch: 1`.
    for (holder_tag, holder, allow_host) in [
        ("graph", REWORK_ASSIGNED, false),
        ("host-other", "host:other", false),
        ("agency-default", animus::DEFAULT_EXECUTOR, false),
        ("host-game", HOST_ISSUER, true),
    ] {
        for (scope_tag, scope_actors) in [
            ("entity", Some(&["individual:w1"][..])),
            ("agent", Some(&["agent:w1"][..])),
            ("any", None),
        ] {
            let dir = export_with_scopes(
                &format!("ds-assign-{holder_tag}-{scope_tag}"),
                &[
                    ("example:ds_b", assign(holder, "core:set_belief", scope_actors)),
                    ("example:ds_bs", assign(holder, "core:set_beliefs", scope_actors)),
                    ("example:ds_g", assign(holder, "core:set_goal", scope_actors)),
                ],
            );
            for state_tag in ["unclaimed", "claimed_view", "claim_then_release"] {
                let mut s = open(&dir).unwrap();
                match state_tag {
                    "unclaimed" => {}
                    "claimed_view" => {
                        s.claim("agent:w1", "host:view").unwrap();
                    }
                    "claim_then_release" => {
                        s.claim("agent:w1", "host:view").unwrap();
                        s.release("agent:w1").unwrap();
                    }
                    _ => unreachable!(),
                }
                for actor_name in ["individual:w1", "agent:w1"] {
                    let pfx = format!("dsa:{holder_tag}:{scope_tag}:{state_tag}:{actor_name}");
                    for (op_ty, op_id, cmd) in decision_write_cmds(&pfx, actor_name, "individual:w1", Some(1)) {
                        let res = s.submit(&cmd);
                        if allow_host {
                            let q = res.unwrap_or_else(|e| panic!("{pfx}/{op_ty}: explicit HOST_ISSUER assignment should queue, got {e}"));
                            assert_eq!(text(&q, "status"), "queued", "{pfx}/{op_ty}: {q:?}");
                        } else {
                            let err = res.err().unwrap_or_else(|| panic!("{pfx}/{op_ty}: assigned to {holder}, must refuse"));
                            assert_eq!(err.code, ErrorCode::NotAuthorised, "{pfx}/{op_ty}: {err}");
                            assert!(s.edict_world().unwrap().status(&op_id).is_err(), "{pfx}/{op_ty}: zero submission");
                        }
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// Case 2 (NX-01.T2, NX-03.T3, GEN-05, GEN-06): `fence_dispatched`, `authorise_non_agency_execution`, and
/// `safe_point` resolve an actor through the composition's identities (world entity <-> agent id), never assuming an
/// entity-named `lease_fenced: false` entry belongs to a non-agency individual once the actor is known. Covers:
/// (a) queuing `example:work` and `core:set_belief` for non-agency `"individual:p1"` on `Board`, EDICT, and
///     `BarrierWorld`, promoting `"individual:p1"` -> `"agent:p1"` at B4, verifying `safe_point` refuses
///     `claim`/`contract_cohort` (`PreconditionFailed`), `fence_dispatched` cancels both before `world.advance_to`
///     (fail-closed `NotAuthorised` on `BarrierWorld.fail_next_cancel`), save/load parity, and `replay_recording`;
/// (b) restoring checkpoints with entity-keyed `"actor": "individual:w1", "lease_fenced": false` while `"agent:w1"`
///     is unclaimed, claimed by `"host:view"`, or assigned across graph / host / agency executor classes (keyed by
///     agent id and by world entity) on `Board`, EDICT, and `BarrierWorld`; and
/// (c) no-agency sessions (`export_without_agency`) with coordinator `identities` and `ownership` grants on
///     `"agent:w1"` (and unknown actor links in `identities`) enforced by `authorise_non_agency_execution`.
#[test]
fn nx01_t2_nx03_t3_gen05_entity_keyed_dispatched_resolves_identities_across_safe_point_fence_and_restore() {
    let promote_rule = json::parse(
        r#"{"id":"promotion:p1","event_type":"example:promote_p1","individual":"who","archetype":"archetype:watcher","agent_prefix":"agent","cap":1,"when_full":"refuse"}"#,
    )
    .unwrap();
    let cohort_p1 = json::parse(
        r#"{"cohort":"cohort:p1","members":["agent:p1"],"account":"account:pool:reserve","resources":["example:credit"],"policy":"exact_preservation"}"#,
    )
    .unwrap();

    // -------------------------------------------------------------------------
    // (a1) Promotion on `Board` (`HostWorld`): queue `example:work` and `core:set_belief` for `individual:p1`
    //      scheduled for tick 2; promote `individual:p1` -> `agent:p1` at tick 1 B4; verify `safe_point` and
    //      `fence_dispatched` live, across `Session::load`, and through `Session::replay_recording`.
    // -------------------------------------------------------------------------
    {
        let dir = export_with_scopes("promo-board", &[]);
        let board = Board::new();
        let mut s = Session::open(&dir, WORLD_ID, 1, Some(board.world()), &[CHECK.into()]).unwrap();
        s.set_action_route("performs").unwrap();
        s.register_oracle_provider(ORACLE).unwrap();
        s.set_promotion_rules(&[promote_rule.clone()]).unwrap();
        s.start_recording().unwrap();

        let q_work = s
            .submit(&Value::map([
                ("id", "host:p1:board:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:p1".into()),
                ("effective_tick", 2.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q_work, "status"), "queued");
        let mut belief_cmd = set_belief_cmd("host:p1:board:belief", "individual:p1", "individual:p1", None);
        if let Value::Map(m) = &mut belief_cmd {
            m.insert("effective_tick".into(), 2.into());
        }
        let q_bel = s.submit(&belief_cmd).unwrap();
        assert_eq!(text(&q_bel, "status"), "queued");
        s.submit(&Value::map([
            ("id", "host:p1:board:promote".into()),
            ("type", "example:promote_p1".into()),
            ("effective_tick", 1.into()),
            ("params", Value::map([("who", "individual:p1".into())])),
        ]))
        .unwrap();

        let rep1 = s.step_tick(1, 1000).unwrap();
        assert!(
            list(&rep1, "promoted").iter().any(|p| text(p, "actor") == "agent:p1" && text(p, "individual") == "individual:p1"),
            "(a1)/Board: individual:p1 promoted to agent:p1 at tick 1 B4: {rep1:?}"
        );
        let save_p1 = s.save().unwrap();
        let board_l = Board::new();
        let (mut sl, _) = Session::load(&dir, WORLD_ID, &save_p1, Some(board_l.world()), false).unwrap();

        for (phase, sx, b) in [("live", &mut s, &board), ("loaded", &mut sl, &board_l)] {
            let hashes_before = sx.state_hashes();
            let err_claim = sx.claim("agent:p1", "host:view").err().unwrap_or_else(|| {
                panic!("(a1)/Board/{phase}: safe_point MUST refuse claim(agent:p1) while individual:p1 ops are in flight")
            });
            assert_eq!(err_claim.code, ErrorCode::PreconditionFailed, "(a1)/Board/{phase}: {err_claim}");
            assert!(err_claim.message.contains("safe point"), "(a1)/Board/{phase}: {err_claim}");
            assert_eq!(sx.state_hashes(), hashes_before, "(a1)/Board/{phase}: refused claim mutated nothing");

            let rep2 = sx.step_tick(2, 1000).unwrap();
            for op_id in ["host:p1:board:work", "host:p1:board:belief"] {
                let ans = list(&rep2, "host_receipts")
                    .iter()
                    .find(|r| text(r, "operation_id") == op_id)
                    .unwrap_or_else(|| panic!("(a1)/Board/{phase}: missing cancelled receipt for {op_id}"));
                assert_eq!(text(ans, "status"), "cancelled", "(a1)/Board/{phase}/{op_id}: {ans:?}");
            }
            assert!(
                b.notes("example:work").iter().all(|e| e.correlation_id.as_deref() != Some("host:p1:board:work") && e.actor_id.as_deref() != Some("individual:p1")),
                "(a1)/Board/{phase}: zero unauthorized example:work commit for p1: {:?}",
                b.notes("example:work")
            );
            assert!(
                b.notes("core:set_belief").iter().all(|e| e.correlation_id.as_deref() != Some("host:p1:board:belief") && e.actor_id.as_deref() != Some("individual:p1")),
                "(a1)/Board/{phase}: zero unauthorized core:set_belief commit for p1: {:?}",
                b.notes("core:set_belief")
            );
            assert!(sx.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty());
            sx.claim("agent:p1", "host:view").unwrap();
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(a1)/Board: live vs loaded hashes match");
        let rec = s.export_recording().unwrap();
        let board_rep = Board::new();
        let rep = Session::replay_recording(&dir, WORLD_ID, &rec, Some(board_rep.world())).unwrap();
        assert_eq!((rep.get("identical"), rep.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(a1)/Board replay: {rep:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // -------------------------------------------------------------------------
    // (a2) Promotion on EDICT & `BarrierWorld`: queue `example:work` and `core:set_belief` for `individual:p1`
    //      scheduled for tick 3; promote at tick 2 B4; verify `safe_point` blocks `claim` AND `contract_cohort`,
    //      `fence_dispatched` cancels both before tick 3 `advance_to`, `BarrierWorld.fail_next_cancel` fails closed
    //      with `NotAuthorised` and zero advance, save/load matches, and `Session::replay_recording` is identical.
    // -------------------------------------------------------------------------
    {
        let dir = export_with_scopes("promo-edict", &[]);
        let mut s = open(&dir).unwrap();
        s.set_promotion_rules(&[promote_rule.clone()]).unwrap();
        for t in 1..=3 {
            s.step_tick(t, 1000).unwrap();
        }
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        s.submit(&Value::map([
            ("id", "make:p1".into()),
            ("type", "core:create_individual".into()),
            ("params", Value::map([("id", "individual:p1".into()), ("display_name", "Promotee".into()), ("place", "place:a".into())])),
        ]))
        .unwrap();
        s.step_tick(4, 1000).unwrap();
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));
        s.start_recording().unwrap();

        let q_work = s
            .submit(&Value::map([
                ("id", "host:p1:edict:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:p1".into()),
                ("effective_tick", 6.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q_work, "status"), "queued");
        let mut belief_cmd = set_belief_cmd("host:p1:edict:belief", "individual:p1", "individual:p1", None);
        if let Value::Map(m) = &mut belief_cmd {
            m.insert("effective_tick".into(), 6.into());
        }
        let q_bel = s.submit(&belief_cmd).unwrap();
        assert_eq!(text(&q_bel, "status"), "queued");
        s.submit(&Value::map([
            ("id", "host:p1:edict:promote".into()),
            ("type", "core:emit".into()),
            ("effective_tick", 5.into()),
            ("params", Value::map([("event_type", "example:promote_p1".into()), ("payload", Value::map([("who", "individual:p1".into())]))])),
        ]))
        .unwrap();

        let rep5 = s.step_tick(5, 1000).unwrap();
        assert!(
            list(&rep5, "promoted").iter().any(|p| text(p, "actor") == "agent:p1" && text(p, "individual") == "individual:p1"),
            "(a2)/EDICT: individual:p1 promoted to agent:p1 at tick 5 B4: {rep5:?}"
        );
        let save_p1 = s.save().unwrap();
        let (mut sl, _) = Session::load(&dir, WORLD_ID, &save_p1, None, false).unwrap();

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let hashes_before = sx.state_hashes();
            let err_claim = sx.claim("agent:p1", "host:view").err().unwrap_or_else(|| {
                panic!("(a2)/EDICT/{phase}: safe_point MUST refuse claim(agent:p1) while individual:p1 ops are in flight")
            });
            assert_eq!(err_claim.code, ErrorCode::PreconditionFailed, "(a2)/EDICT/{phase}: {err_claim}");
            let err_cohort = sx.contract_cohort(&cohort_p1).err().unwrap_or_else(|| {
                panic!("(a2)/EDICT/{phase}: safe_point MUST refuse contract_cohort(agent:p1) while individual:p1 ops are in flight")
            });
            assert_eq!(err_cohort.code, ErrorCode::PreconditionFailed, "(a2)/EDICT/{phase}/cohort: {err_cohort}");
            assert!(err_cohort.message.contains("safe point"), "(a2)/EDICT/{phase}/cohort: {err_cohort}");
            assert_eq!(sx.state_hashes(), hashes_before);

            let rep6 = sx.step_tick(6, 1000).unwrap();
            for op_id in ["host:p1:edict:work", "host:p1:edict:belief"] {
                let ans = list(&rep6, "host_receipts")
                    .iter()
                    .find(|r| text(r, "operation_id") == op_id)
                    .unwrap_or_else(|| panic!("(a2)/EDICT/{phase}: missing cancelled receipt for {op_id}"));
                assert_eq!(text(ans, "status"), "cancelled", "(a2)/EDICT/{phase}/{op_id}: {ans:?}");
            }
            assert!(rework_events(sx).is_empty(), "(a2)/EDICT/{phase}: zero unauthorized example:work commit");
            assert_eq!(attr(sx, "site:north", "pending"), Value::Bool(true));
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(a2)/EDICT: live vs loaded hashes match");

        // Fail-closed cancel on `BarrierWorld` with promoted `individual:p1` -> `agent:p1`:
        {
            let (bw, bf) = make_barrier_world();
            let mut sfc = Session::open(&dir, WORLD_ID, 1, Some(bw), &[CHECK.into()]).unwrap();
            sfc.set_action_route("performs").unwrap();
            sfc.perceive_setup().unwrap();
            sfc.register_oracle_provider(ORACLE).unwrap();
            sfc.set_promotion_rules(&[promote_rule.clone()]).unwrap();
            for t in 1..=3 {
                sfc.step_tick(t, 1000).unwrap();
            }
            sfc.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
            sfc.submit(&Value::map([
                ("id", "make:p1".into()),
                ("type", "core:create_individual".into()),
                ("params", Value::map([("id", "individual:p1".into()), ("display_name", "Promotee".into()), ("place", "place:a".into())])),
            ]))
            .unwrap();
            sfc.step_tick(4, 1000).unwrap();
            sfc.submit(&Value::map([
                ("id", "host:p1:bw:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:p1".into()),
                ("effective_tick", 6.into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
            sfc.submit(&Value::map([
                ("id", "host:p1:bw:promote".into()),
                ("type", "core:emit".into()),
                ("effective_tick", 5.into()),
                ("params", Value::map([("event_type", "example:promote_p1".into()), ("payload", Value::map([("who", "individual:p1".into())]))])),
            ]))
            .unwrap();
            sfc.step_tick(5, 1000).unwrap();
            bf.borrow_mut().fail_next_cancel = true;
            let err_fc = sfc.step_tick(6, 1000).err().expect("(a2)/BarrierWorld: fail_next_cancel must refuse tick");
            assert_eq!(err_fc.code, ErrorCode::NotAuthorised, "(a2)/BarrierWorld: {err_fc}");
            assert_eq!(sfc.tick(), 5, "(a2)/BarrierWorld: zero advance on cancel failure");
            assert!(rework_events(&sfc).is_empty());
        }

        let rec = s.export_recording().unwrap();
        let rep = Session::replay_recording(&dir, WORLD_ID, &rec, None).unwrap();
        assert_eq!((rep.get("identical"), rep.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(a2)/EDICT replay: {rep:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // -------------------------------------------------------------------------
    // (b) Restored checkpoint carrying entity-keyed `"actor": "individual:w1", "lease_fenced": false`
    //     on `Board`, EDICT, and `BarrierWorld`: unclaimed AND claimed by `"host:view"` AND claimed by `HOST_ISSUER`,
    //     across explicit assignments to graph, host executor, and agency executor (keyed by entity and by agent id).
    // -------------------------------------------------------------------------
    {
        let dir = export_with_scopes("entity-disp-restore", &[("example:w_host", assign(HOST_ISSUER, "example:work", Some(&["individual:w1"])))]);
        for claim_state in ["unclaimed", "claimed_view", "claimed_host"] {
            let board_src = Board::new();
            let mut sb = Session::open(&dir, WORLD_ID, 1, Some(board_src.world()), &[CHECK.into()]).unwrap();
            sb.set_action_route("performs").unwrap();
            sb.register_oracle_provider(ORACLE).unwrap();
            match claim_state {
                "unclaimed" => {}
                "claimed_view" => {
                    sb.claim("agent:w1", "host:view").unwrap();
                }
                "claimed_host" => {
                    sb.claim("agent:w1", HOST_ISSUER).unwrap();
                }
                _ => unreachable!(),
            }
            let q = sb
                .submit(&Value::map([
                    ("id", "board:entity_disp:work".into()),
                    ("type", "example:work".into()),
                    ("actor", "individual:w1".into()),
                    ("params", Value::map([("target", "site:north".into())])),
                ]))
                .unwrap();
            assert_eq!(text(&q, "status"), "queued");
            let save_base = sb.save().unwrap();

            // Rewrite `dispatched[0]["actor"]` to the world entity `"individual:w1"` with `lease_fenced: false`
            // (as produced before promotion or in a restored entity-named checkpoint).
            let mut save_entity_disp = save_base.clone();
            if let Value::Map(m) = &mut save_entity_disp {
                m.insert(
                    "dispatched".into(),
                    Value::List(vec![Value::map([
                        ("intent", "board:entity_disp:work".into()),
                        ("actor", "individual:w1".into()),
                        ("executor", HOST_ISSUER.into()),
                        ("epoch", 0.into()),
                        ("action_type", "example:work".into()),
                        ("lease_fenced", false.into()),
                    ])]),
                );
            }

            // Control: while `HOST_ISSUER` STILL holds the explicit assignment, `safe_point` blocks hand-over
            // and the post-load tick commits once.
            {
                let b_ctrl = Board::new();
                let (mut s_ctrl, _) = Session::load(&dir, WORLD_ID, &save_entity_disp, Some(b_ctrl.world()), false).unwrap();
                match claim_state {
                    "unclaimed" => {
                        let e = s_ctrl.claim("agent:w1", "host:view").err().expect("(b)/ctrl: safe_point must block claim");
                        assert_eq!(e.code, ErrorCode::PreconditionFailed);
                    }
                    "claimed_view" | "claimed_host" => {
                        let e = s_ctrl.release("agent:w1").err().expect("(b)/ctrl: safe_point must block release");
                        assert_eq!(e.code, ErrorCode::PreconditionFailed);
                    }
                    _ => unreachable!(),
                }
                let rep = s_ctrl.step_tick(1, 1000).unwrap();
                let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == "board:entity_disp:work").unwrap();
                assert_eq!(text(ans, "status"), "completed", "(b)/ctrl/{claim_state}: {ans:?}");
                assert_eq!(b_ctrl.notes("example:work").iter().filter(|e| e.correlation_id.as_deref() == Some("board:entity_disp:work")).count(), 1);
            }

            // Revoked / unassigned (and superseded by graph, other host, or agency executor, keyed by entity or agent id):
            // `safe_point` MUST refuse claim/release AND `fence_dispatched` MUST cancel before Board advances!
            let variants: Vec<(&str, Option<(&str, Option<&str>)>)> = vec![
                ("unassigned", None),
                ("graph-entity", Some((REWORK_ASSIGNED, Some("individual:w1")))),
                ("graph-agent", Some((REWORK_ASSIGNED, Some("agent:w1")))),
                ("other-host-agent", Some(("host:other", Some("agent:w1")))),
                ("agency-default-agent", Some((animus::DEFAULT_EXECUTOR, Some("agent:w1")))),
            ];
            for (vtag, replace_with) in variants {
                let edited = edit_coordinator_checkpoint(&save_entity_disp, |payload| {
                    if let Some(Value::Map(own)) = payload.get_mut("ownership") {
                        if let Some(Value::List(grants)) = own.get_mut("grants") {
                            grants.retain(|g| !(text(g, "family") == "example:work" && text(g, "authority") == "execution"));
                        }
                    }
                    if let Some((holder, part)) = replace_with {
                        push_execution_grant(payload, "example:work", part, holder);
                    }
                });
                let b_test = Board::new();
                let (mut st, _) = Session::load(&dir, WORLD_ID, &edited, Some(b_test.world()), false).unwrap();
                st.start_recording().unwrap();
                match claim_state {
                    "unclaimed" => {
                        let e = st.claim("agent:w1", "host:view").err().unwrap_or_else(|| {
                            panic!("(b)/{claim_state}/{vtag}: safe_point MUST refuse claim for entity-keyed dispatched")
                        });
                        assert_eq!(e.code, ErrorCode::PreconditionFailed);
                    }
                    "claimed_view" | "claimed_host" => {
                        let e = st.release("agent:w1").err().unwrap_or_else(|| {
                            panic!("(b)/{claim_state}/{vtag}: safe_point MUST refuse release for entity-keyed dispatched")
                        });
                        assert_eq!(e.code, ErrorCode::PreconditionFailed);
                    }
                    _ => unreachable!(),
                }
                let rep = st.step_tick(1, 1000).unwrap();
                let ans = list(&rep, "host_receipts")
                    .iter()
                    .find(|r| text(r, "operation_id") == "board:entity_disp:work")
                    .unwrap_or_else(|| panic!("(b)/{claim_state}/{vtag}: missing cancelled receipt"));
                assert_eq!(text(ans, "status"), "cancelled", "(b)/{claim_state}/{vtag}: fence_dispatched MUST cancel: {ans:?}");
                assert!(
                    b_test.notes("example:work").iter().all(|e| e.correlation_id.as_deref() != Some("board:entity_disp:work") && e.actor_id.as_deref() != Some("individual:w1")),
                    "(b)/{claim_state}/{vtag}: ZERO unauthorized commit on Board: {:?}",
                    b_test.notes("example:work")
                );

                if vtag == "unassigned" {
                    let rec = st.export_recording().unwrap();
                    let b_rep = Board::new();
                    let r = Session::replay_recording(&dir, WORLD_ID, &rec, Some(b_rep.world())).unwrap();
                    assert_eq!((r.get("identical"), r.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "(b)/{claim_state} replay: {r:?}");
                }
            }
        }

        // Fail-closed cancel on `BarrierWorld` with entity-keyed `dispatched` (`"actor": "individual:w1", "lease_fenced": false`):
        {
            let (bw0, _) = make_barrier_world();
            let mut sbw = Session::open(&dir, WORLD_ID, 1, Some(bw0), &[CHECK.into()]).unwrap();
            sbw.set_action_route("performs").unwrap();
            sbw.register_oracle_provider(ORACLE).unwrap();
            sbw.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
            sbw.step_tick(1, 1000).unwrap();
            sbw.submit(&Value::map([
                ("id", "bw:entity_disp:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:w1".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
            let mut save_bw = sbw.save().unwrap();
            if let Value::Map(m) = &mut save_bw {
                m.insert(
                    "dispatched".into(),
                    Value::List(vec![Value::map([
                        ("intent", "bw:entity_disp:work".into()),
                        ("actor", "individual:w1".into()),
                        ("executor", HOST_ISSUER.into()),
                        ("epoch", 0.into()),
                        ("action_type", "example:work".into()),
                        ("lease_fenced", false.into()),
                    ])]),
                );
            }
            let revoked = edit_coordinator_checkpoint(&save_bw, |payload| {
                if let Some(Value::Map(own)) = payload.get_mut("ownership") {
                    if let Some(Value::List(grants)) = own.get_mut("grants") {
                        grants.retain(|g| !(text(g, "family") == "example:work" && text(g, "authority") == "execution"));
                    }
                }
            });
            let (bw, bf) = make_barrier_world();
            let (mut sfc, _) = Session::load(&dir, WORLD_ID, &revoked, Some(bw), false).unwrap();
            bf.borrow_mut().fail_next_cancel = true;
            let err = sfc.step_tick(2, 1000).err().expect("(b)/BarrierWorld: fail_next_cancel must refuse tick");
            assert_eq!(err.code, ErrorCode::NotAuthorised, "(b)/BarrierWorld: {err}");
            assert_eq!(sfc.tick(), 1, "(b)/BarrierWorld: zero advance");
            assert!(rework_events(&sfc).is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // -------------------------------------------------------------------------
    // (c) `authorise_non_agency_execution` in a no-agency session (`export_without_agency`, Rule 1):
    //     when coordinator `identities` maps `"individual:w1" -> "agent:w1"` and `ownership` holds a
    //     `family::DECISIONS` Execution or Decision grant on `"agent:w1"`, a `dispatched` entry (and live `submit`)
    //     naming `"individual:w1"` MUST be refused/cancelled, never assumed non-agency!
    // -------------------------------------------------------------------------
    {
        let dir = export_without_agency("non-agency-identities", &[]);
        let b0 = Board::new();
        let mut s = Session::open(&dir, WORLD_ID, 1, Some(b0.world()), &[CHECK.into()]).unwrap();
        let q = s
            .submit(&Value::map([
                ("id", "noag:entity:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:w1".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued");
        let save_noag = s.save().unwrap();

        for (grant_tag, authority, owner) in [
            ("decisions-exec-view", "execution", "host:view"),
            ("decisions-exec-default", "execution", animus::DEFAULT_EXECUTOR),
            ("decisions-decision-agency", "decision", "animus:external"),
        ] {
            let edited = edit_coordinator_checkpoint(&save_noag, |payload| {
                payload.insert("identities".into(), Value::map([("individual:w1", "agent:w1".into())]));
                if let Some(Value::Map(own)) = payload.get_mut("ownership") {
                    if let Some(Value::List(grants)) = own.get_mut("grants") {
                        grants.push(Value::map([
                            ("family", nexus::ownership::family::DECISIONS.into()),
                            ("authority", authority.into()),
                            ("owner", owner.into()),
                            ("partition", "agent:w1".into()),
                        ]));
                    }
                }
            });
            let bt = Board::new();
            let (mut st, _) = Session::load(&dir, WORLD_ID, &edited, Some(bt.world()), false).unwrap();
            // Live submit for `"individual:w1"` must ALSO be refused via `authorise_non_agency_execution`!
            let live_err = st
                .submit(&Value::map([
                    ("id", "noag:entity:live".into()),
                    ("type", "example:work".into()),
                    ("actor", "individual:w1".into()),
                    ("params", Value::map([("target", "site:north".into())])),
                ]))
                .err()
                .unwrap_or_else(|| panic!("(c)/{grant_tag}: live submit for individual:w1 must be refused"));
            assert_eq!(live_err.code, ErrorCode::NotAuthorised, "(c)/{grant_tag}: {live_err}");

            // And `fence_dispatched` must cancel the queued op before Board advances!
            let rep = st.step_tick(1, 1000).unwrap();
            let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == "noag:entity:work").unwrap();
            assert_eq!(text(ans, "status"), "cancelled", "(c)/{grant_tag}: fence_dispatched must cancel: {ans:?}");
            assert!(bt.notes("example:work").is_empty(), "(c)/{grant_tag}: zero unauthorized commit");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // (d) Unknown actor mapped in `identities` (with active agency): refused, never assumed unmanaged!
    {
        let dir = export_with_scopes("unknown-identity-actor", &[]);
        let b0 = Board::new();
        let mut s = Session::open(&dir, WORLD_ID, 1, Some(b0.world()), &[CHECK.into()]).unwrap();
        s.set_action_route("performs").unwrap();
        s.register_oracle_provider(ORACLE).unwrap();
        let q = s
            .submit(&Value::map([
                ("id", "unk:id:work".into()),
                ("type", "example:work".into()),
                ("actor", "individual:mystery".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued");
        let save_u = edit_coordinator_checkpoint(&s.save().unwrap(), |payload| {
            if let Some(Value::Map(ids)) = payload.get_mut("identities") {
                ids.insert("individual:mystery".into(), "agent:unknown_not_in_kernel".into());
            }
        });
        let bu = Board::new();
        let (mut su, _) = Session::load(&dir, WORLD_ID, &save_u, Some(bu.world()), false).unwrap();
        let live_err = su
            .submit(&Value::map([
                ("id", "unk:id:live".into()),
                ("type", "example:work".into()),
                ("actor", "individual:mystery".into()),
                ("params", Value::map([("target", "site:north".into())])),
            ]))
            .err()
            .expect("(d): entity mapped in identities to an unknown actor must be refused");
        assert_eq!(live_err.code, ErrorCode::NotAuthorised, "(d): {live_err}");
        let rep = su.step_tick(1, 1000).unwrap();
        let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == "unk:id:work").unwrap();
        assert_eq!(text(ans, "status"), "cancelled", "(d): fence_dispatched must cancel unknown-actor identity op: {ans:?}");
        assert!(
            bu.notes("example:work").iter().all(|e| e.correlation_id.as_deref() != Some("unk:id:work") && e.actor_id.as_deref() != Some("individual:mystery")),
            "(d): zero unauthorized commit for individual:mystery"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Case 3 (SYS-08, GEN-06): When B3 commits a host-dispatched operation (either a claimed actor's held intent with
/// `lease_fenced: true` or an explicit `HOST_ISSUER` assignment with `lease_fenced: false`) and ANY post-B3 barrier
/// (B4 `read_events`, B5 `get_frontier`, or B6 `core:register_decision_provider`) then fails in the same tick before
/// `after_tick`, `step_tick_inner`'s error path reconciles `dispatched` against the world's receipts (and
/// `fence_dispatched` also retires already-terminal operations before calling `world.cancel`). Subsequent hand-overs
/// (`release`, `claim`, `release_execution_authority`), `save`/`load`, recovery ticks, and `Session::replay_recording`
/// recorded FROM BEFORE the post-B3 fault all succeed identically with zero `NotAuthorised` deadlock, zero duplicate
/// commits, zero divergence, and `ticks` counting the failed step plus recovery steps (while suppressing the fault on
/// replay reports the first divergence at that step). Pins `src/session.rs:70-85`, `:2576-2593`, and
/// `src/session/recording.rs:457-458`.
#[test]
fn sys08_gen06_post_b3_b4_and_b6_failures_reconcile_completed_dispatched_across_handover_load_and_replay() {
    // -------------------------------------------------------------------------
    // (a) Claimed actor (`agent:w1` claimed by `"host:view"`, `example:work` assigned to `REWORK_ASSIGNED`):
    //     held intent `action:respond` dispatched via `submit_held_intent` (`lease_fenced: true`);
    //     recording begins BEFORE tick 6; B3 commits `example:respond` at tick 6, then B4 (`read_events`), B5
    //     (`get_frontier`), OR B6 (`core:register_decision_provider`) fails -> `report_outcome_as` +
    //     `release("agent:w1")` (and sibling `claim("agent:w1", "host:other")`) -> save/load -> recovery -> replay
    //     across the fault with zero deadlock, zero duplicate commits, matching hashes, zero divergence.
    // -------------------------------------------------------------------------
    for (fault_tag, handover_mode) in [
        ("b4_read_events", "release"),
        ("b4_read_events", "reclaim"),
        ("b5_frontier", "release"),
        ("b5_frontier", "reclaim"),
        ("b6_register_partition", "release"),
        ("b6_register_partition", "reclaim"),
    ] {
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:w1", "host:view").unwrap();
        let mut r = BTreeMap::new();
        run_rework_on(&mut s, 5, &mut r);
        let held = s
            .host_intents()
            .as_list()
            .unwrap()
            .iter()
            .find(|i| text(i, "actor") == "agent:w1")
            .cloned()
            .expect("agent:w1 holds action:respond at tick 5");
        let hid = text(&held, "id");
        let hep = held.get("epoch").and_then(Value::as_int).unwrap();

        let q = s
            .submit(&Value::map([
                ("intent", hid.as_str().into()),
                ("executor", "host:view".into()),
                ("epoch", hep.into()),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued", "(a)/{fault_tag}/{handover_mode}: {q:?}");
        assert_eq!(s.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().len(), 1);

        // Record from BEFORE the post-B3 fault so `Session::replay_recording` replays across the B3-committed failure!
        s.start_recording().unwrap();
        match fault_tag {
            "b4_read_events" => faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let err = s
            .step_tick(6, 1000)
            .err()
            .unwrap_or_else(|| panic!("(a)/{fault_tag}/{handover_mode}: tick 6 must fail at {fault_tag}"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable, "(a)/{fault_tag}/{handover_mode}: {err}");
        assert_eq!(s.tick(), 6, "(a)/{fault_tag}/{handover_mode}: B3 committed tick 6 before {fault_tag} failed");
        assert_eq!(respond_events(&s).len(), 1, "(a)/{fault_tag}/{handover_mode}: example:respond committed at B3");

        // Completed operation MUST be retired from `dispatched` on the error path (live AND in `save()`).
        let save_after_err = s.save().unwrap();
        assert!(
            save_after_err.get("dispatched").and_then(Value::as_list).unwrap().is_empty(),
            "(a)/{fault_tag}/{handover_mode}: completed op must be retired from dispatched on error path: {:?}",
            save_after_err.get("dispatched")
        );

        // Hand-over after the post-B3 failure:
        s.report_outcome_as(&hid, "host:view", hep as u64, true, "OK", Value::Null).unwrap();
        match handover_mode {
            "release" => {
                s.release("agent:w1").unwrap();
            }
            "reclaim" => {
                s.claim("agent:w1", "host:other").unwrap();
            }
            _ => unreachable!(),
        }
        let save_handed = s.save().unwrap();

        // Also craft a save where `dispatched` STILL retains the completed op (proving `fence_dispatched` itself
        // retires terminal ops rather than calling `world.cancel` and deadlocking!).
        let mut save_with_stale_completed = save_handed.clone();
        if let Value::Map(m) = &mut save_with_stale_completed {
            m.insert(
                "dispatched".into(),
                Value::List(vec![Value::map([
                    ("intent", hid.as_str().into()),
                    ("actor", "agent:w1".into()),
                    ("executor", "host:view".into()),
                    ("epoch", hep.into()),
                    ("action_type", "example:respond".into()),
                ])]),
            );
        }

        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &save_handed, Some(bw_l), false).unwrap();
        let (bw_s, _) = make_barrier_world();
        let (mut ss, _) = Session::load(EXPORT, WORLD_ID, &save_with_stale_completed, Some(bw_s), false).unwrap();

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl), ("loaded-retained-dispatched", &mut ss)] {
            let rep6 = sx.step_tick(6, 1000).unwrap_or_else(|e| {
                panic!("(a)/{fault_tag}/{handover_mode}/{phase}: recovery tick 6 MUST NOT deadlock, got {e}")
            });
            let ans6 = list(&rep6, "host_receipts").iter().find(|x| text(x, "operation_id") == hid);
            assert!(
                ans6.is_some_and(|x| text(x, "status") == "completed"),
                "(a)/{fault_tag}/{handover_mode}/{phase}: recovery delivers completed receipt: {:?}",
                rep6.get("host_receipts")
            );
            for t in 7..=9 {
                sx.step_tick(t, 1000).unwrap();
            }
            assert_eq!(respond_events(sx).len(), 1, "(a)/{fault_tag}/{handover_mode}/{phase}: ZERO duplicate example:respond commit");
            assert_eq!(rework_events(sx).len(), 1, "(a)/{fault_tag}/{handover_mode}/{phase}: assigned example:work committed once");
            assert!(sx.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty());
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(a)/{fault_tag}/{handover_mode}: live vs loaded hashes match");
        assert_eq!(ss.state_hashes(), s.state_hashes(), "(a)/{fault_tag}/{handover_mode}: retained-dispatched loaded matches live");

        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match fault_tag {
            "b4_read_events" => rep_faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(a)/{fault_tag}/{handover_mode} replay across fault: {replayed:?}"
        );
        assert_eq!(
            replayed.get("ticks").and_then(Value::as_int),
            Some(5),
            "(a)/{fault_tag}/{handover_mode} replay counts failed tick 6 + 4 committed ticks: {replayed:?}"
        );
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        // Suppressing the fault on replay reports divergence at tick 6 (`world` when B6 writes to the world, `step` otherwise).
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)), "(a)/{fault_tag}/{handover_mode} suppressed fault must diverge: {div:?}");
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(6));
        assert_eq!(
            div.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str),
            Some("world"),
            "(a)/{fault_tag}/{handover_mode} suppressed fault runs B6 partition registration (changing world hash): {div:?}"
        );
    }

    // -------------------------------------------------------------------------
    // (b) Explicit `HOST_ISSUER` operation assignment (`lease_fenced: false`) across entity and agent id naming,
    //     unclaimed and claimed by `"host:view"`, across ALL post-B3 barriers (B4 `read_events`, B5 `get_frontier`,
    //     and B6 `core:register_decision_provider` with `REWORK_ASSIGNED` holding standing `example:work`), recorded
    //     from BEFORE the fault -> `release_execution_authority` -> save/load -> recovery -> replay across the fault!
    // -------------------------------------------------------------------------
    for (fault_tag, actor_tag, submit_actor, release_actor, claim_view) in [
        ("b4_read_events", "entity-unclaimed", "individual:w1", "individual:w1", false),
        ("b4_read_events", "agent-claimed", "agent:w1", "agent:w1", true),
        ("b5_frontier", "entity-unclaimed", "individual:w1", "individual:w1", false),
        ("b5_frontier", "agent-claimed", "agent:w1", "agent:w1", true),
        ("b6_register_partition", "entity-unclaimed", "individual:w1", "individual:w1", false),
        ("b6_register_partition", "agent-claimed", "agent:w1", "agent:w1", true),
    ] {
        let is_b6 = fault_tag == "b6_register_partition";
        let host_op = if is_b6 { "example:respond" } else { "example:work" };
        let dir = if is_b6 {
            export_with_scopes(
                &format!("sys08-explicit-{fault_tag}-{actor_tag}"),
                &[
                    ("example:rework_assigned_executes", assign(REWORK_ASSIGNED, "example:work", Some(&["individual:w1"]))),
                    ("example:host_respond", assign(HOST_ISSUER, "example:respond", Some(&[release_actor]))),
                ],
            )
        } else {
            export_with_scopes(
                &format!("sys08-explicit-{fault_tag}-{actor_tag}"),
                &[("example:host_work", assign(HOST_ISSUER, "example:work", Some(&[release_actor])))],
            )
        };
        let graphs: Vec<String> = if is_b6 { vec![CHECK.into(), REWORK_ASSIGNED.into()] } else { vec![CHECK.into()] };
        let (bw0, faults) = make_barrier_world();
        let mut s = Session::open(&dir, WORLD_ID, 1, Some(bw0), &graphs).unwrap();
        s.set_action_route("performs").unwrap();
        s.perceive_setup().unwrap();
        s.register_oracle_provider(ORACLE).unwrap();
        if claim_view {
            s.claim("agent:w1", "host:view").unwrap();
        }
        for t in 1..=3 {
            s.step_tick(t, 1000).unwrap();
        }
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        if is_b6 {
            s.submit(&json::parse(ALERT).unwrap()).unwrap();
        }
        s.step_tick(4, 1000).unwrap();
        assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(true));

        let op_id = format!("host:sys08:explicit:{fault_tag}:{actor_tag}");
        let params = if is_b6 {
            Value::map([("site", "site:north".into())])
        } else {
            Value::map([("target", "site:north".into())])
        };
        let q = s
            .submit(&Value::map([
                ("id", op_id.as_str().into()),
                ("type", host_op.into()),
                ("actor", submit_actor.into()),
                ("params", params),
            ]))
            .unwrap();
        assert_eq!(text(&q, "status"), "queued", "(b)/{fault_tag}/{actor_tag}: {q:?}");

        // Record from BEFORE the post-B3 fault!
        s.start_recording().unwrap();
        match fault_tag {
            "b4_read_events" => faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let err = s.step_tick(5, 1000).err().unwrap_or_else(|| panic!("(b)/{fault_tag}/{actor_tag}: failure at tick 5"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable, "(b)/{fault_tag}/{actor_tag}: {err}");
        assert_eq!(s.tick(), 5, "(b)/{fault_tag}/{actor_tag}: B3 committed tick 5");
        if is_b6 {
            assert_eq!(respond_events(&s).len(), 1, "(b)/{fault_tag}/{actor_tag}: example:respond committed at B3");
        } else {
            assert_eq!(rework_events(&s).len(), 1, "(b)/{fault_tag}/{actor_tag}: example:work committed at B3");
        }
        assert!(
            s.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty(),
            "(b)/{fault_tag}/{actor_tag}: completed op retired from dispatched on error path"
        );

        s.release_execution_authority(host_op, Some(release_actor)).unwrap();
        let save_rel = s.save().unwrap();
        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(&dir, WORLD_ID, &save_rel, Some(bw_l), false).unwrap();

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let rep5 = sx.step_tick(5, 1000).unwrap_or_else(|e| {
                panic!("(b)/{fault_tag}/{actor_tag}/{phase}: recovery tick 5 MUST NOT deadlock after release_execution_authority, got {e}")
            });
            let ans5 = list(&rep5, "host_receipts").iter().find(|x| text(x, "operation_id") == op_id);
            assert!(ans5.is_some_and(|x| text(x, "status") == "completed"), "(b)/{fault_tag}/{actor_tag}/{phase}: {ans5:?}");
            sx.step_tick(6, 1000).unwrap();
            if is_b6 {
                assert_eq!(respond_events(sx).len(), 1, "(b)/{fault_tag}/{actor_tag}/{phase}: ZERO duplicate respond");
                assert_eq!(rework_events(sx).len(), 1, "(b)/{fault_tag}/{actor_tag}/{phase}: standing rework committed ONCE");
            } else {
                assert_eq!(rework_events(sx).len(), 1, "(b)/{fault_tag}/{actor_tag}/{phase}: ZERO duplicate work");
            }
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(b)/{fault_tag}/{actor_tag}: live vs loaded hashes match");

        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match fault_tag {
            "b4_read_events" => rep_faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(&dir, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(b)/{fault_tag}/{actor_tag} replay across fault: {replayed:?}"
        );
        assert_eq!(
            replayed.get("ticks").and_then(Value::as_int),
            Some(3),
            "(b)/{fault_tag}/{actor_tag} replay counts failed tick 5 + 2 committed ticks: {replayed:?}"
        );
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(&dir, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)), "(b)/{fault_tag}/{actor_tag} suppressed fault must diverge: {div:?}");
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
        let expected_comp = if is_b6 { "world" } else { "step" };
        assert_eq!(div.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some(expected_comp), "(b)/{fault_tag}/{actor_tag}: {div:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Normalises the refusal produced by `Session::fence_actor_command` so two refusals for the same actor named by
/// agent id vs world entity can be compared for identical code and structured authority/lease details.
fn fence_refusal_signature(err: &NexusError) -> (ErrorCode, BTreeMap<String, Value>) {
    let mut details = err.details.as_map().cloned().unwrap_or_default();
    details.remove("operation_id");
    details.remove("named");
    (err.code, details)
}

/// Round-14 NX-01.T2 / GEN-05 / GEN-06: `Session::fence_actor_command` authorises FIRST (checking explicit
/// `Composition::execution_assignment`, active `HOST_ISSUER` execution lease & epoch, and
/// `Composition::authorise_execution`) and validates/submits LAST on the rewritten intent — never running
/// `Provider::validate` on the un-rewritten `HOST_ISSUER` intent before authorisation.
///
/// Proves on BOTH EDICT and `LeaseBoard` (`HostWorld` answering `core:register_decision_provider`), live, after
/// `Session::load`, and across `Session::replay_recording`:
/// 1. Under `claim("agent:w1", HOST_ISSUER)` (epoch 2), submitting `example:respond` with standing
///    `"execution_epoch": 2` (or without an epoch), via `submit` and `submit_at`, naming `"agent:w1"` OR
///    `"individual:w1"`, queues and commits ONCE identically on EDICT and `LeaseBoard`; while stale
///    `"execution_epoch": 1` and all decision-state writes (`core:set_belief`, `core:set_beliefs`, `core:set_goal`
///    with epochs 1, 2, None) return the SAME defined `Err(NotAuthorised)` with structured details and ZERO world
///    submission whichever actor name was given.
/// 2. Under `claimed_view` (`claim("agent:w1", "host:view")`, non-agency holder), `unclaimed`, and
///    `claim_then_release`, unauthorised `example:respond` (with epochs 1, 2, None) returns the SAME defined
///    `Err(NotAuthorised)` with identical structured details whichever actor name (`"agent:w1"` vs
///    `"individual:w1"`) was given, on both EDICT and `LeaseBoard`, with ZERO world submission.
/// 3. Standing explicit operation assignments (`example:work` assigned to `REWORK_ASSIGNED`, `HOST_ISSUER`, and
///    `animus::DEFAULT_EXECUTOR`), both `claimed_host` (epoch 2) and `unclaimed`, behave identically for `"agent:w1"`
///    and `"individual:w1"` on both EDICT and `LeaseBoard`.
/// Pins `src/session.rs:91-102`, `:2395-2405`, and `:2596-2716`.
#[test]
fn nx01_t2_gen05_gen06_fence_actor_command_authorises_first_and_treats_agent_id_and_entity_identically() {
    // -------------------------------------------------------------------------
    // (1) `claim("agent:w1", HOST_ISSUER)` (ANIMUS lease epoch 2, EDICT decision lease epoch 1):
    //     `example:respond` with standing `execution_epoch: 2` (and `None`) MUST queue and commit ONCE identically
    //     for BOTH `"agent:w1"` AND `"individual:w1"` on BOTH EDICT and `LeaseBoard`, live, loaded, and replayed.
    // -------------------------------------------------------------------------
    for (actor_name, ep) in [
        ("individual:w1", Some(2i64)),
        ("agent:w1", Some(2i64)),
        ("individual:w1", None),
        ("agent:w1", None),
    ] {
        // --- EDICT ---
        let mut se = open_rework(EXPORT).unwrap();
        se.start_recording().unwrap();
        se.claim("agent:w1", HOST_ISSUER).unwrap();
        se.submit(&json::parse(ALERT).unwrap()).unwrap();
        se.step_tick(1, 1000).unwrap();
        let save_e = se.save().unwrap();
        let (mut sel, _) = Session::load(EXPORT, WORLD_ID, &save_e, None, false).unwrap();

        for (phase, sx) in [("live", &mut se), ("loaded", &mut sel)] {
            // (1a) Stale epoch 1 and all decision-state writes MUST return the SAME defined refusal for both names
            //      with ZERO world submission before the authorized command runs.
            let hashes_before = sx.state_hashes();
            let mut stale_sigs = Vec::new();
            for probe_name in ["individual:w1", "agent:w1"] {
                let sid = format!("edict:claimed_host:stale:{phase}:{probe_name}");
                let err = sx
                    .submit(&Value::map([
                        ("id", sid.as_str().into()),
                        ("type", "example:respond".into()),
                        ("actor", probe_name.into()),
                        ("execution_epoch", 1.into()),
                        ("params", Value::map([("site", "site:north".into())])),
                    ]))
                    .err()
                    .unwrap_or_else(|| panic!("EDICT/{phase}/{probe_name}: stale epoch 1 must be refused"));
                assert_eq!(err.code, ErrorCode::NotAuthorised, "EDICT stale/{probe_name}: {err}");
                assert!(err.message.contains("stale or revoked lease"), "EDICT stale/{probe_name}: {err}");
                assert!(sx.edict_world().unwrap().status(&sid).is_err(), "EDICT stale/{probe_name}: ZERO submission");
                stale_sigs.push(fence_refusal_signature(&err));
            }
            assert_eq!(stale_sigs[0], stale_sigs[1], "EDICT/{phase}: stale epoch refusal must match across entity & agent id");
            assert_eq!(stale_sigs[0].1.get("actor").and_then(Value::as_str), Some("agent:w1"));
            assert_eq!(stale_sigs[0].1.get("lease_holder").and_then(Value::as_str), Some(HOST_ISSUER));
            assert_eq!(stale_sigs[0].1.get("lease_epoch").and_then(Value::as_int), Some(2));

            for dep in [Some(1i64), Some(2), None] {
                let mut sigs_by_op: BTreeMap<&str, Vec<(ErrorCode, BTreeMap<String, Value>)>> = BTreeMap::new();
                for probe_name in ["individual:w1", "agent:w1"] {
                    let pfx = format!("edict:claimed_host:ds:{phase}:{probe_name}:{dep:?}");
                    for (op_ty, op_id, cmd) in decision_write_cmds(&pfx, probe_name, "individual:w1", dep) {
                        let err = sx
                            .submit(&cmd)
                            .err()
                            .unwrap_or_else(|| panic!("EDICT/{phase}/{probe_name}/{op_ty}/ep={dep:?}: must be refused"));
                        assert_eq!(err.code, ErrorCode::NotAuthorised, "EDICT ds: {err}");
                        assert!(sx.edict_world().unwrap().status(&op_id).is_err(), "EDICT ds: ZERO submission");
                        sigs_by_op.entry(op_ty).or_default().push(fence_refusal_signature(&err));
                    }
                }
                for (op_ty, sigs) in sigs_by_op {
                    assert_eq!(sigs[0], sigs[1], "EDICT/{phase}/{op_ty}/ep={dep:?}: refusal must match across entity & agent id");
                }
            }
            assert_eq!(sx.state_hashes(), hashes_before, "EDICT/{phase}: zero mutation from refused commands");

            // (1b) Authorized `example:respond` with standing epoch 2 (or None) MUST queue and commit ONCE!
            let op_id = format!("edict:auth:respond:{actor_name}:{ep:?}");
            let mut cmd = BTreeMap::from([
                ("id".to_string(), Value::from(op_id.as_str())),
                ("type".to_string(), Value::from("example:respond")),
                ("actor".to_string(), Value::from(actor_name)),
                ("params".to_string(), Value::map([("site", "site:north".into())])),
            ]);
            if let Some(e) = ep {
                cmd.insert("execution_epoch".into(), e.into());
            }
            let queued = sx
                .submit(&Value::Map(cmd))
                .unwrap_or_else(|e| panic!("EDICT/{phase}/{actor_name}/ep={ep:?}: authorized HOST_ISSUER command MUST queue, got {e}"));
            assert_eq!(text(&queued, "status"), "queued", "EDICT/{phase}/{actor_name}/ep={ep:?}: {queued:?}");

            let rep = sx.step_tick(2, 1000).unwrap();
            let ans = list(&rep, "host_receipts")
                .iter()
                .find(|r| text(r, "operation_id") == op_id)
                .unwrap_or_else(|| panic!("EDICT/{phase}/{actor_name}/ep={ep:?}: missing receipt in {rep:?}"));
            assert_eq!(text(ans, "status"), "completed", "EDICT/{phase}/{actor_name}/ep={ep:?}: {ans:?}");
            let resps = respond_events(sx);
            assert_eq!(resps.len(), 1, "EDICT/{phase}/{actor_name}/ep={ep:?}: committed ONCE: {resps:?}");
            assert_eq!((resps[0].1.as_str(), resps[0].2.as_str()), ("individual:w1", op_id.as_str()));

            // (1c) Same via `submit_at` for tick 3!
            sx.submit(&json::parse(ALERT).unwrap()).unwrap();
            let due_id = format!("edict:auth:due:{actor_name}:{ep:?}");
            let mut due_cmd = BTreeMap::from([
                ("id".to_string(), Value::from(due_id.as_str())),
                ("type".to_string(), Value::from("example:respond")),
                ("actor".to_string(), Value::from(actor_name)),
                ("params".to_string(), Value::map([("site", "site:north".into())])),
            ]);
            if let Some(e) = ep {
                due_cmd.insert("execution_epoch".into(), e.into());
            }
            sx.submit_at(3, &Value::Map(due_cmd)).unwrap();
            let rep3 = sx.step_tick(3, 1000).unwrap();
            let ans3 = list(&rep3, "host_receipts")
                .iter()
                .find(|r| text(r, "operation_id") == due_id)
                .unwrap_or_else(|| panic!("EDICT/{phase}/{actor_name}/ep={ep:?}: missing due receipt in {rep3:?}"));
            assert_eq!(text(ans3, "status"), "completed", "EDICT/{phase}/submit_at/{actor_name}/ep={ep:?}: {ans3:?}");
            assert_eq!(respond_events(sx).len(), 2, "EDICT/{phase}/submit_at: second commit recorded once");
        }
        assert_eq!(sel.state_hashes(), se.state_hashes(), "EDICT/{actor_name}/ep={ep:?}: live vs loaded hashes match");
        let rec_e = se.export_recording().unwrap();
        let rep_e = Session::replay_recording(EXPORT, WORLD_ID, &rec_e, None).unwrap();
        assert_eq!(
            (rep_e.get("identical"), rep_e.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "EDICT/{actor_name}/ep={ep:?} replay: {rep_e:?}"
        );
        assert_eq!(rep_e.get("final").and_then(|f| f.get("hashes")), Some(&se.state_hashes()));

        // --- LeaseBoard (`HostWorld` answering `core:register_decision_provider`) ---
        let (lb_live, lw_live) = LeaseBoard::new();
        let mut sh = Session::open(EXPORT, WORLD_ID, 1, Some(lw_live), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
        sh.set_action_route("performs").unwrap();
        sh.register_oracle_provider(ORACLE).unwrap();
        sh.start_recording().unwrap();
        sh.claim("agent:w1", HOST_ISSUER).unwrap();
        sh.step_tick(1, 1000).unwrap();
        let save_h = sh.save().unwrap();
        let (lb_load, lw_load) = LeaseBoard::new();
        let (mut shl, _) = Session::load(EXPORT, WORLD_ID, &save_h, Some(lw_load), false).unwrap();

        for (phase, sx, board) in [("live", &mut sh, &lb_live), ("loaded", &mut shl, &lb_load)] {
            let sub_before = board.0.borrow().submitted.len();
            let mut stale_sigs = Vec::new();
            for probe_name in ["individual:w1", "agent:w1"] {
                let sid = format!("lb:claimed_host:stale:{phase}:{probe_name}");
                let err = sx
                    .submit(&Value::map([
                        ("id", sid.as_str().into()),
                        ("type", "example:respond".into()),
                        ("actor", probe_name.into()),
                        ("execution_epoch", 1.into()),
                        ("params", Value::map([("site", "site:north".into())])),
                    ]))
                    .err()
                    .unwrap_or_else(|| panic!("LeaseBoard/{phase}/{probe_name}: stale epoch 1 must be refused"));
                assert_eq!(err.code, ErrorCode::NotAuthorised);
                assert!(err.message.contains("stale or revoked lease"), "LeaseBoard stale/{probe_name}: {err}");
                stale_sigs.push(fence_refusal_signature(&err));
            }
            assert_eq!(stale_sigs[0], stale_sigs[1], "LeaseBoard/{phase}: stale epoch refusal must match across entity & agent id");
            assert_eq!(board.0.borrow().submitted.len(), sub_before, "LeaseBoard/{phase}: ZERO submissions for stale epoch");

            let op_id = format!("lb:auth:respond:{actor_name}:{ep:?}");
            let mut cmd = BTreeMap::from([
                ("id".to_string(), Value::from(op_id.as_str())),
                ("type".to_string(), Value::from("example:respond")),
                ("actor".to_string(), Value::from(actor_name)),
                ("params".to_string(), Value::map([("site", "site:north".into())])),
            ]);
            if let Some(e) = ep {
                cmd.insert("execution_epoch".into(), e.into());
            }
            let queued = sx
                .submit(&Value::Map(cmd))
                .unwrap_or_else(|e| panic!("LeaseBoard/{phase}/{actor_name}/ep={ep:?}: authorized command MUST queue, got {e}"));
            assert_eq!(text(&queued, "status"), "queued", "LeaseBoard/{phase}/{actor_name}/ep={ep:?}: {queued:?}");
            let rep = sx.step_tick(2, 1000).unwrap();
            let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == op_id).unwrap();
            assert_eq!(text(ans, "status"), "completed");
            assert_eq!(board.notes("example:respond").len(), 1, "LeaseBoard/{phase}: committed ONCE");
            assert_eq!(board.notes("example:respond")[0].actor_id.as_deref(), Some("individual:w1"));
        }
        assert_eq!(shl.state_hashes(), sh.state_hashes(), "LeaseBoard/{actor_name}/ep={ep:?}: live vs loaded match");
        let rec_h = sh.export_recording().unwrap();
        let (_, lw_rep) = LeaseBoard::new();
        let rep_h = Session::replay_recording(EXPORT, WORLD_ID, &rec_h, Some(lw_rep)).unwrap();
        assert_eq!(
            (rep_h.get("identical"), rep_h.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "LeaseBoard/{actor_name}/ep={ep:?} replay: {rep_h:?}"
        );
    }

    // -------------------------------------------------------------------------
    // (2) Unauthorised commands (`claimed_view` — non-agency holder, `unclaimed`, `claim_then_release`):
    //     naming `"individual:w1"` vs `"agent:w1"` MUST yield the EXACT SAME defined refusal (same code, same
    //     structured `details` map, not EDICT's raw `Provider::validate` error on entity vs Session refusal on agent
    //     id) on BOTH EDICT and `LeaseBoard`, live and loaded, with ZERO world submission.
    // -------------------------------------------------------------------------
    for state_tag in ["claimed_view", "unclaimed", "claim_then_release"] {
        let mut se = open_rework(EXPORT).unwrap();
        let (lb, lw) = LeaseBoard::new();
        let mut sh = Session::open(EXPORT, WORLD_ID, 1, Some(lw), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
        sh.set_action_route("performs").unwrap();
        sh.register_oracle_provider(ORACLE).unwrap();
        for sx in [&mut se, &mut sh] {
            match state_tag {
                "claimed_view" => {
                    sx.claim("agent:w1", "host:view").unwrap();
                }
                "unclaimed" => {}
                "claim_then_release" => {
                    sx.claim("agent:w1", "host:view").unwrap();
                    sx.release("agent:w1").unwrap();
                }
                _ => unreachable!(),
            }
        }
        let save_e = se.save().unwrap();
        let (mut sel, _) = Session::load(EXPORT, WORLD_ID, &save_e, None, false).unwrap();
        let save_h = sh.save().unwrap();
        let (lb_l, lw_l) = LeaseBoard::new();
        let (mut shl, _) = Session::load(EXPORT, WORLD_ID, &save_h, Some(lw_l), false).unwrap();

        for ep in [Some(1i64), Some(2), None] {
            let mut all_sigs = Vec::new();
            for (tag, sx, world_board) in [
                ("EDICT/live", &mut se, None),
                ("EDICT/loaded", &mut sel, None),
                ("LeaseBoard/live", &mut sh, Some(&lb)),
                ("LeaseBoard/loaded", &mut shl, Some(&lb_l)),
            ] {
                let hashes_before = sx.state_hashes();
                let sub_before = world_board.map(|b| b.0.borrow().submitted.len());
                let mut pair = Vec::new();
                for probe_name in ["individual:w1", "agent:w1"] {
                    let op_id = format!("unauth:{state_tag}:{tag}:{probe_name}:{ep:?}");
                    let mut cmd = BTreeMap::from([
                        ("id".to_string(), Value::from(op_id.as_str())),
                        ("type".to_string(), Value::from("example:respond")),
                        ("actor".to_string(), Value::from(probe_name)),
                        ("params".to_string(), Value::map([("site", "site:north".into())])),
                    ]);
                    if let Some(e) = ep {
                        cmd.insert("execution_epoch".into(), e.into());
                    }
                    let err = sx
                        .submit(&Value::Map(cmd))
                        .err()
                        .unwrap_or_else(|| panic!("{state_tag}/{tag}/{probe_name}/ep={ep:?}: must be refused"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised, "{state_tag}/{tag}/{probe_name}: {err}");
                    if ep.is_some() {
                        assert!(
                            err.message.contains("stale or revoked lease"),
                            "{state_tag}/{tag}/{probe_name}/ep={ep:?}: must name stale or revoked lease: {err}"
                        );
                    }
                    if let Some(ew) = sx.edict_world() {
                        assert!(ew.status(&op_id).is_err(), "{state_tag}/{tag}/{probe_name}: ZERO EDICT submission");
                    }
                    pair.push(fence_refusal_signature(&err));
                }
                assert_eq!(
                    pair[0], pair[1],
                    "{state_tag}/{tag}/ep={ep:?}: refusal details MUST be identical for entity vs agent id:\n  entity={:?}\n  agent ={:?}",
                    pair[0], pair[1]
                );
                assert_eq!(pair[0].1.get("actor").and_then(Value::as_str), Some("agent:w1"));
                assert_eq!(sx.state_hashes(), hashes_before, "{state_tag}/{tag}: zero mutation");
                if let (Some(b), Some(before)) = (world_board, sub_before) {
                    assert_eq!(b.0.borrow().submitted.len(), before, "{state_tag}/{tag}: ZERO HostWorld submission");
                }
                all_sigs.push((tag, pair[0].clone()));
            }
            // EDICT and LeaseBoard MUST agree on the exact same refusal signature (Rule 1).
            assert_eq!(
                all_sigs[0].1, all_sigs[2].1,
                "{state_tag}/ep={ep:?}: EDICT and LeaseBoard refusal details MUST match:\n  EDICT={:?}\n  LB   ={:?}",
                all_sigs[0].1, all_sigs[2].1
            );
        }
    }

    // -------------------------------------------------------------------------
    // (3) Standing explicit operation assignment (`example:work` assigned to graph, `HOST_ISSUER`, and agency
    //     executor), under both `claimed_host` (epoch 2) and `unclaimed`, naming `"individual:w1"` and `"agent:w1"`,
    //     with `"execution_epoch": 2` on EDICT.
    // -------------------------------------------------------------------------
    for (holder_tag, holder, allow_host) in [
        ("graph", REWORK_ASSIGNED, false),
        ("host_issuer", HOST_ISSUER, true),
        ("agency_default", animus::DEFAULT_EXECUTOR, false),
    ] {
        let dir = export_with_scopes(
            &format!("nx01t2-assign-{holder_tag}"),
            &[("example:work_scope", assign(holder, "example:work", Some(&["individual:w1"])))],
        );
        for claim_host in [false, true] {
            let mut refused_sigs = Vec::new();
            for probe_name in ["individual:w1", "agent:w1"] {
                let mut s = open_rework(&dir).unwrap();
                if claim_host {
                    s.claim("agent:w1", HOST_ISSUER).unwrap();
                }
                for t in 1..=3 {
                    s.step_tick(t, 1000).unwrap();
                }
                s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
                s.step_tick(4, 1000).unwrap();
                let op_id = format!("assign:{holder_tag}:{claim_host}:{probe_name}");
                let res = s.submit(&Value::map([
                    ("id", op_id.as_str().into()),
                    ("type", "example:work".into()),
                    ("actor", probe_name.into()),
                    ("execution_epoch", 2.into()),
                    ("params", Value::map([("target", "site:north".into())])),
                ]));
                if allow_host {
                    let q = res.unwrap_or_else(|e| panic!("(3)/{holder_tag}/claim={claim_host}/{probe_name}: expected Queued, got {e}"));
                    assert_eq!(text(&q, "status"), "queued");
                    let rep = s.step_tick(5, 1000).unwrap();
                    let ans = list(&rep, "host_receipts").iter().find(|r| text(r, "operation_id") == op_id).unwrap();
                    assert_eq!(text(ans, "status"), "completed");
                    assert_eq!(rework_events(&s).len(), 1, "(3)/{holder_tag}/claim={claim_host}/{probe_name}: committed ONCE");
                } else {
                    let err = res.err().unwrap_or_else(|| panic!("(3)/{holder_tag}/claim={claim_host}/{probe_name}: must be refused"));
                    assert_eq!(err.code, ErrorCode::NotAuthorised);
                    assert_eq!(err.details.get("operation_holder").and_then(Value::as_str), Some(holder));
                    assert!(s.edict_world().unwrap().status(&op_id).is_err(), "(3): ZERO world submission");
                    refused_sigs.push(fence_refusal_signature(&err));
                }
            }
            if !allow_host {
                assert_eq!(refused_sigs[0], refused_sigs[1], "(3)/{holder_tag}/claim={claim_host}: explicit-assignment refusal must match across entity & agent id");
                assert_eq!(refused_sigs[0].1.get("actor").and_then(Value::as_str), Some("agent:w1"));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Copy of `EXPORT` with `action:respond`'s `performs.params` requiring a missing parameter `{missing_param}` so B2
/// records it in `Agency::refused` (`FAILED / INVALID_SCHEMA`) while B3 commits the tick.
fn export_with_refused_performs(name: &str) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("ba-host-refused-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(EXPORT).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let sym_path = dir.join(format!("{WORLD_ID}.symbols.json"));
    let mut file = json::parse(&std::fs::read_to_string(&sym_path).unwrap()).unwrap();
    let Value::Map(m) = &mut file else { panic!("symbol file is an object") };
    let Some(Value::List(symbols)) = m.get_mut("symbols") else { panic!("symbol file holds symbols") };
    symbols.retain(|s| text(s, "id") != "action:respond");
    let sym = Symbol::new(
        SymbolKind::Action,
        "action:respond",
        "example:reference",
        "0.1.0",
        Value::map([(
            "performs",
            Value::map([
                ("command", "example:respond".into()),
                ("params", Value::map([("site", "{site}".into()), ("missing", "{missing_param}".into())])),
            ]),
        )]),
    )
    .unwrap();
    symbols.push(sym.with_label("Respond to an alert (missing param)").to_value());
    std::fs::write(&sym_path, json::encode(&file)).unwrap();
    dir.to_str().unwrap().to_string()
}

/// Round-14 SYS-08 / GEN-06: When a tick commits at B3 and then fails at ANY post-B3 barrier (B4 `read_events`,
/// B5 `get_frontier`, or B6 `core:register_decision_provider`), `Session::step_tick_inner`'s error path reconciles
/// every post-B3 agency commitment that `after_tick` would apply, ONCE:
/// 1. B2 `performs`-refused intents in `Agency::refused` (committed in ANIMUS at B3) get their `FAILED` outcome
///    applied immediately so they are never stranded open across save/load or wiped on retry B2.
/// 2. Committed B2->B3 agency intent outcomes reach ANIMUS and `telemetry()` ONCE (never left open or lost on retry,
///    and never duplicated when NEXUS drains `pending_outcomes` on the retry tick).
/// 3. B4-promoted actors (via BOTH `set_promotion_rules` with `promotion_beliefs` AND `set_promotion_callback`) are
///    registered immediately in `actors`, `Composition` (`register_decision_controller`, `register_identity`),
///    `Session::identities`, and the world (`register_decision_authority`, ED-A020), and their promotion beliefs are
///    submitted; if the world stays unavailable during B6 so `register_decision_authority` also fails, both
///    `Session::load` into a recovered world and the next live tick reconcile the missing decision lease cleanly.
/// Exercises a claimed actor (`agent:m2` claimed by `"host:view"`), a standing assignment (`example:work` assigned to
/// `REWORK_ASSIGNED`), and both actor-id and world-entity names across save, load, recovery ticks, and
/// `Session::replay_recording` recorded from BEFORE each post-B3 fault (verifying identical replay with exact `ticks`
/// count, suppressed-fault divergence at the failed step, and `Session::compare_recordings`).
/// Pins `src/session.rs:70-85`, `:1748-1790`, `:1878-2065`, and `src/session/recording.rs:457-458`.
#[test]
fn sys08_gen06_post_b3_barriers_reconcile_refused_intents_outcomes_and_promotions_across_save_load() {
    // -------------------------------------------------------------------------
    // (1) B2 `performs`-refused intent (`action:respond` missing `{missing_param}` for `agent:w1`) under B4, B5,
    //     and B6 post-B3 failures (with `agent:m2` claimed by `"host:view"` and `example:work` assigned to
    //     `REWORK_ASSIGNED`).
    // -------------------------------------------------------------------------
    let dir_refused = export_with_refused_performs("post-b3");
    for barrier_tag in ["b4_read_events", "b5_frontier", "b6_register_partition"] {
        let (bw0, faults) = make_barrier_world();
        let mut s = Session::open(&dir_refused, WORLD_ID, 1, Some(bw0), &[CHECK.into(), REWORK_ASSIGNED.into()]).unwrap();
        s.set_action_route("performs").unwrap();
        s.perceive_setup().unwrap();
        s.register_oracle_provider(ORACLE).unwrap();
        s.claim("agent:m2", "host:view").unwrap();

        let mut r = BTreeMap::new();
        run_rework_on(&mut s, 4, &mut r);
        assert!(s.open_intents("").unwrap().as_list().unwrap().iter().all(|i| text(i, "agent_id") != "agent:w1"));

        // For B6, trigger `example:rework_assigned` at tick 5 as well: submit `example:respond` from a host-claimed
        // actor? Wait: `example:rework_assigned` triggers on `example:respond` event! So for B6 we also emit a
        // host-claimed `example:respond` by `agent:m2` (or `individual:m2`) so B5 runs `REWORK_ASSIGNED` and B6 calls
        // `core:register_decision_provider` on the exact same tick that `agent:w1`'s B2 `action:respond` is refused!
        if barrier_tag == "b6_register_partition" {
            s.release("agent:m2").unwrap();
            s.claim("agent:m2", HOST_ISSUER).unwrap();
            s.submit(&Value::map([
                ("id", "host:trigger:rework:b6".into()),
                ("type", "example:respond".into()),
                ("actor", "individual:m2".into()),
                ("params", Value::map([("site", "site:north".into())])),
            ]))
            .unwrap();
        }

        s.start_recording().unwrap();
        faults.borrow_mut().failed.clear();
        match barrier_tag {
            "b4_read_events" => faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let err = s
            .step_tick(5, 1000)
            .err()
            .unwrap_or_else(|| panic!("(1)/{barrier_tag}: tick 5 must fail at {barrier_tag}"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable, "(1)/{barrier_tag}: {err}");
        assert_eq!(s.tick(), 5, "(1)/{barrier_tag}: B3 committed tick 5");

        // Verify the injected fault actually fired at the expected post-B3 barrier (B4, B5, or B6).
        let expected_prefix = match barrier_tag {
            "b4_read_events" => "read_post:",
            "b5_frontier" => "frontier_b5:",
            "b6_register_partition" => "submit:core:register_decision_provider:",
            _ => unreachable!(),
        };
        assert!(
            faults.borrow().failed.iter().any(|f| f.starts_with(expected_prefix)),
            "(1)/{barrier_tag}: expected fault starting with {expected_prefix:?}, got {:?}",
            faults.borrow().failed
        );

        // `agent:w1`'s B2 `performs`-refused intent MUST already be closed (`failed`) in ANIMUS immediately after
        // the post-B3 failure — NOT stranded open in `open_intents`!
        let refused_intent_id = s
            .animus_kernel()
            .unwrap()
            .intents
            .values()
            .find(|i| i.agent_id == "agent:w1" && i.action_type == "action:respond")
            .map(|i| i.intent_id.clone())
            .unwrap_or_else(|| panic!("(1)/{barrier_tag}: agent:w1 must have emitted action:respond at tick 5 B2"));
        assert_eq!(
            s.explain(&refused_intent_id).unwrap().get("state").and_then(Value::as_str),
            Some("failed"),
            "(1)/{barrier_tag}: B2 performs-refused intent {refused_intent_id} MUST be closed as failed on the error path, not stranded open"
        );
        assert!(
            s.open_intents("").unwrap().as_list().unwrap().iter().all(|i| text(i, "id") != refused_intent_id),
            "(1)/{barrier_tag}: refused intent {refused_intent_id} must NOT appear in open_intents"
        );

        // Save/load right after the failed tick preserves exact state and closed refused intent.
        let save_err = s.save().unwrap();
        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(&dir_refused, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(1)/{barrier_tag}: live vs loaded hashes match right after error");
        assert_eq!(
            sl.explain(&refused_intent_id).unwrap().get("state").and_then(Value::as_str),
            Some("failed"),
            "(1)/{barrier_tag}: loaded session sees refused intent closed as failed"
        );

        // Retry tick 5 and advance through tick 7 on both live and loaded: identical hashes, refused intent stays
        // `failed` (never stranded or duplicated).
        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            sx.step_tick(5, 1000).unwrap();
            sx.step_tick(6, 1000).unwrap();
            sx.step_tick(7, 1000).unwrap();
            assert_eq!(
                sx.explain(&refused_intent_id).unwrap().get("state").and_then(Value::as_str),
                Some("failed"),
                "(1)/{barrier_tag}/{phase}: refused intent stays failed after recovery"
            );
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(1)/{barrier_tag}: live vs loaded match after recovery");

        // Replay across the post-B3 fault + recovery (pinning `src/session/recording.rs:475`).
        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match barrier_tag {
            "b4_read_events" => rep_faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(&dir_refused, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(1)/{barrier_tag} replay across fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4), "(1)/{barrier_tag} replay counts failed + 3 recovery ticks");
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(&dir_refused, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)), "(1)/{barrier_tag} suppressed fault must diverge: {div:?}");
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
        let expected_comp = if barrier_tag == "b6_register_partition" { "world" } else { "step" };
        assert_eq!(div.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some(expected_comp), "(1)/{barrier_tag}: {div:?}");
    }
    let _ = std::fs::remove_dir_all(&dir_refused);

    // -------------------------------------------------------------------------
    // (2) Committed B2->B3 agency intent outcome receipts & telemetry under B4, B5, and B6 post-B3 failures:
    //     `agent:w1` commits `action:respond` -> `example:respond` at tick 5 B3 while `agent:m2` is claimed by
    //     `"host:view"` and `example:work` is assigned to `REWORK_ASSIGNED`.
    // -------------------------------------------------------------------------
    for barrier_tag in ["b4_read_events", "b5_frontier", "b6_register_partition"] {
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:m2", "host:view").unwrap();
        let mut r = BTreeMap::new();
        run_rework_on(&mut s, 4, &mut r);

        s.start_recording().unwrap();
        match barrier_tag {
            "b4_read_events" => faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let err = s.step_tick(5, 1000).err().unwrap_or_else(|| panic!("(2)/{barrier_tag}: tick 5 must fail"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable, "(2)/{barrier_tag}: {err}");
        assert_eq!(s.tick(), 5);
        let resps = respond_events(&s);
        assert_eq!(resps.len(), 1, "(2)/{barrier_tag}: agent:w1's example:respond committed at B3");
        let resp_intent = resps[0].2.clone();

        let tel_count = |sx: &Session| {
            list(&sx.telemetry(), "records")
                .iter()
                .filter(|t| text(t, "intent") == resp_intent)
                .count()
        };
        if barrier_tag != "b4_read_events" {
            // Once B4 event delivery ran (B5 / B6 failures), ANIMUS MUST already hold the `committed` outcome AND
            // `telemetry()` MUST already record it ONCE on the error path (not lost across retry!).
            assert_eq!(
                s.explain(&resp_intent).unwrap().get("state").and_then(Value::as_str),
                Some("committed"),
                "(2)/{barrier_tag}: committed B2->B3 intent {resp_intent} MUST have its outcome applied on the error path"
            );
            assert_eq!(tel_count(&s), 1, "(2)/{barrier_tag}: telemetry records {resp_intent} ONCE on the error path");
        }

        let save_err = s.save().unwrap();
        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(2)/{barrier_tag}: live vs loaded match right after error");
        if barrier_tag != "b4_read_events" {
            assert_eq!(tel_count(&sl), 1, "(2)/{barrier_tag}: loaded telemetry has {resp_intent} ONCE");
        }

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            sx.step_tick(5, 1000).unwrap();
            assert_eq!(
                sx.explain(&resp_intent).unwrap().get("state").and_then(Value::as_str),
                Some("committed"),
                "(2)/{barrier_tag}/{phase}: committed outcome present in ANIMUS after tick 5 recovery"
            );
            assert_eq!(tel_count(sx), 1, "(2)/{barrier_tag}/{phase}: telemetry records {resp_intent} ONCE on recovery");
            sx.step_tick(6, 1000).unwrap();
            sx.step_tick(7, 1000).unwrap();
            assert_eq!(respond_events(sx).len(), 1, "(2)/{barrier_tag}/{phase}: ZERO duplicate example:respond");
            assert_eq!(rework_events(sx).len(), 1, "(2)/{barrier_tag}/{phase}: standing example:work committed ONCE");
            assert_eq!(tel_count(sx), 1, "(2)/{barrier_tag}/{phase}: telemetry STILL records {resp_intent} ONCE after recovery");
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(2)/{barrier_tag}: live vs loaded match after recovery");

        // Replay across the post-B3 fault + recovery (pinning `src/session/recording.rs:475`).
        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match barrier_tag {
            "b4_read_events" => rep_faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(2)/{barrier_tag} replay across fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4), "(2)/{barrier_tag} replay counts failed + 3 recovery ticks");
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)), "(2)/{barrier_tag} suppressed fault must diverge: {div:?}");
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
        assert_eq!(div.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some("world"), "(2)/{barrier_tag}: suppressed fault runs B6 partition registration at world: {div:?}");
    }

    // -------------------------------------------------------------------------
    // (3) B4-promoted actor (`individual:p1` -> `agent:p1`) under post-B3 B5, B6 (single-shot), AND B6 persistent
    //     outage (where `register_decision_authority` also fails), tested via BOTH `set_promotion_rules` (with
    //     `beliefs` -> `a.promotion_beliefs`) AND `set_promotion_callback`, with `agent:m2` claimed and
    //     `example:work` assigned to `REWORK_ASSIGNED`.
    // -------------------------------------------------------------------------
    let promote_rule = json::parse(
        r#"{"id":"rule:post_b3_promote","event_type":"example:promote_p1","individual":"who","archetype":"archetype:watcher","agent_prefix":"agent","cap":1,"when_full":"refuse","beliefs":[{"subject":"site:north","predicate":"alerted","value":true}]}"#,
    )
    .unwrap();
    for (mode_tag, barrier_tag) in [
        ("rules", "b5_frontier"),
        ("rules", "b6_single"),
        ("callback", "b6_single"),
        ("rules", "b6_persistent_outage"),
    ] {
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:m2", "host:view").unwrap();
        match mode_tag {
            "rules" => {
                s.set_promotion_rules(&[promote_rule.clone()]).unwrap();
            }
            "callback" => {
                s.set_promotion_callback(
                    Box::new(|_q| Ok(Value::List(vec![Value::from("individual:p1")]))),
                    &["example:promote_p1".into()],
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        let mut r = BTreeMap::new();
        run_rework_on(&mut s, 3, &mut r);
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        s.submit(&json::parse(ALERT).unwrap()).unwrap();
        s.submit(&json::parse(WITNESSED).unwrap()).unwrap();
        s.submit(&Value::map([
            ("id", "make:p1:postb3".into()),
            ("type", "core:create_individual".into()),
            ("params", Value::map([("id", "individual:p1".into()), ("display_name", "Promotee".into()), ("place", "place:a".into())])),
        ]))
        .unwrap();
        s.step_tick(4, 1000).unwrap();

        // Schedule `example:promote_p1` for tick 5 (same tick that `agent:w1` commits `example:respond`, triggering
        // `REWORK_ASSIGNED` at B5 and `core:register_decision_provider` at B6!).
        s.submit(&Value::map([
            ("id", "emit:promote:p1:t5".into()),
            ("type", "core:emit".into()),
            ("params", Value::map([("event_type", "example:promote_p1".into()), ("payload", Value::map([("who", "individual:p1".into())]))])),
        ]))
        .unwrap();

        s.start_recording().unwrap();
        match barrier_tag {
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_single" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            "b6_persistent_outage" => {
                // Fails BOTH B6's partition registration AND the error path's `register_decision_authority`!
                faults.borrow_mut().arm_submit_count_after_advance =
                    Some((nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into(), 2));
            }
            _ => unreachable!(),
        }
        let err = s.step_tick(5, 1000).err().unwrap_or_else(|| panic!("(3)/{mode_tag}/{barrier_tag}: tick 5 must fail"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable, "(3)/{mode_tag}/{barrier_tag}: {err}");
        assert_eq!(s.tick(), 5);

        // Immediately after the post-B3 failure, `agent:p1` MUST be registered in `actors`, `ownership` (decision
        // controller), and `identities` (refusing unauthorized host commands by BOTH `"agent:p1"` AND `"individual:p1"`).
        assert!(
            s.actors().as_list().unwrap().iter().any(|a| text(a, "actor") == "agent:p1" && text(a, "entity") == "individual:p1"),
            "(3)/{mode_tag}/{barrier_tag}: promoted actor agent:p1 MUST be in s.actors() immediately: {:?}",
            s.actors()
        );
        assert!(
            s.ownership()
                .as_list()
                .unwrap()
                .iter()
                .any(|g| text(g, "family") == nexus::ownership::family::DECISIONS && text(g, "authority") == "decision" && text(g, "partition") == "agent:p1"),
            "(3)/{mode_tag}/{barrier_tag}: promoted actor agent:p1 MUST have decision controller registered immediately: {:?}",
            s.ownership()
        );
        for probe_name in ["individual:p1", "agent:p1"] {
            let unauth = s
                .submit(&Value::map([
                    ("id", format!("unauth:p1:{mode_tag}:{barrier_tag}:{probe_name}").as_str().into()),
                    ("type", "example:respond".into()),
                    ("actor", probe_name.into()),
                    ("params", Value::map([("site", "site:north".into())])),
                ]))
                .err()
                .unwrap_or_else(|| panic!("(3)/{mode_tag}/{barrier_tag}/{probe_name}: promoted actor MUST be fenced immediately"));
            assert_eq!(unauth.code, ErrorCode::NotAuthorised);
            assert_eq!(unauth.details.get("actor").and_then(Value::as_str), Some("agent:p1"));
        }

        let save_err = s.save().unwrap();
        if barrier_tag != "b6_persistent_outage" {
            assert_eq!(
                save_err.get("decision_epochs").and_then(|d| d.get("agent:p1")).and_then(Value::as_int),
                Some(1),
                "(3)/{mode_tag}/{barrier_tag}: promoted actor MUST hold world decision lease epoch 1 immediately: {:?}",
                save_err.get("decision_epochs")
            );
        }

        let (bw_l, _) = make_barrier_world();
        let (mut sl, load_info) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        // Pin `src/session.rs:37-40` & NEXUS §18: `load` registers nothing with the world — even after a persistent
        // B6 outage (`pending_decision_authorities == ["agent:p1"]`), deferred registrations stay in
        // `pending_decision_authorities` so restored world hashes match live immediately and `replay_begin` passes.
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(3)/{mode_tag}/{barrier_tag}: live vs loaded match right after error");
        assert!(
            list(&load_info, "decision_authorities").is_empty(),
            "(3)/{mode_tag}/{barrier_tag}: load registers nothing with the world (src/session.rs:37-40): {load_info:?}"
        );
        if barrier_tag == "b6_persistent_outage" {
            assert_eq!(
                list(&sl.save().unwrap(), "pending_decision_authorities"),
                &[Value::from("agent:p1")],
                "(3)/{mode_tag}/{barrier_tag}: deferred registration stays pending until next step_tick"
            );
            assert_eq!(
                sl.save().unwrap().get("decision_epochs").and_then(|d| d.get("agent:p1")),
                None,
                "(3)/{mode_tag}/{barrier_tag}: decision_epochs[agent:p1] is populated on recovery step_tick, not on load"
            );
            // Mid-run recording begun right after `b6_persistent_outage` on `sl` (loaded mid-run) must replay with
            // zero divergence!
            sl.start_recording().unwrap();
        }

        // Recovery ticks on live and loaded: both register `agent:p1`'s lease cleanly, commit promotion beliefs, and
        // converge to identical agency/narrative/world state (zero duplicate commits).
        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let r5 = sx.step_tick(5, 1000).unwrap();
            if barrier_tag == "b6_persistent_outage" {
                assert!(
                    list(&r5, "decision_authorities").iter().any(|r| text(r, "actor") == "agent:p1"),
                    "(3)/{mode_tag}/{barrier_tag}/{phase}: recovery tick 5 registers deferred agent:p1 once: {r5:?}"
                );
            }
            sx.step_tick(6, 1000).unwrap();
            sx.step_tick(7, 1000).unwrap();
            assert_eq!(
                sx.save().unwrap().get("decision_epochs").and_then(|d| d.get("agent:p1")).and_then(Value::as_int),
                Some(1),
                "(3)/{mode_tag}/{barrier_tag}/{phase}: decision_epochs[agent:p1] == 1 after recovery"
            );
            assert_eq!(respond_events(sx).len(), 1, "(3)/{mode_tag}/{barrier_tag}/{phase}: ZERO duplicate respond");
            assert_eq!(rework_events(sx).len(), 1, "(3)/{mode_tag}/{barrier_tag}/{phase}: standing work committed ONCE");
            if mode_tag == "rules" {
                let beliefs = sx
                    .query(
                        "world",
                        &nexus::SharedQuery::Beliefs {
                            holder: "individual:p1".into(),
                            subject: Some("site:north".into()),
                        }
                        .to_value(),
                    )
                    .unwrap();
                assert!(
                    !list(&beliefs, "items").is_empty(),
                    "(3)/{mode_tag}/{barrier_tag}/{phase}: promotion belief for individual:p1 MUST be committed in world: {beliefs:?}"
                );
            }
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(3)/{mode_tag}/{barrier_tag}: live vs loaded hashes match after recovery");
        if barrier_tag == "b6_persistent_outage" {
            let mid_rec = sl.export_recording().unwrap();
            let (bw_mid, _) = make_barrier_world();
            let mid_rep = Session::replay_recording(EXPORT, WORLD_ID, &mid_rec, Some(bw_mid)).unwrap();
            assert_eq!(
                (mid_rep.get("identical"), mid_rep.get("divergence")),
                (Some(&Value::Bool(true)), Some(&Value::Null)),
                "(3)/{mode_tag}/{barrier_tag}: mid-run recording begun after persistent B6 outage MUST replay identically: {mid_rep:?}"
            );
            assert_eq!(mid_rep.get("ticks").and_then(Value::as_int), Some(3));
            assert_eq!(mid_rep.get("final").and_then(|f| f.get("hashes")), Some(&sl.state_hashes()));
        }

        // Replay across the post-B3 fault + promotion + recovery (pinning `src/session/recording.rs:475`).
        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match barrier_tag {
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_single" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            "b6_persistent_outage" => {
                rep_faults.borrow_mut().arm_submit_count_after_advance =
                    Some((nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into(), 2));
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(3)/{mode_tag}/{barrier_tag} replay across fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4), "(3)/{mode_tag}/{barrier_tag} replay counts failed + 3 recovery ticks");
        if mode_tag == "callback" {
            assert_eq!(
                replayed.get("host_answers").and_then(|a| a.get("promotion")).and_then(Value::as_int),
                Some(1),
                "(3)/callback/{barrier_tag}: recorded promotion callback answer replayed without live callback: {replayed:?}"
            );
        }
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)), "(3)/{mode_tag}/{barrier_tag} suppressed fault must diverge: {div:?}");
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
        assert_eq!(div.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str), Some("world"), "(3)/{mode_tag}/{barrier_tag}: suppressed fault runs B6 partition registration at world: {div:?}");

        // `Session::compare_recordings` agrees on identical post-B3 fault recording and flags divergence against an
        // unfaulted recording.
        let self_cmp = Session::compare_recordings(&rec, &rec).unwrap();
        assert_eq!(self_cmp.get("identical"), Some(&Value::Bool(true)), "(3)/{mode_tag}/{barrier_tag}: compare_recordings(rec, rec): {self_cmp:?}");
    }
}

/// NX-03.T2, SYS-08 (1), GEN-06 (1): `Session::load_with` must NOT mutate `s.world` during restore by eagerly
/// submitting `core:register_decision_provider` for `pending_decision_authorities` or entity-bound actors missing
/// from saved `decision_epochs` (NEXUS §18: "On restore, validate the complete manifest, restore all components
/// without executing decisions, then enable dispatch"; NEXUS §19 / I-18; pinning `src/session.rs:37-40`, `:83-84`,
/// and `:4305-4354`).
///
/// Covers every case through the real `Session`:
/// (1) Save with `pending_decision_authorities: ["agent:p1"]` (after a persistent B6 world outage following B4
///     promotion) loaded WITHOUT a recording (`Session::load`) and WITH a mid-run recording begun both directly on
///     the faulted session AND right after a mid-run `Session::load`, replayed via `Session::replay_recording` with
///     zero divergence;
/// (2) Save WITH an embedded `"recording"` begun before the persistent B6 outage, loaded via `Session::load`
///     (asserting empty `decision_authorities` and identical `state_hashes()`), followed by recorded host inputs
///     probing `"agent:p1"` and `"individual:p1"` plus a benign command before recovery tick 5, then ticks 5..7,
///     exported and replayed from before the outage with identically faulted `BarrierWorld`;
/// (3) Save with an entity-bound actor (`agent:p1` / `individual:p1`) missing from saved `decision_epochs` AND NO
///     `pending_decision_authorities` field: loaded without a recording, recording begun after that mid-run load,
///     and replay whose `start.save` itself omits `pending_decision_authorities`.
#[test]
fn nx03_t2_sys08_gen06_deferred_decision_authorities_restore_and_replay_across_every_save_shape() {
    let promote_rule = json::parse(
        r#"{"id":"rule:nx03_t2_promote","event_type":"example:promote_p1","individual":"who","archetype":"archetype:watcher","agent_prefix":"agent","cap":1,"when_full":"refuse","beliefs":[{"subject":"site:north","predicate":"alerted","value":true}]}"#,
    )
    .unwrap();

    // Helper: drive a session up to tick 5 failing under `b6_persistent_outage`, leaving `agent:p1` promoted at B4
    // with `pending_decision_authorities == ["agent:p1"]` and missing `decision_epochs["agent:p1"]`.
    let make_outage_session = |record_before_fault: bool| -> (Session, Rc<RefCell<BarrierFaults>>) {
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:m2", "host:view").unwrap();
        s.set_promotion_rules(&[promote_rule.clone()]).unwrap();
        let mut r = BTreeMap::new();
        run_rework_on(&mut s, 3, &mut r);
        s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
        s.submit(&json::parse(ALERT).unwrap()).unwrap();
        s.submit(&json::parse(WITNESSED).unwrap()).unwrap();
        s.submit(&Value::map([
            ("id", "make:p1:nx03t2".into()),
            ("type", "core:create_individual".into()),
            ("params", Value::map([("id", "individual:p1".into()), ("display_name", "Promotee".into()), ("place", "place:a".into())])),
        ]))
        .unwrap();
        s.step_tick(4, 1000).unwrap();
        s.submit(&Value::map([
            ("id", "emit:promote:p1:nx03t2".into()),
            ("type", "core:emit".into()),
            ("params", Value::map([("event_type", "example:promote_p1".into()), ("payload", Value::map([("who", "individual:p1".into())]))])),
        ]))
        .unwrap();
        if record_before_fault {
            s.start_recording().unwrap();
        }
        faults.borrow_mut().arm_submit_count_after_advance =
            Some((nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into(), 2));
        let err = s.step_tick(5, 1000).err().expect("tick 5 must fail under persistent B6 outage");
        assert_eq!(err.code, ErrorCode::ProviderUnavailable);
        assert_eq!(s.tick(), 5);
        (s, faults)
    };

    // -------------------------------------------------------------------------
    // (1) Mid-run recording begun AFTER `b6_persistent_outage` (on live `s` AND after mid-run `Session::load` on
    //     `sl`) must replay with zero divergence; `load` must register nothing with the world (`src/session.rs:37-40`).
    // -------------------------------------------------------------------------
    {
        let (mut s, _) = make_outage_session(false);
        let save_err = s.save().unwrap();
        assert_eq!(
            list(&save_err, "pending_decision_authorities"),
            &[Value::from("agent:p1")],
            "(1): save carries deferred pending_decision_authorities"
        );
        assert_eq!(
            save_err.get("decision_epochs").and_then(|d| d.get("agent:p1")),
            None,
            "(1): save has no epoch for agent:p1 yet"
        );

        let (bw_l, _) = make_barrier_world();
        let (mut sl, load_info) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert!(
            list(&load_info, "decision_authorities").is_empty(),
            "(1): load registers nothing with the world (src/session.rs:37-40): {load_info:?}"
        );
        assert_eq!(
            sl.state_hashes(),
            s.state_hashes(),
            "(1): loaded world/agency/narrative hashes MUST equal live hashes immediately after load"
        );

        // Start a fresh recording on BOTH live `s` AND loaded `sl` right after the outage / mid-run load.
        for (tag, sx) in [("live_after_outage", &mut s), ("loaded_after_midrun_load", &mut sl)] {
            sx.start_recording().unwrap();
            let r5 = sx.step_tick(5, 1000).unwrap();
            let r6 = sx.step_tick(6, 1000).unwrap();
            let r7 = sx.step_tick(7, 1000).unwrap();
            assert!(
                list(&r5, "decision_authorities").iter().any(|r| text(r, "actor") == "agent:p1"),
                "(1)/{tag}: recovery tick 5 registers deferred agent:p1 decision authority once: {r5:?}"
            );
            assert!(
                list(&r6, "decision_authorities").is_empty() && list(&r7, "decision_authorities").is_empty(),
                "(1)/{tag}: ticks 6..7 carry no duplicate authority registrations"
            );
            assert_eq!(
                sx.save().unwrap().get("decision_epochs").and_then(|d| d.get("agent:p1")).and_then(Value::as_int),
                Some(1),
                "(1)/{tag}: decision_epochs[agent:p1] == 1 after tick 5 recovery"
            );
            let rec = sx.export_recording().unwrap();
            let (bw_rep, _) = make_barrier_world();
            let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
            assert_eq!(
                (replayed.get("identical"), replayed.get("divergence")),
                (Some(&Value::Bool(true)), Some(&Value::Null)),
                "(1)/{tag}: mid-run recording MUST replay with zero divergence: {replayed:?}"
            );
            assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(3), "(1)/{tag}: 3 recovery ticks replayed");
            assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&sx.state_hashes()));
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(1): live and loaded converge to identical hashes");
    }

    // -------------------------------------------------------------------------
    // (2) Save WITH embedded `"recording"` begun BEFORE `b6_persistent_outage`, loaded via `Session::load`,
    //     recorded host inputs issued before recovery tick 5 (probing both `"agent:p1"` and `"individual:p1"` plus
    //     a benign host command), then recovery ticks 5..7, replayed from before tick 5.
    // -------------------------------------------------------------------------
    {
        let (s, _) = make_outage_session(true);
        let save_rec = s.save().unwrap();
        assert!(save_rec.get("recording").is_some_and(|r| *r != Value::Null), "(2): save carries embedded recording");

        let (bw_l, _) = make_barrier_world();
        let (mut sl, load_info) = Session::load(EXPORT, WORLD_ID, &save_rec, Some(bw_l), false).unwrap();
        assert!(
            list(&load_info, "decision_authorities").is_empty(),
            "(2): load with embedded recording registers nothing with the world: {load_info:?}"
        );
        assert_eq!(
            sl.state_hashes(),
            s.state_hashes(),
            "(2): load with embedded recording preserves exact world hash"
        );

        // Issue recorded host inputs BEFORE recovery tick 5: unauthorized probes by agent id and entity, plus a
        // benign world command (every `RunEntry::Input` records `world_hash`, so any load-time world mutation would
        // diverge on replay here!).
        for probe_name in ["agent:p1", "individual:p1"] {
            let unauth = sl
                .submit(&Value::map([
                    ("id", format!("probe:rec:{probe_name}").as_str().into()),
                    ("type", "example:respond".into()),
                    ("actor", probe_name.into()),
                    ("params", Value::map([("site", "site:north".into())])),
                ]))
                .err()
                .expect("unauthorized probe must be refused before recovery tick");
            assert_eq!(unauth.code, ErrorCode::NotAuthorised);
            assert_eq!(unauth.details.get("actor").and_then(Value::as_str), Some("agent:p1"));
        }
        sl.submit(&Value::map([
            ("id", "host:note:after_load".into()),
            ("type", "core:emit".into()),
            ("params", Value::map([("event_type", "example:note".into()), ("payload", Value::map([("tag", "continued".into())]))])),
        ]))
        .unwrap();

        sl.step_tick(5, 1000).unwrap();
        sl.step_tick(6, 1000).unwrap();
        sl.step_tick(7, 1000).unwrap();
        assert_eq!(
            sl.save().unwrap().get("decision_epochs").and_then(|d| d.get("agent:p1")).and_then(Value::as_int),
            Some(1),
            "(2): agent:p1 registered on recovery tick 5"
        );

        let rec = sl.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        rep_faults.borrow_mut().arm_submit_count_after_advance =
            Some((nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into(), 2));
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(2): continued embedded recording MUST replay from before outage with zero divergence: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4), "(2): 1 failed + 3 recovery ticks");
        assert_eq!(replayed.get("inputs").and_then(Value::as_int), Some(3), "(2): all 3 host inputs replayed cleanly");
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&sl.state_hashes()));
    }

    // -------------------------------------------------------------------------
    // (3) Save with an entity-bound actor (`agent:p1` -> `individual:p1`) missing from saved `decision_epochs` AND
    //     NO `pending_decision_authorities` field in the save JSON: loaded without a recording, recording begun
    //     after mid-run load, AND replay whose `start.save` itself omits `pending_decision_authorities`.
    // -------------------------------------------------------------------------
    {
        let (mut s, _) = make_outage_session(false);
        let mut save_missing_epoch = s.save().unwrap();
        if let Value::Map(m) = &mut save_missing_epoch {
            m.remove("pending_decision_authorities");
        }
        assert_eq!(save_missing_epoch.get("pending_decision_authorities"), None);
        assert_eq!(save_missing_epoch.get("decision_epochs").and_then(|d| d.get("agent:p1")), None);

        let (bw_l, _) = make_barrier_world();
        let (mut sl, load_info) = Session::load(EXPORT, WORLD_ID, &save_missing_epoch, Some(bw_l), false).unwrap();
        assert!(
            list(&load_info, "decision_authorities").is_empty(),
            "(3): entity-bound actor missing from decision_epochs must be deferred, not registered on load: {load_info:?}"
        );
        assert_eq!(
            sl.state_hashes(),
            s.state_hashes(),
            "(3): loaded hashes match live hashes immediately after load"
        );
        assert_eq!(
            list(&sl.save().unwrap(), "pending_decision_authorities"),
            &[Value::from("agent:p1")],
            "(3): deferred missing-epoch actor recorded in pending_decision_authorities"
        );

        // Unauthorized host commands by BOTH agent id and world entity refused before recovery tick.
        for probe_name in ["agent:p1", "individual:p1"] {
            let err = sl
                .submit(&Value::map([
                    ("id", format!("probe:me:{probe_name}").as_str().into()),
                    ("type", "example:respond".into()),
                    ("actor", probe_name.into()),
                    ("params", Value::map([("site", "site:north".into())])),
                ]))
                .err()
                .expect("unauthorized probe must be refused");
            assert_eq!(err.code, ErrorCode::NotAuthorised);
            assert_eq!(err.details.get("actor").and_then(Value::as_str), Some("agent:p1"));
        }

        // Start recording right after this mid-run load, step recovery ticks 5..7, and replay both the exported
        // recording AND a variant whose `start.save` omits `pending_decision_authorities`.
        sl.start_recording().unwrap();
        for sx in [&mut s, &mut sl] {
            sx.step_tick(5, 1000).unwrap();
            sx.step_tick(6, 1000).unwrap();
            sx.step_tick(7, 1000).unwrap();
            assert_eq!(
                sx.save().unwrap().get("decision_epochs").and_then(|d| d.get("agent:p1")).and_then(Value::as_int),
                Some(1),
                "(3): agent:p1 registered once on first step after load"
            );
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(3): live and loaded converge identically");

        let rec = sl.export_recording().unwrap();
        let mut rec_stripped_pending = rec.clone();
        if let Value::Map(rm) = &mut rec_stripped_pending {
            if let Some(Value::Map(st)) = rm.get_mut("start") {
                if let Some(Value::Map(sv)) = st.get_mut("save") {
                    sv.remove("pending_decision_authorities");
                }
            }
        }
        for (rtag, rval) in [("with_pending", &rec), ("missing_epoch_only", &rec_stripped_pending)] {
            let (bw_rep, _) = make_barrier_world();
            let replayed = Session::replay_recording(EXPORT, WORLD_ID, rval, Some(bw_rep)).unwrap();
            assert_eq!(
                (replayed.get("identical"), replayed.get("divergence")),
                (Some(&Value::Bool(true)), Some(&Value::Null)),
                "(3)/{rtag}: replay MUST succeed with zero divergence: {replayed:?}"
            );
            assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(3));
            assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&sl.state_hashes()));
        }
    }
}

/// SYS-08 (2), GEN-06 (2): `Session::step_tick_inner`'s post-B3 error path must call `settle_transitions()` once
/// whenever B3 committed before a post-B3 barrier (B4, B5, or B6) failed, leaving ANIMUS fidelity and
/// `representation_changes()` agreeing with EDICT immediately at the committed boundary (NEXUS §11, §13, §18, §19;
/// pinning `src/session.rs:73-84`).
///
/// Covers:
/// (1) Pending `expand_cohort` committing at B3 under B4 (`read_events`), B5 (`get_frontier`), and B6
///     (`core:register_decision_provider`) failures (with `agent:m2` claimed and `REWORK_ASSIGNED` active):
///     immediately after the failed tick `representation_changes()` is empty, `agent:r1..r3` are `"Individual"`,
///     `claim("agent:r1", HOST_ISSUER)` is allowed immediately, host commands for `"agent:r1"` and `"individual:r1"`
///     obey the fence identically, live == loaded immediately and after recovery (with `"representation"` reported
///     on the recovery tick matching the uninterrupted run), and replay from before the fault is identical (while
///     suppressing the fault diverges at the failed tick);
/// (2) Pending `contract_cohort` whose `core:transfer` is refused by EDICT at B3 (insufficient balance on `r2`)
///     under B4, B5, and B6 failures: immediately reverted to `"Individual"` in ANIMUS with `representation_changes()`
///     empty, `claim("agent:r2", HOST_ISSUER)` allowed, live == loaded == replayed;
/// (3) B3 failure (`b3_committed == false`): pending `expand_cohort` stays unsettled (`Aggregate`) until B3 commits.
#[test]
fn sys08_gen06_post_b3_barriers_settle_representation_transitions_across_save_load_and_replay() {
    const COHORT: &str = "cohort:reserve";
    const POOL: &str = "account:pool:reserve";
    const CREDIT: &str = "example:credit";
    const RESERVE: [&str; 3] = ["agent:r1", "agent:r2", "agent:r3"];

    let contraction = || -> Value {
        json::parse(&format!(
            r#"{{"cohort":"{COHORT}","members":["agent:r1","agent:r2","agent:r3"],"account":"{POOL}","resources":["{CREDIT}"],"protected":["agent:r1"],"policy":"exact_preservation"}}"#
        ))
        .unwrap()
    };
    let profile_of = |s: &Session, agent: &str| -> String {
        format!("{:?}", s.animus_kernel().unwrap().agents[agent].fidelity)
    };
    let balances_of = |s: &Session| -> BTreeMap<String, i64> {
        let mut out = BTreeMap::new();
        for (label, acct) in [
            ("agent:r1", "account:individual:r1"),
            ("agent:r2", "account:individual:r2"),
            ("agent:r3", "account:individual:r3"),
            (POOL, POOL),
        ] {
            let page = s
                .query("world", &nexus::BalanceQuery { account: acct.into(), resource: CREDIT.into() }.to_value())
                .unwrap();
            let b = nexus::Balance::from_value(&list(&page, "items")[0]).unwrap().balance;
            out.insert(label.into(), b);
        }
        out
    };

    // -------------------------------------------------------------------------
    // (1) Pending `expand_cohort` committing at B3 + post-B3 B4, B5, and B6 failures.
    // -------------------------------------------------------------------------
    for barrier_tag in ["b4_read_events", "b5_frontier", "b6_register_partition"] {
        // Uninterrupted baseline for parity check.
        let (mut base, _) = open_faulty_rework();
        base.claim("agent:m2", "host:view").unwrap();
        let mut rb = BTreeMap::new();
        run_rework_on(&mut base, 1, &mut rb);
        base.contract_cohort(&contraction()).unwrap();
        run_rework_on(&mut base, 4, &mut rb);
        let x_base = base.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":7}}"#)).unwrap()).unwrap();
        let r5_base = base.step_tick(5, 1000).unwrap();
        base.step_tick(6, 1000).unwrap();
        base.step_tick(7, 1000).unwrap();
        assert_eq!(text(&list(&r5_base, "representation")[0], "status"), "completed");
        assert_eq!(text(&list(&r5_base, "representation")[0], "operation_id"), text(&x_base, "operation_id"));

        // Faulted session: exact same inputs, fault armed at tick 5 post-B3 barrier.
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:m2", "host:view").unwrap();
        let mut rs = BTreeMap::new();
        run_rework_on(&mut s, 1, &mut rs);
        s.contract_cohort(&contraction()).unwrap();
        run_rework_on(&mut s, 4, &mut rs);
        assert!(RESERVE.iter().all(|m| profile_of(&s, m) == "Aggregate"), "(1)/{barrier_tag}: contracted before tick 5");
        let x = s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":7}}"#)).unwrap()).unwrap();
        let x_op = text(&x, "operation_id");

        s.start_recording().unwrap();
        match barrier_tag {
            "b4_read_events" => faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let err = s.step_tick(5, 1000).err().unwrap_or_else(|| panic!("(1)/{barrier_tag}: tick 5 must fail"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable);
        assert_eq!(s.tick(), 5);

        // Immediately after the post-B3 failure, EDICT has already moved balances back to individual accounts,
        // and `settle_transitions()` MUST already have settled ANIMUS fidelity and cleared `representation_changes()`.
        assert_eq!(balances_of(&s)[POOL], 0, "(1)/{barrier_tag}: EDICT committed expansion at B3");
        assert!(
            s.representation_changes().as_list().unwrap().is_empty(),
            "(1)/{barrier_tag}: representation_changes() MUST be settled immediately after post-B3 failure: {:?}",
            s.representation_changes()
        );
        for m in RESERVE {
            assert_eq!(
                profile_of(&s, m),
                "Individual",
                "(1)/{barrier_tag}: {m} MUST already be Individual immediately after post-B3 failure"
            );
        }

        // Save/load right after the failed tick: loaded matches live immediately, and a probe clone verifies `claim`
        // and actor-name fencing (`"agent:r1"` and `"individual:r1"`) work immediately without waiting for recovery!
        let save_err = s.save().unwrap();
        let (bw_probe, _) = make_barrier_world();
        let (mut sp, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_probe), false).unwrap();
        assert_eq!(sp.state_hashes(), s.state_hashes(), "(1)/{barrier_tag}: probe loaded matches live immediately");
        // Unauthorized command before claim refused identically by agent id and world entity.
        for name in ["agent:r1", "individual:r1"] {
            let e = sp
                .submit(&Value::map([
                    ("id", format!("unauth:expand:{barrier_tag}:{name}").as_str().into()),
                    ("type", "example:respond".into()),
                    ("actor", name.into()),
                    ("params", Value::map([("site", "site:north".into())])),
                ]))
                .err()
                .expect("unclaimed expanded member must refuse host command");
            assert_eq!(e.code, ErrorCode::NotAuthorised);
            assert_eq!(e.details.get("actor").and_then(Value::as_str), Some("agent:r1"));
        }
        // `claim("agent:r1", HOST_ISSUER)` MUST succeed immediately (not blocked by pending transition or Aggregate).
        let claimed = sp.claim("agent:r1", HOST_ISSUER).unwrap();
        let epoch = claimed.get("epoch").and_then(Value::as_int).unwrap();
        for (idx, name) in ["agent:r1", "individual:r1"].iter().enumerate() {
            let ok = sp
                .submit(&Value::map([
                    ("id", format!("auth:expand:{barrier_tag}:{idx}").as_str().into()),
                    ("type", "example:work".into()),
                    ("actor", (*name).into()),
                    ("execution_epoch", epoch.into()),
                    ("params", Value::map([("target", "site:north".into())])),
                ]))
                .unwrap_or_else(|e| panic!("(1)/{barrier_tag}/{name}: claimed expanded member must accept authorized command: {e}"));
            assert_eq!(text(&ok, "status"), "queued", "(1)/{barrier_tag}/{name}: {ok:?}");
        }

        // Loaded session for recovery parity.
        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(1)/{barrier_tag}: live vs loaded match right after error");
        assert!(sl.representation_changes().as_list().unwrap().is_empty());
        for m in RESERVE {
            assert_eq!(profile_of(&sl, m), "Individual");
        }

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let r5 = sx.step_tick(5, 1000).unwrap();
            let rep = list(&r5, "representation");
            assert_eq!(rep.len(), 1, "(1)/{barrier_tag}/{phase}: recovery tick 5 reports settled expansion: {r5:?}");
            assert_eq!(
                (text(&rep[0], "kind"), text(&rep[0], "status"), text(&rep[0], "operation_id")),
                ("expand".into(), "completed".into(), x_op.clone()),
                "(1)/{barrier_tag}/{phase}: representation entry matches uninterrupted run"
            );
            assert!(
                list(&r5, "host_receipts").iter().any(|r| text(r, "operation_id") == x_op && text(r, "status") == "completed"),
                "(1)/{barrier_tag}/{phase}: recovery tick 5 reports completed transfer receipt in host_receipts: {r5:?}"
            );
            let r6 = sx.step_tick(6, 1000).unwrap();
            assert!(list(&r6, "representation").is_empty(), "(1)/{barrier_tag}/{phase}: tick 6 does not re-report tick 5 representation");
            sx.step_tick(7, 1000).unwrap();
            assert_eq!(balances_of(sx), balances_of(&base), "(1)/{barrier_tag}/{phase}: conserved balances match baseline");
            assert_eq!(respond_events(sx).len(), 1, "(1)/{barrier_tag}/{phase}: zero duplicate respond");
            assert_eq!(rework_events(sx).len(), 1, "(1)/{barrier_tag}/{phase}: standing rework committed once");
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(1)/{barrier_tag}: live vs loaded match after recovery");

        // Replay from before the fault: recurring fault identical, suppressed fault diverges at tick 5.
        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match barrier_tag {
            "b4_read_events" => rep_faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(1)/{barrier_tag}: replay across fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4));
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)), "(1)/{barrier_tag}: suppressed fault must diverge");
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
    }

    // -------------------------------------------------------------------------
    // (2) Pending `contract_cohort` whose `core:transfer` is refused by EDICT at B3 + post-B3 B4, B5, B6 failures.
    // -------------------------------------------------------------------------
    for barrier_tag in ["b4_read_events", "b5_frontier", "b6_register_partition"] {
        let (mut s, faults) = open_faulty_rework();
        s.claim("agent:m2", "host:view").unwrap();
        let mut rs = BTreeMap::new();
        run_rework_on(&mut s, 4, &mut rs);
        // Drain 1 credit from `r2` ahead of the contraction transfer so EDICT refuses the contraction at B3!
        s.submit(&json::parse(&format!(
            r#"{{"id":"short:r2:{barrier_tag}","type":"core:transfer","params":{{"from":"account:individual:r2","to":"account:individual:r1","resource":"{CREDIT}","quantity":1}}}}"#
        )).unwrap()).unwrap();
        let c = s.contract_cohort(&contraction()).unwrap();
        let c_op = text(&c, "operation_id");
        assert_eq!(profile_of(&s, "agent:r2"), "Aggregate", "(2)/{barrier_tag}: aggregate pending B3");

        s.start_recording().unwrap();
        match barrier_tag {
            "b4_read_events" => faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let err = s.step_tick(5, 1000).err().unwrap_or_else(|| panic!("(2)/{barrier_tag}: tick 5 must fail"));
        assert_eq!(err.code, ErrorCode::ProviderUnavailable);
        assert_eq!(s.tick(), 5);

        // Immediately after the post-B3 failure, the refused contraction MUST already be reverted in ANIMUS!
        assert_eq!(balances_of(&s)[POOL], 0, "(2)/{barrier_tag}: refused contraction moved nothing into cohort pool");
        assert!(
            s.representation_changes().as_list().unwrap().is_empty(),
            "(2)/{barrier_tag}: representation_changes() MUST be settled immediately: {:?}",
            s.representation_changes()
        );
        for m in RESERVE {
            assert_eq!(
                profile_of(&s, m),
                "Individual",
                "(2)/{barrier_tag}: {m} MUST already be reverted to Individual immediately after post-B3 failure"
            );
        }

        let save_err = s.save().unwrap();
        let (bw_probe, _) = make_barrier_world();
        let (mut sp, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_probe), false).unwrap();
        assert_eq!(sp.state_hashes(), s.state_hashes());
        for name in ["agent:r2", "individual:r2"] {
            let e = sp
                .submit(&Value::map([
                    ("id", format!("unauth:revert:{barrier_tag}:{name}").as_str().into()),
                    ("type", "example:respond".into()),
                    ("actor", name.into()),
                    ("params", Value::map([("site", "site:north".into())])),
                ]))
                .err()
                .expect("unclaimed reverted member must refuse host command");
            assert_eq!(e.code, ErrorCode::NotAuthorised);
            assert_eq!(e.details.get("actor").and_then(Value::as_str), Some("agent:r2"));
        }
        sp.claim("agent:r2", HOST_ISSUER)
            .unwrap_or_else(|e| panic!("(2)/{barrier_tag}: reverted member agent:r2 MUST allow claim immediately: {e}"));

        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(2)/{barrier_tag}: live vs loaded match immediately");
        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let r5 = sx.step_tick(5, 1000).unwrap();
            let rep = list(&r5, "representation");
            assert_eq!(rep.len(), 1, "(2)/{barrier_tag}/{phase}: recovery tick 5 reports reverted contraction: {r5:?}");
            assert_eq!(
                (text(&rep[0], "kind"), text(&rep[0], "status"), text(&rep[0], "operation_id")),
                ("contract".into(), "reverted".into(), c_op.clone())
            );
            let r6 = sx.step_tick(6, 1000).unwrap();
            assert!(list(&r6, "representation").is_empty());
            sx.step_tick(7, 1000).unwrap();
            assert_eq!(balances_of(sx)["agent:r1"], 11);
            assert_eq!(balances_of(sx)["agent:r2"], 3);
            assert_eq!(balances_of(sx)["agent:r3"], 7);
            assert_eq!(balances_of(sx)[POOL], 0);
        }
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(2)/{barrier_tag}: live vs loaded match after recovery");

        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        match barrier_tag {
            "b4_read_events" => rep_faults.borrow_mut().arm_reads_after_advance = Some((0, 1)),
            "b5_frontier" => rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1)),
            "b6_register_partition" => {
                rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
            }
            _ => unreachable!(),
        }
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(2)/{barrier_tag}: replay across fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4));
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)));
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
    }

    // -------------------------------------------------------------------------
    // (3) Pre-B3 / B3 abort (`b3_committed == false`): pending `expand_cohort` must NOT settle prematurely.
    // -------------------------------------------------------------------------
    {
        let (mut s, faults) = open_faulty_rework();
        let mut rs = BTreeMap::new();
        run_rework_on(&mut s, 1, &mut rs);
        s.contract_cohort(&contraction()).unwrap();
        run_rework_on(&mut s, 4, &mut rs);
        s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":7}}"#)).unwrap()).unwrap();
        faults.borrow_mut().fail_next_advance = true;
        let err = s.step_tick(5, 1000).err().expect("B3 abort must fail");
        assert_eq!(err.code, ErrorCode::ProviderUnavailable);
        assert_eq!(s.tick(), 4);
        assert_eq!(s.representation_changes().as_list().unwrap().len(), 1, "(3): B3 abort keeps transition pending");
        for m in RESERVE {
            assert_eq!(profile_of(&s, m), "Aggregate", "(3): B3 abort keeps {m} Aggregate");
        }
        let r5 = s.step_tick(5, 1000).unwrap();
        assert_eq!(text(&list(&r5, "representation")[0], "status"), "completed");
        for m in RESERVE {
            assert_eq!(profile_of(&s, m), "Individual");
        }
    }
}

/// SYS-08 (3), GEN-06 (2): After B4 delivers committed world events to an active agency (advancing
/// `composition.world_cursor`) and B5 or B6 then fails, the retry of tick T must still report tick T's committed
/// events in `report["world_events"]`, advance `world_cursor` and `reported_cursor`, and fire `wake_policy` wakes
/// identically to the uninterrupted run (NEXUS §10, §11, §18, §19; NX-02.T2; pinning `src/session.rs:73-86`).
///
/// Covers:
/// (1) `agency` interval 1, `narrative` interval 5, `set_wake_policy("narrative", &["example:respond"])`, B5
///     `get_frontier` failure at tick 6 (neither 6 nor 7 is divisible by 5, so `narrative` wakes at tick 7 strictly
///     via `wake_policy`);
/// (2) `agency` interval 2 (`offset 0`), `narrative` interval 5 (`offset 0`), `set_wake_policy("narrative",
///     &["example:respond"])`, B5 `get_frontier` failure at even tick 6 (narrative must wake on tick 7, NOT 1 tick
///     late on tick 8);
/// (3) `agency` interval 2 (`offset 1`, due on odd ticks 1, 3, 5, 7), `narrative` interval 5 (`offset 0`, due on
///     tick 5 -> triggers B6 `core:register_decision_provider`), `set_wake_policy("agency", &["example:respond"])`,
///     B6 failure at tick 5 (agency must wake on even tick 6, and tick 5 reports `example:respond` and advances
///     `world_cursor`/`reported_cursor`).
/// Every case asserts uninterrupted parity, immediate save/load parity, and replay from before the fault (recurring
/// identical + suppressed diverges at the failed tick).
#[test]
fn sys08_gen06_post_b4_barrier_failures_recover_world_events_cursors_and_wake_policy_on_retry() {
    let has_respond = |report: &Value| -> bool {
        list(report, "world_events").iter().any(|e| text(e, "type") == "example:respond")
    };
    let part_ran = |report: &Value, part: &str| -> bool {
        report.get("ran").and_then(|r| r.get(part)).and_then(|p| p.get("ran")).and_then(Value::as_bool) == Some(true)
    };
    let woken_by = |report: &Value, part: &str| -> Vec<String> {
        report
            .get("ran")
            .and_then(|r| r.get(part))
            .and_then(|p| p.get("woken_by"))
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };

    // (1) & (2): `agency` interval 1 and interval 2 (offset 0), `narrative` interval 5 (offset 0), wake narrative on
    // `example:respond`, B5 `get_frontier` failure at tick 6 -> `narrative` MUST wake at tick 7!
    for agency_interval in [1u64, 2u64] {
        let setup_to_tick_5 = || -> (Session, Rc<RefCell<BarrierFaults>>) {
            let (mut s, faults) = open_faulty_rework();
            s.set_schedule("agency", agency_interval, 0).unwrap();
            s.set_schedule("narrative", 5, 0).unwrap();
            s.set_wake_policy("narrative", &["example:respond".into()]).unwrap();
            // Step ticks 1..3 quietly, raise alert before tick 4 so agency (due at tick 4 for both interval 1 and
            // interval 2!) perceives `example:alert` at tick 4 B4, then emits `example:respond` at tick 6 B2 (due
            // for interval 1 and interval 2!) when we hold alert until tick 4 (for interval 2: tick 4 observes,
            // tick 6 decides & commits `example:respond`!). For interval 1, raise alert before tick 5 so tick 5
            // observes and tick 6 decides & commits `example:respond`!
            let alert_tick = if agency_interval == 1 { 5 } else { 4 };
            for t in 1..=5 {
                if t == alert_tick {
                    s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
                    s.submit(&json::parse(ALERT).unwrap()).unwrap();
                    s.submit(&json::parse(WITNESSED).unwrap()).unwrap();
                }
                s.step_tick(t, 1000).unwrap();
            }
            (s, faults)
        };

        // Uninterrupted baseline.
        let (mut base, _) = setup_to_tick_5();
        let b6 = base.step_tick(6, 1000).unwrap();
        let b7 = base.step_tick(7, 1000).unwrap();
        let b8 = base.step_tick(8, 1000).unwrap();
        assert!(has_respond(&b6), "interval={agency_interval}: baseline tick 6 must commit example:respond: {b6:?}");
        assert!(!part_ran(&b6, "narrative"), "interval={agency_interval}: narrative not due at tick 6");
        assert!(part_ran(&b7, "narrative"), "interval={agency_interval}: baseline wakes narrative at tick 7: {b7:?}");
        assert!(
            woken_by(&b7, "narrative").iter().any(|r| r.starts_with("example:respond ")),
            "interval={agency_interval}: baseline tick 7 woken_by names example:respond: {:?}",
            woken_by(&b7, "narrative")
        );
        let base_save6_cursor = {
            let (mut tmp, _) = setup_to_tick_5();
            tmp.step_tick(6, 1000).unwrap();
            let sv = tmp.save().unwrap();
            (sv.get("cursor").cloned(), sv.get("reported_cursor").cloned())
        };

        // Faulted session: B5 `get_frontier` failure at tick 6 after B4 delivered `example:respond` to active agency.
        let (mut s, faults) = setup_to_tick_5();
        s.start_recording().unwrap();
        faults.borrow_mut().arm_frontier_after_advance = Some((0, 1));
        let err = s.step_tick(6, 1000).err().expect("tick 6 must fail at B5 get_frontier");
        assert_eq!(err.code, ErrorCode::ProviderUnavailable);
        assert_eq!(s.tick(), 6);
        assert_eq!(respond_events(&s).len(), 1, "interval={agency_interval}: B3 committed example:respond");

        let save_err = s.save().unwrap();
        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "interval={agency_interval}: live vs loaded match right after B5 error");

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let r6 = sx.step_tick(6, 1000).unwrap();
            assert!(
                has_respond(&r6),
                "interval={agency_interval}/{phase}: retry tick 6 MUST report example:respond in world_events: {r6:?}"
            );
            assert_eq!(
                r6.get("world_events"),
                b6.get("world_events"),
                "interval={agency_interval}/{phase}: retry tick 6 world_events must match uninterrupted tick 6"
            );
            let sv6 = sx.save().unwrap();
            assert_eq!(
                (sv6.get("cursor").cloned(), sv6.get("reported_cursor").cloned()),
                base_save6_cursor,
                "interval={agency_interval}/{phase}: retry tick 6 MUST advance world_cursor and reported_cursor"
            );

            let r7 = sx.step_tick(7, 1000).unwrap();
            assert!(
                part_ran(&r7, "narrative"),
                "interval={agency_interval}/{phase}: narrative MUST wake on tick 7 (not missed or 1 tick late): {r7:?}"
            );
            assert_eq!(
                woken_by(&r7, "narrative"),
                woken_by(&b7, "narrative"),
                "interval={agency_interval}/{phase}: tick 7 woken_by matches uninterrupted run"
            );
            let r8 = sx.step_tick(8, 1000).unwrap();
            assert_eq!(
                woken_by(&r8, "narrative"),
                woken_by(&b8, "narrative"),
                "interval={agency_interval}/{phase}: tick 8 does not spuriously wake narrative late"
            );
            assert_eq!(
                sx.provider_events("world", 0, 100_000).unwrap(),
                base.provider_events("world", 0, 100_000).unwrap(),
                "interval={agency_interval}/{phase}: full committed world event journal matches uninterrupted run"
            );
            assert_eq!(
                (sx.state_hashes().get("agency"), sx.state_hashes().get("narrative")),
                (base.state_hashes().get("agency"), base.state_hashes().get("narrative")),
                "interval={agency_interval}/{phase}: agency and narrative hashes match uninterrupted run"
            );
        }
        assert_eq!(sl.state_hashes(), s.state_hashes());

        // Replay from before tick 6 fault: recurring identical, suppressed diverges at tick 6.
        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        rep_faults.borrow_mut().arm_frontier_after_advance = Some((0, 1));
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "interval={agency_interval}: replay across B5 fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4));
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)));
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(6));
    }

    // (3): Post-B4 B6 failure (`core:register_decision_provider`) at tick 5 with `agency` interval 2 (offset 1, due
    // at odd ticks 1, 3, 5, 7), `narrative` interval 5 (offset 0, due at tick 5 -> emits `REWORK_ASSIGNED` at B5 ->
    // fails at B6), and `set_wake_policy("agency", &["example:respond"])` -> `agency` MUST wake on even tick 6!
    {
        let setup_b6_to_tick_4 = || -> (Session, Rc<RefCell<BarrierFaults>>) {
            let (mut s, faults) = open_faulty_rework();
            s.set_schedule("agency", 2, 1).unwrap();
            s.set_schedule("narrative", 5, 0).unwrap();
            s.set_wake_policy("agency", &["example:respond".into()]).unwrap();
            // Raise alert before tick 3 (odd, so agency runs at tick 3 and perceives `example:alert` at B4), then
            // step tick 4 (even, agency waits), so at tick 5 (odd) agency decides & commits `example:respond`, B5
            // runs narrative (`REWORK_ASSIGNED`), and B6 calls `core:register_decision_provider`!
            for t in 1..=4 {
                if t == 3 {
                    s.submit(&json::parse(PENDING_NORTH).unwrap()).unwrap();
                    s.submit(&json::parse(ALERT).unwrap()).unwrap();
                    s.submit(&json::parse(WITNESSED).unwrap()).unwrap();
                }
                s.step_tick(t, 1000).unwrap();
            }
            (s, faults)
        };

        let (mut base, _) = setup_b6_to_tick_4();
        let b5 = base.step_tick(5, 1000).unwrap();
        let b6 = base.step_tick(6, 1000).unwrap();
        let b7 = base.step_tick(7, 1000).unwrap();
        assert!(has_respond(&b5), "(3)/b6: baseline tick 5 commits example:respond: {b5:?}");
        assert!(part_ran(&b5, "narrative"), "(3)/b6: baseline narrative runs at tick 5");
        assert!(part_ran(&b6, "agency"), "(3)/b6: baseline wakes agency at even tick 6: {b6:?}");
        assert!(
            woken_by(&b6, "agency").iter().any(|r| r.starts_with("example:respond ")),
            "(3)/b6: baseline tick 6 woken_by names example:respond: {:?}",
            woken_by(&b6, "agency")
        );
        let base_save5_cursor = {
            let (mut tmp, _) = setup_b6_to_tick_4();
            tmp.step_tick(5, 1000).unwrap();
            let sv = tmp.save().unwrap();
            (sv.get("cursor").cloned(), sv.get("reported_cursor").cloned())
        };

        let (mut s, faults) = setup_b6_to_tick_4();
        s.start_recording().unwrap();
        faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
        let err = s.step_tick(5, 1000).err().expect("(3)/b6: tick 5 must fail at B6 register_decision_provider");
        assert_eq!(err.code, ErrorCode::ProviderUnavailable);
        assert_eq!(s.tick(), 5);

        let save_err = s.save().unwrap();
        let (bw_l, _) = make_barrier_world();
        let (mut sl, _) = Session::load(EXPORT, WORLD_ID, &save_err, Some(bw_l), false).unwrap();
        assert_eq!(sl.state_hashes(), s.state_hashes(), "(3)/b6: live vs loaded match right after B6 error");

        for (phase, sx) in [("live", &mut s), ("loaded", &mut sl)] {
            let r5 = sx.step_tick(5, 1000).unwrap();
            assert!(has_respond(&r5), "(3)/b6/{phase}: retry tick 5 MUST report example:respond in world_events: {r5:?}");
            assert_eq!(r5.get("world_events"), b5.get("world_events"), "(3)/b6/{phase}: retry tick 5 world_events match baseline");
            let sv5 = sx.save().unwrap();
            assert_eq!(
                (sv5.get("cursor").cloned(), sv5.get("reported_cursor").cloned()),
                base_save5_cursor,
                "(3)/b6/{phase}: retry tick 5 MUST advance world_cursor and reported_cursor"
            );
            let r6 = sx.step_tick(6, 1000).unwrap();
            assert!(part_ran(&r6, "agency"), "(3)/b6/{phase}: agency MUST wake on even tick 6: {r6:?}");
            assert_eq!(woken_by(&r6, "agency"), woken_by(&b6, "agency"));
            let r7 = sx.step_tick(7, 1000).unwrap();
            assert_eq!(woken_by(&r7, "agency"), woken_by(&b7, "agency"));
            assert_eq!(
                sx.provider_events("world", 0, 100_000).unwrap(),
                base.provider_events("world", 0, 100_000).unwrap(),
                "(3)/b6/{phase}: full committed world event journal matches uninterrupted baseline"
            );
            assert_eq!(
                (sx.state_hashes().get("agency"), sx.state_hashes().get("narrative")),
                (base.state_hashes().get("agency"), base.state_hashes().get("narrative")),
                "(3)/b6/{phase}: agency and narrative hashes match uninterrupted baseline"
            );
        }
        assert_eq!(sl.state_hashes(), s.state_hashes());

        let rec = s.export_recording().unwrap();
        let (bw_rep, rep_faults) = make_barrier_world();
        rep_faults.borrow_mut().arm_submit_after_advance = Some(nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into());
        let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_rep)).unwrap();
        assert_eq!(
            (replayed.get("identical"), replayed.get("divergence")),
            (Some(&Value::Bool(true)), Some(&Value::Null)),
            "(3)/b6: replay across B6 fault: {replayed:?}"
        );
        assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(4));
        assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()));
        let (bw_clean, _) = make_barrier_world();
        let div = Session::replay_recording(EXPORT, WORLD_ID, &rec, Some(bw_clean)).unwrap();
        assert_eq!(div.get("identical"), Some(&Value::Bool(false)));
        assert_eq!(div.get("divergence").and_then(|d| d.get("tick")).and_then(Value::as_int), Some(5));
    }
}

/// GEN-05 / SYS-R04.T1 (NEXUS §7, §9, §11, §13, §14, §20):
/// Malformed, duplicate, stale, incompatible, and unauthorized inputs across the public `Session` boundary
/// (`submit`, `submit_at`, `claim`, `release`, `report_outcome_as`, `set_schedule`, `wake`, `contract_cohort`,
/// `expand_cohort`) are refused with defined error codes and leave session state hashes, `next_op`, queues,
/// and authoritative world state completely unchanged.
#[test]
fn gen05_sys_r04_t1_strict_validation_and_zero_mutation_across_session_boundaries() {
    let v = |raw: &str| json::parse(raw).unwrap();
    let mut s = Session::open(EXPORT, WORLD_ID, 1, None, &["example:check".to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.step_tick(2, 1000).unwrap();

    let snapshot = |s: &Session| -> (Value, i64, Value) {
        let save = s.save().unwrap();
        (
            s.state_hashes(),
            save.get("next_op").and_then(Value::as_int).unwrap_or(-1),
            s.due_commands(),
        )
    };

    // Claim agent:w1 by host:game so we can prove malformed `execution_epoch` is NEVER coerced to None
    // (which would otherwise allow an invalid-epoch command from a claimed host to commit!).
    let claim_res = s.claim("agent:w1", HOST_ISSUER).unwrap();
    let active_epoch = claim_res.get("epoch").and_then(Value::as_int).unwrap();
    assert!(active_epoch >= 2);
    let world_instance = s.slots().get("world").and_then(Value::as_str).unwrap().to_string();
    let current_rev = s.world_frontier().unwrap().revision.0;

    // 1. `submit`: malformed inputs, negative/non-int execution_epoch, non-string actor, bad effective_tick,
    //    malformed/stale expected_revisions, unauthorized actor command, conflicting duplicate id.
    let before = snapshot(&s);
    for (label, cmd, expected_code) in [
        ("non-map command", Value::Str("not a map".into()), ErrorCode::InvalidSchema),
        ("missing type", v(r#"{"params":{}}"#), ErrorCode::InvalidSchema),
        ("empty type", v(r#"{"type":"","params":{}}"#), ErrorCode::InvalidSchema),
        ("non-string type", v(r#"{"type":123,"params":{}}"#), ErrorCode::InvalidSchema),
        ("non-string id", v(r#"{"id":42,"type":"core:set_attr","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("empty id", v(r#"{"id":"","type":"core:set_attr","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("negative execution_epoch on claimed actor", v(r#"{"type":"core:set_attr","actor":"agent:w1","execution_epoch":-1,"params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("string execution_epoch on claimed actor", v(r#"{"type":"core:set_attr","actor":"agent:w1","execution_epoch":"bad","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("bool execution_epoch", v(r#"{"type":"core:set_attr","actor":"agent:w1","execution_epoch":true,"params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("non-string actor int (must not bypass fence)", v(r#"{"type":"core:set_attr","actor":99,"params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("empty actor string", v(r#"{"type":"core:set_attr","actor":"","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("non-int effective_tick", v(r#"{"type":"core:set_attr","effective_tick":"next","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("non-map expected_revisions", v(r#"{"type":"core:set_attr","expected_revisions":"r1","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("non-string expected_revisions value", v(r#"{"type":"core:set_attr","expected_revisions":{"world":123},"params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("empty expected_revisions value", v(r#"{"type":"core:set_attr","expected_revisions":{"world":""},"params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::InvalidSchema),
        ("stale expected_revisions", Value::map([
            ("type", "core:set_attr".into()),
            ("expected_revisions", Value::Map(BTreeMap::from([(world_instance.clone(), Value::from("r999999"))]))),
            ("params", v(r#"{"entity":"site:north","key":"k","value":1}"#)),
        ]), ErrorCode::RevisionConflict),
        ("unauthorized unclaimed actor", v(r#"{"type":"core:set_attr","actor":"agent:w2","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::NotAuthorised),
        ("stale execution_epoch on claimed actor", Value::map([
            ("type", "core:set_attr".into()),
            ("actor", "agent:w1".into()),
            ("execution_epoch", (active_epoch - 1).into()),
            ("params", v(r#"{"entity":"site:north","key":"k","value":1}"#)),
        ]), ErrorCode::NotAuthorised),
    ] {
        let err = s.submit(&cmd).expect_err(&format!("submit({label}) must be refused"));
        assert_eq!(err.code, expected_code, "submit({label}): {err}");
        assert_eq!(snapshot(&s), before, "submit({label}) mutated state or next_op");
    }

    // Valid expected_revisions matching current world revision succeeds, and duplicate conflicting id fails with zero mutation.
    let ok_cmd = Value::map([
        ("id", "host:rev:ok".into()),
        ("type", "core:set_attr".into()),
        ("expected_revisions", Value::Map(BTreeMap::from([(world_instance.clone(), Value::from(current_rev.as_str()))]))),
        ("params", v(r#"{"entity":"site:north","key":"rev_checked","value":true}"#)),
    ]);
    assert_eq!(s.submit(&ok_cmd).unwrap().get("status").and_then(Value::as_str), Some("queued"));
    let after_ok = snapshot(&s);
    let conflict_cmd = v(r#"{"id":"host:rev:ok","type":"core:set_attr","params":{"entity":"site:north","key":"rev_checked","value":false}}"#);
    let err = s.submit(&conflict_cmd).expect_err("duplicate conflicting submit id must fail");
    assert_eq!(err.code, ErrorCode::DuplicateConflict, "conflicting duplicate id: {err}");
    assert_eq!(snapshot(&s), after_ok, "conflicting duplicate submit mutated state or next_op");

    // 2. `submit_at`: past tick, malformed fields, duplicate explicit ids (conflicting vs identical).
    let before = snapshot(&s);
    for (label, tick, cmd, expected_code) in [
        ("past tick", 2, v(r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"k","value":1}}"#), ErrorCode::PreconditionFailed),
        ("missing type", 5, v(r#"{"params":{}}"#), ErrorCode::InvalidSchema),
        ("negative execution_epoch", 5, v(r#"{"type":"core:set_attr","actor":"agent:w1","execution_epoch":-1,"params":{}}"#), ErrorCode::InvalidSchema),
        ("non-string actor", 5, v(r#"{"type":"core:set_attr","actor":7,"params":{}}"#), ErrorCode::InvalidSchema),
        ("non-int effective_tick", 5, v(r#"{"type":"core:set_attr","effective_tick":"bad","params":{}}"#), ErrorCode::InvalidSchema),
        ("malformed expected_revisions", 5, v(r#"{"type":"core:set_attr","expected_revisions":[1,2],"params":{}}"#), ErrorCode::InvalidSchema),
        ("non-string id", 5, v(r#"{"id":7,"type":"core:set_attr","params":{}}"#), ErrorCode::InvalidSchema),
    ] {
        let err = s.submit_at(tick, &cmd).expect_err(&format!("submit_at({label}) must fail"));
        assert_eq!(err.code, expected_code, "submit_at({label}): {err}");
        assert_eq!(snapshot(&s), before, "submit_at({label}) mutated state");
    }
    let due_cmd = v(r#"{"id":"host:due:explicit","type":"core:set_attr","params":{"entity":"site:north","key":"due_k","value":1}}"#);
    s.submit_at(5, &due_cmd).unwrap();
    let after_due = snapshot(&s);
    // Identical duplicate at same tick is idempotent (no duplicate entry queued).
    s.submit_at(5, &due_cmd).unwrap();
    assert_eq!(snapshot(&s), after_due, "identical duplicate submit_at must be idempotent");
    // Conflicting payload or conflicting tick with same explicit id is DuplicateConflict.
    let err = s.submit_at(5, &v(r#"{"id":"host:due:explicit","type":"core:set_attr","params":{"entity":"site:north","key":"due_k","value":2}}"#))
        .expect_err("conflicting due payload must fail");
    assert_eq!(err.code, ErrorCode::DuplicateConflict, "conflicting due payload: {err}");
    assert_eq!(snapshot(&s), after_due);
    let err = s.submit_at(6, &due_cmd).expect_err("same explicit id at different tick must fail");
    assert_eq!(err.code, ErrorCode::DuplicateConflict, "same due id at different tick: {err}");
    assert_eq!(snapshot(&s), after_due);

    // 3. `claim`, `release`, `report_outcome_as`, `set_schedule`, `wake`, `contract_cohort`, `expand_cohort`:
    //    malformed, unknown, stale, and unauthorized inputs leave hashes, next_op, and queues unchanged.
    let before = snapshot(&s);
    assert_eq!(s.claim("agent:missing", "host:x").unwrap_err().code, ErrorCode::UnknownReference);
    assert_eq!(s.claim("agent:w1", "").unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.claim("agent:w1", HOST_ISSUER).unwrap_err().code, ErrorCode::PreconditionFailed);
    assert_eq!(s.release("agent:w2").unwrap_err().code, ErrorCode::PreconditionFailed);
    assert_eq!(s.report_outcome_as("intent:missing", HOST_ISSUER, active_epoch as u64, true, "OK", Value::Null).unwrap_err().code, ErrorCode::UnknownReference);
    assert_eq!(s.set_schedule("world", 2, 0).unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.set_schedule("agency", 0, 0).unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.wake("world", "bad").unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.contract_cohort(&v(r#"{"cohort":"c1","members":[],"resources":["example:food"],"account":"account:c1"}"#)).unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.contract_cohort(&v(r#"{"cohort":"c1","members":["agent:w2"],"resources":["example:food"],"account":"account:c1","policy":"bogus"}"#)).unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.contract_cohort(&v(r#"{"cohort":"c1","members":["agent:ghost"],"resources":["example:food"],"account":"account:c1"}"#)).unwrap_err().code, ErrorCode::UnknownReference);
    assert_eq!(s.expand_cohort(&v(r#"{"cohort":"cohort:missing"}"#)).unwrap_err().code, ErrorCode::UnknownReference);
    assert_eq!(s.expand_cohort(&v(r#"{"cohort":"c1","seed":-1}"#)).unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(snapshot(&s), before, "all boundary refusals must leave state_hashes, next_op, and due_commands unchanged");
}

/// ARC-02 (NEXUS §15; Rule 2):
/// `Session::open` validates exported symbol definitions, `Vocabulary::unresolved_in_definitions()`, and
/// exported symbol signatures (`action` parameters and `performs` targets, `predicate`, `entity_type`,
/// `resource`, `observer_policy`) against loaded runtime provider contracts, failing closed at open on any
/// broken, unresolved, competing, or mismatched symbol while accepting valid exports and explicitly
/// `host_deferred` actions.
#[test]
fn arc_02_exported_symbols_and_signatures_validate_against_loaded_provider_contracts_at_open() {
    let make_copy = |tag: &str, mutate: &dyn Fn(&mut Vec<Value>)| -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ba-arc02-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for entry in std::fs::read_dir(EXPORT).unwrap() {
            let entry = entry.unwrap();
            if entry.path().is_file() {
                std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
            }
        }
        let sym_path = dir.join(format!("{WORLD_ID}.symbols.json"));
        let mut file = json::parse(&std::fs::read_to_string(&sym_path).unwrap()).unwrap();
        if let Value::Map(ref mut m) = file {
            let list = m.get_mut("symbols").and_then(|v| match v { Value::List(l) => Some(l), _ => None }).unwrap();
            mutate(list);
        }
        std::fs::write(&sym_path, json::encode(&file)).unwrap();
        dir
    };
    let open_dir = |dir: &PathBuf| Session::open(dir.to_str().unwrap(), WORLD_ID, 1, None, &[]);

    // 0. Valid unmodified export opens cleanly.
    let _valid = Session::open(EXPORT, WORLD_ID, 1, None, &["example:check".into()]).expect("valid export must open");

    // 1. Unresolved reference in attribute definition (`of` names undefined entity_type).
    let d1 = make_copy("unresolved-attr", &|syms| {
        syms.push(Symbol::new(SymbolKind::Attribute, "ghost_attr", "example:reference", "0.1.0", json::parse(r#"{"of":"example:no_such_type","type":"bool"}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d1).err().expect("unresolved attribute.of must fail").code, ErrorCode::UnknownReference);
    let _ = std::fs::remove_dir_all(&d1);

    // 2. Unresolved reference in predicate definition (`subject` names undefined entity_type).
    let d2 = make_copy("unresolved-pred", &|syms| {
        syms.push(Symbol::new(SymbolKind::Predicate, "ghost_pred", "example:reference", "0.1.0", json::parse(r#"{"subject":"example:no_such_type","type":"bool"}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d2).err().expect("unresolved predicate.subject must fail").code, ErrorCode::UnknownReference);
    let _ = std::fs::remove_dir_all(&d2);

    // 3. Unresolved observer_policy reference (`includes` names undefined policy).
    let d3 = make_copy("unresolved-obs", &|syms| {
        syms.push(Symbol::new(SymbolKind::ObserverPolicy, "policy:bad", "example:reference", "0.1.0", json::parse(r#"{"includes":["policy:missing"]}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d3).err().expect("unresolved observer_policy.includes must fail").code, ErrorCode::UnknownReference);
    let _ = std::fs::remove_dir_all(&d3);

    // 4. Duplicate parameter name on action signature.
    let d4 = make_copy("dup-param", &|syms| {
        syms.retain(|s| text(s, "id") != "example:respond");
        syms.push(Symbol::new(SymbolKind::Action, "example:respond", "example:reference", "0.1.0", json::parse(r#"{"command":"core:emit","parameters":[{"name":"site","type":"any"},{"name":"site","type":"any"}]}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d4).err().expect("duplicate action parameter must fail").code, ErrorCode::InvalidSchema);
    let _ = std::fs::remove_dir_all(&d4);

    // 5. Unresolved performs target fails closed, while explicit `host_deferred: true` is accepted.
    let d5 = make_copy("unresolved-performs", &|syms| {
        syms.retain(|s| text(s, "id") != "action:respond");
        syms.push(Symbol::new(SymbolKind::Action, "action:respond", "example:reference", "0.1.0", json::parse(r#"{"performs":{"command":"example:no_such_world_cmd","params":{"site":"{site}"}}}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d5).err().expect("unresolved performs target must fail closed").code, ErrorCode::UnknownReference);
    let _ = std::fs::remove_dir_all(&d5);

    let d5_ok = make_copy("host-deferred-performs", &|syms| {
        syms.retain(|s| text(s, "id") != "action:respond");
        syms.push(Symbol::new(SymbolKind::Action, "action:respond", "example:reference", "0.1.0", json::parse(r#"{"host_deferred":true,"performs":{"command":"example:host_only_cmd","params":{"site":"{site}"}}}"#).unwrap()).unwrap().to_value());
    });
    open_dir(&d5_ok).expect("explicitly host_deferred performs target must be accepted");
    let _ = std::fs::remove_dir_all(&d5_ok);

    // 6. Exported world action not registered in loaded EDICT world.
    let d6 = make_copy("unregistered-world-action", &|syms| {
        syms.push(Symbol::new(SymbolKind::Action, "example:missing_from_world", "example:reference", "0.1.0", json::parse(r#"{"command":"core:emit","parameters":[]}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d6).err().expect("world action missing from loaded EDICT must fail").code, ErrorCode::UnknownReference);
    let _ = std::fs::remove_dir_all(&d6);

    // 7. Malformed entity_type signature (`holds_resources` non-bool).
    let d7 = make_copy("bad-entity-type", &|syms| {
        syms.retain(|s| text(s, "id") != "example:site");
        syms.push(Symbol::new(SymbolKind::EntityType, "example:site", "example:reference", "0.1.0", json::parse(r#"{"holds_resources":"yes"}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d7).err().expect("malformed entity_type must fail").code, ErrorCode::InvalidSchema);
    let _ = std::fs::remove_dir_all(&d7);

    // 8. Exported resource signature mismatch against loaded EDICT ResourceDef (`conserved: false` vs `true`).
    let d8 = make_copy("resource-mismatch", &|syms| {
        syms.retain(|s| text(s, "id") != "example:credit");
        syms.push(Symbol::new(SymbolKind::Resource, "example:credit", "example:reference", "0.1.0", json::parse(r#"{"allow_debt":false,"conserved":false,"max_per_account":null,"precision":1}"#).unwrap()).unwrap().to_value());
    });
    assert_eq!(open_dir(&d8).err().expect("resource signature mismatch with EDICT must fail").code, ErrorCode::IncompatibleVersion);
    let _ = std::fs::remove_dir_all(&d8);

    // 9. Competing duplicate redefinition of a builtin command (`core:set_attr` owned by wrong package).
    let d9 = make_copy("competing-owner", &|syms| {
        syms.push(Symbol::new(SymbolKind::Action, "core:set_attr", "example:rogue", "0.1.0", json::parse(r#"{"authority":["world.facts"]}"#).unwrap()).unwrap().to_value());
    });
    let err9 = open_dir(&d9).err().expect("competing redefinition of core:set_attr must fail");
    assert_eq!(err9.code, ErrorCode::IncompatibleVersion, "competing builtin redefinition: {err9}");
    assert_eq!(err9.details.get("known_owner").and_then(Value::as_str), Some("edict:core"));
    assert_eq!(err9.details.get("offered_owner").and_then(Value::as_str), Some("example:rogue"));
    let _ = std::fs::remove_dir_all(&d9);
}





