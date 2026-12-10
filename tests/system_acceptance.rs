//! BA-CAR-001 section 13, final system acceptance: SYS-01 to SYS-10 on one application-neutral reference fixture.
//!
//! The fixture is authored in SCRIBE (`tests/fixtures/reference/project.json`) and exported by SCRIBE's own command
//! (`scribe export tests/fixtures/reference`, which writes `tests/fixtures/reference/dist/`). This file loads the
//! exported files only, through the host library's `Session` over NEXUS's `Composition`: EDICT fills the world slot,
//! ANIMUS the agency, OMEN the narrative, and ORACLE answers the stages a decision profile names, through the host
//! library's adapter behind ANIMUS's decision-provider trait. Nothing of SCRIBE is linked or run here (SYS-10).
//!
//! What the content holds, in neutral terms:
//!
//! - **Changing authoritative state** (EDICT): three sites with a `pending` flag, a `load` and an `alert`; a conserved
//!   resource (`example:credit`) in the accounts of three reserve subjects and a pool's account; two world actions,
//!   `example:work` (only while a site is pending) and `example:respond` (only while a site's alert is set), each with
//!   its precondition and effect.
//! - **Individual subjects** (ANIMUS): two watchers in two places, who respond to an alert they saw; a lead; three crew
//!   members; an outsider; three reserve subjects.
//! - **A collective subject**: the crew, speaking for its lead, directs a member to each site the lead believes pending
//!   (the lead believes `site:east` pending, which the world says it is not). A member answers for itself: `agent:m2`
//!   holds a post of a higher priority and declines; `agent:m1` decides by the kernel's own stages; `agent:m3`'s goal
//!   and plan stages are ORACLE's (decision profile `decision:m3_by_oracle`).
//! - **A conditional development** (OMEN): `example:check` waits for a committed `example:respond` and then asks the
//!   world, through the composition, to mark the site checked.
//! - **Different evaluation intervals and checkpoint restoration** are the session's: `set_schedule`, `advance_to`,
//!   `save`/`load`, the recording and its replay.
//!
//! Each test names the SYS row it demonstrates and quotes it. The run is the same in every test: the host's inputs are
//! `inputs` below, given at the same logical ticks.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen", feature = "oracle"))]

use blackaxiom_host::Session;
use nexus::{json, ErrorCode, EventFilter, Observer, Provider, Tick, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The exported files, as SCRIBE wrote them.
const EXPORT: &str = "tests/fixtures/reference/dist";
const WORLD_ID: &str = "reference";
/// The development the session instantiates.
const CHECK: &str = "example:check";
/// The name the decision profile's stages name, and the host registers the ORACLE adapter under.
const ORACLE: &str = "oracle:reference";
/// The tick before which the host raises the alert at `site:north`, in `place:a`.
const ALERT_AT: Tick = 4;

// ------------------------------------------------------------------------------------------------- the run

/// How the alert is given in a run: not at all, as the world's state and the witnessed event together, or as the event
/// alone (the world's site never set: the world refuses a response).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Alert {
    None,
    Raised,
    EventOnly,
}

/// A session on the export: actions routed by their definitions' `performs`, the setup perceived, ORACLE registered
/// under the name the decision profile gives.
fn open() -> Session {
    open_at(EXPORT)
}

fn open_at(dir: &str) -> Session {
    let mut s = Session::open(dir, WORLD_ID, 1, None, &[CHECK.to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    s
}

fn cmd(s: &mut Session, command: &str) -> Value {
    s.submit(&json::parse(command).unwrap()).unwrap()
}

/// The host's inputs due before `tick`: the alert at `site:north` (place A) before `ALERT_AT`.
fn inputs(s: &mut Session, tick: Tick, alert: Alert) {
    if tick != ALERT_AT {
        return;
    }
    if alert == Alert::Raised {
        cmd(s, r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"alert","value":true}}"#);
    }
    if alert != Alert::None {
        cmd(s, r#"{"type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:a","site":"site:north"}}}"#);
    }
}

fn step(s: &mut Session, alert: Alert) -> Value {
    let t = s.tick() + 1;
    inputs(s, t, alert);
    s.step_tick(t, 1000).unwrap()
}

/// A run to `until`: the session and each tick's report, by tick.
fn run(alert: Alert, until: Tick) -> (Session, BTreeMap<Tick, Value>) {
    let mut s = open();
    let mut reports = BTreeMap::new();
    while s.tick() < until {
        let r = step(&mut s, alert);
        reports.insert(s.tick(), r);
    }
    (s, reports)
}

// ------------------------------------------------------------------------------------------------- reading

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_list).unwrap_or(&[])
}

/// The actions a tick report shows submitted to the world (beliefs and goals the agency projects put aside):
/// `(actor entity, world action, parameters, status, code, operation id, receipt)`.
#[derive(Clone, Debug)]
struct Act {
    actor: String,
    action: String,
    params: Value,
    status: String,
    code: String,
    id: String,
    receipt: Value,
}

fn acts(r: &Value) -> Vec<Act> {
    list(r, "submitted")
        .iter()
        .filter_map(|x| {
            let i = x.get("intent")?;
            let action = i.get("action_type").and_then(Value::as_str)?;
            if action.starts_with("core:set_belief") || action == "core:set_goal" {
                return None;
            }
            let receipt = x.get("receipt")?.clone();
            Some(Act {
                actor: text(i, "actor_ref"),
                action: action.to_string(),
                params: i.get("parameters").cloned().unwrap_or(Value::Null),
                status: text(&receipt, "status"),
                code: text(&receipt, "code"),
                id: text(i, "operation_id"),
                receipt,
            })
        })
        .collect()
}

fn all_acts(reports: &BTreeMap<Tick, Value>) -> Vec<(Tick, Act)> {
    reports.iter().flat_map(|(t, r)| acts(r).into_iter().map(move |a| (*t, a))).collect()
}

/// The world's journal through the contract, as the host reads it (unrestricted).
fn world_events(s: &Session) -> Vec<Value> {
    list(&s.provider_events("world", 0, 100_000).unwrap(), "events").to_vec()
}

fn of_type(evs: &[Value], ty: &str) -> Vec<Value> {
    evs.iter().filter(|e| text(e, "type") == ty).cloned().collect()
}

/// The agency's own journal through the contract.
fn agency_journal(s: &Session) -> Vec<Value> {
    list(&s.provider_events("agency", 0, 100_000).unwrap(), "events").to_vec()
}

/// An actor's entries in the agency's journal: `(tick, type, payload)`.
fn entries(s: &Session, actor: &str) -> Vec<(i64, String, Value)> {
    agency_journal(s)
        .into_iter()
        .filter(|e| text(e, "actor_id") == actor)
        .map(|e| (e.get("tick").and_then(Value::as_int).unwrap_or(-1), text(&e, "type"), e.get("payload").cloned().unwrap_or(Value::Null)))
        .collect()
}

fn entries_of(s: &Session, actor: &str, ty: &str) -> Vec<(i64, Value)> {
    entries(s, actor).into_iter().filter(|(_, t, _)| t == ty).map(|(k, _, p)| (k, p)).collect()
}

