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

use blackaxiom_host::Session;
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
