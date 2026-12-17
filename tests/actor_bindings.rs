//! BA-CAR-001 SC-01.T2: what SCRIBE exports for the agency beside its package (`<world>.actorbindings.json`, format
//! `scribe.actor_bindings`) takes effect at run time, applied by `Session::open` itself through ANIMUS's own host calls
//! (`set_goal_temporal`, `set_agent_observer_policies`), with no code of the test's applying it.
//!
//! The export is the reference fixture SCRIBE wrote (`tests/fixtures/reference/dist`), copied, with its bindings as an
//! author sets them in the actors view: a window on `goal:respond` (its `earliest_tick` or its `deadline_tick`, the goal
//! form's fields) and a visibility policy an actor `sees`. Everything else is the export as written.
//!
//! - A goal is not dispatched before its authored earliest tick: the watcher who saw the alert at tick 4 responds at
//!   tick 5 without a window, and not before tick 8 with `earliest_tick: 8`.
//! - Past its authored deadline the goal's plan is rejected `INFEASIBLE_TEMPORAL` and nothing is dispatched for it.
//! - An event under a policy is seen only by the actor granted it: an alert under `example:radio` reaches the agency's
//!   observation intake and the actor whose `sees` names the policy, and no other actor.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen", feature = "oracle"))]

use blackaxiom_host::Session;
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
/// An alert at the south site under a policy of its own: only an observer holding `example:radio` reads it.
const RADIO: &str = r#"{"type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:b","site":"site:south"},"visibility":"example:radio"}}"#;

/// A copy of the export with its bindings changed by `edit`, in a folder of its own.
fn export_with(name: &str, edit: impl FnOnce(&mut BTreeMap<nexus::Text, Value>)) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("ba-host-bindings-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(EXPORT).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let path = dir.join(format!("{WORLD_ID}.actorbindings.json"));
    let Value::Map(mut b) = json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap() else { panic!("the bindings are a map") };
    assert_eq!(b.get("format").and_then(Value::as_str), Some("scribe.actor_bindings"));
    edit(&mut b);
    std::fs::write(&path, json::encode(&Value::Map(b))).unwrap();
    dir.to_str().unwrap().to_string()
}

fn window(earliest: Option<i64>, deadline: Option<i64>) -> impl FnOnce(&mut BTreeMap<nexus::Text, Value>) {
    move |b| {
        let mut w = BTreeMap::new();
        if let Some(t) = earliest {
            w.insert("earliest_tick".into(), t.into());
        }
        if let Some(t) = deadline {
            w.insert("deadline_tick".into(), t.into());
        }
        b.insert("goals".into(), Value::map([("goal:respond", Value::Map(w.into()))]));
    }
}

fn sees(actor: &'static str, policy: &'static str) -> impl FnOnce(&mut BTreeMap<nexus::Text, Value>) {
    move |b| {
        let Some(Value::Map(actors)) = b.get_mut("actors") else { panic!("the bindings list the actors") };
        let Some(Value::Map(entry)) = actors.get_mut(actor) else { panic!("{actor} is listed") };
        entry.insert("policies".into(), Value::List(vec![policy.into()]));
    }
}

