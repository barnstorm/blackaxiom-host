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
use nexus::{json, ErrorCode, Tick, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

const EXPORT: &str = "tests/fixtures/reference/dist";
const WORLD_ID: &str = "reference";
const CHECK: &str = "example:check";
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