fn believed(s: &Session, actor: &str, subject: &str, predicate: &str) -> Option<Value> {
    s.animus_kernel().unwrap().beliefs.get(actor).and_then(|b| b.beliefs.get(&(subject.to_string(), predicate.to_string()))).map(|b| b.value.clone())
}

/// A site's attribute as the world answers for it through the contract.
fn attr(s: &Session, entity: &str, key: &str) -> Value {
    let page = s.query("world", &Value::map([("kind", "entity".into()), ("id", entity.into())])).unwrap();
    list(&page, "items")[0].get("attrs").and_then(|a| a.get(key)).cloned().unwrap_or(Value::Null)
}

/// The narrative's state through the contract.
fn narrative(s: &Session) -> Value {
    list(&s.query("narrative", &Value::map([("kind", "state".into())])).unwrap(), "items")[0].clone()
}

fn instance_of(s: &Session, graph: &str) -> Value {
    narrative(s).get("instances").and_then(Value::as_map).unwrap().values().find(|i| text(i, "graph_id") == graph).cloned().unwrap()
}

fn assignments(s: &Session) -> Vec<Value> {
    s.animus_kernel().unwrap().assignments_value().as_list().unwrap().to_vec()
}

/// The decision records of `actor`'s stages: `(stage, provider)`.
fn provider_records(s: &Session, actor: &str) -> Vec<(String, String)> {
    s.animus_kernel().unwrap().decision_records().iter().filter(|r| r.agent_id == actor).map(|r| (format!("{:?}", r.stage), r.provider.clone())).collect()
}

// ======================================================================================================= SYS-01

