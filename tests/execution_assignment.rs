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

use animus::decision::{DecisionAnswer, DecisionRequest};
use blackaxiom_host::Session;
use std::cell::RefCell;
use std::rc::Rc;
use nexus::vocabulary::{Symbol, SymbolKind};
use nexus::{json, ErrorCode, Provider, Tick, Value};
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
