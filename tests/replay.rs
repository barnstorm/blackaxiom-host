//! NX-03, the session half of NEXUS §19: "Record accepted inputs, provider observations, external outcomes, content
//! versions, random state, work budgets, and scheduling order. Use canonical per-engine hashes and a composite
//! manifest hash. Replay with live dispatch disabled. Report the first divergent component, frontier, event, and
//! input." (I-18: "Same inputs produce matching component hashes".) And the library call behind SC-04.T2: "The
//! inspector can compare two recorded runs and identify their first available differing causal event or state
//! transition."
//!
//! The run-time path is the session's public surface: `start_recording`, `export_recording`,
//! `Session::replay_recording`, `Session::compare_recordings`, and the calls a host drives a session with. Run on the
//! alife export the baseline writes (baseline/runs-phase9c/alife-export/dist) with EDICT, ANIMUS and OMEN, and over
//! the tests' own board world (tests/support).

#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

mod support;

use animus::decision::{DecisionAnswer, DecisionRequest};
use blackaxiom_host::Session;
use nexus::record::{DivergenceReport, Recording};
use nexus::{json, ErrorCode, Value};
use std::cell::Cell;
use std::rc::Rc;
use support::Board;

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";

fn export() -> String {
    let symbols = format!("{EXPORT}/alife.symbols.json");
    assert!(std::path::Path::new(&symbols).exists(), "the alife export is absent: {symbols} (the baseline writes it)");
    EXPORT.to_string()
}

fn command(text: &str) -> Value {
    json::parse(text).unwrap()
}

const FACT: &str = r#"{"id":"host:fact","type":"core:assert_fact","params":{"id":"fact:market_brawl","subject":"place:market","predicate":"brawl_by","value":"individual:ben"}}"#;

fn brawl(culprit: &str) -> Value {
    command(&format!(r#"{{"id":"host:brawl","type":"core:emit","params":{{"event_type":"example:brawl","payload":{{"place":"place:market","culprit":"{culprit}","record":"fact:market_brawl","witnesses":["individual:dee"]}},"visibility":"witnessed","witnesses":["individual:dee"]}}}}"#))
}

/// alife's promotion declaration, as the project writes it: whoever sees a brawl becomes a resident.
fn promotion_rule() -> Value {
    command(r#"{"id":"promotion:witness","label":"Whoever sees a brawl is remembered","event_type":"example:brawl","individual":"$witnesses","archetype":"archetype:resident","agent_prefix":"agent","cap":10,"when_full":"refuse","needs":{"hunger":321},"beliefs":[]}"#)
}

fn get<'a>(v: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(v, |v, k| v.get(k).unwrap_or_else(|| panic!("{k} of {path:?} in {}", json::encode(v).chars().take(300).collect::<String>())))
}

fn list<'a>(v: &'a Value, path: &[&str]) -> &'a [Value] {
    get(v, path).as_list().unwrap_or_else(|| panic!("{path:?} is a list"))
}

fn text<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    get(v, path).as_str().unwrap_or_else(|| panic!("{path:?} is text: {:?}", get(v, path)))
}

fn int(v: &Value, path: &[&str]) -> i64 {
    get(v, path).as_int().unwrap_or_else(|| panic!("{path:?} is a number: {:?}", get(v, path)))
}

/// `v` with the value at `path` replaced by `change`'s (maps by key, lists by index).
fn changed(v: &Value, path: &[&str], change: &dyn Fn(&Value) -> Value) -> Value {
    let Some((head, rest)) = path.split_first() else { return change(v) };
    match v {
        Value::Map(m) => {
            let mut m = m.clone();
            let inner = changed(m.get(*head).unwrap_or_else(|| panic!("no {head}")), rest, change);
            m.insert(head.to_string(), inner);
            Value::Map(m)
        }
        Value::List(l) => {
            let mut l = l.clone();
            let i: usize = head.parse().unwrap();
            l[i] = changed(&l[i], rest, change);
            Value::List(l)
        }
        other => panic!("{head} of {other:?}"),
    }
}

/// `recording` without its entry `index` (an input: the ticks' own records are untouched).
fn without(recording: &Value, index: usize) -> Value {
    changed(recording, &["entries"], &|entries| Value::List(entries.as_list().unwrap().iter().enumerate().filter(|(i, _)| *i != index).map(|(_, e)| e.clone()).collect()))
}

/// The entries of a recording that are host inputs: `(entry index, call)`.
fn inputs(recording: &Value) -> Vec<(usize, String)> {
    list(recording, &["entries"]).iter().enumerate().filter(|(_, e)| text(e, &["kind"]) == "input").map(|(i, e)| (i, text(e, &["call"]).to_string())).collect()
}

/// The entries of a recording that are ticks: `(entry index, target tick, budget)`.
fn ticks(recording: &Value) -> Vec<(usize, i64, i64)> {
    list(recording, &["entries"]).iter().enumerate().filter(|(_, e)| text(e, &["kind"]) == "tick").map(|(i, e)| (i, int(e, &["target"]), int(e, &["budget"]))).collect()
}