/// SYS-01: "A permitted observation changes a subject's decision. An unauthorized observer does not receive that
/// observation."
///
/// The alert at `site:north` is a witnessed event in place A. `agent:w1` stands there; `agent:w2` stands in place B.
/// Against a run without the alert (the same inputs otherwise): w1 comes to believe the site alerted and its decision
/// changes, from no plan to a plan and an action on the site; w2 never holds the belief, its every journal entry is
/// the same as in the run without the alert, and the world's journal read under w2's observer does not hold the event,
/// where read under w1's it does.
#[test]
fn sys01_a_permitted_observation_changes_a_subjects_decision_and_an_unauthorized_observer_receives_none() {
    let (with, wr) = run(Alert::Raised, 7);
    let (without, nr) = run(Alert::None, 7);

    // The event is the world's, witnessed by who was there.
    let alert = of_type(&world_events(&with), "example:alert");
    assert_eq!(alert.len(), 1, "one alert committed");
    assert_eq!(text(&alert[0], "visibility"), "witnessed");
    assert_eq!(alert[0].get("payload").and_then(|p| p.get("witnesses")), Some(&json::parse(r#"["individual:w1"]"#).unwrap()), "only the watcher in place A witnessed it");
    assert_eq!(alert[0].get("tick").and_then(Value::as_int), Some(ALERT_AT as i64));

    // The permitted observation reaches w1 and changes its decision.
    assert_eq!(believed(&with, "agent:w1", "site:north", "alerted"), Some(Value::Bool(true)), "w1 observed the alert");
    assert_eq!(believed(&without, "agent:w1", "site:north", "alerted"), None);
    let responds = |reports: &BTreeMap<Tick, Value>, who: &str| all_acts(reports).into_iter().filter(|(_, a)| a.actor == who && a.action == "example:respond").collect::<Vec<_>>();
    let w1 = responds(&wr, "individual:w1");
    assert_eq!(w1.len(), 1, "w1 decided to respond, once: {w1:?}");
    assert_eq!(w1[0].0, ALERT_AT + 1, "at the first decision after the observation");
    assert!(responds(&nr, "individual:w1").is_empty(), "without the observation w1 does not act");
    // Its plan stage: no plan before the observation in both runs, a plan after it only in the run that has it.
    let plans = |s: &Session| entries(s, "agent:w1").into_iter().filter(|(_, t, _)| t == "plan.generated" || t == "plan.rejected").map(|(k, t, _)| (k, t)).collect::<Vec<_>>();
    let (pw, pn) = (plans(&with), plans(&without));
    assert!(pn.iter().all(|(_, t)| t == "plan.rejected"), "without it, w1 never has a plan: {pn:?}");
    assert!(pw.iter().filter(|(k, _)| *k < ALERT_AT as i64).all(|(_, t)| t == "plan.rejected"), "before it, w1 had no plan: {pw:?}");
    assert!(pw.iter().any(|(k, t)| *k >= ALERT_AT as i64 && t == "plan.generated"), "after it, w1 has one: {pw:?}");

    // The unauthorized observer: w2 never receives it, and nothing of w2's decisions changed.
    assert_eq!(believed(&with, "agent:w2", "site:north", "alerted"), None, "w2 was not there");
    assert!(responds(&wr, "individual:w2").is_empty());
    assert_eq!(entries(&with, "agent:w2"), entries(&without, "agent:w2"), "w2's every decision and observation is the same as in the run without the alert");
    // The world's journal, read under each subject's own observer.
    let world = with.edict_world().unwrap();
    let read_as = |id: &str| -> Vec<String> {
        let page = Provider::read_events(world, nexus::journal::WORLD, 0, None, &EventFilter::of_type("example:alert"), &Observer::scoped(id, &[]), 10_000).unwrap();
        page.events.iter().map(|e| e.event_id.clone()).collect()
    };
    assert_eq!(read_as("individual:w1"), vec![text(&alert[0], "event_id")], "w1's observer reads the alert");
    assert!(read_as("individual:w2").is_empty(), "w2's observer reads nothing of it");
    // The same events otherwise: the alert is the only thing w2 is kept from.
    let public = |id: &str| Provider::read_events(world, nexus::journal::WORLD, 0, None, &EventFilter::of_type("example:work"), &Observer::scoped(id, &[]), 10_000).unwrap().events.len();
    assert!(public("individual:w2") > 0 && public("individual:w2") == public("individual:w1"), "public work events reach both");
}

// ======================================================================================================= SYS-02

/// SYS-02: "A subject selects a grounded action. The authoritative provider validates it and reports a confirmed
/// outcome."
///
/// w1's `action:respond` is grounded on what it believes: its parameter `site` is bound from its belief
/// `site:north.alerted`, and the definition's `performs` makes it the world's `example:respond` with that site. The
/// world validates the precondition (the site's alert is set) and commits it, once, answering with the event; the
/// agency takes the confirmed outcome and w1's goal is met. Where the world's site is not alerted (the event alone),
/// the same grounded action is refused by the world with its code, commits nothing, and the agency is told so.
#[test]
fn sys02_a_grounded_action_is_validated_by_the_world_and_its_confirmed_outcome_reported() {
    let (s, reports) = run(Alert::Raised, 8);
    let (t, act) = all_acts(&reports).into_iter().find(|(_, a)| a.actor == "individual:w1" && a.action == "example:respond").expect("w1 responded");
    // Grounded: the parameter is the site the subject believes alerted, and the basis cites the belief.
    assert_eq!(act.params, json::parse(r#"{"site":"site:north"}"#).unwrap());
    let basis = s.explain(&act.id).unwrap();
    assert_eq!(text(&basis, "action"), "action:respond", "{basis:?}");
    assert!(json::encode(&basis).contains("site:north.alerted") || json::encode(&basis).contains("\"alerted\""), "the basis cites the belief it is grounded on: {basis:?}");
    // Validated and confirmed by the world: completed, the event it names is the committed event, once.
    assert_eq!((act.status.as_str(), act.code.as_str()), ("completed", ""), "{:?}", act.receipt);
    let refs: Vec<String> = list(&act.receipt, "event_refs").iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
    let evs = world_events(&s);
    let mine: Vec<&Value> = evs.iter().filter(|e| text(e, "correlation_id") == act.id).collect();
    assert_eq!(of_type(&mine.iter().map(|e| (*e).clone()).collect::<Vec<_>>(), "example:respond").len(), 1, "one response committed for the intent");
    assert!(refs.iter().all(|r| mine.iter().any(|e| &text(e, "event_id") == r)) && !refs.is_empty(), "the receipt names the committed events: {refs:?}");
    assert!(mine.iter().all(|e| e.get("tick").and_then(Value::as_int) == Some(t as i64)), "committed at the tick it was submitted for");
    assert_eq!(attr(&s, "site:north", "alert"), Value::Bool(false), "the action's effect is the world's state");
    // The confirmed outcome reached the agency: the telemetry records it as the world answered, w1 believes its goal
    // met, and it never acts again for it.
    let outcome = list(&s.telemetry(), "records").iter().find(|o| text(o, "intent") == act.id).cloned().expect("the outcome is in the telemetry");
    assert_eq!((outcome.get("ok"), text(&outcome, "code").as_str(), text(&outcome, "actor").as_str()), (Some(&Value::Bool(true)), "OK", "agent:w1"), "{outcome:?}");
    assert_eq!(believed(&s, "agent:w1", "agent", "responded"), Some(Value::Bool(true)));
    assert_eq!(all_acts(&reports).iter().filter(|(_, a)| a.actor == "individual:w1").count(), 1, "the goal met, nothing more is sent");

    // The world is the validator: the same grounded action on a site the world does not hold alerted is refused.
    let (refused_s, refused) = run(Alert::EventOnly, 8);
    let (_, r) = all_acts(&refused).into_iter().find(|(_, a)| a.actor == "individual:w1" && a.action == "example:respond").expect("w1 still decides to respond on what it saw");
    assert_eq!(r.params, act.params, "the same grounding");
    assert_eq!((r.status.as_str(), r.code.as_str()), ("failed", "PRECONDITION_FAILED"), "{:?}", r.receipt);
    assert!(world_events(&refused_s).iter().all(|e| text(e, "correlation_id") != r.id), "nothing committed for it");
    assert!(of_type(&world_events(&refused_s), "example:respond").is_empty());
    let told = list(&refused_s.telemetry(), "records").iter().find(|o| text(o, "intent") == r.id).cloned().expect("the refusal is reported");
    assert_eq!((told.get("ok"), text(&told, "code").as_str()), (Some(&Value::Bool(false)), "PRECONDITION_FAILED"));
    assert_eq!(believed(&refused_s, "agent:w1", "agent", "responded"), None, "the refused action's expected effect is not taken as fact");
}

// ======================================================================================================= SYS-03

/// SYS-03: "A collective delegates an objective. Independent recipients respond according to their configured
/// authority and decision policy."
///
/// The crew, speaking for its lead, directs a member to each site the lead believes pending, under the group's scope.
/// Only members are directed (the outsider, as free and as able, never is). `agent:m2`, held by a post of a higher
/// priority, declines every direction by its own priorities; `agent:m1` accepts and decides by the kernel's own
/// stages; `agent:m3` accepts and its goal and plan are ORACLE's, the provider its decision profile names. Each
/// accepted direction is carried out as the recipient's own action, committed by the world as that recipient's, and
/// the outcome goes back to the lead as a report.
#[test]
fn sys03_a_collective_delegates_and_each_recipient_answers_by_its_own_authority_and_policy() {
    let (s, reports) = run(Alert::None, 8);
    let given = assignments(&s);
    assert!(given.len() >= 4, "{given:?}");
    // Delegated under the group's authority, to members only.
    for a in &given {
        assert_eq!((text(a, "issuer").as_str(), text(a, "scope").as_str(), text(a, "activity").as_str()), ("collective:crew", "group:crew", "directed_to"), "{a:?}");
        assert!(["agent:m1", "agent:m2", "agent:m3"].contains(&text(a, "recipient").as_str()), "only a member is directed: {a:?}");
    }
    assert!(entries(&s, "agent:o1").iter().all(|(_, t, _)| !t.starts_with("assignment.")), "the outsider is never directed");
    assert!(!all_acts(&reports).iter().any(|(_, a)| a.actor == "individual:o1"), "and does nothing of the crew's");
    // From what the lead believes: each direction names a site the lead held pending, ranked by its load.
    let targets: BTreeSet<String> = given.iter().map(|a| text(a, "target")).collect();
    assert_eq!(targets, BTreeSet::from(["site:east".to_string(), "site:north".to_string(), "site:south".to_string()]));
    assert!(given.iter().all(|a| text(a, "cause").starts_with(&format!("{} scored ", text(a, "target")))), "{given:?}");

    // m2 declines by its own priorities, every time; it never acts for the crew.
    let to = |who: &str| given.iter().filter(|a| text(a, "recipient") == who).cloned().collect::<Vec<_>>();
    assert!(!to("agent:m2").is_empty() && to("agent:m2").iter().all(|a| text(a, "status") == "declined"), "{:?}", to("agent:m2"));
    let declined = entries_of(&s, "agent:m2", "assignment.declined");
    assert_eq!(declined.len(), to("agent:m2").len());
    assert!(declined.iter().all(|(_, p)| text(p, "reason") == "HIGHER_PRIORITY"), "{declined:?}");
    assert!(!all_acts(&reports).iter().any(|(_, a)| a.actor == "individual:m2"));
    // m1 and m3 accept, by their own answer (not compulsory).
    for who in ["agent:m1", "agent:m3"] {
        let accepted = entries_of(&s, who, "assignment.accepted");
        assert!(!accepted.is_empty() && accepted.iter().all(|(_, p)| text(p, "reason") == "ACCEPTED"), "{who}: {accepted:?}");
    }
    // Their decision policies differ: m1's stages are the kernel's, m3's ORACLE's, the provider its profile names.
    assert!(provider_records(&s, "agent:m1").is_empty() && provider_records(&s, "agent:m2").is_empty(), "no provider is asked for m1 or m2");
    let m3 = provider_records(&s, "agent:m3");
    assert!(m3.iter().any(|(st, _)| st == "Goal") && m3.iter().any(|(st, _)| st == "Plan") && m3.iter().all(|(_, p)| p == ORACLE), "m3's stages are ORACLE's: {m3:?}");
    let goal_by = |who: &str| entries_of(&s, who, "goal.selected").into_iter().map(|(_, p)| (text(&p, "reason"), text(&p, "provider"))).collect::<BTreeSet<_>>();
    assert_eq!(goal_by("agent:m1"), BTreeSet::from([("UTILITY".to_string(), String::new())]));
    assert_eq!(goal_by("agent:m3"), BTreeSet::from([("PROVIDER".to_string(), ORACLE.to_string())]));
    assert!(entries_of(&s, "agent:m3", "plan.generated").iter().all(|(_, p)| text(p, "provider") == ORACLE));
    assert!(entries_of(&s, "agent:m1", "plan.generated").iter().all(|(_, p)| text(p, "reason") == "GOAP"));
    // Each carried out the direction as its own action, committed by the world as its own.
    let work = of_type(&world_events(&s), "example:work");
    let by: BTreeSet<(String, String)> = work.iter().map(|e| (e.get("payload").map(|p| text(p, "actor_id")).unwrap_or_default(), e.get("payload").map(|p| text(p, "target")).unwrap_or_default())).collect();
    assert_eq!(by, BTreeSet::from([("individual:m3".to_string(), "site:north".to_string()), ("individual:m1".to_string(), "site:south".to_string())]), "{work:?}");
    // Decision authority over each recipient is the agency's, one controller per subject (AUTH-005).
    let own = s.ownership();
    for who in ["agent:m1", "agent:m2", "agent:m3"] {
        let owners: Vec<String> = own.as_list().unwrap().iter().filter(|g| text(g, "family") == "agent.decisions" && text(g, "partition") == who).map(|g| text(g, "owner")).collect();
        assert_eq!(owners.len(), 1, "{who}: {owners:?}");
    }
    // The outcomes go back to the lead as reports, not as a change to its beliefs about the world.
    assert_eq!(believed(&s, "agent:lead", "site:north", "directed_to_outcome"), Some(Value::from("fulfilled")));
    assert_eq!(believed(&s, "agent:lead", "site:south", "directed_to_outcome"), Some(Value::from("fulfilled")));
    assert_eq!(believed(&s, "agent:lead", "site:east", "directed_to_outcome"), Some(Value::from("failed")));
}

// ======================================================================================================= SYS-04

/// SYS-04: "An unexpected outcome changes a plan or activity without duplicate committed work."
///
/// The lead believes `site:east` pending; the world does not. `agent:m1`, directed there, acts on the direction and the
/// world refuses the work. The refusal fails the direction, cools the step down and changes m1's plan: it is directed
/// to `site:south` and works there. Over the run every site is worked once at most: no operation is committed twice,
/// nothing is committed for the refused one, and each site's state changes once.
#[test]
fn sys04_an_unexpected_outcome_changes_the_plan_without_duplicate_committed_work() {
    let (s, reports) = run(Alert::None, 10);
    let m1: Vec<(Tick, Act)> = all_acts(&reports).into_iter().filter(|(_, a)| a.actor == "individual:m1").collect();
    let (t_east, east) = m1.iter().find(|(_, a)| a.params.get("target") == Some(&Value::from("site:east"))).cloned().expect("m1 acted on the wrong direction");
    assert_eq!((east.status.as_str(), east.code.as_str()), ("failed", "PRECONDITION_FAILED"), "the unexpected outcome: {:?}", east.receipt);
    // The outcome changed the activity: the direction failed and the step was cooled down at once, by the refusal.
    let failed = entries_of(&s, "agent:m1", "assignment.failed");
    let cooled = entries_of(&s, "agent:m1", "action.cooldown");
    assert!(failed.iter().any(|(k, _)| *k == t_east as i64 - 1 || *k == t_east as i64), "the direction failed with the refusal: {failed:?}");
    assert!(cooled.iter().any(|(_, p)| text(p, "reason") == "FAILED"), "{cooled:?}");
    let east_assignment = assignments(&s).into_iter().find(|a| text(a, "target") == "site:east" && text(a, "recipient") == "agent:m1").unwrap();
    assert_eq!(text(&east_assignment, "status"), "failed");
    // And the plan: m1 is not sent back to the refused site, and works another.
    let after: Vec<&(Tick, Act)> = m1.iter().filter(|(t, _)| *t > t_east).collect();
    assert!(after.iter().all(|(_, a)| a.params.get("target") != Some(&Value::from("site:east"))), "the refused step is not sent again: {after:?}");
    let next = after.first().expect("m1 acts again");
    assert_eq!((next.1.params.get("target"), next.1.status.as_str()), (Some(&Value::from("site:south")), "completed"), "its next work is the other site: {next:?}");
    assert!(entries_of(&s, "agent:m1", "plan.generated").iter().any(|(k, _)| *k >= t_east as i64), "a new plan after the refusal");

    // No duplicate committed work.
    let evs = world_events(&s);
    assert!(evs.iter().all(|e| text(e, "correlation_id") != east.id), "nothing committed for the refused work");
    assert_eq!(attr(&s, "site:east", "pending"), Value::Bool(false), "the refused site is as it was");
    let work = of_type(&evs, "example:work");
    let targets: Vec<String> = work.iter().map(|e| e.get("payload").map(|p| text(p, "target")).unwrap_or_default()).collect();
    let unique: BTreeSet<&String> = targets.iter().collect();
    assert_eq!(unique.len(), targets.len(), "each site worked once at most: {targets:?}");
    assert_eq!(unique, BTreeSet::from([&"site:north".to_string(), &"site:south".to_string()]));
    let ops: Vec<String> = work.iter().map(|e| text(e, "correlation_id")).collect();
    assert_eq!(ops.iter().collect::<BTreeSet<_>>().len(), ops.len(), "no operation committed twice");
    let pending_changes = of_type(&evs, "entity.attribute_set").into_iter().filter(|e| e.get("payload").map(|p| text(p, "key")) == Some("pending".into())).count();
    assert_eq!(pending_changes, 2, "each worked site's state changed once");
    let completed: Vec<String> = all_acts(&reports).into_iter().filter(|(_, a)| a.action == "example:work" && a.status == "completed").map(|(_, a)| a.id).collect();
    assert_eq!(completed.iter().collect::<BTreeSet<_>>().len(), completed.len());
    assert_eq!(completed.len(), work.len(), "every committed work is one completed intent");
}

// ======================================================================================================= SYS-05

/// SYS-05: "A committed change affects an independent conditional development. The development uses public interfaces
/// to request any further state change."
///
/// `example:check` knows nothing of the subjects: it waits for a committed `example:respond`. When the world commits
/// w1's response, the narrative's epoch at that committed frontier selects its node, which asks the world for a
/// further change (`core:set_attr`, the site checked) as a request in its outbox. The composition routes it to the
/// world for the next permitted tick; the world commits it there under the request's operation; the narrative takes
/// the answer and resolves. Until the world commits it, the site is not checked: the development changed nothing
/// itself. Without the response the development never starts and the site is never checked.
#[test]
fn sys05_a_committed_change_drives_an_independent_development_which_requests_further_change_through_the_contract() {
    let (s, reports) = run(Alert::Raised, 8);
    let respond = of_type(&world_events(&s), "example:respond");
    assert_eq!(respond.len(), 1);
    let t = respond[0].get("tick").and_then(Value::as_int).unwrap() as Tick;
    // The committed change affects the development, at the committed frontier.
    let epoch = reports[&t].get("narrative_epoch").cloned().unwrap();
    assert_eq!(epoch.get("tick").and_then(Value::as_int), Some(t as i64), "evaluated at the tick the change committed");
    assert_eq!((epoch.get("occurrences_selected").and_then(Value::as_int), epoch.get("requests_created").and_then(Value::as_int)), (Some(1), Some(1)), "{epoch:?}");
    for (k, r) in reports.range(..t) {
        let e = r.get("narrative_epoch").unwrap();
        assert_eq!(e.get("occurrences_selected").and_then(Value::as_int), Some(0), "tick {k}: nothing selected before the change: {e:?}");
    }
    // The request goes out through the contract: routed by the composition for a later tick, the world unchanged now.
    let routed = list(&reports[&t], "routed_requests").to_vec();
    assert_eq!(routed.len(), 1, "{routed:?}");
    let op = text(&routed[0], "operation_id");
    assert_eq!(text(&routed[0], "outcome"), "queued", "{routed:?}");
    let req = text(&routed[0], "request_id");
    let at_request: Vec<Value> = world_events(&s).into_iter().filter(|e| e.get("tick").and_then(Value::as_int) == Some(t as i64)).collect();
    assert!(at_request.iter().all(|e| !(text(e, "type") == "entity.attribute_set" && e.get("payload").map(|p| text(p, "key")) == Some("checked".into()))), "the development changed nothing itself at its own epoch");
    // The world commits it under the request's operation at the next tick, and nothing else changes the site's check.
    let checks: Vec<Value> = of_type(&world_events(&s), "entity.attribute_set").into_iter().filter(|e| e.get("payload").map(|p| text(p, "key")) == Some("checked".into())).collect();
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(text(&checks[0], "correlation_id"), op, "the change is the routed request's");
    assert_eq!(checks[0].get("tick").and_then(Value::as_int), Some(t as i64 + 1), "at the next permitted world tick");
    assert_eq!(checks[0].get("payload").and_then(|p| p.get("value")), Some(&Value::Bool(true)));
    assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(true));
    let answered = list(&reports[&(t + 1)], "routed_requests").to_vec();
    assert_eq!(answered.iter().map(|r| (text(r, "request_id"), text(r, "status"))).collect::<Vec<_>>(), vec![(req.clone(), "completed".to_string())], "the answer goes back to the narrative");
    // The development took the world's answer and resolved; it is bound to no subject.
    let inst = instance_of(&s, CHECK);
    assert_eq!(text(&inst, "status"), "resolved", "{inst:?}");
    let occ = list(&inst, "occurrences")[0].clone();
    assert_eq!((text(&occ, "outcome").as_str(), text(&occ, "status").as_str()), ("checked", "resolved"));
    assert_eq!(list(&occ, "request_ids").iter().filter_map(Value::as_str).collect::<Vec<_>>(), vec![req.as_str()]);
    assert_eq!(inst.get("bindings"), Some(&Value::Map(Default::default())), "the development binds no subject");

    // Without the committed change, the development never starts.
    let (q, qr) = run(Alert::None, 8);
    assert!(qr.values().all(|r| r.get("narrative_epoch").and_then(|e| e.get("occurrences_selected")).and_then(Value::as_int) == Some(0)));
    assert_eq!(attr(&q, "site:north", "checked"), Value::Bool(false));
    assert_ne!(text(&instance_of(&q, CHECK), "status"), "resolved");
}

// ======================================================================================================= SYS-06

const COHORT: &str = "cohort:reserve";
const POOL: &str = "account:pool:reserve";
const CREDIT: &str = "example:credit";
const RESERVE: [&str; 3] = ["agent:r1", "agent:r2", "agent:r3"];

fn account_of(agent: &str) -> String {
    format!("account:individual:{}", agent.trim_start_matches("agent:"))
}

/// A balance as the world answers for it through the contract.
fn balance(s: &Session, account: &str) -> i64 {
    let page = s.query("world", &Value::map([("kind", "balance".into()), ("account", account.into()), ("resource", CREDIT.into())])).unwrap();
    list(&page, "items")[0].get("balance").and_then(Value::as_int).unwrap()
}

fn balances(s: &Session) -> BTreeMap<String, i64> {
    RESERVE.iter().map(|a| (a.to_string(), balance(s, &account_of(a)))).chain([(POOL.to_string(), balance(s, POOL))]).collect()
}

/// What a protected subject keeps: its needs, preferences and location as the agency holds them.
fn kept(s: &Session, agent: &str) -> (Value, Value, Option<String>) {
    let a = &s.animus_kernel().unwrap().agents[agent];
    let ints = |m: &BTreeMap<String, i64>| Value::Map(m.iter().map(|(k, v)| (k.clone(), Value::Int(*v))).collect());
    (ints(&a.needs), ints(&a.preferences), a.location.clone())
}

fn profile(s: &Session, agent: &str) -> String {
    format!("{:?}", s.animus_kernel().unwrap().agents[agent].fidelity)
}

fn contraction(policy: &str) -> Value {
    json::parse(&format!(r#"{{"cohort":"{COHORT}","members":["agent:r1","agent:r2","agent:r3"],"account":"{POOL}","resources":["{CREDIT}"],"protected":["agent:r1"],"policy":"{policy}"}}"#)).unwrap()
}

/// The representation entries a tick report carries for the cohort: `(kind, status, operation id)`.
fn transitions(r: &Value) -> Vec<(String, String, String)> {
    list(r, "representation").iter().map(|x| (text(x, "kind"), text(x, "status"), text(x, "operation_id"))).collect()
}

/// At a committed boundary the two representations agree with each other and with the authoritative total: the
/// world's own ledger check holds; the total is the declared one; while the reserve is aggregate the pool holds
/// exactly what the agency's ledger says the cohort holds, the members' own accounts nothing, and every member is in
/// the cohort and aggregate; while individual, the pool is empty and every member is individual; the protected subject
/// keeps its attributes, in the ledger while aggregate and on its own record always.
fn reconcile(s: &Session, total: i64, protected: &(Value, Value, Option<String>), at: &str) {
    s.edict_world().unwrap().check_invariants().unwrap_or_else(|e| panic!("{at}: {e}"));
    let b = balances(s);
    assert_eq!(b.values().sum::<i64>(), total, "{at}: the authoritative total: {b:?}");
    let k = s.animus_kernel().unwrap();
    match k.fidelity.cohorts.get(COHORT) {
        Some(c) => {
            assert_eq!(c.conserved_totals.get(CREDIT).copied().unwrap_or(0), b[POOL], "{at}: the pool holds the ledger's total");
            assert_eq!(c.member_ids, RESERVE.iter().map(|x| x.to_string()).collect::<Vec<_>>(), "{at}: each member once");
            for m in RESERVE {
                assert_eq!(b[m], 0, "{at}: {m} holds nothing of its own while aggregate");
                assert_eq!(profile(s, m), "Aggregate", "{at}: {m}");
            }
            let ledger = &c.protected_attributes["agent:r1"];
            assert_eq!((ledger.get("needs"), ledger.get("preferences")), (Some(&protected.0), Some(&protected.1)), "{at}: the ledger keeps the protected subject's attributes");
        }
        None => {
            assert_eq!(b[POOL], 0, "{at}: the pool is empty while the members are individual");
            for m in RESERVE {
                assert_eq!(profile(s, m), "Individual", "{at}: {m}");
            }
        }
    }
    assert_eq!(&kept(s, "agent:r1"), protected, "{at}: the protected subject's own record");
}

/// SYS-06: "Aggregate and individual representations conserve the required quantities and protected attributes."
///
/// The reserve's three subjects are contracted into one aggregate cohort and expanded again, twice, by the session's
/// change of representation (NEXUS 13: a safe point, the figures read from the world, the conversion, the world's one
/// atomic transfer, a new lease; ANIMUS 12.2, A10). The first cycle preserves each member's quantity exactly; the
/// second redistributes the unprotected members' quantities by a seeded rule while the protected subject's is kept.
/// At every committed boundary the world's ledger and the agency's agree with each other and the declared total. A
/// change of representation the world refuses at its commit is undone in the agency at that boundary; one the agency
/// refuses never reaches the world; and nothing is lost, made or left in two representations.
#[test]
fn sys06_aggregate_and_individual_representations_conserve_quantities_and_protected_attributes() {
    let mut s = open();
    step(&mut s, Alert::None);
    let start = balances(&s);
    assert_eq!(start, BTreeMap::from([("agent:r1".to_string(), 10), ("agent:r2".to_string(), 4), ("agent:r3".to_string(), 7), (POOL.to_string(), 0)]));
    let total: i64 = start.values().sum();
    let protected = kept(&s, "agent:r1");
    assert_eq!(protected.1, json::parse(r#"{"care":700}"#).unwrap(), "the protected subject has attributes of its own");
    reconcile(&s, total, &protected, "start");

    // Cycle 1, exact preservation. The agency converts at once; the world moves the quantities at its next commit.
    let c = s.contract_cohort(&contraction("exact_preservation")).unwrap();
    assert_eq!(text(&c, "status"), "pending", "{c:?}");
    assert_eq!(c.get("holdings"), Some(&json::parse(r#"{"agent:r1":{"example:credit":10},"agent:r2":{"example:credit":4},"agent:r3":{"example:credit":7}}"#).unwrap()), "the figures are the world's");
    assert_eq!(balances(&s), start, "nothing is committed before the world's tick");
    let e = s.contract_cohort(&contraction("exact_preservation")).unwrap_err();
    assert_eq!(e.code, ErrorCode::PreconditionFailed, "one change of a cohort at a time: {e}");
    let r = step(&mut s, Alert::None);
    assert_eq!(transitions(&r), vec![("contract".to_string(), "completed".to_string(), text(&c, "operation_id"))]);
    let moved = of_type(&world_events(&s), "resource.transferred").into_iter().filter(|e| text(e, "correlation_id") == text(&c, "operation_id")).count();
    assert_eq!(moved, 3, "one atomic transfer, one leg a member");
    reconcile(&s, total, &protected, "contracted");
    for _ in 0..2 {
        step(&mut s, Alert::None);
        reconcile(&s, total, &protected, "aggregate");
    }
    let x = s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":7}}"#)).unwrap()).unwrap();
    assert_eq!(text(&x, "status"), "pending");
    reconcile(&s, total, &protected, "expansion asked, not committed");
    let r = step(&mut s, Alert::None);
    assert_eq!(transitions(&r), vec![("expand".to_string(), "completed".to_string(), text(&x, "operation_id"))]);
    reconcile(&s, total, &protected, "expanded");
    assert_eq!(balances(&s), start, "exact preservation: each member holds again exactly what it held");

    // Cycle 2, seeded redistribution of what is not protected.
    s.contract_cohort(&contraction("statistical_redistribution")).unwrap();
    step(&mut s, Alert::None);
    reconcile(&s, total, &protected, "contracted again");
    s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":11}}"#)).unwrap()).unwrap();
    step(&mut s, Alert::None);
    reconcile(&s, total, &protected, "expanded again");
    let b = balances(&s);
    assert_eq!(b["agent:r1"], 10, "the protected subject's quantity is kept exactly");
    assert_eq!(b["agent:r2"] + b["agent:r3"], 11, "the others' total is conserved, however it is shared");

    // A change the world refuses at its commit: a transfer queued ahead of it leaves r2 short of what was read, so the
    // world refuses the whole transfer, and the agency's conversion is undone at that boundary.
    let before = balances(&s);
    cmd(&mut s, &format!(r#"{{"type":"core:transfer","params":{{"from":"{}","to":"{}","resource":"{CREDIT}","quantity":1}}}}"#, account_of("agent:r2"), account_of("agent:r1")));
    let c = s.contract_cohort(&contraction("exact_preservation")).unwrap();
    assert_eq!(profile(&s, "agent:r2"), "Aggregate", "converted, pending the world's commit");
    let r = step(&mut s, Alert::None);
    let entry = list(&r, "representation")[0].clone();
    assert_eq!((text(&entry, "kind"), text(&entry, "status")), ("contract".to_string(), "reverted".to_string()), "{entry:?}");
    assert_eq!(text(entry.get("receipt").unwrap(), "status"), "failed", "{entry:?}");
    assert!(world_events(&s).iter().all(|e| text(e, "correlation_id") != text(&c, "operation_id")), "the refused transfer moved nothing");
    reconcile(&s, total, &protected, "refused contraction");
    let after = balances(&s);
    assert_eq!((after["agent:r1"], after["agent:r2"], after["agent:r3"]), (before["agent:r1"] + 1, before["agent:r2"] - 1, before["agent:r3"]), "only the queued transfer moved anything");

    // A change the agency refuses never reaches the world: a member the host holds, an unknown member, a protected
    // subject that is not a member, an unknown policy.
    let unchanged = (balances(&s), s.state_hashes());
    s.claim("agent:r3", "host:view").unwrap();
    assert_eq!(s.contract_cohort(&contraction("exact_preservation")).unwrap_err().code, ErrorCode::PreconditionFailed);
    s.release("agent:r3").unwrap();
    let mut bad = contraction("exact_preservation");
    if let Value::Map(m) = &mut bad {
        m.insert("members".into(), json::parse(r#"["agent:r1","agent:nobody"]"#).unwrap());
    }
    assert_eq!(s.contract_cohort(&bad).unwrap_err().code, ErrorCode::UnknownReference);
    let mut bad = contraction("exact_preservation");
    if let Value::Map(m) = &mut bad {
        m.insert("protected".into(), json::parse(r#"["agent:m1"]"#).unwrap());
    }
    assert_eq!(s.contract_cohort(&bad).unwrap_err().code, ErrorCode::PreconditionFailed);
    assert_eq!(s.contract_cohort(&contraction("rounded")).unwrap_err().code, ErrorCode::InvalidSchema);
    assert_eq!(s.expand_cohort(&json::parse(r#"{"cohort":"cohort:none","seed":1}"#).unwrap()).unwrap_err().code, ErrorCode::UnknownReference);
    let r = step(&mut s, Alert::None);
    assert!(transitions(&r).is_empty());
    assert_eq!(balances(&s), unchanged.0, "nothing reached the world");
    reconcile(&s, total, &protected, "refused by the agency");
}

// ======================================================================================================= SYS-07

/// Reports compared across runs: the report as data, with the receipts' authority revisions kept (they are the world's).
fn same(a: &BTreeMap<Tick, Value>, b: &BTreeMap<Tick, Value>) -> bool {
    a == b
}

/// The reference run with intervals: the agency every second tick, the narrative every fifth, the narrative woken by
/// a committed response. `frames`: the logical ticks each host frame advances (`advance_to`), cycled.
fn run_with_intervals(frames: &[Tick], until: Tick) -> (Session, BTreeMap<Tick, Value>, Vec<(Tick, String)>) {
    let mut s = open();
    s.set_schedule("agency", 2, 0).unwrap();
    s.set_schedule("narrative", 5, 0).unwrap();
    s.set_wake_policy("narrative", &["example:respond".to_string()]).unwrap();
    let mut reports = BTreeMap::new();
    let mut hashes = Vec::new();
    let mut f = 0;
    while s.tick() < until {
        let target = (s.tick() + frames[f % frames.len()]).min(until);
        f += 1;
        // The host's inputs due inside this frame are given at their logical ticks.
        for t in s.tick() + 1..=target {
            if t == ALERT_AT {
                s.submit_at(t, &json::parse(r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"alert","value":true}}"#).unwrap()).unwrap();
                s.submit_at(t, &json::parse(r#"{"type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:a","site":"site:north"}}}"#).unwrap()).unwrap();
            }
        }
        let frame = s.advance_to(target, 1000).unwrap();
        for r in frame.as_list().unwrap() {
            let t = r.get("tick").and_then(Value::as_int).unwrap() as Tick;
            reports.insert(t, r.clone());
        }
        hashes.push((s.tick(), json::encode(&s.state_hashes())));
    }
    (s, reports, hashes)
}

/// SYS-07: "Different evaluation intervals preserve causal order and the authorized frontier."
///
/// The agency takes part every second tick, the narrative every fifth and when a committed response wakes it. Each
/// part takes part only when it is due or woken; every committed world event reaches the agency once, in order, and
/// never before it was committed; the response comes after the observation it answers and the check after the
/// response; the narrative evaluates only the committed frontier of its tick. The same inputs at the same logical ticks
/// give the same authoritative results whether the host steps one tick a frame or several, and a tick asked for by
/// anyone but the clock owner, or one in the past, is refused with nothing changed.
#[test]
fn sys07_different_evaluation_intervals_preserve_causal_order_and_the_authorized_frontier() {
    let until: Tick = 13;
    let (s, reports, _) = run_with_intervals(&[1], until);
    let ran = |r: &Value, part: &str| r.get("ran").and_then(|x| x.get(part)).and_then(|p| p.get("ran")).and_then(Value::as_bool).unwrap_or(false);
    let woken = |r: &Value, part: &str| list(r.get("ran").and_then(|x| x.get(part)).unwrap_or(&Value::Null), "woken_by").to_vec();
    let mut shown: Vec<i64> = Vec::new();
    let mut respond_tick = None;
    for (t, r) in &reports {
        // Each part takes part on its interval, or when the policy woke it.
        assert_eq!(ran(r, "agency"), t % 2 == 0, "tick {t}: the agency on its interval");
        assert_eq!(ran(r, "narrative"), t % 5 == 0 || !woken(r, "narrative").is_empty(), "tick {t}: the narrative on its interval or woken: {:?}", r.get("ran"));
        if !woken(r, "narrative").is_empty() {
            assert!(woken(r, "narrative").iter().all(|w| w.as_str().map_or(false, |w| w.starts_with("example:respond "))), "{:?}", woken(r, "narrative"));
            assert!(respond_tick.map_or(false, |rt| rt + 1 == *t), "woken the tick after the response committed");
        }
        // The agency is shown committed events only (B4 follows the world's commit), each once, in order, never one of a
        // later tick than its own.
        let here: Vec<i64> = list(r.get("ran").and_then(|x| x.get("agency")).unwrap_or(&Value::Null), "shown").iter().filter_map(Value::as_int).collect();
        if !ran(r, "agency") {
            assert!(here.is_empty(), "tick {t}: shown nothing while it waits");
        }
        shown.extend(here);
        let frontier = r.get("world_frontier").and_then(|f| f.get("tick")).and_then(Value::as_int).unwrap();
        assert_eq!(frontier, *t as i64, "tick {t}: the world stands at the authorized tick");
        if let Some(e) = r.get("narrative_epoch").filter(|e| **e != Value::Null) {
            assert_eq!(e.get("tick").and_then(Value::as_int), Some(*t as i64), "tick {t}: the narrative evaluates its tick's committed frontier");
        }
        if list(r, "world_events").iter().any(|e| text(e, "type") == "example:respond") {
            respond_tick = Some(*t);
        }
    }
    let all: Vec<Value> = world_events(&s);
    let by_seq: BTreeMap<i64, Value> = all.iter().map(|e| (e.get("sequence").and_then(Value::as_int).unwrap(), e.clone())).collect();
    let mut sorted = shown.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(shown, sorted, "each event shown once, in commit order");
    let last_agency_tick = reports.iter().filter(|(_, r)| ran(r, "agency")).map(|(t, _)| *t).max().unwrap();
    let due: Vec<i64> = by_seq.iter().filter(|(_, e)| e.get("tick").and_then(Value::as_int).unwrap() <= last_agency_tick as i64).map(|(q, _)| *q).collect();
    assert!(due.iter().all(|q| shown.contains(q)), "no committed event before the agency's last run is missed");
    for (t, r) in &reports {
        for q in list(r.get("ran").and_then(|x| x.get("agency")).unwrap_or(&Value::Null), "shown").iter().filter_map(Value::as_int) {
            assert!(by_seq[&q].get("tick").and_then(Value::as_int).unwrap() <= *t as i64, "tick {t}: event {q} was committed by then (B4 delivers the tick's own commit)");
        }
    }
    // Causal order across the parts: the observation, the response to it, the development's request, its commit.
    let tick_of = |ty: &str, key: Option<&str>| all.iter().find(|e| text(e, "type") == ty && key.map_or(true, |k| e.get("payload").map(|p| text(p, "key")) == Some(k.to_string()))).and_then(|e| e.get("tick").and_then(Value::as_int)).unwrap();
    let (alerted, responded, checked) = (tick_of("example:alert", None), tick_of("example:respond", None), tick_of("entity.attribute_set", Some("checked")));
    assert!(alerted < responded && responded < checked, "{alerted} < {responded} < {checked}");
    assert_eq!(responded % 2, 0, "the response is decided at an agency tick");
    let requested = reports.iter().find(|(_, r)| !list(r, "routed_requests").is_empty()).map(|(t, _)| *t as i64).unwrap();
    assert_eq!(requested, responded + 1, "the woken narrative requests at the tick after the response, not at its interval");
    assert_eq!(checked, requested + 1);

    // The same inputs at the same logical ticks, other frames: the same authoritative results.
    for frames in [&[3][..], &[5][..], &[1, 4, 2][..], &[12][..]] {
        let (o, other, _) = run_with_intervals(frames, until);
        assert!(same(&reports, &other), "frames {frames:?}: every tick's report is the same");
        assert_eq!(o.state_hashes(), s.state_hashes(), "frames {frames:?}");
        assert_eq!(world_events(&o), all, "frames {frames:?}: the world's journal");
        assert_eq!(agency_journal(&o), agency_journal(&s), "frames {frames:?}: the agency's journal");
    }

    // The authorized frontier: only the clock owner advances it, never backwards; a refusal changes nothing.
    let mut s = s;
    let before = (s.tick(), s.state_hashes());
    let e = s.step_tick_as("host:somebody", until + 1, 1000).unwrap_err();
    assert_eq!(e.code, ErrorCode::NotAuthorised, "{e}");
    let e = s.step_tick(until - 1, 1000).unwrap_err();
    assert_eq!(e.code, ErrorCode::PreconditionFailed, "{e}");
    assert_eq!((s.tick(), s.state_hashes()), before);
}

// ======================================================================================================= SYS-10

/// SYS-10: "The exported content loads in the target runtimes without SCRIBE or application-specific engine
/// modifications."
///
/// The exported files alone, copied to a folder of their own: NEXUS validates the manifest and the hash of every file
/// it lists; EDICT, ANIMUS and OMEN each load their own package with their own loader; the host session opens the
/// folder and runs. No SCRIBE crate is in this library's dependency graph (its lock file and `cargo tree`), and no
/// engine's source names anything of this content: the engines are the stock ones.
#[test]
fn sys10_the_exported_content_loads_in_the_target_runtimes_without_scribe_or_engine_changes() {
    let dir = std::env::temp_dir().join(format!("host-sys10-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for e in std::fs::read_dir(EXPORT).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_str().unwrap().to_string();
        std::fs::copy(&p, dir.join(&name)).unwrap();
        files.push(name);
    }
    files.sort();
    assert!(!files.iter().any(|f| f == "project.json"), "the export holds no SCRIBE project: {files:?}");
    let read = |name: &str| json::parse(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap();

    // NEXUS: the manifest, each definition's hash, the vocabulary.
    let manifest = read("blackaxiom.manifest.json");
    let defs = manifest.get("definitions").and_then(Value::as_map).unwrap().clone();
    assert_eq!(defs.keys().cloned().collect::<BTreeSet<_>>(), BTreeSet::from([format!("{WORLD_ID}.actorbindings.json"), format!("{WORLD_ID}.animuspack.json"), format!("{WORLD_ID}.cngpack.json"), format!("{WORLD_ID}.edictpack.json"), format!("{WORLD_ID}.symbols.json")]));
    let parsed = nexus::content::ContentManifest::from_value(&manifest).unwrap();
    let pack_id = parsed.pack_id.clone();
    assert_eq!(pack_id, "example:reference");
    let mut registry = nexus::content::ContentRegistry::new();
    registry.add(parsed).unwrap();
    assert_eq!(registry.resolve().unwrap().len(), 1, "no dependency left unresolved");
    let mut contents: BTreeMap<String, Value> = BTreeMap::new();
    for name in defs.keys() {
        contents.insert(name.clone(), read(name));
    }
    registry.validate_definitions(&pack_id, &contents).unwrap();
    let mut tampered = contents.clone();
    tampered.insert(format!("{WORLD_ID}.edictpack.json"), Value::map([("changed", true.into())]));
    assert_eq!(registry.validate_definitions(&pack_id, &tampered).unwrap_err().code, ErrorCode::InvalidSchema, "the manifest pins each file");
    let symbols = read(&format!("{WORLD_ID}.symbols.json"));
    assert_eq!(text(&symbols, "format"), "blackaxiom.symbols");
    let mut vocabulary = nexus::vocabulary::Vocabulary::new();
    vocabulary.add_file(&symbols).unwrap();
    use nexus::vocabulary::SymbolKind;
    for (kind, name) in [(SymbolKind::Event, "example:work"), (SymbolKind::Event, "example:alert"), (SymbolKind::Action, "action:respond"), (SymbolKind::Resource, "example:credit"), (SymbolKind::Predicate, "directed_to"), (SymbolKind::EntityType, "example:site")] {
        assert!(vocabulary.contains(kind, name), "the vocabulary names {kind:?} {name}");
    }

    // EDICT, alone, from its package.
    let world = edict::WorldPackage::from_value(&read(&format!("{WORLD_ID}.edictpack.json"))).unwrap().instantiate(false).unwrap();
    world.check_invariants().unwrap();
    // ANIMUS, alone, from its package.
    let agents = animus::AgentPackage::from_value(&read(&format!("{WORLD_ID}.animuspack.json"))).unwrap();
    let issues = agents.validate();
    assert!(issues.iter().all(|i| !i.error), "{issues:?}");
    assert_eq!(agents.decision_profiles.len(), 1);
    let kernel = agents.instantiate().unwrap();
    assert_eq!(kernel.agents.len(), 10);
    // OMEN, alone, from its package.
    let pack = omen::load::content_pack(&read(&format!("{WORLD_ID}.cngpack.json"))).unwrap();
    assert!(pack.graphs.contains_key(CHECK));

    // The host session over the copied folder: the same run as over the export.
    let mut s = open_at(dir.to_str().unwrap());
    let mut reference = open();
    for _ in 0..5 {
        let a = step(&mut s, Alert::Raised);
        let b = step(&mut reference, Alert::Raised);
        assert_eq!(a, b);
    }
    assert_eq!(s.state_hashes(), reference.state_hashes());
    assert_eq!(s.export_hash(), reference.export_hash());

    // No SCRIBE in the dependency graph: the lock file, and cargo's own tree.
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).unwrap();
    let packages: Vec<&str> = lock.lines().filter_map(|l| l.strip_prefix("name = \"")).map(|l| l.trim_end_matches('"')).collect();
    assert!(packages.contains(&"blackaxiom-edict") && packages.contains(&"blackaxiom-oracle"), "{packages:?}");
    assert!(!packages.iter().any(|p| p.contains("scribe")), "{packages:?}");
    let tree = std::process::Command::new(env!("CARGO")).args(["tree", "--offline", "--all-features", "-e", "normal,build,dev", "--prefix", "none", "--manifest-path", concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")]).output().unwrap();
    assert!(tree.status.success(), "{}", String::from_utf8_lossy(&tree.stderr));
    let tree = String::from_utf8_lossy(&tree.stdout).to_string();
    assert!(tree.contains("blackaxiom-animus") && tree.contains("blackaxiom-omen"), "{tree}");
    assert!(!tree.to_lowercase().contains("scribe"), "{tree}");

    // The engines are not modified for this content: no engine's source names anything the fixture defines.
    let names = ["example:reference", "collective:crew", "example:mark_checked", "decision:m3_by_oracle", "example:respond", "directed_to", "site:north"];
    for engine in ["blackaxiom-nexus", "blackaxiom-edict", "blackaxiom-animus", "blackaxiom-omen", "blackaxiom-oracle"] {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(engine).join("src");
        let mut stack = vec![root.clone()];
        let mut read_any = false;
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().map_or(false, |x| x == "rs") {
                    read_any = true;
                    let src = std::fs::read_to_string(&p).unwrap();
                    for n in names {
                        assert!(!src.contains(n), "{} names {n}", p.display());
                    }
                }
            }
        }
        assert!(read_any, "{} read", root.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
