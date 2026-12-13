//! A headless session runs EDICT, ANIMUS, ORACLE and OMEN together (BA-CAR-001 NX-01.T1; NEXUS §11, §12; ANIMUS
//! addendum A6.1; ORACLE §4 "Direct algorithm", §16, §21): the world slot is EDICT, the agency ANIMUS, the narrative
//! OMEN, and the choosing of the actors a decision profile binds is ORACLE's, behind ANIMUS's own decision-provider
//! trait through an adapter that lives in the host library. No engine links another. Run with `--features oracle` on
//! the alife export the baseline writes (baseline/runs-phase9c/alife-export/dist); the tests fail where it is absent.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen", feature = "oracle"))]

use animus::decision::DecisionStage;
use blackaxiom_host::Session;
use nexus::{json, Value};

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";
/// The name the decision profile's stages name and the host registers the ORACLE adapter under.
const ORACLE: &str = "oracle:reference";

/// The alife export copied to a temp dir with one decision profile added to the actor package, as content: the
/// traders' goal stage and plan stage are answered by the provider named `oracle:reference`, each with a work budget
/// (ANIMUS addendum A6.1, A9). The guards and the captain are bound by no profile and decide by the kernel's own.
fn export_with_an_oracle_profile(tag: &str) -> String {
    assert!(std::path::Path::new(&format!("{EXPORT}/alife.symbols.json")).exists(), "the alife export is absent: {EXPORT} (the baseline writes it)");
    let dir = std::env::temp_dir().join(format!("host-oracle-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["alife.symbols.json", "alife.edictpack.json", "alife.cngpack.json", "alife.actorbindings.json"] {
        std::fs::copy(format!("{EXPORT}/{name}"), dir.join(name)).unwrap();
    }
    // The package as ANIMUS reads it, with the profile added and written back with its hash, as SCRIBE writes one.
    let pack = json::parse(&std::fs::read_to_string(format!("{EXPORT}/alife.animuspack.json")).unwrap()).unwrap();
    let mut package = animus::AgentPackage::from_value(&pack).unwrap();
    let profile = json::parse(&format!(r#"{{"id":"profile:traders_by_oracle","version":1,"archetype":"archetype:trader","goal":{{"provider":"{ORACLE}","budget":16}},"plan":{{"provider":"{ORACLE}","budget":2000}}}}"#)).unwrap();
    package.decision_profiles.push(animus::DecisionProfile::from_value(&profile).unwrap());
    std::fs::write(dir.join("alife.animuspack.json"), json::encode(&package.to_value())).unwrap();
    dir.to_str().unwrap().to_string()
}

fn open(dir: &str) -> Session {
    let mut s = Session::open(dir, "alife", 1, None, &["example:hearing".to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s
}

fn step(s: &mut Session) -> Value {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap()
}

/// The actions submitted in a tick report: `(actor, action, status, operation id, receipt)`.
fn actions(r: &Value) -> Vec<(String, String, String, String, Value)> {
    r.get("submitted")
        .and_then(Value::as_list)
        .unwrap_or(&[])
        .iter()
        .filter_map(|x| {
            let i = x.get("intent")?;
            let receipt = x.get("receipt")?.clone();
            Some((
                i.get("actor_ref").and_then(Value::as_str).unwrap_or("").to_string(),
                i.get("action_type").and_then(Value::as_str)?.to_string(),
                receipt.get("status").and_then(Value::as_str).unwrap_or("").to_string(),
                i.get("operation_id").and_then(Value::as_str).unwrap_or("").to_string(),
                receipt,
            ))
        })
        .collect()
}

fn believes(s: &Session, actor: &str, fact: &str) -> bool {
    s.animus_kernel().unwrap().beliefs.get(actor).map_or(false, |b| b.beliefs.keys().any(|(subject, predicate)| format!("{subject}.{predicate}") == fact))
}

/// The decision records of `actor` at `stage`: `(provider, result)`.
fn decided(s: &Session, actor: &str, stage: DecisionStage) -> Vec<(String, Value)> {
    s.animus_kernel().unwrap().decision_records().iter().filter(|r| r.agent_id == actor && r.stage == stage).map(|r| (r.provider.clone(), r.result.clone())).collect()
}

fn agency_events(s: &Session, actor: &str, ty: &str) -> Vec<Value> {
    let page = s.provider_events("agency", 0, 2000).unwrap();
    page.get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("type").and_then(Value::as_str) == Some(ty) && e.get("actor_id").and_then(Value::as_str) == Some(actor)).cloned().collect()
}

/// NX-01.T1: "A headless session runs EDICT, ANIMUS, ORACLE and OMEN together. A permitted observation causes an
/// autonomous decision, a committed action and an evaluated development." Ada, a trader, perceives the offer at the
/// stall (the permitted observation); her profile puts her goal stage and her plan stage to ORACLE, whose utility
/// evaluation selects the goal and whose GOAP search returns the plan (the autonomous decision, recorded by the kernel
/// under the provider's name); the world commits her action once and answers with its event (the committed action);
/// and the narrative, reading the committed state at B5, evaluates the hearing a brawl opens (the evaluated
/// development). The guard the profile does not bind decides by the kernel's own stages in the same session.
#[test]
fn a_headless_session_runs_edict_animus_oracle_and_omen_together() {
    let dir = export_with_an_oracle_profile("together");
    let mut s = open(&dir);
    let registered = s.register_oracle_provider(ORACLE).unwrap();
    assert_eq!(registered.get("provider").and_then(Value::as_str), Some(ORACLE), "{registered:?}");
    assert!(blackaxiom_host::features().contains(&"oracle"), "the library says it was built with ORACLE: {:?}", blackaxiom_host::features());
    let described = s.describe();
    for slot in ["world", "agency", "narrative"] {
        assert!(described.get(slot).is_some(), "the {slot} slot is filled: {described:?}");
    }
    assert_eq!(described.get("decision_providers"), Some(&json::parse(&format!(r#"[{{"name":"{ORACLE}","kind":"oracle"}}]"#)).unwrap()), "{described:?}");

    let r = step(&mut s);
    // The permitted observation.
    assert!(believes(&s, "agent:ada", "offer:stall.available"), "ada perceived the offer at the stall");
    // The autonomous decision, by ORACLE: the goal stage and the plan stage of ada's profile were answered by the
    // provider the host registered, and by nobody else.
    let goals = decided(&s, "agent:ada", DecisionStage::Goal);
    assert!(!goals.is_empty() && goals.iter().all(|(p, _)| p == ORACLE), "ada's goal stage was ORACLE's: {goals:?}");
    assert_eq!(goals[0].1, json::parse(r#"{"kind":"selected","goal_id":"goal:trade"}"#).unwrap(), "ORACLE's utility evaluation selected the trade");
    let plans = decided(&s, "agent:ada", DecisionStage::Plan);
    assert!(!plans.is_empty() && plans.iter().all(|(p, _)| p == ORACLE), "ada's plan stage was ORACLE's: {plans:?}");
    let plan = plans[0].1.get("result").cloned().unwrap();
    assert_eq!(plan.get("kind").and_then(Value::as_str), Some("planned"), "ORACLE's search returned a plan: {plan:?}");
    let steps: Vec<String> = plan.get("plan").and_then(|p| p.get("steps")).and_then(Value::as_list).unwrap().iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
    assert!(steps.first().map_or(false, |x| x.starts_with("action:take_work")), "the plan begins with taking the work: {steps:?}");
    assert!(plans[0].1.get("work").and_then(Value::as_int).unwrap_or(0) > 0, "the search reports the work it spent: {:?}", plans[0].1);
    let selected = agency_events(&s, "agent:ada", "goal.selected");
    assert!(selected.iter().any(|e| e.get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str) == Some("PROVIDER") && e.get("payload").and_then(|p| p.get("provider")).and_then(Value::as_str) == Some(ORACLE)), "the kernel took the provider's goal: {selected:?}");
    // The guard is bound by no profile: the kernel's own stages decided for him, and ORACLE was not asked.
    assert!(decided(&s, "agent:cal", DecisionStage::Goal).is_empty() && decided(&s, "agent:cal", DecisionStage::Plan).is_empty(), "no provider call for the guard");
    assert!(!agency_events(&s, "agent:cal", "goal.selected").is_empty(), "the guard decided all the same");
    // The committed action: ada's step, routed by its definition to the world command, committed once.
    let (_, _, status, id, receipt) = actions(&r).into_iter().find(|(who, a, ..)| who == "individual:ada" && a == "core:take_offer").expect("ada took the work ORACLE planned");
    assert_eq!(status, "completed", "{receipt:?}");
    let refs = receipt.get("event_refs").and_then(Value::as_list).expect("the receipt names its event");
    assert_eq!(refs.len(), 1, "{receipt:?}");
    let events = r.get("world_events").and_then(Value::as_list).unwrap();
    assert_eq!(events.iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(id.as_str())).count(), 1, "one event in the journal for the intent");
    assert!(events.iter().any(|e| e.get("event_id") == refs.first()), "the event the receipt names is in the journal");
    // The evaluated development: a brawl opens the hearing, which the narrative evaluates at the committed frontier.
    let before = s.state_hashes().get("narrative").cloned().unwrap();
    s.submit(&json::parse(r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}}"#).unwrap()).unwrap();
    let r2 = step(&mut s);
    let epoch = r2.get("narrative_epoch").expect("the narrative ran an epoch");
    assert_eq!(epoch.get("tick").and_then(Value::as_int), Some(s.tick()), "evaluated at the committed tick: {epoch:?}");
    assert!(epoch.get("occurrences_selected").and_then(Value::as_int).unwrap_or(0) >= 1 && epoch.get("requests_created").and_then(Value::as_int).unwrap_or(0) >= 1, "a node was selected and a request made: {epoch:?}");
    assert_ne!(s.state_hashes().get("narrative"), Some(&before), "the narrative's state moved");
    assert!(s.narrative_requests().iter().any(|q| q.get("graph_id").and_then(Value::as_str) == Some("example:hearing")), "the hearing's request is outstanding");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A profile names a provider by name, and the host fills it (rule 1): until the adapter is registered the traders do
/// not decide, one event each saying which name was lacking, and the actors no profile binds advance all the same.
/// A session saved with the adapter registered loads with it registered again (the kernel does not save a provider:
/// "a host registers again after a restore"), and the next tick of the loaded session is the original's.
#[test]
fn the_oracle_provider_is_the_host_s_to_register_and_a_load_registers_it_again() {
    let dir = export_with_an_oracle_profile("register");
    let mut bare = open(&dir);
    step(&mut bare);
    let lacking = agency_events(&bare, "agent:ada", "goal.rejected");
    assert!(lacking.iter().any(|e| e.get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str) == Some("PROVIDER_UNKNOWN")), "ada does not decide while her profile's provider is not registered: {lacking:?}");
    assert!(!agency_events(&bare, "agent:cal", "goal.selected").is_empty(), "the guard advances all the same");
    assert!(bare.register_oracle_provider("reference").is_err(), "the kernel's own name is not the host's to take");

    let mut s = open(&dir);
    s.register_oracle_provider(ORACLE).unwrap();
    assert!(s.register_oracle_provider(ORACLE).is_err(), "a name is registered once");
    step(&mut s);
    let save = s.save().unwrap();
    let (mut b, loaded) = Session::load(&dir, "alife", &save, None, false).unwrap();
    assert_eq!(b.describe().get("decision_providers"), s.describe().get("decision_providers"), "{loaded:?}");
    assert_eq!(b.animus_kernel().unwrap().decision_provider_names(), vec![ORACLE], "the adapter is registered with the restored kernel");
    for i in 0..3 {
        let (ra, rb) = (step(&mut s), step(&mut b));
        assert_eq!(b.state_hashes(), s.state_hashes(), "tick {}: the restored session decides and commits as the original", s.tick());
        assert_eq!(ra.get("submitted"), rb.get("submitted"), "step {i}: the same intents and receipts");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A host's own decision provider: it counts its calls and answers as ORACLE's adapter does.
struct Counting {
    inner: blackaxiom_host::OracleDecisionAdapter,
    calls: std::rc::Rc<std::cell::Cell<usize>>,
}

impl animus::decision::DecisionProvider for Counting {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn select_goal(&mut self, request: &animus::decision::GoalRequest) -> nexus::Result<animus::decision::GoalResult> {
        self.calls.set(self.calls.get() + 1);
        self.inner.select_goal(request)
    }
    fn plan(&mut self, request: &animus::decision::PlanRequest) -> nexus::Result<animus::decision::PlanOutcome> {
        self.calls.set(self.calls.get() + 1);
        self.inner.plan(request)
    }
}

/// The decisions the providers gave in a recording, in order, from the host's own observations of each step (the
/// answers its code gave inside it): `(index in the host's list, index in the step, record)`.
fn provider_records(recording: &Value) -> Vec<(usize, usize, Value)> {
    let host = recording.get("host").and_then(Value::as_list).unwrap();
    host.iter().enumerate().flat_map(|(i, h)| h.get("answers").and_then(|a| a.get("providers")).and_then(Value::as_list).map(|l| l.to_vec()).unwrap_or_default().into_iter().enumerate().map(move |(k, r)| (i, k, r))).collect()
}

/// `recording` with the provider record `k` of the host's observation `entry` changed by `change` (None: left out).
fn with_provider_record(recording: &Value, entry: usize, k: usize, change: &dyn Fn(&Value) -> Option<Value>) -> Value {
    let Value::Map(mut top) = recording.clone() else { panic!("a recording is a map") };
    let Some(Value::List(host)) = top.get_mut("host") else { panic!("host") };
    let Value::Map(e) = &mut host[entry] else { panic!("an observation is a map") };
    let Some(Value::Map(answers)) = e.get_mut("answers") else { panic!("answers") };
    let Some(Value::List(providers)) = answers.get_mut("providers") else { panic!("providers") };
    match change(&providers[k]) {
        Some(v) => providers[k] = v,
        None => {
            providers.remove(k);
        }
    }
    Value::Map(top)
}

/// NX-03 (NEXUS §19 "Replay with live dispatch disabled"; ANIMUS addendum A12, AN-V043): the decisions a decision
/// provider gave are inputs of the record (ANIMUS's own `DecisionRecord`s, each with its request hash and result),
/// and a replay answers the kernel from them through ANIMUS's `RecordedProvider`: neither the host's provider nor
/// ORACLE is called. Three ways a provider is in a session: the host's own, registered before the recording starts
/// (the record's starting save names it); the host's own, registered while recording (an input of the record); and
/// ORACLE, registered while recording. Each replays to the recorded run, and a record with a decision changed or
/// left out does not: the replay has nothing else to answer from.
#[test]
fn provider_decisions_are_replayed_from_the_record_with_no_live_dispatch() {
    let dir = export_with_an_oracle_profile("replay");
    let run = |how: &str, calls: &std::rc::Rc<std::cell::Cell<usize>>| {
        let host = || Box::new(Counting { inner: blackaxiom_host::OracleDecisionAdapter::new(ORACLE), calls: calls.clone() });
        let mut s = open(&dir);
        if how == "host, before the recording" {
            s.register_decision_provider(ORACLE, host()).unwrap();
        }
        step(&mut s);
        s.start_recording().unwrap();
        match how {
            "host, while recording" => drop(s.register_decision_provider(ORACLE, host()).unwrap()),
            "oracle, while recording" => drop(s.register_oracle_provider(ORACLE).unwrap()),
            _ => {}
        }
        for _ in 0..6 {
            step(&mut s);
        }
        let recording = s.export_recording().unwrap();
        (s, recording)
    };
    for how in ["host, before the recording", "host, while recording", "oracle, while recording"] {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let (s, recording) = run(how, &calls);
        let called = calls.get();
        let records = provider_records(&recording);
        // The record: every decision the provider gave while recording, for the traders its profile binds.
        assert!(records.len() >= 4, "{how}: the provider decided {} times", records.len());
        for (_, _, r) in &records {
            assert_eq!(r.get("provider").and_then(Value::as_str), Some(ORACLE), "{how}");
            assert!(["agent:ada", "agent:ben"].contains(&r.get("agent_id").and_then(Value::as_str).unwrap()), "{how}: {r:?}");
            assert_eq!(r.get("result_hash").and_then(Value::as_str).map(str::to_string), r.get("result").map(json::hash), "{how}: the result with its hash");
            assert_eq!(r.get("request_hash").and_then(Value::as_str).map(str::len), Some(64), "{how}");
        }
        if how.starts_with("host") {
            assert!(called >= records.len(), "{how}: the host's provider was called {called} times in the run");
        }
        let registered: Vec<&str> = recording.get("run").and_then(|r| r.get("entries")).and_then(Value::as_list).unwrap().iter().filter(|e| e.get("kind").and_then(Value::as_str) == Some("input")).filter_map(|e| e.get("call").and_then(Value::as_str)).collect();
        assert_eq!(registered, match how {
            "host, while recording" => vec!["register_decision_provider"],
            "oracle, while recording" => vec!["register_oracle_provider"],
            _ => Vec::new(),
        }, "{how}: the registration is an input when it is made while recording");

        // The replay: the recorded run, and the host's provider is not called.
        let result = Session::replay_recording(&dir, "alife", &recording, None).unwrap();
        assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{how}: {}", json::encode(result.get("divergence").unwrap()));
        assert_eq!(calls.get(), called, "{how}: no live dispatch");
        assert_eq!(result.get("host_answers").and_then(|h| h.get("providers")).and_then(Value::as_int), Some(records.len() as i64), "{how}: the decisions the replay answered from");
        assert_eq!(result.get("final").and_then(|f| f.get("hashes")), Some(&s.state_hashes()), "{how}");

        // A decision of the record changed: its result is not the one its hash is of, and ANIMUS's recorded provider
        // refuses it. The subject does not decide as it did and does not submit what it did: NEXUS's replay compares the
        // agency's decisions first, so the divergence is the agency's at that tick, with the first intent that differs.
        let (entry, k, record) = records.iter().find(|(_, _, r)| r.get("stage").and_then(Value::as_str) == Some("goal")).cloned().expect("a goal decision");
        let tick = record.get("tick").and_then(Value::as_int).unwrap();
        let tampered = with_provider_record(&recording, entry, k, &|r| {
            let Value::Map(mut m) = r.clone() else { panic!() };
            m.insert("result".into(), Value::map([("goal", "goal:another".into())]));
            Some(Value::Map(m))
        });
        let result = Session::replay_recording(&dir, "alife", &tampered, None).unwrap();
        assert_eq!(result.get("identical").and_then(Value::as_bool), Some(false), "{how}: a live provider would have answered as before");
        let d = nexus::record::DivergenceReport::from_value(result.get("divergence").unwrap()).unwrap();
        assert_eq!((d.tick, d.component.as_str()), (tick, "agency"), "{how}: {d:?}");
        assert!(d.first_differing_receipt.is_some(), "{how}: the first intent the two do not share: {d:?}");
        let agency_event = result.get("divergence").and_then(|d| d.get("event")).unwrap();
        assert!(agency_event.get("expected").is_some() && d.first_differing_event.is_some(), "{how}: the first event the two do not share: {agency_event:?}");
        // A decision left out: the same.
        let result = Session::replay_recording(&dir, "alife", &with_provider_record(&recording, entry, k, &|_| None), None).unwrap();
        let d = nexus::record::DivergenceReport::from_value(result.get("divergence").unwrap()).unwrap();
        assert_eq!((d.tick, d.component.as_str()), (tick, "agency"), "{how}: {d:?}");
        assert_eq!(calls.get(), called, "{how}: still no live dispatch");
        // The two records compared as data: the first differing input is the provider's decision.
        let r = Session::compare_recordings(&recording, &tampered).unwrap();
        let input = r.get("first_differing_input").unwrap();
        assert_eq!((input.get("kind").and_then(Value::as_str), input.get("tick").and_then(Value::as_int), input.get("index").and_then(Value::as_int)), (Some("provider"), Some(tick), Some(k as i64)), "{how}: {input:?}");
        assert_eq!(input.get("expected"), Some(&record), "{how}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// SYS-R03.T3 (NEXUS §19; ANIMUS A12):
/// Every recorded external decision-provider answer is consumed exactly once by replay: injecting an extra
/// unused answer for a registered or unregistered provider reports divergence (`identical: false`), and
/// attempting to consume an already-consumed `RecordedProvider` record fails with `ReplayMismatch`.
#[test]
fn sys_r03_t3_extra_unused_or_double_consumed_provider_answers_report_divergence() {
    let dir = export_with_an_oracle_profile("sys-r03-t3");
    let mut s = open(&dir);
    s.register_oracle_provider(ORACLE).unwrap();
    s.start_recording().unwrap();
    s.submit(&json::parse(r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ben","record":"place:market"}}}"#).unwrap()).unwrap();
    for _ in 0..4 {
        step(&mut s);
    }
    let recording = s.export_recording().unwrap();

    // Control: unmodified recording replays identically.
    let ok = Session::replay_recording(&dir, "alife", &recording, None).unwrap();
    assert_eq!(ok.get("identical").and_then(Value::as_bool), Some(true), "unmodified replay: {ok:?}");

    // Find an existing recorded provider answer to duplicate/clone as an extra unused answer.
    let first_rec = recording
        .get("host")
        .and_then(Value::as_list)
        .unwrap()
        .iter()
        .enumerate()
        .find_map(|(hi, h)| {
            h.get("answers")
                .and_then(|a| a.get("providers"))
                .and_then(Value::as_list)
                .and_then(|l| l.first().cloned().map(|r| (hi, r)))
        })
        .expect("recording holds at least one provider DecisionRecord");

    // (a) Extra unused copy of a real recorded answer injected into the same step's providers list.
    let mut extra_same = recording.clone();
    if let Value::Map(ref mut m) = extra_same {
        if let Some(Value::List(ref mut host)) = m.get_mut("host") {
            if let Some(Value::Map(ref mut hm)) = host.get_mut(first_rec.0) {
                if let Some(Value::Map(ref mut ans)) = hm.get_mut("answers") {
                    if let Some(Value::List(ref mut provs)) = ans.get_mut("providers") {
                        provs.push(first_rec.1.clone());
                    }
                }
            }
        }
    }
    let div_extra = Session::replay_recording(&dir, "alife", &extra_same, None).unwrap();
    assert_eq!(
        div_extra.get("identical").and_then(Value::as_bool),
        Some(false),
        "injected extra unused provider answer must report divergence: {div_extra:?}"
    );
    assert_eq!(
        div_extra.get("divergence").and_then(|d| d.get("component")).and_then(Value::as_str),
        Some("agency"),
        "divergence component must be agency: {div_extra:?}"
    );

    // (b) Extra unused provider answer for an unregistered provider name.
    let mut ghost_rec = first_rec.1.clone();
    if let Value::Map(ref mut gm) = ghost_rec {
        gm.insert("provider".into(), "oracle:ghost_unused".into());
    }
    let mut extra_ghost = recording.clone();
    if let Value::Map(ref mut m) = extra_ghost {
        if let Some(Value::List(ref mut host)) = m.get_mut("host") {
            if let Some(Value::Map(ref mut hm)) = host.get_mut(first_rec.0) {
                if let Some(Value::Map(ref mut ans)) = hm.get_mut("answers") {
                    if let Some(Value::List(ref mut provs)) = ans.get_mut("providers") {
                        provs.push(ghost_rec);
                    }
                }
            }
        }
    }
    let div_ghost = Session::replay_recording(&dir, "alife", &extra_ghost, None).unwrap();
    assert_eq!(
        div_ghost.get("identical").and_then(Value::as_bool),
        Some(false),
        "injected extra answer for unregistered provider must report divergence: {div_ghost:?}"
    );

    // (c) Direct single-use check on RecordedProvider: second lookup of identical request fails ReplayMismatch.
    let parsed_rec = animus::decision::DecisionRecord::from_value(&first_rec.1).unwrap();
    let rp = animus::decision::RecordedProvider::new(&parsed_rec.provider, vec![parsed_rec.clone()]);
    assert!(rp.lookup(parsed_rec.stage, &parsed_rec.agent_id, parsed_rec.tick, &parsed_rec.request_hash).is_ok());
    assert!(rp.all_consumed());
    assert!(
        rp.lookup(parsed_rec.stage, &parsed_rec.agent_id, parsed_rec.tick, &parsed_rec.request_hash).is_err(),
        "second lookup of an already-consumed record must fail ReplayMismatch"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