/// The run of the main test: a session set up before the recording starts (the action route, the perceived setup,
/// the promotion declaration) and stepped once, then recorded while the host does everything a host does: gives a part its interval
/// and a wake policy, claims an actor and carries out and reports its action, schedules commands for a tick, answers
/// the narrative's host task, changes an actor's observation demand, releases the actor, and steps in frames of
/// uneven length with a different work budget each. `culprit` is the brawl's.
fn recorded_run(culprit: &str) -> (Session, Value) {
    let mut s = Session::open(&export(), "alife", 1, None, &["example:hearing".to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.set_promotion_rules(&[promotion_rule()]).unwrap();
    s.step_tick(2, 1000).unwrap();
    assert_eq!(text(&s.start_recording().unwrap(), &["format"]), "blackaxiom.session_recording");

    s.set_schedule("narrative", 2, 1).unwrap();
    s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    s.claim("agent:ada", "host:view").unwrap();
    s.submit_at(5, &command(FACT)).unwrap();
    s.submit_at(5, &brawl(culprit)).unwrap();
    s.advance_to(3, 1000).unwrap();
    // The host's executor carries out ada's action and reports it, under its lease.
    let held = s.host_intents().as_list().unwrap().iter().find(|i| text(i, &["actor"]) == "agent:ada").cloned().expect("ada's action is held for the host");
    let id = text(&held, &["id"]).to_string();
    let (executor, epoch) = (text(&held, &["executor"]).to_string(), int(&held, &["epoch"]) as u64);
    assert_eq!((executor.as_str(), epoch), ("host:view", 2), "the held intent names the lease it is held under: {held:?}");
    s.submit(&command(&format!(r#"{{"intent":"{id}","executor":"{executor}","epoch":{epoch}}}"#))).unwrap();
    s.step_tick(4, 900).unwrap();
    s.report_outcome_as(&id, &executor, epoch, true, "OK", Value::Null).unwrap();
    s.advance_to(7, 800).unwrap();
    // The hearing's host task, answered by the host.
    let task = s.narrative_requests().into_iter().find(|r| r.get("target_adapter").and_then(Value::as_str) == Some("host")).map(|r| text(&r, &["request_id"]).to_string()).expect("the hearing asks the host");
    s.report_outcome(&task, true, "OK").unwrap();
    s.set_observation_demand("agent:ben", 900).unwrap();
    // Whatever ada holds for the host by now is reported, and ada is given back.
    for i in s.host_intents().as_list().unwrap().to_vec() {
        s.report_outcome(text(&i, &["id"]), false, "BLOCKED").unwrap();
    }
    s.release("agent:ada").unwrap();
    s.advance_to(11, 1000).unwrap();
    let recording = s.export_recording().unwrap();
    (s, recording)
}

fn replay(recording: &Value) -> Value {
    Session::replay_recording(&export(), "alife", recording, None).unwrap()
}

fn divergence(result: &Value) -> DivergenceReport {
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(false), "{}", json::encode(result).chars().take(600).collect::<String>());
    DivergenceReport::from_value(get(result, &["divergence"])).expect("the divergence is NEXUS's report")
}

/// NX-03, replay: "Record accepted inputs, provider observations, external outcomes, content versions, random state,
/// work budgets, and scheduling order ... Replay with live dispatch disabled. Report the first divergent component,
/// frontier, event, and input."
///
/// The record: the seed, the export's and each component's content version, the state the recording started from,
/// every host input in order with its result, and every tick with its target, its work budget, who called for it,
/// which parts took part, the intents submitted and their receipts, the world events delivered, and the canonical
/// state hash of the world, the agency, the narrative and the coordinator after it.
///
/// The replay: a fresh session opened from the export and the record, driven by the record alone; every tick's
/// component hashes, events and receipts are the recorded ones, and it ends at the recorded session's state.
///
/// The first divergence: a record whose hash for one component at one tick is not what the replay computes is
/// reported at that tick and that component, for each of the four components; a record whose input is not the one
/// the run was made with diverges at the first tick the input changes, in the world, at the first differing event;
/// and so does a record of another work budget.
#[test]
fn session_recording_replays_to_identical_hashes_and_reports_first_divergence() {
    let (s, recording) = recorded_run("individual:ben");

    // What is recorded.
    assert_eq!((text(&recording, &["format"]), int(&recording, &["version"])), ("blackaxiom.session_recording", 1));
    assert_eq!(int(&recording, &["seed"]), 1, "the random state the run started from");
    assert_eq!(text(&recording, &["export_hash"]), s.export_hash(), "the content version of the export");
    let nexus_recording = Recording::from_value(get(&recording, &["recording"])).expect("the ticks are a NEXUS recording");
    assert_eq!(nexus_recording.session_id, s.session_id);
    let slots = s.slots();
    for slot in ["world", "agency", "narrative"] {
        let instance = slots.get(slot).and_then(Value::as_str).unwrap();
        assert!(nexus_recording.content_versions.get(instance).map_or(false, |h| h.len() == 64), "the content version of the {slot} ({instance}): {:?}", nexus_recording.content_versions);
    }
    assert_eq!(int(&recording, &["start", "tick"]), 2, "the frontier the recording started from");
    assert_eq!(list(&recording, &["start", "setup", "promotion_rules"]).len(), 1, "what the host had set up before it: the promotion declaration");
    // The host's inputs, in the order it gave them.
    let calls: Vec<String> = inputs(&recording).into_iter().map(|(_, c)| c).collect();
    assert_eq!(calls[..6], ["set_schedule", "set_wake_policy", "claim", "submit_at", "submit_at", "submit"].map(String::from), "{calls:?}");
    for call in ["report_outcome_as", "report_outcome", "set_observation_demand", "release"] {
        assert!(calls.iter().any(|c| c == call), "{call} is recorded: {calls:?}");
    }
    assert_eq!((calls.iter().filter(|c| *c == "report_outcome_as").count(), calls.iter().filter(|c| *c == "report_outcome").count() >= 1), (1, true), "the action's outcome, reported by its executor under its lease, and the host task's: {calls:?}");
    // The scheduling order and the work budgets: every logical tick with its target and budget, in order.
    let stepped = ticks(&recording);
    assert_eq!(stepped.iter().map(|t| (t.1, t.2)).collect::<Vec<_>>(), [(3, 1000), (4, 900), (5, 800), (6, 800), (7, 800), (8, 1000), (9, 1000), (10, 1000), (11, 1000)]);
    assert_eq!(nexus_recording.ticks.len(), 9);
    for (record, (entry, target, budget)) in nexus_recording.ticks.iter().zip(&stepped) {
        assert_eq!((record.target_tick, record.budget as i64), (*target, *budget));
        assert_eq!(record.component_hashes.keys().map(String::as_str).collect::<Vec<_>>(), ["agency", "coordinator", "narrative", "world"], "the canonical hash of each component after tick {target}");
        assert!(record.component_hashes.values().all(|h| h.len() == 64));
        assert_eq!(record.world_frontier.as_ref().map(|f| f.tick), Some(*target), "the frontier");
        let e = &list(&recording, &["entries"])[*entry];
        assert_eq!(text(e, &["caller"]), "host:clock", "who authorized the tick");
        assert_eq!(text(e, &["composite_hash"]).len(), 64, "the composite hash of the tick's component hashes");
        assert_eq!(list(e, &["journals", "world"]).iter().map(|x| text(x, &["event_id"]).to_string()).collect::<Vec<_>>(), record.delivered_event_ids, "the provider observations: the world events of the tick");
    }
    let last = nexus_recording.ticks.last().unwrap();
    for (name, hash) in s.state_hashes().as_map().unwrap() {
        assert_eq!(last.component_hashes.get(name).map(String::as_str), hash.as_str(), "the last tick's {name} hash is the session's");
    }
    let third = &nexus_recording.ticks[1];
    assert!(third.submitted_receipts.len() == third.submitted_intents.len() && nexus_recording.ticks.iter().any(|t| !t.submitted_intents.is_empty()), "the intents submitted and their receipts");
    assert!(nexus_recording.ticks.iter().any(|t| t.delivered_event_ids.len() > 1));
    // The ran flags: the narrative at its interval and where the brawl woke it.
    let narrative_ran: Vec<i64> = stepped.iter().filter(|(entry, ..)| get(&list(&recording, &["entries"])[*entry], &["ran", "narrative", "ran"]).as_bool() == Some(true)).map(|t| t.1).collect();
    assert_eq!(narrative_ran, [3, 5, 7, 9, 11], "the brawl is committed at tick 5, where the narrative is due anyway: {narrative_ran:?}");

    // The replay.
    let result = replay(&recording);
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(get(&result, &["divergence"])));
    assert_eq!(get(&result, &["divergence"]), &Value::Null);
    assert_eq!((int(&result, &["ticks"]), int(&result, &["inputs"])), (9, calls.len() as i64), "every tick and every input of the record");
    assert_eq!(int(&result, &["final", "tick"]), 11);
    assert_eq!(json::encode(get(&result, &["final", "hashes"])), json::encode(&s.state_hashes()), "the replay ends at the recorded session's state");
    // The same record replays the same way again, and the recorded session is untouched by it.
    assert_eq!(json::encode(&replay(&recording)), json::encode(&result));
    assert_eq!(json::encode(&s.export_recording().unwrap()), json::encode(&recording));

    // The first divergent component: one component's recorded hash at one tick is not the replay's.
    for (at, component) in [(3, "world"), (5, "agency"), (6, "narrative"), (8, "coordinator")] {
        let index = nexus_recording.ticks.iter().position(|t| t.target_tick == at).unwrap().to_string();
        let tampered = changed(&recording, &["recording", "ticks", &index, "component_hashes", component], &|_| "0".repeat(64).into());
        let result = replay(&tampered);
        let d = divergence(&result);
        assert_eq!((d.tick, d.component.as_str(), d.expected.as_str()), (at, component, "0".repeat(64).as_str()), "{d:?}");
        assert_eq!(d.actual, nexus_recording.ticks[index.parse::<usize>().unwrap()].component_hashes[component], "the replay's own hash is the true one");
        assert_eq!(int(&result, &["divergence", "frontier", "actual", "tick"]), at, "the frontier it diverged at");
        assert_eq!(int(&result, &["ticks"]), index.parse::<i64>().unwrap(), "the ticks before it replayed");
    }

    // The first divergent event and input: the record says another culprit than the run's brawl had.
    let brawl_entry = inputs(&recording).iter().filter(|(_, c)| c == "submit_at").nth(1).unwrap().0.to_string();
    let other = changed(&recording, &["entries", &brawl_entry, "args", "command", "params", "payload", "culprit"], &|_| "individual:ada".into());
    let result = replay(&other);
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str()), (5, "world"), "the tick that commits the brawl, in the world: {d:?}");
    let recorded_brawl = list(&list(&recording, &["entries"])[stepped[2].0], &["journals", "world"]).iter().find(|e| text(e, &["type"]) == "example:brawl").cloned().expect("the brawl is among tick 5's world events");
    assert_eq!(d.first_differing_event.as_deref(), Some(text(&recorded_brawl, &["event_id"])), "the first differing event is the brawl");
    assert_eq!(text(&result, &["divergence", "event", "expected", "hash"]), text(&recorded_brawl, &["hash"]), "as recorded");
    assert_ne!(text(&result, &["divergence", "event", "actual", "hash"]), text(&recorded_brawl, &["hash"]), "and as replayed");
    assert_eq!((text(&result, &["divergence", "input", "call"]), int(&result, &["divergence", "input", "entry"])), ("submit_at", brawl_entry.parse::<i64>().unwrap()), "the input the differing event came from");

    // Another work budget than the run's: the tick does not go as recorded.
    // Tick 5, where the brawl is perceived, with a budget of one unit of work: the agency does less than it did.
    let with_budget = |k: usize, budget: i64| changed(&changed(&recording, &["entries", &stepped[k].0.to_string(), "budget"], &|_| budget.into()), &["recording", "ticks", &k.to_string(), "budget"], &|_| budget.into());
    let result = replay(&with_budget(2, 1));
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str()), (5, "agency"), "the budget is an input of the tick: {d:?}");
    assert_eq!(d.expected, nexus_recording.ticks[2].component_hashes["agency"]);
    assert_eq!(text(&result, &["divergence", "event", "component"]), "agency", "the first event the starved agency did not record");
    assert_eq!(get(&result, &["divergence", "event", "actual"]), &Value::Null);
    assert_eq!(int(&result, &["ticks"]), 2);
    // With no budget at all the tick does not commit, where the record says it did.
    let result = replay(&with_budget(1, 0));
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str(), d.expected.as_str(), d.actual.as_str()), (4, "clock", "committed", "WORK_LIMIT_REACHED"), "{d:?}");
    assert_eq!(int(&result, &["ticks"]), 1);

    // A record whose input does not go as recorded: the claim names an actor the session does not have.
    let claim_entry = inputs(&recording).iter().find(|(_, c)| c == "claim").unwrap().0;
    let result = replay(&changed(&recording, &["entries", &claim_entry.to_string(), "args", "actor"], &|_| "agent:nobody".into()));
    let d = divergence(&result);
    assert_eq!((d.component.as_str(), d.tick, d.actual.as_str()), ("input", 2, "error UNKNOWN_REFERENCE"), "{d:?}");
    assert_eq!((text(&result, &["divergence", "input", "call"]), int(&result, &["divergence", "input", "entry"]), int(&result, &["inputs"]), int(&result, &["ticks"])), ("claim", claim_entry as i64, 2, 0), "the input, and what replayed before it");
    // A record with an input left out: the release never happens, and the agency is not the recorded one.
    let release_entry = inputs(&recording).iter().find(|(_, c)| c == "release").unwrap().0;
    let d = divergence(&replay(&without(&recording, release_entry)));
    assert_eq!((d.tick, d.component.as_str()), (8, "agency"), "the first tick after the release that was not given: {d:?}");
    // A record whose receipt is not the replay's, where every hash and event agrees: reported as the receipt.
    let with_receipts = nexus_recording.ticks.iter().position(|t| !t.submitted_receipts.is_empty()).unwrap();
    let operation = nexus_recording.ticks[with_receipts].submitted_receipts[0].operation_id.clone();
    let result = replay(&changed(&recording, &["recording", "ticks", &with_receipts.to_string(), "submitted_receipts", "0", "message"], &|_| "another answer".into()));
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str(), d.first_differing_receipt.as_deref()), (nexus_recording.ticks[with_receipts].target_tick, "receipts", Some(operation.as_str())), "{d:?}");
    assert_ne!(d.expected, d.actual);
    // A record whose event is not the replay's, where every hash agrees: reported as the event, in its journal.
    let (k, entry) = stepped.iter().enumerate().find(|(_, t)| !list(&list(&recording, &["entries"])[t.0], &["journals", "agency"]).is_empty()).map(|(k, t)| (k, t.0)).unwrap();
    let result = replay(&changed(&recording, &["entries", &entry.to_string(), "journals", "agency", "0", "hash"], &|_| "0".repeat(64).into()));
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str(), d.expected.as_str()), (stepped[k].1, "events", "0".repeat(64).as_str()), "{d:?}");
    assert_eq!((text(&result, &["divergence", "event", "component"]), text(&result, &["divergence", "event", "actual", "hash"])), ("agency", text(&list(&list(&recording, &["entries"])[entry], &["journals", "agency"])[0], &["hash"])), "the event as the replay has it is the run's");
    // A record that says another part took part: reported as the schedule.
    let result = replay(&changed(&recording, &["entries", &stepped[3].0.to_string(), "ran", "narrative", "ran"], &|_| true.into()));
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str()), (6, "schedule"), "the narrative did not take part in tick 6: {d:?}");
    assert!(d.expected.contains(r#""narrative":{"ran":true"#) && d.actual.contains(r#""narrative":{"ran":false"#), "{d:?}");
    // The host's outcomes are inputs: a record without the outcome of the action the host carried out, or without
    // its answer to the narrative's task, is another run from the tick after.
    let entry_of = |call: &str| inputs(&recording).iter().find(|(_, c)| c == call).map(|(i, _)| *i).unwrap();
    for (entry, at, component) in [(entry_of("report_outcome_as"), 5, "agency"), (entry_of("report_outcome"), 8, "narrative")] {
        let d = divergence(&replay(&without(&recording, entry)));
        assert_eq!((d.tick, d.component.as_str()), (at, component), "without the outcome at entry {entry}: {d:?}");
        assert!(d.first_differing_event.is_some(), "the first event the component did not record as the run did: {d:?}");
    }
    // A record that starts from another state than its save holds: reported before any tick.
    let result = replay(&changed(&recording, &["start", "hashes", "narrative"], &|_| "0".repeat(64).into()));
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str(), d.expected.as_str(), int(&result, &["ticks"]), int(&result, &["inputs"])), (2, "narrative", "0".repeat(64).as_str(), 0, 0), "{d:?}");

    // A record of another export, or one that is not a recording, is refused.
    assert!(Session::replay_recording(&export(), "alife", &changed(&recording, &["export_hash"], &|_| "another".into()), None).is_err());
    assert!(Session::replay_recording(&export(), "alife", &command(r#"{"format":"something else"}"#), None).is_err());
}

/// NX-03, "Replay with live dispatch disabled", and §19 "Supply simulated or recorded host results": the host's own
/// answers are inputs. The run has a host chooser (every decision request goes to the host's code) and a promotion
/// callback (who becomes an actor is the host's answer). The record holds each request with the answer given; the
/// replay is given neither the chooser nor the callback and answers from the record, so it is the recorded run; a
/// record with one answer changed diverges at the tick of that answer, in the agency.
#[test]
fn host_answers_are_replayed_from_the_record_with_no_live_dispatch() {
    let (asked, promoted) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut s = Session::open(&export(), "alife", 1, None, &["example:hearing".to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.step_tick(2, 1000).unwrap();
    s.start_recording().unwrap();
    let count = asked.clone();
    // The host's chooser: the last candidate, where the reference order would take the first.
    s.set_decision_point(Box::new(move |request: &DecisionRequest| {
        count.set(count.get() + 1);
        match request.candidate_count() {
            0 => DecisionAnswer::Decline,
            n => DecisionAnswer::Choose(n - 1),
        }
    }))
    .unwrap();
    let count = promoted.clone();
    s.set_promotion_callback(
        Box::new(move |question: &Value| {
            count.set(count.get() + 1);
            Ok(Value::List(question.get("candidates").and_then(Value::as_list).unwrap().iter().map(|c| Value::map([("individual", c.clone()), ("archetype", "archetype:resident".into())])).collect()))
        }),
        &["example:brawl".to_string()],
    )
    .unwrap();
    s.submit_at(5, &command(FACT)).unwrap();
    s.submit_at(5, &brawl("individual:ben")).unwrap();
    s.advance_to(10, 1000).unwrap();
    let recording = s.export_recording().unwrap();
    let (asked_in_run, promoted_in_run) = (asked.get(), promoted.get());
    assert!(asked_in_run > 3 && promoted_in_run == 1, "the host was asked {asked_in_run} decisions and {promoted_in_run} promotion");
    assert_eq!(s.actors().as_list().map(|l| l.len()), Some(6), "the witness became an actor: {:?}", s.actors());

    // The record holds every answer.
    let entries = list(&recording, &["entries"]);
    let recorded_answers: usize = entries.iter().filter(|e| text(e, &["kind"]) == "tick").map(|e| list(e, &["host_answers", "chooser"]).len()).sum();
    let recorded_promotions: usize = entries.iter().filter(|e| text(e, &["kind"]) == "tick").map(|e| list(e, &["host_answers", "promotion"]).len()).sum();
    assert_eq!((recorded_answers, recorded_promotions), (asked_in_run, promoted_in_run));

    // The replay is given no chooser and no callback.
    let result = replay(&recording);
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(get(&result, &["divergence"])));
    assert_eq!((asked.get(), promoted.get()), (asked_in_run, promoted_in_run), "the host's code was not called by the replay");
    assert_eq!((int(&result, &["host_answers", "chooser"]), int(&result, &["host_answers", "promotion"])), (asked_in_run as i64, promoted_in_run as i64), "every recorded answer was given again");
    assert_eq!(json::encode(get(&result, &["final", "hashes"])), json::encode(&s.state_hashes()));

    // One recorded answer changed: the first of a tick where the host chose among several.
    let (entry, at, answer) = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| text(e, &["kind"]) == "tick")
        .find_map(|(i, e)| list(e, &["host_answers", "chooser"]).iter().position(|a| int(a, &["answer"]) > 0).map(|k| (i, int(e, &["target"]), k)))
        .expect("the host chose a later candidate somewhere");
    let tampered = changed(&recording, &["entries", &entry.to_string(), "host_answers", "chooser", &answer.to_string(), "answer"], &|_| 0.into());
    let result = replay(&tampered);
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str()), (at, "agency"), "another answer, another decision: the agency diverges at that tick: {d:?}");
    assert_eq!((asked.get(), promoted.get()), (asked_in_run, promoted_in_run), "still without the host's code");

    // A record whose request is not the one the replay makes at that place: reported as the request, and no answer
    // of the record is given to a request it was not given to.
    let mismatched = changed(&recording, &["entries", &entry.to_string(), "host_answers", "chooser", "0", "request_hash"], &|_| "0".repeat(64).into());
    let result = replay(&mismatched);
    let d = divergence(&result);
    assert_eq!((d.tick, d.component.as_str(), d.expected.as_str()), (at, "agency", format!("decision request {}", "0".repeat(64)).as_str()), "{d:?}");
    assert_eq!(d.actual, format!("decision request {}", text(&list(&entries[entry], &["host_answers", "chooser"])[0], &["request_hash"])), "the request the replay made is the recorded run's");

    // The two records compared as data: the first differing input is the host's answer.
    let r = Session::compare_recordings(&recording, &tampered).unwrap();
    assert_eq!((text(&r, &["first_differing_input", "kind"]), int(&r, &["first_differing_input", "tick"]), int(&r, &["first_differing_input", "index"])), ("chooser", at, answer as i64), "{}", json::encode(get(&r, &["first_differing_input"])));
    assert_eq!((int(&r, &["first_differing_input", "expected", "answer"]) > 0, int(&r, &["first_differing_input", "actual", "answer"])), (true, 0));
    assert_eq!((get(&r, &["divergence"]), text(&r, &["first"]), r.get("identical").and_then(Value::as_bool)), (&Value::Null, "input", Some(false)), "the records' states are the same: only the answer differs");

    // A record whose promotion answer names nobody: the witness is never an actor, and the agency diverges.
    let (entry, at) = entries.iter().enumerate().filter(|(_, e)| text(e, &["kind"]) == "tick").find_map(|(i, e)| (!list(e, &["host_answers", "promotion"]).is_empty()).then(|| (i, int(e, &["target"])))).unwrap();
    assert_eq!(at, 5);
    let nobody = changed(&recording, &["entries", &entry.to_string(), "host_answers", "promotion", "0", "answer"], &|_| Value::List(Vec::new()));
    let d = divergence(&replay(&nobody));
    assert_eq!((d.tick, d.component.as_str()), (5, "agency"), "{d:?}");
    let r = Session::compare_recordings(&recording, &nobody).unwrap();
    assert_eq!((text(&r, &["first_differing_input", "kind"]), int(&r, &["first_differing_input", "tick"])), ("promotion", 5));
    assert_eq!(get(&r, &["first_differing_input", "actual", "answer"]), &Value::List(Vec::new()));
}

