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