fn open(dir: &str) -> Session {
    let mut s = Session::open(dir, WORLD_ID, 1, None, &[CHECK.to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    s
}

/// A run to `until`, the witnessed alert raised before `ALERT_AT` (and the radio alert with it when `radio`): each
/// tick's report, by tick.
fn run(dir: &str, until: Tick, radio: bool) -> (Session, BTreeMap<Tick, Value>) {
    let mut s = open(dir);
    let mut reports = BTreeMap::new();
    while s.tick() < until {
        let t = s.tick() + 1;
        if t == ALERT_AT {
            for c in [ALERT, WITNESSED].into_iter().chain(radio.then_some(RADIO)) {
                s.submit(&json::parse(c).unwrap()).unwrap();
            }
        }
        reports.insert(t, s.step_tick(t, 1000).unwrap());
    }
    (s, reports)
}

/// The ticks at which w1's response went to the world.
fn responses(reports: &BTreeMap<Tick, Value>) -> Vec<Tick> {
    reports
        .iter()
        .filter(|(_, r)| {
            r.get("submitted").and_then(Value::as_list).unwrap().iter().any(|x| {
                let i = x.get("intent").unwrap();
                i.get("action_type").and_then(Value::as_str) == Some("example:respond") && i.get("actor_ref").and_then(Value::as_str) == Some("individual:w1")
            })
        })
        .map(|(t, _)| *t)
        .collect()
}

/// `actor`'s plan-stage entries for `goal:respond` in the agency's journal: `(tick, type, reason)`.
fn respond_plans(s: &Session, actor: &str) -> Vec<(i64, String, String)> {
    let events = s.provider_events("agency", 0, 100_000).unwrap();
    events
        .get("events")
        .and_then(Value::as_list)
        .unwrap()
        .iter()
        .filter(|e| e.get("actor_id").and_then(Value::as_str) == Some(actor))
        .filter(|e| matches!(e.get("type").and_then(Value::as_str), Some("plan.generated" | "plan.rejected")))
        .filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some("goal:respond"))
        .map(|e| {
            let p = e.get("payload").unwrap();
            (e.get("tick").and_then(Value::as_int).unwrap(), e.get("type").and_then(Value::as_str).unwrap().to_string(), p.get("reason").and_then(Value::as_str).unwrap_or_default().to_string())
        })
        .collect()
}

fn believes(s: &Session, actor: &str, subject: &str, predicate: &str) -> Option<Value> {
    s.animus_kernel().unwrap().beliefs.get(actor).and_then(|b| b.beliefs.get(&(subject.to_string(), predicate.to_string()))).map(|b| b.value.clone())
}

/// "A goal is not dispatched before its authored earliest tick."
#[test]
fn an_authored_earliest_tick_holds_the_goal_back_until_then() {
    let (_, control) = run(EXPORT, 10, false);
    assert_eq!(responses(&control), vec![ALERT_AT + 1], "without a window w1 responds at the first decision after the alert");

    let dir = export_with("earliest", window(Some(8), None));
    let (s, reports) = run(&dir, 10, false);
    let k = s.animus_kernel().unwrap();
    let w = k.temporal_constraint_for("agent:w1", "goal:respond").expect("the session gave the goal its window");
    assert_eq!((w.earliest_tick, w.deadline_tick), (Some(8), None));
    let at = responses(&reports);
    assert_eq!(at.len(), 1, "w1 responds once: {at:?}");
    assert!(at[0] >= 8, "not dispatched before its earliest tick 8: {at:?}");
    assert!(reports.range(..8).all(|(_, r)| !json::encode(r.get("submitted").unwrap()).contains("example:respond")), "nothing of the goal went to the world before tick 8");
    let _ = std::fs::remove_dir_all(&dir);
}

/// "INFEASIBLE_TEMPORAL past its deadline."
#[test]
fn past_an_authored_deadline_the_goal_is_infeasible() {
    // The control: without a window, w1 plans the response at the first decision after the alert.
    let (c, _) = run(EXPORT, 8, false);
    let control = respond_plans(&c, "agent:w1");
    assert!(control.contains(&(ALERT_AT + 1, "plan.generated".to_string(), "GOAP".to_string())), "{control:?}");
    assert!(control.iter().all(|(_, _, reason)| reason != "INFEASIBLE_TEMPORAL"), "{control:?}");

    let dir = export_with("deadline", window(None, Some(3)));
    let (s, reports) = run(&dir, 8, false);
    assert!(responses(&reports).is_empty(), "nothing is dispatched for a goal past its deadline");
    let plans = respond_plans(&s, "agent:w1");
    let after: Vec<&(i64, String, String)> = plans.iter().filter(|(t, _, _)| *t > ALERT_AT).collect();
    assert_eq!(after.len(), 4, "w1 takes the goal up at each decision after the alert, ticks 5 to 8, where the control plans it: {plans:?}");
    assert!(after.iter().all(|(_, ty, reason)| ty == "plan.rejected" && reason == "INFEASIBLE_TEMPORAL"), "every plan for it is rejected INFEASIBLE_TEMPORAL: {plans:?}");
    assert_eq!(believes(&s, "agent:w1", "site:north", "alerted"), Some(Value::Bool(true)), "w1 did see the alert");
    let _ = std::fs::remove_dir_all(&dir);
}

/// "An event seen only by the actor granted the policy."
#[test]
fn an_event_under_a_policy_is_seen_only_by_the_actor_granted_it() {
    // The control: nobody sees example:radio; the agency is never handed the radio alert.
    let (c, control) = run(EXPORT, 7, true);
    let radio_seq = |s: &Session| -> i64 {
        let events = s.provider_events("world", 0, 100_000).unwrap();
        let e = events.get("events").and_then(Value::as_list).unwrap().iter().find(|e| e.get("visibility").and_then(Value::as_str) == Some("example:radio")).cloned().expect("the radio alert is committed");
        e.get("sequence").and_then(Value::as_int).unwrap()
    };
    let shown = |reports: &BTreeMap<Tick, Value>| -> Vec<i64> {
        reports.values().flat_map(|r| r.get("ran").and_then(|x| x.get("agency")).and_then(|x| x.get("shown")).and_then(Value::as_list).unwrap().iter().filter_map(Value::as_int).collect::<Vec<_>>()).collect()
    };
    assert!(!shown(&control).contains(&radio_seq(&c)), "no actor sees example:radio, so the agency is not handed it");
    for actor in c.animus_kernel().unwrap().agents.keys() {
        assert_eq!(believes(&c, actor, "site:south", "alerted"), None, "{actor}");
    }

    let dir = export_with("sees", sees("agent:w2", "example:radio"));
    let (s, reports) = run(&dir, 7, true);
    assert_eq!(s.animus_kernel().unwrap().agents["agent:w2"].observer_policies.iter().collect::<Vec<_>>(), vec!["example:radio"], "the session granted w2 the policy it sees");
    assert!(shown(&reports).contains(&radio_seq(&s)), "the agency is handed the radio alert, for w2");
    assert_eq!(believes(&s, "agent:w2", "site:south", "alerted"), Some(Value::Bool(true)), "w2, granted example:radio, sees it");
    for actor in s.animus_kernel().unwrap().agents.keys().filter(|a| *a != "agent:w2") {
        assert_eq!(believes(&s, actor, "site:south", "alerted"), None, "{actor} is not granted example:radio and does not see it");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Bindings the session cannot apply are refused, and other bindings are another export: a save made on one is not
/// loaded on the other.
#[test]
fn bindings_it_cannot_apply_are_refused_and_other_bindings_are_another_export() {
    let unknown = export_with("unknown", |b| {
        let Some(Value::Map(actors)) = b.get_mut("actors") else { unreachable!() };
        actors.insert("agent:nobody".into(), Value::map([("entity", "individual:nobody".into()), ("policies", Value::List(vec!["example:radio".into()]))]));
    });
    let err = Session::open(&unknown, WORLD_ID, 1, None, &[]).err().expect("bindings for an actor the package does not hold were applied");
    assert_eq!(err.code, ErrorCode::UnknownReference, "{err}");
    let bad_tick = export_with("bad_tick", window(Some(-1), None));
    assert_eq!(Session::open(&bad_tick, WORLD_ID, 1, None, &[]).err().map(|e| e.code), Some(ErrorCode::InvalidSchema));

    let mut s = open(EXPORT);
    s.step_tick(s.tick() + 1, 1000).unwrap();
    let save = s.save().unwrap();
    let other = export_with("other", window(Some(8), None));
    let err = Session::load(&other, WORLD_ID, &save, None, false).err().expect("a save was loaded on other bindings");
    assert!(err.message.starts_with("EXPORT_CHANGED"), "{err}");
    for d in [unknown, bad_tick, other] {
        let _ = std::fs::remove_dir_all(&d);
    }
}