/// The library call behind SC-04.T2: "The inspector can compare two recorded runs and identify their first available
/// differing causal event or state transition." `Session::compare_recordings` reads two recordings as data (no
/// session is opened) and reports the first difference between them:
///
/// - the first differing input: the host call, the scheduled command, the host answer, the work budget, the tick
///   schedule or the seed that one run was given and the other was not;
/// - the first differing state transition: the tick and the component whose canonical hash first differs, with both
///   hashes and both frontiers;
/// - the first differing causal event: the first event of that tick, in that component's journal, that the two runs
///   do not share, as each run recorded it (its id, type, actor, causes and hash).
///
/// A run compared with itself, or with its own replay's record, has no difference.
#[test]
fn two_recordings_compare_to_their_first_differing_input_event_and_state() {
    let (_, a) = recorded_run("individual:ben");
    let (_, same) = recorded_run("individual:ben");
    let (_, b) = recorded_run("individual:ada");
    let compare = |x: &Value, y: &Value| Session::compare_recordings(x, y).unwrap();

    // The same run twice.
    let r = compare(&a, &same);
    assert_eq!(r.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(&r));
    assert_eq!((get(&r, &["first_differing_input"]), get(&r, &["divergence"])), (&Value::Null, &Value::Null));
    assert_eq!(int(&r, &["compared_ticks"]), 9);

    // Two runs whose brawls name different culprits: scheduled for tick 5.
    let r = compare(&a, &b);
    assert_eq!(r.get("identical").and_then(Value::as_bool), Some(false));
    // The first differing input: the second scheduled command.
    let brawl_entry = inputs(&a).iter().filter(|(_, c)| c == "submit_at").nth(1).unwrap().0 as i64;
    assert_eq!((text(&r, &["first_differing_input", "kind"]), text(&r, &["first_differing_input", "call"]), int(&r, &["first_differing_input", "entry"])), ("call", "submit_at", brawl_entry));
    assert_eq!(text(&r, &["first_differing_input", "expected", "command", "params", "payload", "culprit"]), "individual:ben");
    assert_eq!(text(&r, &["first_differing_input", "actual", "command", "params", "payload", "culprit"]), "individual:ada");
    // The first differing state transition: tick 5, the world.
    let d = DivergenceReport::from_value(get(&r, &["divergence"])).unwrap();
    assert_eq!((d.tick, d.component.as_str()), (5, "world"), "{d:?}");
    let hash_at = |rec: &Value, tick: i64, component: &str| Recording::from_value(get(rec, &["recording"])).unwrap().ticks.iter().find(|t| t.target_tick == tick).unwrap().component_hashes[component].clone();
    assert_eq!((d.expected.clone(), d.actual.clone()), (hash_at(&a, 5, "world"), hash_at(&b, 5, "world")), "each run's own hash");
    assert_eq!(hash_at(&a, 4, "world"), hash_at(&b, 4, "world"), "(the tick before, the two worlds were one)");
    assert_eq!((int(&r, &["divergence", "frontier", "expected", "tick"]), int(&r, &["divergence", "frontier", "actual", "tick"])), (5, 5));
    // The first differing causal event: the brawl, as each run recorded it.
    assert_eq!((text(&r, &["divergence", "event", "expected", "type"]), text(&r, &["divergence", "event", "actual", "type"])), ("example:brawl", "example:brawl"));
    assert_ne!(text(&r, &["divergence", "event", "expected", "hash"]), text(&r, &["divergence", "event", "actual", "hash"]));
    assert_eq!(d.first_differing_event.as_deref(), Some(text(&r, &["divergence", "event", "expected", "event_id"])));
    assert_eq!(text(&r, &["divergence", "event", "component"]), "world");
    assert_eq!(text(&r, &["first"]), "input", "the input precedes the state it changed");
    // Compared the other way round, the same difference with the sides exchanged.
    let back = compare(&b, &a);
    assert_eq!((text(&back, &["divergence", "expected"]), text(&back, &["divergence", "actual"])), (d.actual.as_str(), d.expected.as_str()));

    // A difference with no differing host call: the same calls, another seed.
    let run = |seed: u64, budget: usize, frames: &[i64]| {
        let mut s = Session::open(&export(), "alife", seed, None, &["example:hearing".to_string()]).unwrap();
        s.set_action_route("performs").unwrap();
        s.perceive_setup().unwrap();
        s.step_tick(2, 1000).unwrap();
        s.start_recording().unwrap();
        s.submit_at(5, &command(FACT)).unwrap();
        s.submit_at(5, &brawl("individual:ben")).unwrap();
        for f in frames {
            let target = s.tick() + f;
            s.advance_to(target, budget).unwrap();
        }
        s.export_recording().unwrap()
    };
    let one = run(1, 1000, &[3, 3, 3]);
    let r = compare(&one, &run(2, 1000, &[3, 3, 3]));
    assert_eq!((text(&r, &["first_differing_input", "kind"]), int(&r, &["first_differing_input", "expected"]), int(&r, &["first_differing_input", "actual"])), ("seed", 1, 2), "{}", json::encode(get(&r, &["first_differing_input"])));
    assert_eq!(r.get("identical").and_then(Value::as_bool), Some(false));

    // The same run in other frames is the same run: the frames are not an input, the logical ticks are.
    let r = compare(&one, &run(1, 1000, &[1, 2, 6]));
    assert_eq!(r.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(&r).chars().take(500).collect::<String>());

    // Another work budget: the budget of the first tick is the first differing input.
    let r = compare(&one, &run(1, 7, &[3, 3, 3]));
    assert_eq!((text(&r, &["first_differing_input", "kind"]), int(&r, &["first_differing_input", "tick"]), int(&r, &["first_differing_input", "expected"]), int(&r, &["first_differing_input", "actual"])), ("budget", 3, 1000, 7));

    // A run that stopped earlier: the ticks both have are compared, and the lengths are told.
    let r = compare(&one, &run(1, 1000, &[3, 3]));
    assert_eq!((r.get("identical").and_then(Value::as_bool), int(&r, &["compared_ticks"]), int(&r, &["ticks", "expected"]), int(&r, &["ticks", "actual"])), (Some(true), 6, 9, 6), "the common part is one run");

    // Another schedule: the second run's clock named another tick, or another caller, for its fourth step.
    let fourth = ticks(&one)[3].0.to_string();
    let r = compare(&one, &changed(&one, &["entries", &fourth, "target"], &|_| 9.into()));
    assert_eq!((text(&r, &["first_differing_input", "kind"]), int(&r, &["first_differing_input", "tick"]), int(&r, &["first_differing_input", "expected", "target"]), int(&r, &["first_differing_input", "actual", "target"])), ("schedule", 6, 6, 9));
    let r = compare(&one, &changed(&one, &["entries", &fourth, "caller"], &|_| "host:other".into()));
    assert_eq!((text(&r, &["first_differing_input", "kind"]), text(&r, &["first_differing_input", "expected", "caller"]), text(&r, &["first_differing_input", "actual", "caller"])), ("schedule", "host:clock", "host:other"));
    // Other content: another export.
    let r = compare(&one, &changed(&one, &["export_hash"], &|_| "another".into()));
    assert_eq!((text(&r, &["first_differing_input", "kind"]), text(&r, &["first_differing_input", "actual", "export_hash"])), ("content", "another"));
    // Another setup before the recording: the main run declares who is promoted, this one does not.
    let r = compare(&a, &changed(&a, &["start", "setup", "promotion_rules"], &|_| Value::List(Vec::new())));
    assert_eq!((text(&r, &["first_differing_input", "kind"]), list(&r, &["first_differing_input", "expected", "promotion_rules"]).len(), list(&r, &["first_differing_input", "actual", "promotion_rules"]).len()), ("setup", 1, 0));
    // A state that differs with no differing input (a run that was not deterministic, or a damaged record): the
    // state transition is the first difference, at the tick and the component it is in.
    let r = compare(&one, &changed(&one, &["recording", "ticks", "4", "component_hashes", "narrative"], &|_| "0".repeat(64).into()));
    let d = DivergenceReport::from_value(get(&r, &["divergence"])).unwrap();
    assert_eq!((get(&r, &["first_differing_input"]), text(&r, &["first"]), d.tick, d.component.as_str(), d.actual.as_str()), (&Value::Null, "state", 7, "narrative", "0".repeat(64).as_str()));
    // A tick that committed in one run and failed in the other.
    let failed = changed(&one, &["entries", &fourth], &|e| Value::map([("kind", "tick".into()), ("caller", get(e, &["caller"]).clone()), ("target", get(e, &["target"]).clone()), ("budget", get(e, &["budget"]).clone()), ("tick", Value::Null), ("error", command(r#"{"code":"WORK_LIMIT_REACHED","message":"m"}"#))]));
    let r = compare(&one, &failed);
    let d = DivergenceReport::from_value(get(&r, &["divergence"])).unwrap();
    assert_eq!((d.tick, d.component.as_str(), d.expected.as_str(), d.actual.as_str()), (6, "clock", "committed", "WORK_LIMIT_REACHED"));

    // What is not a recording is refused.
    assert!(Session::compare_recordings(&a, &command(r#"{"format":"x"}"#)).is_err());
}

/// NX-03, "Record accepted inputs ... and scheduling order": every call a host changes a session with is an input of
/// the record, in the order it was made, and a replay makes each again: the action route, the perceived setup, a
/// chooser set and cleared, a promotion callback set and cleared, the promotion declarations, a narrative input, the
/// intervals of two parts, a wake, a part suspended and resumed, a command. A call the session refused and a tick that
/// failed are in the record as they went, and the replay goes the same way. A record with one of those inputs left
/// out, or with a refusal or a failure it did not have, does not replay.
#[test]
fn every_host_call_and_a_failed_tick_are_recorded_and_replayed() {
    let asked = Rc::new(Cell::new(0));
    let mut s = Session::open(&export(), "alife", 1, None, &[]).unwrap();
    s.step_tick(2, 1000).unwrap();
    assert!(!s.is_recording() && s.export_recording().is_err());
    s.start_recording().unwrap();
    assert!(s.is_recording());

    s.set_action_route("performs").unwrap();
    assert_eq!(s.perceive_setup().err().map(|e| e.code), Some(ErrorCode::InvalidTransition), "the setup is perceived before the first tick or not at all");
    let count = asked.clone();
    s.set_decision_point(Box::new(move |request: &DecisionRequest| {
        count.set(count.get() + 1);
        request.default_answer()
    }))
    .unwrap();
    s.set_promotion_callback(Box::new(|_question: &Value| Ok(Value::Null)), &["example:brawl".to_string()]).unwrap();
    s.step_tick(3, 1000).unwrap();
    s.clear_decision_point().unwrap();
    s.clear_promotion_callback().unwrap();
    s.set_promotion_rules(&[promotion_rule()]).unwrap();
    s.narrative_input("host:start_hearing", "core:instantiate_graph", command(r#"{"graph_id":"example:hearing"}"#)).unwrap();
    s.set_schedule("narrative", 5, 0).unwrap();
    s.set_schedule("agency", 2, 0).unwrap();
    s.wake("narrative", "the host asks").unwrap();
    s.step_tick(4, 1000).unwrap();
    assert_eq!(s.claim("agent:nobody", "host:view").err().map(|e| e.code), Some(ErrorCode::UnknownReference));
    assert!(s.wake("world", "no").is_err());
    s.suspend_part("agency").unwrap();
    s.submit(&brawl("individual:ben")).unwrap();
    s.step_tick(5, 1000).unwrap();
    s.resume_part("agency").unwrap();
    assert_eq!(s.step_tick(6, 0).err().map(|e| e.code), Some(ErrorCode::WorkLimitReached), "a tick with no work budget does not commit");
    s.advance_to(8, 1000).unwrap();
    let recording = s.export_recording().unwrap();
    let asked_in_run = asked.get();
    assert!(asked_in_run > 0, "the chooser was asked while it was set");

    // The record: every call in order, the refused ones with their error, the failed tick with its.
    let calls = inputs(&recording);
    assert_eq!(
        calls.iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>(),
        ["set_action_route", "perceive_setup", "set_decision_point", "set_promotion_callback", "clear_decision_point", "clear_promotion_callback", "set_promotion_rules", "narrative_input", "set_schedule", "set_schedule", "wake", "claim", "wake", "suspend_part", "submit", "resume_part"]
    );
    let entries = list(&recording, &["entries"]);
    let entry_of = |call: &str, nth: usize| calls.iter().filter(|(_, c)| c == call).nth(nth).unwrap().0;
    for (call, nth, code) in [("perceive_setup", 0, "INVALID_TRANSITION"), ("claim", 0, "UNKNOWN_REFERENCE"), ("wake", 1, "INVALID_SCHEMA")] {
        let e = &entries[entry_of(call, nth)];
        assert_eq!((get(e, &["ok"]).as_bool(), text(e, &["error", "code"])), (Some(false), code), "the refused {call}");
    }
    assert_eq!(get(&entries[entry_of("wake", 0)], &["ok"]).as_bool(), Some(true));
    let stepped = ticks(&recording);
    assert_eq!(stepped.iter().map(|t| (t.1, t.2)).collect::<Vec<_>>(), [(3, 1000), (4, 1000), (5, 1000), (6, 0), (6, 1000), (7, 1000), (8, 1000)]);
    let failed = &entries[stepped[3].0];
    assert_eq!((text(failed, &["error", "code"]), get(failed, &["tick"])), ("WORK_LIMIT_REACHED", &Value::Null), "the failed tick has no tick record");
    let nexus_recording = Recording::from_value(get(&recording, &["recording"])).unwrap();
    assert_eq!(nexus_recording.ticks.iter().map(|t| t.target_tick).collect::<Vec<_>>(), [3, 4, 5, 6, 7, 8], "the ticks that committed");
    // The narrative input is in the record of the tick it was given before.
    let given = &nexus_recording.ticks[1].narrative_inputs;
    assert_eq!(given.iter().map(|i| (i.operation_id.as_str(), i.input_type.as_str())).collect::<Vec<_>>(), [("host:start_hearing", "core:instantiate_graph")]);
    assert_eq!(given[0].payload.get("graph_id").and_then(Value::as_str), Some("example:hearing"));
    assert!(nexus_recording.ticks.iter().enumerate().all(|(i, t)| i == 1 || t.narrative_inputs.is_empty()));
    // What the calls did, as the record's ticks tell it: the wake ran the narrative off its interval, the suspended
    // agency sat a tick out, and its interval holds after.
    let ran = |k: usize, part: &str| get(&entries[stepped[k].0], &["ran", part, "ran"]).as_bool().unwrap();
    assert_eq!([0, 1, 2, 4, 5, 6].map(|k| ran(k, "narrative")), [true, true, true, false, false, false], "ticks 3 (every tick), 4 (woken), 5 (its interval), then not until 10");
    assert_eq!([0, 1, 2, 4, 5, 6].map(|k| ran(k, "agency")), [true, true, false, true, false, true], "ticks 3, 4, 5 (suspended), 6, 7, 8 at an interval of 2");

    // The replay, with none of the host's code.
    let result = replay(&recording);
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(get(&result, &["divergence"])));
    assert_eq!((int(&result, &["inputs"]), int(&result, &["ticks"]), int(&result, &["host_answers", "chooser"])), (16, 7, asked_in_run as i64), "every input, every tick (the failed one failing again), every answer");
    assert_eq!(asked.get(), asked_in_run, "the host's chooser was not called by the replay");
    assert_eq!(json::encode(get(&result, &["final", "hashes"])), json::encode(&s.state_hashes()));

    // An input left out is a run that did not happen: the narrative that was not woken, or had no instance, at tick
    // 4; the suspension the coordinator has no record of at tick 5; the agency that acts at tick 7, off the interval
    // it was not given, and changes the world; the brawl the world never committed.
    for (call, nth, at, component) in [("wake", 0, 4, "narrative"), ("narrative_input", 0, 4, "narrative"), ("suspend_part", 0, 5, "coordinator"), ("set_schedule", 1, 7, "world"), ("submit", 0, 5, "world")] {
        let d = divergence(&replay(&without(&recording, entry_of(call, nth))));
        assert_eq!((d.tick, d.component.as_str()), (at, component), "without the {call}: {d:?}");
    }
    // A refusal the run did not have, and a failure it did not have.
    let claim = entry_of("claim", 0).to_string();
    let result = replay(&changed(&recording, &["entries", &claim, "ok"], &|_| true.into()));
    let d = divergence(&result);
    assert_eq!((d.component.as_str(), d.actual.as_str(), text(&result, &["divergence", "input", "call"])), ("input", "error UNKNOWN_REFERENCE", "claim"), "{d:?}");
    let other_failure = changed(&recording, &["entries", &stepped[3].0.to_string(), "error", "code"], &|_| "TIMEOUT".into());
    let d = divergence(&replay(&other_failure));
    assert_eq!((d.tick, d.component.as_str(), d.expected.as_str(), d.actual.as_str()), (6, "clock", "TIMEOUT", "WORK_LIMIT_REACHED"), "{d:?}");
}

/// Another export: alife copied to a temp dir without its collective (the watch, which orders its members about).
fn export_without_collectives(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("host-replay-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["alife.symbols.json", "alife.edictpack.json", "alife.cngpack.json", "alife.actorbindings.json"] {
        std::fs::copy(format!("{}/{name}", export()), dir.join(name)).unwrap();
    }
    let pack = json::parse(&std::fs::read_to_string(format!("{}/alife.animuspack.json", export())).unwrap()).unwrap();
    let mut package = animus::AgentPackage::from_value(&pack).unwrap();
    assert_eq!(package.collectives.len(), 1);
    package.collectives.clear();
    std::fs::write(dir.join("alife.animuspack.json"), json::encode(&package.to_value())).unwrap();
    dir.to_str().unwrap().to_string()
}

/// NX-03: a recording that starts where the session does, before its first tick. The perceived setup is then an input
/// of the record, and the replay gives it again: the first tick of the replay shows the agency the world's whole
/// setup, as the recorded run's did; a record without it shows the agency only that tick's events. The record's
/// starting frontier is then a save of a session that has not stepped: the agency has decided nothing and the
/// captain has ordered nobody about, and the replay, which starts with a load of that save, issues her first order
/// under the id the recorded run gave it (NX-03.T2 for the earliest save there is).
#[test]
fn a_recording_started_before_the_first_tick_replays_with_its_perceived_setup() {
    let mut s = Session::open(&export(), "alife", 1, None, &["example:hearing".to_string()]).unwrap();
    s.start_recording().unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.submit_at(3, &command(FACT)).unwrap();
    s.submit_at(3, &brawl("individual:ben")).unwrap();
    s.advance_to(8, 1000).unwrap();
    let recording = s.export_recording().unwrap();
    assert_eq!(int(&recording, &["start", "tick"]), 1, "the world's setup stands at tick 1");
    assert_eq!(inputs(&recording).iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>(), ["set_action_route", "perceive_setup", "submit_at", "submit_at"]);
    let entries = list(&recording, &["entries"]);
    let first = &entries[ticks(&recording)[0].0];
    let shown = list(first, &["ran", "agency", "shown"]).len();
    assert!(shown > 20 && int(&list(first, &["ran", "agency", "shown"])[0], &[]) == 1, "the first tick shows the agency the setup from its first event: {shown} events");
    // The run has the collective's orders in it, the first under the first id a kernel gives.
    let orders: Vec<&str> = entries.iter().filter(|e| text(e, &["kind"]) == "tick").flat_map(|e| list(e, &["journals", "agency"]).iter()).filter(|e| text(e, &["type"]) == "assignment.proposed").map(|e| text(e, &["correlation_id"])).collect();
    assert_eq!(orders.first().copied(), Some("assignment.0"), "the captain's first order: {orders:?}");

    let result = replay(&recording);
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(get(&result, &["divergence"])));
    assert_eq!((int(&result, &["inputs"]), int(&result, &["ticks"]), int(&result, &["final", "tick"])), (4, 7, 8));
    assert_eq!(json::encode(get(&result, &["final", "hashes"])), json::encode(&s.state_hashes()));

    // Without the perceived setup the agency of the first tick is another.
    let perceive = inputs(&recording).iter().find(|(_, c)| c == "perceive_setup").unwrap().0;
    let d = divergence(&replay(&without(&recording, perceive)));
    assert_eq!((d.tick, d.component.as_str()), (2, "world"), "the agency that has perceived nothing acts otherwise, and the world is another: {d:?}");
    // And the record is of this export: replayed over another (the same files without the collective) it is refused.
    let other = export_without_collectives("another");
    assert_eq!(Session::replay_recording(&other, "alife", &recording, None).err().map(|e| e.code), Some(ErrorCode::IncompatibleVersion));
    let _ = std::fs::remove_dir_all(&other);
}

/// NX-03 over a second environment representation, and the record in the save: a session whose world is the host's
/// own (the board) is recorded, saved in the middle with its record, loaded, and run on; the loaded session's record
/// is the whole run from the first recorded tick, and it replays into a fresh board to the same state.
#[test]
fn a_recording_over_a_host_world_goes_through_a_save_and_replays_into_a_fresh_world() {
    let board = Board::new();
    let mut s = Session::open(&export(), "alife", 1, Some(board.world()), &["example:hearing".to_string()]).unwrap();
    s.advance_to(1, 1000).unwrap();
    s.start_recording().unwrap();
    s.submit_at(3, &command(r#"{"id":"host:brawl","type":"example:brawl","params":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}"#)).unwrap();
    s.advance_to(4, 1000).unwrap();
    let save = s.save().unwrap();
    assert_eq!(ticks(get(&save, &["recording"])).len(), 3, "the save carries the record so far");

    let second = Board::new();
    let (mut l, _) = Session::load(&export(), "alife", &save, Some(second.world()), false).unwrap();
    l.advance_to(8, 1000).unwrap();
    s.advance_to(8, 1000).unwrap();
    let (whole, loaded) = (s.export_recording().unwrap(), l.export_recording().unwrap());
    assert_eq!(ticks(&loaded).iter().map(|t| t.1).collect::<Vec<_>>(), (2..=8).collect::<Vec<_>>(), "the loaded session's record is the whole run");
    let r = Session::compare_recordings(&whole, &loaded).unwrap();
    assert_eq!(r.get("identical").and_then(Value::as_bool), Some(true), "the run that was saved and loaded is the run that was not: {}", json::encode(&r).chars().take(500).collect::<String>());

    let fresh = Board::new();
    let result = Session::replay_recording(&export(), "alife", &loaded, Some(fresh.world())).unwrap();
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(get(&result, &["divergence"])));
    assert_eq!(json::encode(get(&result, &["final", "hashes"])), json::encode(&l.state_hashes()));
    assert_eq!(fresh.notes("example:brawl").len(), 1, "the replay drove the fresh board");
    assert_eq!(json::encode(&Value::Map(fresh.0.borrow().facts.clone())), json::encode(&Value::Map(second.0.borrow().facts.clone())));
    // A replay without the world the record was made over is refused: the slot is the host's to fill.
    assert!(Session::replay_recording(&export(), "alife", &loaded, None).is_err());

    // Stopped, a session records no more.
    let n = ticks(&s.export_recording().unwrap()).len();
    s.stop_recording().unwrap();
    s.advance_to(9, 1000).unwrap();
    assert!(s.export_recording().is_err(), "a session that is not recording has no record to export");
    assert_eq!(n, 7);
}
