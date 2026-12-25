//! BA-CAR-001 section 13, final system acceptance: SYS-01 to SYS-10 on one application-neutral reference fixture.
//!
//! The fixture is authored in SCRIBE (`tests/fixtures/reference/project.json`) and exported by SCRIBE's own command
//! (`scribe export tests/fixtures/reference`, which writes `tests/fixtures/reference/dist/`; last run with scribe
//! 57e1ff1, whose export the folder is byte for byte, the import lock named `cng.lock`). This file loads the
//! exported files only, through the host library's `Session` over NEXUS's `Composition`: EDICT fills the world slot,
//! ANIMUS the agency, OMEN the narrative, and ORACLE answers the stages a decision profile names, through the host
//! library's adapter behind ANIMUS's decision-provider trait. Nothing of SCRIBE is linked or run here (SYS-10).
//!
//! What the content holds, in neutral terms:
//!
//! - **Changing authoritative state** (EDICT): three sites with a `pending` flag, a `load` and an `alert`; a conserved
//!   resource (`example:credit`) in the accounts of three reserve subjects and a pool's account; two world actions,
//!   `example:work` (only while a site is pending) and `example:respond` (only while a site's alert is set), each with
//!   its precondition and effect; a public `example:reopen` the host emits when a site needs work again.
//! - **Individual subjects** (ANIMUS): two watchers in two places, who respond to each alert they saw (an alert tells
//!   its witness it has not responded yet); a lead; three crew members, who work again when a site is reopened; an
//!   outsider; three reserve subjects.
//! - **A collective subject**: the crew, speaking for its lead, directs a member to each site the lead believes pending
//!   (the lead believes `site:east` pending, which the world says it is not). A member answers for itself: `agent:m2`
//!   holds a post of a higher priority and declines; `agent:m1` decides by the kernel's own stages; `agent:m3`'s goal
//!   and plan stages are ORACLE's (decision profile `decision:m3_by_oracle`).
//! - **Conditional developments** (OMEN): `example:check` waits for a committed `example:respond` and then asks the
//!   world, through the composition, to mark the site checked (a built-in command). `example:rework` waits for the same
//!   and asks the world for one of its own actions, `example:work` at `site:north`, which the world validates by its
//!   precondition. `example:rework_assigned` waits for the same and asks the world for `example:work` at `site:north`
//!   naming the agency actor `individual:w1`, with `authority_scopes` (`example:rework_assigned_executes`) in
//!   `project.json` assigning `example:rework_assigned` execution authority over `example:work` for `individual:w1`.
//!   The session instantiates `example:check`; the SYS-05 tests instantiate `example:rework` or
//!   `example:rework_assigned` beside it.
//! - **Different evaluation intervals and checkpoint restoration** are the session's: `set_schedule`, `advance_to`,
//!   `save`/`load`, the recording and its replay.
//!
//! Each test names the SYS row it demonstrates and quotes it. The run is the same in every test: the host's inputs are
//! `inputs` below, given at the same logical ticks.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen", feature = "oracle"))]

use blackaxiom_host::{HostWorld, Session};
use nexus::{json, ErrorCode, EventFilter, NexusError, Observer, Provider, Tick, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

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
    s.animus_kernel().unwrap().beliefs.get(actor).and_then(|b| b.belief(subject, predicate)).map(|b| b.value)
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

/// The world event sequences the session handed the agency kernel's observation intake at a tick's B4
/// (`ran.agency.shown`: the page the composition read under the agency's observer, passed to
/// `AnimusKernel::observe_events` as it is).
fn shown_to_agency(r: &Value) -> Vec<i64> {
    r.get("ran").and_then(|x| x.get("agency")).and_then(|x| x.get("shown")).and_then(Value::as_list).unwrap().iter().filter_map(Value::as_int).collect()
}

/// SYS-01, through the run-time path the agency is fed by: "An unauthorized observer does not receive that
/// observation." The agency reads the world under its own scoped observer (NEXUS 8: "The coordinator shall not pass an
/// unrestricted provider projection to a decision module"; I-06), not the host's unrestricted one. Beside the witnessed
/// alert at `site:north`, the host commits at the same tick an alert at `site:south` under a policy of its own that no
/// actor holds (`host:private`). The host reads both in its tick report; the kernel's observation intake is handed the
/// witnessed one (w1 was there) and never the private one, no actor comes to believe anything of `site:south`, and
/// every actor's journal is the same as in the run without the private alert.
#[test]
fn sys01_an_event_no_agency_actor_may_read_never_reaches_the_agency_kernel() {
    let private = r#"{"type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:a","site":"site:south"},"visibility":"host:private"}}"#;
    let run_with = |with_private: bool| {
        let mut s = open();
        let mut reports = BTreeMap::new();
        while s.tick() < 7 {
            let t = s.tick() + 1;
            if with_private && t == ALERT_AT {
                cmd(&mut s, private);
            }
            inputs(&mut s, t, Alert::Raised);
            reports.insert(t, s.step_tick(t, 1000).unwrap());
        }
        (s, reports)
    };
    let (s, reports) = run_with(true);
    let (control, control_reports) = run_with(false);

    let alerts = of_type(&world_events(&s), "example:alert");
    assert_eq!(alerts.len(), 2, "both alerts committed: {alerts:?}");
    let seq = |site: &str| {
        let e = alerts.iter().find(|e| e.get("payload").and_then(|p| p.get("site")).and_then(Value::as_str) == Some(site)).unwrap();
        (e.get("sequence").and_then(Value::as_int).unwrap(), text(e, "visibility"))
    };
    let (witnessed, wv) = seq("site:north");
    let (hidden, hv) = seq("site:south");
    assert_eq!(wv, "witnessed");
    assert_eq!(hv, "host:private", "the private alert is under the host's own policy");

    // The host is shown both at the tick that commits them.
    let host_seen: Vec<i64> = list(&reports[&ALERT_AT], "world_events").iter().filter_map(|e| e.get("sequence").and_then(Value::as_int)).collect();
    assert!(host_seen.contains(&witnessed) && host_seen.contains(&hidden), "the host's report holds both: {host_seen:?}");

    // The kernel's observation intake: the witnessed alert, never the private one, at any tick.
    let intake: Vec<i64> = reports.values().flat_map(shown_to_agency).collect();
    assert!(intake.contains(&witnessed), "w1 witnessed the north alert, so the agency is handed it: {intake:?}");
    assert!(!intake.contains(&hidden), "no actor may read the private alert, so the agency is never handed it: {intake:?}");
    // At every tick the agency was handed as many events as in the run without the private alert: it is the only one
    // kept from it, and the host was shown one more event than the agency at that tick.
    for (t, r) in &reports {
        assert_eq!(shown_to_agency(r).len(), shown_to_agency(&control_reports[t]).len(), "tick {t}: the agency's intake is the control run's");
    }
    assert_eq!(list(&reports[&ALERT_AT], "world_events").len(), list(&control_reports[&ALERT_AT], "world_events").len() + 1);

    // Nothing of it reached any actor: no belief of the south site's alert, and every actor's decisions and
    // observations (by tick and kind) are the control run's.
    let k = s.animus_kernel().unwrap();
    assert_eq!(k.agents.keys().collect::<Vec<_>>(), control.animus_kernel().unwrap().agents.keys().collect::<Vec<_>>());
    for actor in k.agents.keys() {
        assert_eq!(believed(&s, actor, "site:south", "alerted"), None, "{actor} learned nothing of the private alert");
        let kinds = |x: &Session| entries(x, actor).into_iter().map(|(t, ty, _)| (t, ty)).collect::<Vec<_>>();
        assert_eq!(kinds(&s), kinds(&control), "{actor}'s journal is the control run's");
    }
    assert_eq!(believed(&s, "agent:w1", "site:north", "alerted"), Some(Value::Bool(true)), "the permitted observation still reached w1");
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
    assert_eq!(believed(&refused_s, "agent:w1", "agent", "responded"), Some(Value::Bool(false)), "the refused action's expected effect is not taken as fact: w1 still believes, as the alert told it, that it has not responded");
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

/// The second development: it waits for a committed `example:respond` and then asks the world for one of the world's
/// own authored actions, `example:work` at `site:north`.
const REWORK: &str = "example:rework";

/// A run to `until` with both developments, the alert raised; with `pending_again`, the host makes `site:north` pending
/// once more as it raises the alert (the world's attribute only: no event, so no subject learns of it).
fn run_rework(pending_again: bool, until: Tick) -> (Session, BTreeMap<Tick, Value>) {
    let mut s = Session::open(EXPORT, WORLD_ID, 1, None, &[CHECK.to_string(), REWORK.to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    let mut reports = BTreeMap::new();
    while s.tick() < until {
        let t = s.tick() + 1;
        if pending_again && t == ALERT_AT {
            cmd(&mut s, r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"pending","value":true}}"#);
        }
        let r = step(&mut s, Alert::Raised);
        reports.insert(t, r);
    }
    (s, reports)
}

/// The world's events that carry `operation`'s correlation.
fn committed_under(s: &Session, operation: &str) -> Vec<Value> {
    world_events(s).into_iter().filter(|e| text(e, "correlation_id") == operation).collect()
}

/// SYS-05, for the world's own permitted changes: "The development uses public interfaces to request any further state
/// change" (NEXUS 12.3: "Map graph requests to world operations through registered action schemas"; NEXUS 14:
/// "Opportunity requests shall use world action schemas"; EDICT 14.2).
///
/// `example:rework` knows nothing of the subjects either. When the world commits w1's response, the narrative's epoch
/// selects its node, which asks the world, as a request in its outbox, for `example:work` at `site:north`: an action the
/// world's content defines, with its precondition (the site is pending) and its effect (the site is no longer pending).
/// The composition routes it to the world as it routes a built-in command; the world, not the development, decides it.
///
/// - **Precondition holds.** The host has made `site:north` pending again. The world commits the work at the next
///   permitted tick under the request's operation, with its effect; the `completed` answer goes back to the narrative
///   and the development resolves `worked`.
/// - **Precondition fails.** The crew worked `site:north` at tick 2 and nothing made it pending since. At the tick the
///   request was queued for, the world refuses it by the action's precondition: its receipt is `failed` with
///   `PRECONDITION_FAILED`, and nothing is committed under its operation; the site is unchanged; the answer, with the
///   world's code, goes back to the narrative, whose node ends `refused`, and the development does not resolve.
///
/// In both runs `example:check` asks for its own change in the same epoch and resolves: two independent developments.
#[test]
fn sys05_a_development_requests_the_world_s_own_authored_action_which_the_world_validates_commits_or_refuses() {
    for pending_again in [true, false] {
        let (s, reports) = run_rework(pending_again, 8);
        let run = if pending_again { "pending again" } else { "not pending" };
        let respond = of_type(&world_events(&s), "example:respond");
        assert_eq!(respond.len(), 1, "{run}");
        let t = respond[0].get("tick").and_then(Value::as_int).unwrap() as Tick;
        // The committed response affects both developments at the committed frontier, and nothing before it.
        let epoch = reports[&t].get("narrative_epoch").cloned().unwrap();
        assert_eq!(epoch.get("tick").and_then(Value::as_int), Some(t as i64), "{run}");
        assert_eq!((epoch.get("occurrences_selected").and_then(Value::as_int), epoch.get("requests_created").and_then(Value::as_int)), (Some(2), Some(2)), "{run}: {epoch:?}");
        for (k, r) in reports.range(..t) {
            assert_eq!(r.get("narrative_epoch").and_then(|e| e.get("occurrences_selected")).and_then(Value::as_int), Some(0), "{run}: tick {k}");
        }
        // The development's request for the world's own action, as the narrative holds it.
        let inst = instance_of(&s, REWORK);
        let occ = list(&inst, "occurrences")[0].clone();
        let reqs: Vec<String> = list(&occ, "request_ids").iter().filter_map(Value::as_str).map(str::to_string).collect();
        assert_eq!(reqs.len(), 1, "{run}: {occ:?}");
        let req = reqs[0].clone();
        let asked = narrative(&s).get("outbox").and_then(|o| o.get(&req)).cloned().unwrap();
        assert_eq!((text(&asked, "action_type"), asked.get("parameters").cloned()), ("example:work".to_string(), Some(json::parse(r#"{"target":"site:north"}"#).unwrap())), "{run}: {asked:?}");
        // Routed through the contract like any request: queued for the next permitted tick, not refused for want of a
        // schema; nothing of it committed at its own epoch.
        let routed: Vec<Value> = list(&reports[&t], "routed_requests").iter().filter(|r| text(r, "request_id") == req).cloned().collect();
        assert_eq!(routed.len(), 1, "{run}: {:?}", list(&reports[&t], "routed_requests"));
        assert_eq!(text(&routed[0], "outcome"), "queued", "{run}: {routed:?}");
        let op = text(&routed[0], "operation_id");
        assert!(!op.is_empty());
        assert!(committed_under(&s, &op).iter().all(|e| e.get("tick").and_then(Value::as_int) != Some(t as i64)), "{run}: the development changed nothing itself at its own epoch");
        // The answer goes back to the narrative at the next tick.
        let answered: Vec<(String, String)> = list(&reports[&(t + 1)], "routed_requests").iter().filter(|r| text(r, "request_id") == req).map(|r| (text(r, "operation_id"), text(r, "status"))).collect();
        let receipt = s.edict_world().unwrap().status(&op).unwrap();
        // The world's work at site:north: the crew's at tick 2, and the development's if the world committed it.
        let worked_north: Vec<Value> = of_type(&world_events(&s), "example:work").into_iter().filter(|e| e.get("payload").map(|p| text(p, "target")) == Some("site:north".into())).collect();
        assert_eq!(worked_north[0].get("tick").and_then(Value::as_int), Some(2), "{run}: the crew's work");
        assert_eq!(worked_north[0].get("payload").map(|p| text(p, "actor_id")), Some("individual:m3".into()), "{run}");
        if pending_again {
            // The world validated the precondition and committed its action, with its effect, under the request's
            // operation, at the next permitted tick.
            assert_eq!((receipt.status, receipt.code), (nexus::Status::Completed, None), "{run}: {receipt:?}");
            let under = committed_under(&s, &op);
            let kinds: Vec<(i64, String)> = under.iter().map(|e| (e.get("tick").and_then(Value::as_int).unwrap(), text(e, "type"))).collect();
            assert_eq!(kinds, vec![(t as i64 + 1, "example:work".to_string()), (t as i64 + 1, "entity.attribute_set".to_string())], "{run}: {under:?}");
            assert_eq!(under[0].get("payload").map(|p| text(p, "target")), Some("site:north".into()));
            let effect = under[1].get("payload").unwrap();
            assert_eq!((text(effect, "entity"), text(effect, "key"), effect.get("previous").cloned(), effect.get("value").cloned()), ("site:north".into(), "pending".into(), Some(Value::Bool(true)), Some(Value::Bool(false))), "{run}: the action's effect");
            assert_eq!(receipt.event_refs, under.iter().map(|e| text(e, "event_id")).collect::<Vec<_>>(), "{run}: the receipt names what was committed");
            assert_eq!(worked_north.len(), 2, "{run}: {worked_north:?}");
            assert_eq!(text(&worked_north[1], "correlation_id"), op);
            assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false), "{run}");
            assert_eq!(answered, vec![(op.clone(), "completed".to_string())], "{run}");
            let told = narrative(&s).get("outbox").and_then(|o| o.get(&req)).cloned().unwrap();
            assert_eq!((text(&told, "status"), told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("completed".to_string(), Some(Value::Null)), "{run}: {told:?}");
            assert_eq!(text(&inst, "status"), "resolved", "{run}: {inst:?}");
            assert_eq!((text(&occ, "outcome").as_str(), text(&occ, "status").as_str()), ("worked", "resolved"), "{run}: {occ:?}");
        } else {
            // The world refused it at its commit tick by the precondition, with its code, and committed nothing.
            assert_eq!((receipt.status, receipt.code), (nexus::Status::Failed, Some(ErrorCode::PreconditionFailed)), "{run}: {receipt:?}");
            assert!(receipt.event_refs.is_empty(), "{run}: {receipt:?}");
            assert_eq!(committed_under(&s, &op), Vec::<Value>::new(), "{run}: nothing committed under the refused operation");
            assert_eq!(worked_north.len(), 1, "{run}: only the crew's work: {worked_north:?}");
            assert_eq!(attr(&s, "site:north", "pending"), Value::Bool(false), "{run}");
            assert_eq!(answered, vec![(op.clone(), "failed".to_string())], "{run}");
            let told = narrative(&s).get("outbox").and_then(|o| o.get(&req)).cloned().unwrap();
            assert_eq!((text(&told, "status"), told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("failed".to_string(), Some(Value::from("PRECONDITION_FAILED"))), "{run}: the narrative is told the world's code: {told:?}");
            assert_eq!(text(&occ, "outcome"), "refused", "{run}: the narrative was told: {occ:?}");
            assert_ne!(text(&inst, "status"), "resolved", "{run}: {inst:?}");
        }
        // The other development asked for its own change in the same epoch and resolved, in both runs.
        assert_eq!(text(&instance_of(&s, CHECK), "status"), "resolved", "{run}");
        assert_eq!(attr(&s, "site:north", "checked"), Value::Bool(true), "{run}");
        assert_eq!(inst.get("bindings"), Some(&Value::Map(Default::default())), "{run}: the development binds no subject");
    }
}

/// The third development: it waits for a committed `example:respond` and asks the world for `example:work` at
/// `site:north` naming `individual:w1` (the agency actor `agent:w1`). `project.json` declares `authority_scopes`
/// entry `example:rework_assigned_executes` assigning `example:rework_assigned` execution authority over
/// `example:work` for `individual:w1`.
const REWORK_ASSIGNED: &str = "example:rework_assigned";

fn open_assigned(dir: &str) -> Session {
    let mut s = Session::open(dir, WORLD_ID, 1, None, &[CHECK.to_string(), REWORK_ASSIGNED.to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    s
}

/// Steps `s` to `until` with the alert raised; when `pending_again`, the host makes `site:north` pending again right
/// before `ALERT_AT` (the world's attribute only: no event, so no subject learns of it).
fn step_assigned(s: &mut Session, pending_again: bool, until: Tick, reports: &mut BTreeMap<Tick, Value>) {
    while s.tick() < until {
        let t = s.tick() + 1;
        if pending_again && t == ALERT_AT {
            cmd(s, r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"pending","value":true}}"#);
        }
        let r = step(s, Alert::Raised);
        reports.insert(t, r);
    }
}

/// A copy of the reference export with `example:rework_assigned_executes` removed from `reference.symbols.json`.
fn export_without_rework_assignment() -> String {
    let dir = std::env::temp_dir().join(format!("host-sys05-no-assign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(EXPORT).unwrap() {
        let p = e.unwrap().path();
        std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
    }
    let sym_path = dir.join(format!("{WORLD_ID}.symbols.json"));
    let mut file = json::parse(&std::fs::read_to_string(&sym_path).unwrap()).unwrap();
    let Value::Map(m) = &mut file else { panic!("symbol file is an object") };
    let Some(Value::List(symbols)) = m.get_mut("symbols") else { panic!("symbol file has symbols") };
    let before = symbols.len();
    symbols.retain(|s| text(s, "id") != "example:rework_assigned_executes");
    assert_eq!(symbols.len(), before - 1, "the exported symbol file declared example:rework_assigned_executes");
    std::fs::write(&sym_path, json::encode(&file)).unwrap();
    dir.to_str().unwrap().to_string()
}

/// Asserts that `REWORK_ASSIGNED`'s request for `example:work` naming the leased agency actor `individual:w1` was
/// routed directly to the world at tick `t`, committed by EDICT at tick `t + 1` under the request's operation with its
/// event and attribute effect in the journal, and resolved `worked`.
fn assert_leased_work_committed(s: &Session, reports: &BTreeMap<Tick, Value>, why: &str) -> (Tick, String, String) {
    let respond = of_type(&world_events(s), "example:respond");
    assert_eq!(respond.len(), 1, "{why}: w1 still decides and commits her own example:respond under her agency lease");
    assert_eq!(respond[0].get("payload").map(|p| text(p, "actor_id")), Some("individual:w1".into()), "{why}");
    let t = respond[0].get("tick").and_then(Value::as_int).unwrap() as Tick;
    let inst = instance_of(s, REWORK_ASSIGNED);
    let occ = list(&inst, "occurrences")[0].clone();
    let reqs: Vec<String> = list(&occ, "request_ids").iter().filter_map(Value::as_str).map(str::to_string).collect();
    assert_eq!(reqs.len(), 1, "{why}: {occ:?}");
    let req = reqs[0].clone();
    let asked = narrative(s).get("outbox").and_then(|o| o.get(&req)).cloned().unwrap();
    assert_eq!(
        (text(&asked, "action_type"), asked.get("parameters").cloned()),
        ("example:work".to_string(), Some(json::parse(r#"{"actor_id":"individual:w1","target":"site:north"}"#).unwrap())),
        "{why}: {asked:?}"
    );
    let routed_at_t: Vec<Value> = list(&reports[&t], "routed_requests").iter().filter(|r| text(r, "request_id") == req).cloned().collect();
    assert_eq!(routed_at_t.len(), 1, "{why}: {:?}", list(&reports[&t], "routed_requests"));
    assert_eq!(text(&routed_at_t[0], "outcome"), "queued", "{why}: direct execution passes EDICT's lease fence: {routed_at_t:?}");
    let op = text(&routed_at_t[0], "operation_id");
    assert!(!op.is_empty(), "{why}");
    let under = committed_under(s, &op);
    assert!(under.iter().all(|e| e.get("tick").and_then(Value::as_int) != Some(t as i64)), "{why}: nothing committed at the narrative epoch itself");
    let receipt = s.edict_world().unwrap().status(&op).unwrap();
    assert_eq!((receipt.status, receipt.code), (nexus::Status::Completed, None), "{why}: {receipt:?}");
    let kinds: Vec<(i64, String)> = under.iter().map(|e| (e.get("tick").and_then(Value::as_int).unwrap(), text(e, "type"))).collect();
    assert_eq!(kinds, vec![(t as i64 + 1, "example:work".to_string()), (t as i64 + 1, "entity.attribute_set".to_string())], "{why}: {under:?}");
    assert_eq!(under[0].get("payload").map(|p| (text(p, "actor_id"), text(p, "target"))), Some(("individual:w1".into(), "site:north".into())), "{why}: committed as the named leased actor: {:?}", under[0]);
    let effect = under[1].get("payload").unwrap();
    assert_eq!(
        (text(effect, "entity"), text(effect, "key"), effect.get("previous").cloned(), effect.get("value").cloned()),
        ("site:north".into(), "pending".into(), Some(Value::Bool(true)), Some(Value::Bool(false))),
        "{why}: the content action's effect"
    );
    assert_eq!(receipt.event_refs, under.iter().map(|e| text(e, "event_id")).collect::<Vec<_>>(), "{why}: receipt names the committed events");
    assert_eq!(attr(s, "site:north", "pending"), Value::Bool(false), "{why}");
    let answered: Vec<(String, String)> = list(&reports[&(t + 1)], "routed_requests").iter().filter(|r| text(r, "request_id") == req).map(|r| (text(r, "operation_id"), text(r, "status"))).collect();
    assert_eq!(answered, vec![(op.clone(), "completed".to_string())], "{why}");
    assert_eq!((text(&asked, "status"), asked.get("result_payload").and_then(|p| p.get("code")).cloned()), ("completed".to_string(), Some(Value::Null)), "{why}: {asked:?}");
    assert_eq!(text(&inst, "status"), "resolved", "{why}: {inst:?}");
    assert_eq!((text(&occ, "outcome").as_str(), text(&occ, "status").as_str()), ("worked", "resolved"), "{why}: {occ:?}");
    assert_eq!(text(&instance_of(s, CHECK), "status"), "resolved", "{why}");
    assert_eq!(attr(s, "site:north", "checked"), Value::Bool(true), "{why}");
    (t, req, op)
}

/// Asserts that `REWORK_ASSIGNED`'s request for `example:work` naming `individual:w1` was put to w1's decision
/// authority and refused `NO_DECISION_HANDLER`, with nothing sent to or committed by the world.
fn assert_leased_work_refused_by_decision_authority(s: &Session, reports: &BTreeMap<Tick, Value>, why: &str) {
    let respond = of_type(&world_events(s), "example:respond");
    assert_eq!(respond.len(), 1, "{why}: w1 still decides and commits her own example:respond");
    let t = respond[0].get("tick").and_then(Value::as_int).unwrap() as Tick;
    let inst = instance_of(s, REWORK_ASSIGNED);
    let occ = list(&inst, "occurrences")[0].clone();
    let reqs: Vec<String> = list(&occ, "request_ids").iter().filter_map(Value::as_str).map(str::to_string).collect();
    assert_eq!(reqs.len(), 1, "{why}: {occ:?}");
    let req = reqs[0].clone();
    let routed_at_t: Vec<Value> = list(&reports[&t], "routed_requests").iter().filter(|r| text(r, "request_id") == req).cloned().collect();
    assert_eq!(routed_at_t.len(), 1, "{why}: {:?}", list(&reports[&t], "routed_requests"));
    assert_eq!(text(&routed_at_t[0], "outcome"), "refused:NO_DECISION_HANDLER", "{why}: put to w1's decision authority and refused: {routed_at_t:?}");
    assert_eq!(text(&routed_at_t[0], "status"), "failed", "{why}: {routed_at_t:?}");
    let op = text(&routed_at_t[0], "operation_id");
    assert!(committed_under(s, &op).is_empty(), "{why}: nothing committed under the refused request");
    let worked_north: Vec<Value> = of_type(&world_events(s), "example:work").into_iter().filter(|e| e.get("payload").map(|p| text(p, "target")) == Some("site:north".into())).collect();
    assert_eq!(worked_north.len(), 1, "{why}: only the crew's tick-2 work at site:north: {worked_north:?}");
    assert_eq!(worked_north[0].get("payload").map(|p| text(p, "actor_id")), Some("individual:m3".into()), "{why}");
    assert_eq!(attr(s, "site:north", "pending"), Value::Bool(true), "{why}: site:north stays pending because nothing worked it");
    let told = narrative(s).get("outbox").and_then(|o| o.get(&req)).cloned().unwrap();
    assert_eq!((text(&told, "status"), told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("failed".to_string(), Some(Value::from("NO_DECISION_HANDLER"))), "{why}: {told:?}");
    assert_eq!(text(&occ, "outcome"), "refused", "{why}: {occ:?}");
    assert_ne!(text(&inst, "status"), "resolved", "{why}: {inst:?}");
    assert_eq!(text(&instance_of(s, CHECK), "status"), "resolved", "{why}: independent check development still resolves");
}

/// NX-01.T2, OM-04.T1, SYS-05: direct execution of an authored world action (`example:work`) for a named, leased
/// agency actor (`individual:w1`, entity of `agent:w1`) through the real `Session::open` and `step_tick` (NEXUS 7, 9,
/// 14: "Direct execution requires assigned authority and an executor. A CNG request shall not override agent decisions
/// implicitly"; NEXUS 18; I-14; EDICT Addendum 01 ED-A020: "Register one active decision authority per entity or
/// collective and declared decision scope ... Reject overlapping scopes unless an explicit partition establishes
/// disjoint authority").
///
/// The reference fixture declares `example:rework_assigned_executes` in its `project.json` (exported by SCRIBE into
/// `reference.symbols.json`), assigning `example:rework_assigned` execution authority over `example:work` for
/// `individual:w1`. `Session::open` registers the agency as whole-actor decision authority for `individual:w1` at
/// EDICT (epoch 1) and loads the export's execution assignment into NEXUS.
///
/// - **Assigned (live export):** `agent:w1` still commits her own `example:respond` under her agency decision lease at
///   tick 5; `example:rework_assigned`'s request for `example:work` naming `individual:w1` registers the disjoint
///   operation partition at EDICT, carries its fencing epoch, commits at tick 6 under the request's operation with its
///   `example:work` event (`actor_id: individual:w1`) and `pending: true -> false` effect in the journal, and resolves
///   `worked`. When the precondition fails (`site:north` not pending), EDICT still validates and fails it
///   `PRECONDITION_FAILED` with nothing committed.
/// - **Released before request & absent from export:** calling `release_execution_authority` before tick 5, or opening
///   an export without the `authority_scope`, routes the same request to `w1`'s decision authority, which refuses it
///   `NO_DECISION_HANDLER`, and nothing is committed.
/// - **Released mid-flight after queuing (I-14):** releasing the assignment after tick 5 queued the epoch-1 command
///   causes NEXUS to revoke the partition (`core:revoke_decision_provider`) before tick 6 commits, so EDICT's commit
///   fence refuses it `NOT_AUTHORISED` and nothing is committed.
/// - **Save and load:** saving before the request (tick 3) and mid-flight after queuing (tick 5), loading into a fresh
///   `Session::load` and running on produces the exact same ticks, events, resolved instance and state hashes as the
///   uninterrupted run.
#[test]
fn sys05_nx01_om04_direct_execution_of_content_action_for_named_leased_actor_through_session() {
    // 1. Assigned, straight from the SCRIBE-exported reference fixture: precondition holds.
    let mut s = open_assigned(EXPORT);
    assert!(
        s.actors().as_list().unwrap().iter().any(|a| text(a, "actor") == "agent:w1" && text(a, "entity") == "individual:w1"),
        "individual:w1 is an agency actor: {:?}",
        s.actors()
    );
    assert!(
        s.ownership()
            .as_list()
            .unwrap()
            .iter()
            .any(|g| text(g, "family") == "example:work" && text(g, "authority") == "execution" && text(g, "partition") == "individual:w1" && text(g, "owner") == REWORK_ASSIGNED),
        "Session::open loaded the fixture's execution authority: {:?}",
        s.ownership()
    );
    let agency_id = Provider::describe(s.animus_kernel().unwrap()).instance_id;
    s.edict_world().unwrap().validate_decision_epoch("individual:w1", &agency_id, 1).expect("EDICT granted the agency w1's whole-actor decision lease at epoch 1");
    assert_eq!(s.edict_world().unwrap().validate_decision_epoch("individual:w1", "host:rogue", 1).unwrap_err().code, ErrorCode::NotAuthorised);

    let mut whole_reports = BTreeMap::new();
    step_assigned(&mut s, true, 8, &mut whole_reports);
    let (t, _req, _op) = assert_leased_work_committed(&s, &whole_reports, "assigned from project.json");
    let whole_hashes = s.state_hashes();

    // 1b. Assigned, precondition fails (site:north already worked by crew at tick 2): passes lease fence, fails precondition.
    let mut pre_s = open_assigned(EXPORT);
    let mut pre_reports = BTreeMap::new();
    step_assigned(&mut pre_s, false, 8, &mut pre_reports);
    let pre_inst = instance_of(&pre_s, REWORK_ASSIGNED);
    let pre_occ = list(&pre_inst, "occurrences")[0].clone();
    let pre_req = list(&pre_occ, "request_ids")[0].as_str().unwrap().to_string();
    let pre_routed: Vec<Value> = list(&pre_reports[&t], "routed_requests").iter().filter(|r| text(r, "request_id") == pre_req).cloned().collect();
    assert_eq!(text(&pre_routed[0], "outcome"), "queued", "passes lease fence before precondition check: {pre_routed:?}");
    let pre_op = text(&pre_routed[0], "operation_id");
    let pre_receipt = pre_s.edict_world().unwrap().status(&pre_op).unwrap();
    assert_eq!((pre_receipt.status, pre_receipt.code), (nexus::Status::Failed, Some(ErrorCode::PreconditionFailed)), "{pre_receipt:?}");
    assert!(committed_under(&pre_s, &pre_op).is_empty(), "precondition failure commits nothing");
    assert_eq!(text(&pre_occ, "outcome"), "refused");
    assert_ne!(text(&pre_inst, "status"), "resolved");

    // 2. Authority released before the request: put to w1's decision authority and refused, nothing committed.
    // Recorded and replayed as well to exercise `release_execution_authority` through session recording/replay.
    let mut rel_s = open_assigned(EXPORT);
    rel_s.start_recording().unwrap();
    let rel = rel_s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    assert_eq!(text(&rel, "previous"), REWORK_ASSIGNED, "{rel:?}");
    assert!(
        !rel_s
            .ownership()
            .as_list()
            .unwrap()
            .iter()
            .any(|g| text(g, "family") == "example:work" && text(g, "authority") == "execution" && text(g, "partition") == "individual:w1"),
        "execution authority removed from ownership map"
    );
    let mut rel_reports = BTreeMap::new();
    step_assigned(&mut rel_s, true, 8, &mut rel_reports);
    assert_leased_work_refused_by_decision_authority(&rel_s, &rel_reports, "released before request");
    let rec = rel_s.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &rec, None).unwrap();
    assert_eq!((replayed.get("identical"), replayed.get("divergence")), (Some(&Value::Bool(true)), Some(&Value::Null)), "release_execution_authority replays with zero divergence: {replayed:?}");

    // 3. Authority released mid-flight after tick t queued the epoch-1 command, before tick t+1 commits (I-14).
    let mut mid_s = open_assigned(EXPORT);
    let mut mid_reports = BTreeMap::new();
    step_assigned(&mut mid_s, true, t, &mut mid_reports);
    let mid_inst = instance_of(&mid_s, REWORK_ASSIGNED);
    let mid_req = list(&list(&mid_inst, "occurrences")[0], "request_ids")[0].as_str().unwrap().to_string();
    let mid_routed: Vec<Value> = list(&mid_reports[&t], "routed_requests").iter().filter(|r| text(r, "request_id") == mid_req).cloned().collect();
    assert_eq!(text(&mid_routed[0], "outcome"), "queued", "queued at tick {t} before release: {mid_routed:?}");
    let mid_op = text(&mid_routed[0], "operation_id");
    mid_s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
    step_assigned(&mut mid_s, true, 8, &mut mid_reports);
    let mid_receipt = mid_s.edict_world().unwrap().status(&mid_op).unwrap();
    assert_eq!((mid_receipt.status, mid_receipt.code), (nexus::Status::Failed, Some(ErrorCode::NotAuthorised)), "I-14: revoked partition refuses queued epoch-1 intent at commit boundary: {mid_receipt:?}");
    assert!(mid_receipt.event_refs.is_empty());
    assert!(committed_under(&mid_s, &mid_op).is_empty(), "revoked epoch commits nothing");
    assert_eq!(attr(&mid_s, "site:north", "pending"), Value::Bool(true), "site:north stays pending after commit-boundary refusal");
    let mid_told = narrative(&mid_s).get("outbox").and_then(|o| o.get(&mid_req)).cloned().unwrap();
    assert_eq!((text(&mid_told, "status"), mid_told.get("result_payload").and_then(|p| p.get("code")).cloned()), ("failed".to_string(), Some(Value::from("NOT_AUTHORISED"))), "{mid_told:?}");
    assert_ne!(text(&instance_of(&mid_s, REWORK_ASSIGNED), "status"), "resolved");

    // 4. Authority absent from the export: same request is put to w1's decision authority and refused, nothing committed.
    let absent_dir = export_without_rework_assignment();
    let mut abs_s = open_assigned(&absent_dir);
    let mut abs_reports = BTreeMap::new();
    step_assigned(&mut abs_s, true, 8, &mut abs_reports);
    assert_leased_work_refused_by_decision_authority(&abs_s, &abs_reports, "authority absent from export");
    let _ = std::fs::remove_dir_all(&absent_dir);

    // 5a. Save and load with the assignment standing: saved before the request (tick 3), loaded, run to tick 8.
    let mut before_s = open_assigned(EXPORT);
    let mut before_reports = BTreeMap::new();
    step_assigned(&mut before_s, true, 3, &mut before_reports);
    let save_before = before_s.save().unwrap();
    let (mut loaded_before, _) = Session::load(EXPORT, WORLD_ID, &save_before, None, false).unwrap();
    step_assigned(&mut loaded_before, true, 8, &mut before_reports);
    assert_leased_work_committed(&loaded_before, &before_reports, "saved at tick 3 and loaded");
    for k in 4..=8 {
        assert_eq!(json::encode(&before_reports[&k]), json::encode(&whole_reports[&k]), "save at tick 3: tick {k} matches uninterrupted run");
    }
    assert_eq!(loaded_before.state_hashes(), whole_hashes, "save at tick 3: state hashes match uninterrupted run");

    // 5b. Save and load mid-flight: saved after tick t registered the partition and queued the request, before commit at tick t+1.
    let mut inflight_s = open_assigned(EXPORT);
    let mut inflight_reports = BTreeMap::new();
    step_assigned(&mut inflight_s, true, t, &mut inflight_reports);
    let save_inflight = inflight_s.save().unwrap();
    let (mut loaded_inflight, _) = Session::load(EXPORT, WORLD_ID, &save_inflight, None, false).unwrap();
    step_assigned(&mut loaded_inflight, true, 8, &mut inflight_reports);
    assert_leased_work_committed(&loaded_inflight, &inflight_reports, "saved mid-flight at tick 5 and loaded");
    for k in (t + 1)..=8 {
        assert_eq!(json::encode(&inflight_reports[&k]), json::encode(&whole_reports[&k]), "save at tick {t}: tick {k} matches uninterrupted run");
    }
    assert_eq!(loaded_inflight.state_hashes(), whole_hashes, "save at tick {t}: state hashes match uninterrupted run");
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
    let ints = |m: &BTreeMap<String, i64>| Value::Map(m.iter().map(|(k, v)| (k.into(), Value::Int(*v))).collect());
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

/// A copy of the export, in a folder of its own, with the agent package changed by `edit` (its stored hash dropped:
/// the package is another one).
fn export_with_package(name: &str, edit: impl FnOnce(&mut BTreeMap<nexus::Text, Value>)) -> String {
    let dir = std::env::temp_dir().join(format!("ba-host-sys06-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(EXPORT).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let path = dir.join(format!("{WORLD_ID}.animuspack.json"));
    let Value::Map(mut pkg) = json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap() else { panic!("the package is a map") };
    pkg.remove("package_hash");
    edit(&mut pkg);
    std::fs::write(&path, json::encode(&Value::Map(pkg))).unwrap();
    dir.to_str().unwrap().to_string()
}

/// The reserve subject's execution lease in the agency: `(holder, epoch, active)`.
fn lease_of(s: &Session, agent: &str) -> (String, u64, bool) {
    s.animus_kernel().unwrap().fidelity.leases.current(agent).map(|l| (l.holder.clone(), l.epoch, l.active)).unwrap()
}

/// The transfer that leaves r2 one short of what a contraction read, queued at the world ahead of it.
fn short_r2(s: &mut Session) {
    cmd(s, &format!(r#"{{"type":"core:transfer","params":{{"from":"{}","to":"{}","resource":"{CREDIT}","quantity":1}}}}"#, account_of("agent:r2"), account_of("agent:r1")));
}

/// SYS-06 under a minimum residence (ANIMUS 12.2: "If conversion fails, preserve the checkpoint and restore the
/// previous profile with a new lease"; NEXUS 13). The agent package keeps each subject at a profile for at least five
/// ticks. A contraction the world refuses at its commit is undone at that boundary although the members entered the
/// aggregate profile a tick before: the change is `reverted` with no problem, each member is individual again under the
/// executor it had, at a new epoch, the agency is not suspended and takes part in the next tick, and the two
/// representations agree. The residence is in force: the members, individual again for less than five ticks, may not
/// be contracted again.
#[test]
fn sys06_a_contraction_the_world_refuses_is_undone_inside_the_minimum_residence() {
    let dir = export_with_package("residence", |pkg| {
        pkg.insert("fidelity".into(), json::parse(r#"{"default":"individual","min_residence_ticks":5}"#).unwrap());
    });
    let mut s = open_at(&dir);
    while s.tick() < 7 {
        step(&mut s, Alert::None);
    }
    assert_eq!(s.animus_kernel().unwrap().fidelity.min_residence_ticks, 5, "the package's minimum residence is in force");
    let total: i64 = balances(&s).values().sum();
    let protected = kept(&s, "agent:r1");
    let before: Vec<(String, u64, bool)> = RESERVE.iter().map(|m| lease_of(&s, m)).collect();
    assert!(before.iter().all(|(holder, _, active)| holder == "executor:default" && *active), "{before:?}");

    short_r2(&mut s);
    s.contract_cohort(&contraction("exact_preservation")).unwrap();
    let contracted: Vec<(String, u64, bool)> = RESERVE.iter().map(|m| lease_of(&s, m)).collect();
    assert!(contracted.iter().all(|(holder, _, _)| holder == COHORT), "the cohort carries them out: {contracted:?}");
    let r = step(&mut s, Alert::None);
    let entry = list(&r, "representation")[0].clone();
    assert_eq!((text(&entry, "kind"), text(&entry, "status")), ("contract".to_string(), "reverted".to_string()), "{entry:?}");
    assert_eq!(entry.get("problem"), None, "undone with no problem: {entry:?}");
    assert_eq!(entry.get("suspended"), None, "{entry:?}");
    for (i, m) in RESERVE.iter().enumerate() {
        assert_eq!(profile(&s, m), "Individual", "{m} is individual again");
        let (holder, epoch, active) = lease_of(&s, m);
        assert_eq!((holder.as_str(), active), ("executor:default", true), "{m}: the executor it had");
        assert!(epoch > contracted[i].1 && contracted[i].1 > before[i].1, "{m}: a new lease at each change: {before:?} {contracted:?} {epoch}");
    }
    assert!(s.suspended_parts().is_empty(), "the agency is not suspended");
    reconcile(&s, total, &protected, "refused contraction inside the residence");
    let r = step(&mut s, Alert::None);
    assert_eq!(r.get("ran").and_then(|x| x.get("agency")).and_then(|x| x.get("ran")).and_then(Value::as_bool), Some(true), "the agency takes part in the next tick");
    assert_eq!(s.contract_cohort(&contraction("exact_preservation")).unwrap_err().code, ErrorCode::PreconditionFailed, "inside the residence the members are not contracted again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save with the agency's state changed by `change` (its snapshot's `state`), the checksums made good again: the
/// load restores the agency in a state other than the one it saved (and says so under `mismatched`).
fn with_agency_state(save: &Value, change: impl FnOnce(&mut BTreeMap<nexus::Text, Value>)) -> Value {
    let mut manifest = json::parse(save.get("checkpoint").and_then(Value::as_str).unwrap()).unwrap();
    {
        let Value::Map(m) = &mut manifest else { unreachable!() };
        let Some(Value::Map(body)) = m.get_mut("body") else { unreachable!() };
        let Some(Value::Map(components)) = body.get_mut("components") else { unreachable!() };
        let agency = components.keys().find(|k| k.starts_with("animus:")).cloned().unwrap();
        let Some(Value::Map(component)) = components.get_mut(&agency) else { unreachable!() };
        let Some(Value::Map(payload)) = component.get_mut("payload") else { unreachable!() };
        {
            let Some(Value::Map(snapshot)) = payload.get_mut("body") else { unreachable!() };
            let Some(Value::Map(state)) = snapshot.get_mut("state") else { unreachable!() };
            change(state);
        }
        let checksum = json::hash(payload.get("body").unwrap());
        payload.insert("checksum".into(), checksum.into());
    }
    let checksum = json::hash(manifest.get("body").unwrap());
    if let Value::Map(m) = &mut manifest {
        m.insert("checksum".into(), checksum.into());
    }
    let Value::Map(mut block) = save.clone() else { unreachable!() };
    block.insert("checkpoint".into(), json::encode(&manifest).into());
    Value::Map(block)
}

/// The cohort's record in an agency snapshot's state.
fn cohort_in(state: &mut BTreeMap<nexus::Text, Value>) -> &mut BTreeMap<nexus::Text, Value> {
    let Some(Value::Map(fidelity)) = state.get_mut("fidelity") else { unreachable!() };
    let Some(Value::Map(cohorts)) = fidelity.get_mut("cohorts") else { unreachable!() };
    let Some(Value::Map(c)) = cohorts.get_mut(COHORT) else { panic!("the cohort is in the snapshot") };
    c
}

/// SYS-06, NEXUS 13: "Do not report compensated partial execution as atomic success." Where the agency cannot do its
/// part at the boundary the world answered a change of representation at, the change is `failed`, never `completed` or
/// `reverted`: the entry says why (`problem`), the agency's scope is suspended (`suspended`) and the agency takes no
/// part in the ticks after, until the host resumes it. Three cases, each a session loaded from a save made while the
/// change was under way, its agency restored in a state that cannot do its part:
///
/// - the world refuses a contraction and the agency cannot undo it (a member is not aggregate in it);
/// - the world commits an expansion and the agency cannot expand (a member is pinned to its profile in it);
/// - the world commits an expansion and the agency would allocate other quantities than the world moved.
#[test]
fn sys06_a_change_the_agency_cannot_finish_at_the_world_s_answer_is_failed_and_the_agency_suspended() {
    let failed = |s: &mut Session, kind: &str, why: &str| {
        let r = step(s, Alert::None);
        let entry = list(&r, "representation")[0].clone();
        assert_eq!((text(&entry, "kind"), text(&entry, "status")), (kind.to_string(), "failed".to_string()), "{why}: {entry:?}");
        assert!(text(&entry, "problem").contains(why), "{why}: the entry says why: {entry:?}");
        assert_eq!(entry.get("suspended"), Some(&Value::Bool(true)), "{why}: {entry:?}");
        assert_eq!(s.suspended_parts(), vec!["agency".to_string()], "{why}: the agency's scope is suspended");
        let next = step(s, Alert::None);
        assert_eq!(next.get("ran").and_then(|x| x.get("agency")).and_then(|x| x.get("ran")).and_then(Value::as_bool), Some(false), "{why}: the agency takes no part until the host resumes it");
        r
    };

    // The world refuses the contraction; the agency cannot undo it.
    let mut s = open();
    step(&mut s, Alert::None);
    let start = balances(&s);
    short_r2(&mut s);
    s.contract_cohort(&contraction("exact_preservation")).unwrap();
    let save = with_agency_state(&s.save().unwrap(), |state| {
        let Some(Value::Map(agents)) = state.get_mut("agents") else { unreachable!() };
        let Some(Value::Map(r3)) = agents.get_mut("agent:r3") else { unreachable!() };
        r3.insert("fidelity".into(), "individual".into());
    });
    let (mut l, _) = Session::load(EXPORT, WORLD_ID, &save, None, false).unwrap();
    failed(&mut l, "contract", "could not undo it");
    assert_eq!(balances(&l)[POOL], 0, "the world kept the quantities where they were");
    assert_eq!(balances(&l)["agent:r2"], start["agent:r2"] - 1);

    // The world commits an expansion; the agency cannot expand, or allocates otherwise.
    let mut s = open();
    step(&mut s, Alert::None);
    s.contract_cohort(&contraction("exact_preservation")).unwrap();
    step(&mut s, Alert::None);
    step(&mut s, Alert::None);
    s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":7}}"#)).unwrap()).unwrap();
    let under_way = s.save().unwrap();
    for (why, change) in [
        ("could not expand", Box::new(|state: &mut BTreeMap<nexus::Text, Value>| {
            let Some(Value::Map(agents)) = state.get_mut("agents") else { unreachable!() };
            let Some(Value::Map(r2)) = agents.get_mut("agent:r2") else { unreachable!() };
            r2.insert("fidelity_pinned".into(), true.into());
        }) as Box<dyn FnOnce(&mut BTreeMap<nexus::Text, Value>)>),
        ("allocated", Box::new(|state: &mut BTreeMap<nexus::Text, Value>| {
            cohort_in(state).insert("retained_allocations".into(), json::parse(r#"{"agent:r1":{"example:credit":10},"agent:r2":{"example:credit":7},"agent:r3":{"example:credit":4}}"#).unwrap());
        })),
    ] {
        let (mut l, _) = Session::load(EXPORT, WORLD_ID, &with_agency_state(&under_way, change), None, false).unwrap();
        failed(&mut l, "expand", why);
        assert_eq!(balances(&l), start_of(&l), "{why}: the world committed the expansion");
    }

    // The control: the same save as it was completes.
    let (mut l, _) = Session::load(EXPORT, WORLD_ID, &under_way, None, false).unwrap();
    let r = step(&mut l, Alert::None);
    assert_eq!(transitions(&r)[0].1, "completed");
    assert!(l.suspended_parts().is_empty());
}

/// The reserve's opening balances, as the export gives them.
fn start_of(_s: &Session) -> BTreeMap<String, i64> {
    BTreeMap::from([("agent:r1".to_string(), 10), ("agent:r2".to_string(), 4), ("agent:r3".to_string(), 7), (POOL.to_string(), 0)])
}

// ------------------------------------------------------------------------------------------------- SYS-06, a world that is not EDICT

/// A world of accounts that is not EDICT and knows, of quantities, only the contract's shared names: the account-quantity
/// query (`nexus::BalanceQuery`) and the atomic transfer (`nexus::contract::Transfer` under `TRANSFER_ACTION`), which it
/// commits at its next advance, every leg or none. It answers every other query with nothing and refuses every other
/// action. It records each query kind and action it was asked for.
struct LedgerWorld {
    held: BTreeMap<String, i64>,
    queued: Vec<nexus::Intent>,
    receipts: BTreeMap<String, nexus::Receipt>,
    tick: Tick,
    asked: Rc<RefCell<Vec<String>>>,
}

impl LedgerWorld {
    fn frontier(&self) -> nexus::Frontier {
        nexus::Frontier { revision: nexus::Revision(format!("ledger:{}", self.tick)), cursor: 0, tick: self.tick }
    }
}

impl Provider for LedgerWorld {
    fn describe(&self) -> nexus::ServiceDescriptor {
        let mut d = nexus::ServiceDescriptor::new("host:ledger", "host_ledger", "0.1.0");
        d.schemas = vec![nexus::contract::TRANSFER_ACTION.into()];
        d.capabilities = BTreeSet::from([nexus::cap::STATE_QUERY.into(), nexus::cap::HISTORY_READ.into(), nexus::cap::ACTION_SUBMIT.into(), nexus::cap::ACTION_STATUS.into(), nexus::cap::CHECKPOINT_EXPORT.into(), nexus::cap::CHECKPOINT_RESTORE.into()]);
        d
    }
    fn get_frontier(&self, _scope: &str) -> nexus::Result<nexus::Frontier> {
        Ok(self.frontier())
    }
    fn query_at(&self, _frontier: Option<&nexus::Frontier>, query: &Value, _observer: &Observer) -> nexus::Result<nexus::provider::ProjectionPage> {
        self.asked.borrow_mut().push(format!("query {}", text(query, "kind")));
        let items = match nexus::BalanceQuery::try_from_value(query)? {
            Some(q) if q.resource == CREDIT => {
                let balance = *self.held.get(&q.account).ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, format!("no account {}", q.account)))?;
                vec![nexus::Balance { balance, available: balance }.to_value()]
            }
            Some(q) => return Err(NexusError::new(ErrorCode::UnknownReference, format!("no resource {}", q.resource))),
            None => Vec::new(),
        };
        Ok(nexus::provider::ProjectionPage { frontier: self.frontier(), items })
    }
    fn read_events(&self, _scope: &str, after: nexus::Cursor, _through: Option<nexus::Cursor>, _filter: &EventFilter, _observer: &Observer, _limit: usize) -> nexus::Result<nexus::provider::EventPage> {
        Ok(nexus::provider::EventPage { events: Vec::new(), next_cursor: after, frontier: self.frontier() })
    }
    fn submit(&mut self, intent: &nexus::Intent) -> nexus::Result<nexus::Receipt> {
        if let Some(r) = self.receipts.get(&intent.operation_id) {
            return Ok(r.clone());
        }
        self.asked.borrow_mut().push(format!("action {}", intent.action_type));
        let r = if intent.action_type == nexus::contract::TRANSFER_ACTION {
            nexus::contract::Transfer::from_parameters(&intent.parameters)?;
            self.queued.push(intent.clone());
            nexus::Receipt::new(&intent.operation_id, nexus::Status::Queued)
        } else {
            let mut r = nexus::Receipt::new(&intent.operation_id, nexus::Status::Rejected);
            r.code = Some(ErrorCode::Unsupported);
            r.message = format!("this world takes {} only", nexus::contract::TRANSFER_ACTION);
            r
        };
        self.receipts.insert(intent.operation_id.clone(), r.clone());
        Ok(r)
    }
    fn status(&self, operation_id: &str) -> nexus::Result<nexus::Receipt> {
        self.receipts.get(operation_id).cloned().ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, operation_id.to_string()))
    }
}

impl nexus::Advance for LedgerWorld {
    fn advance_to(&mut self, target: Tick, _budget: usize) -> nexus::Result<nexus::Frontier> {
        for intent in std::mem::take(&mut self.queued) {
            let transfer = nexus::contract::Transfer::from_parameters(&intent.parameters)?;
            let mut after = self.held.clone();
            let mut short = None;
            for leg in &transfer.legs {
                let from = after.get(&leg.from).copied().unwrap_or(0);
                if from < leg.quantity || !after.contains_key(&leg.to) {
                    short = Some(format!("{} holds {from} of {}, short of {}", leg.from, leg.resource, leg.quantity));
                    break;
                }
                after.insert(leg.from.clone(), from - leg.quantity);
                *after.get_mut(&leg.to).unwrap() += leg.quantity;
            }
            let r = match short {
                None => {
                    self.held = after;
                    nexus::Receipt::new(&intent.operation_id, nexus::Status::Completed)
                }
                Some(why) => {
                    let mut r = nexus::Receipt::new(&intent.operation_id, nexus::Status::Failed);
                    r.code = Some(ErrorCode::PreconditionFailed);
                    r.message = why;
                    r
                }
            };
            self.receipts.insert(intent.operation_id.clone(), r);
        }
        self.tick = target;
        Ok(self.frontier())
    }
}

impl nexus::Checkpoint for LedgerWorld {
    fn state_hash(&self) -> String {
        json::hash(&self.export_checkpoint().unwrap())
    }
    fn export_checkpoint(&self) -> nexus::Result<Value> {
        Ok(Value::map([("tick", self.tick.into()), ("held", Value::Map(self.held.iter().map(|(k, v)| (k.into(), (*v).into())).collect()))]))
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> nexus::Result<()> {
        self.tick = checkpoint.get("tick").and_then(Value::as_int).unwrap_or(0);
        self.held = checkpoint.get("held").and_then(Value::as_map).map(|m| m.iter().map(|(k, v)| (k.into(), v.as_int().unwrap_or(0))).collect()).unwrap_or_default();
        Ok(())
    }
}

impl HostWorld for LedgerWorld {}

/// SYS-06 over a world that is not EDICT (rules 1 and 2): the change of representation reads the members' quantities
/// and moves them through the contract's shared names only, so a host's own world that answers those fills the slot.
/// The reserve is contracted and expanded twice over the ledger world, conserving the total and each member's
/// quantity under exact preservation and the protected subject's under redistribution; a contraction the world
/// refuses at its commit (a transfer queued ahead of it leaves r2 short) moves nothing and is undone in the agency; and
/// every query and action the world was asked for quantities is the shared balance query and the shared transfer.
#[test]
fn sys06_a_change_of_representation_runs_over_a_world_that_is_not_edict() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let held = BTreeMap::from([(account_of("agent:r1"), 10), (account_of("agent:r2"), 4), (account_of("agent:r3"), 7), (POOL.to_string(), 0)]);
    let world = LedgerWorld { held, queued: Vec::new(), receipts: BTreeMap::new(), tick: 0, asked: asked.clone() };
    let mut s = Session::open(EXPORT, WORLD_ID, 1, Some(Box::new(world)), &[]).unwrap();
    assert_eq!(s.slots().get("world").and_then(Value::as_str), Some("host:ledger"), "the world slot is the host's own world");
    let ledger = |s: &Session| -> BTreeMap<String, i64> {
        RESERVE.iter().map(|a| account_of(a)).chain([POOL.to_string()]).map(|acct| {
            let page = s.query("world", &nexus::BalanceQuery { account: acct.clone(), resource: CREDIT.into() }.to_value()).unwrap();
            (acct, nexus::Balance::from_value(&list(&page, "items")[0]).unwrap().balance)
        }).collect()
    };
    let tick = |s: &mut Session| {
        let t = s.tick() + 1;
        s.step_tick(t, 1000).unwrap()
    };
    let agrees = |s: &Session, at: &str| {
        let b = ledger(s);
        assert_eq!(b.values().sum::<i64>(), 21, "{at}: the total is conserved: {b:?}");
        match s.animus_kernel().unwrap().fidelity.cohorts.get(COHORT) {
            Some(c) => {
                assert_eq!(c.conserved_totals.get(CREDIT).copied(), Some(b[POOL]), "{at}: the pool holds the ledger's total");
                assert!(RESERVE.iter().all(|m| b[&account_of(m)] == 0 && profile(s, m) == "Aggregate"), "{at}: {b:?}");
            }
            None => assert!(b[POOL] == 0 && RESERVE.iter().all(|m| profile(s, m) == "Individual"), "{at}: {b:?}"),
        }
    };
    tick(&mut s);
    let start = ledger(&s);
    agrees(&s, "start");

    for (policy, seed) in [("exact_preservation", 7), ("statistical_redistribution", 11)] {
        let c = s.contract_cohort(&contraction(policy)).unwrap();
        assert_eq!(c.get("holdings").and_then(|h| h.get("agent:r2")).and_then(|q| q.get(CREDIT)).and_then(Value::as_int), Some(start[&account_of("agent:r2")]), "{policy}: the figures are the ledger world's");
        let r = tick(&mut s);
        assert_eq!(transitions(&r), vec![("contract".to_string(), "completed".to_string(), text(&c, "operation_id"))], "{policy}");
        agrees(&s, "contracted");
        tick(&mut s);
        let x = s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":{seed}}}"#)).unwrap()).unwrap();
        let r = tick(&mut s);
        assert_eq!(transitions(&r), vec![("expand".to_string(), "completed".to_string(), text(&x, "operation_id"))], "{policy}");
        agrees(&s, "expanded");
        let b = ledger(&s);
        assert_eq!(b[&account_of("agent:r1")], 10, "{policy}: the protected subject's quantity is kept");
        if policy == "exact_preservation" {
            assert_eq!(b, start, "exact preservation gives each member back what it held");
        }
    }

    // Refused at the world's commit: nothing moves, and the agency's conversion is undone.
    let before = ledger(&s);
    s.submit(&Value::map([("type", nexus::contract::TRANSFER_ACTION.into()), ("params", nexus::contract::Transfer { legs: vec![nexus::contract::TransferLeg { from: account_of("agent:r2"), to: account_of("agent:r1"), resource: CREDIT.into(), quantity: before[&account_of("agent:r2")] }] }.parameters())])).unwrap();
    s.contract_cohort(&contraction("exact_preservation")).unwrap();
    let r = tick(&mut s);
    let entry = list(&r, "representation")[0].clone();
    assert_eq!((text(&entry, "status"), entry.get("problem")), ("reverted".to_string(), None), "{entry:?}");
    agrees(&s, "refused");
    assert_eq!(ledger(&s)[POOL], 0);

    // What the world was asked for quantities: the shared names, nothing of EDICT's.
    let asked = asked.borrow();
    assert!(asked.iter().filter(|a| a.starts_with("query balance")).count() >= 9, "the members' figures were read through the shared balance query: {asked:?}");
    let actions: BTreeSet<&String> = asked.iter().filter(|a| a.starts_with("action ")).collect();
    assert!(actions.contains(&format!("action {}", nexus::contract::TRANSFER_ACTION)), "{actions:?}");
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

// ======================================================================================================= SYS-08

/// The host's inputs in the SYS-08 run, due before `tick`: the alert (as in every run), the reserve contracted before
/// tick 4 and expanded before tick 6 (a change of representation the world answers at the tick after), and a transfer
/// between two reserve subjects before tick 9.
fn checkpoint_inputs(s: &mut Session, tick: Tick) {
    inputs(s, tick, Alert::Raised);
    match tick {
        4 => assert_eq!(text(&s.contract_cohort(&contraction("exact_preservation")).unwrap(), "status"), "pending"),
        6 => assert_eq!(text(&s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":5}}"#)).unwrap()).unwrap(), "status"), "pending"),
        9 => {
            cmd(s, &format!(r#"{{"type":"core:transfer","params":{{"from":"{}","to":"{}","resource":"{CREDIT}","quantity":2}}}}"#, account_of("agent:r1"), account_of("agent:r2")));
        }
        _ => {}
    }
}

/// The first place two values differ, as a path (for a failure's message).
fn difference(a: &Value, b: &Value, at: &str) -> Option<String> {
    match (a, b) {
        (Value::Map(x), Value::Map(y)) => x.keys().chain(y.keys()).collect::<BTreeSet<_>>().into_iter().find_map(|k| match (x.get(k), y.get(k)) {
            (Some(p), Some(q)) => difference(p, q, &format!("{at}.{k}")),
            (p, q) => Some(format!("{at}.{k}: {:?} / {:?}", p.map(json::encode), q.map(json::encode))),
        }),
        (Value::List(x), Value::List(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().find_map(|(i, (p, q))| difference(p, q, &format!("{at}[{i}]"))),
        _ if a == b => None,
        _ => Some(format!("{at}: {} / {}", json::encode(a), json::encode(b))),
    }
}

/// What the run looks like at a committed boundary: the tick's report, the three state hashes, the agency's journal and
/// the world's, and the balances of the reserve and the pool.
fn boundary(s: &Session, report: &Value) -> (Value, Value, Vec<Value>, Vec<Value>, BTreeMap<String, i64>) {
    (report.clone(), s.state_hashes(), agency_journal(s), world_events(s), balances(s))
}

/// SYS-08, first sentence: "Checkpoint, restoration and replay preserve behaviour under identical inputs."
///
/// The reference run is saved twice with work in flight: before tick 4 (a crew assignment active, the host's alert
/// commands queued at the world, the reserve's contraction asked of the world and unanswered) and before tick 6 (the
/// narrative's request to the world outstanding, the reserve aggregate and its expansion unanswered). Each session
/// loaded from a save, given the same inputs, gives the same report, state hashes, journals and balances as the
/// uninterrupted run at every tick to 12. The uninterrupted run was recorded from its first tick, in NEXUS's record
/// (`Composition::begin_run_with`, `input_recorded`, `step_tick_recorded`); the record replays on the export with
/// NEXUS's replay (`replay_begin`, `Replay`), with no host code, to identical hashes, journals and receipts at every
/// tick, and a record whose input was changed is reported diverging at that input. ANIMUS's snapshot carries its journal (animus 5508e01), so a
/// restored agency's journal is compared exactly, as the world's is: every event's id, sequence and payload.
#[test]
fn sys08_checkpoint_restoration_and_replay_preserve_behaviour_under_identical_inputs() {
    let mut a = open();
    let started = a.start_recording().unwrap();
    assert_eq!(started.get("tick").and_then(Value::as_int), Some(1));
    let mut restored: Vec<(Tick, Session)> = Vec::new();
    while a.tick() < 12 {
        let t = a.tick() + 1;
        checkpoint_inputs(&mut a, t);
        for (_, b) in restored.iter_mut() {
            checkpoint_inputs(b, t);
        }
        if t == 4 || t == 6 {
            // What is in flight at the save.
            let changes = a.representation_changes();
            assert_eq!(changes.as_list().map(|l| l.len()), Some(1), "before tick {t}: a change of the reserve is asked of the world and unanswered: {changes:?}");
            if t == 4 {
                assert!(assignments(&a).iter().any(|x| text(x, "status") == "active"), "before tick 4: a crew assignment is active: {:?}", assignments(&a));
            } else {
                assert!(a.narrative_requests().iter().any(|r| text(r, "status") == "dispatched"), "before tick 6: the narrative's request is outstanding: {:?}", a.narrative_requests());
                assert!(a.animus_kernel().unwrap().fidelity.cohorts.contains_key(COHORT), "before tick 6: the reserve is aggregate");
            }
            let save = a.save().unwrap();
            assert_eq!(save.get("unsaved"), Some(&Value::List(Vec::new())), "every present part is in the checkpoint");
            let (b, loaded) = Session::load(EXPORT, WORLD_ID, &save, None, false).unwrap();
            assert_eq!(list(&loaded, "mismatched").len(), 0, "each part restored to the hash it saved: {loaded:?}");
            assert_eq!(json::encode(&b.decision_providers()), json::encode(&a.decision_providers()), "ORACLE answers the same stages after the load");
            assert_eq!(b.state_hashes(), a.state_hashes(), "before tick {t}: restored to the saved frontier");
            assert_eq!((b.narrative_requests(), b.representation_changes(), assignments(&b)), (a.narrative_requests(), changes, assignments(&a)));
            restored.push((t, b));
        }
        let ra = a.step_tick(t, 1000).unwrap();
        for (from, b) in restored.iter_mut() {
            let rb = b.step_tick(t, 1000).unwrap();
            let (x, y) = (boundary(b, &rb), boundary(&a, &ra));
            assert_eq!((&x.0, &x.1, &x.3, &x.4), (&y.0, &y.1, &y.3, &y.4), "tick {t}: the session restored before tick {from} is the uninterrupted one (report, state hashes, the world's journal, balances): {:?}", difference(&rb, &ra, "report"));
            assert_eq!(x.2, y.2, "tick {t}: the session restored before tick {from} has the uninterrupted agency's journal, exactly (each event's id, sequence and payload, from the first)");
        }
        if t == 6 {
            assert_eq!(transitions(&ra).iter().map(|x| (x.0.clone(), x.1.clone())).collect::<Vec<_>>(), [("expand".to_string(), "completed".to_string())], "the saved expansion is answered at the tick after the save");
            assert_eq!(attr(&a, "site:north", "checked"), Value::Bool(true), "and the saved request is committed");
        }
    }
    assert_eq!(restored.len(), 2);
    assert_eq!((balances(&a)["agent:r1"], balances(&a)["agent:r2"]), (8, 6), "the tick-9 transfer is in every run");

    // The record replays on the export with no host code to the same hashes at every tick.
    let recording = a.export_recording().unwrap();
    let replayed = Session::replay_recording(EXPORT, WORLD_ID, &recording, None).unwrap();
    assert_eq!(replayed.get("identical").and_then(Value::as_bool), Some(true), "{}", json::encode(replayed.get("divergence").unwrap_or(&Value::Null)));
    assert_eq!(replayed.get("ticks").and_then(Value::as_int), Some(11), "ticks 2 to 12");
    assert_eq!(replayed.get("final").and_then(|f| f.get("hashes")), Some(&a.state_hashes()), "{replayed:?}");
    assert!(replayed.get("host_answers").and_then(|h| h.get("providers")).and_then(Value::as_int).unwrap_or(0) > 0, "ORACLE's decisions are answered from the record: {replayed:?}");

    // The same record with the contraction's members changed diverges where that input takes effect.
    let mut tampered = recording.clone();
    let mut at = None;
    if let Value::Map(m) = &mut tampered {
        let Some(Value::Map(run)) = m.get_mut("run") else { panic!("the recording holds NEXUS's run record") };
        if let Some(Value::List(entries)) = run.get_mut("entries") {
            for (i, e) in entries.iter_mut().enumerate() {
                if text(e, "call") != "contract_cohort" {
                    continue;
                }
                if let Value::Map(e) = e {
                    if let Some(Value::Map(args)) = e.get_mut("args") {
                        if let Some(Value::Map(req)) = args.get_mut("request") {
                            req.insert("members".into(), json::parse(r#"["agent:r1","agent:r2"]"#).unwrap());
                            at = Some(i as i64);
                        }
                    }
                }
            }
        }
    }
    assert!(at.is_some(), "the record holds the contraction");
    let diverged = Session::replay_recording(EXPORT, WORLD_ID, &tampered, None).unwrap();
    assert_eq!(diverged.get("identical").and_then(Value::as_bool), Some(false));
    // NEXUS's `Replay::host_input` compares what the changed contraction came to with the record's: it is answered
    // otherwise (`host`) where it is given, at frontier 3 before tick 4, before any step after it.
    let d = diverged.get("divergence").unwrap();
    assert_eq!(
        (d.get("tick").and_then(Value::as_int), text(d, "component"), d.get("entry").and_then(Value::as_int), d.get("cause").map(|i| text(i, "call"))),
        (Some(3), "host".to_string(), at, Some("contract_cohort".to_string())),
        "the changed input is answered otherwise where it is given, at frontier 3 before tick 4: {}",
        json::encode(d)
    );
    assert_eq!(diverged.get("ticks").and_then(Value::as_int), Some(2), "ticks 2 and 3 replayed as recorded before it");
}

/// A world that fails where a test asks: EDICT's world behind the contract, through which every call passes unchanged
/// until a fault is armed. Faults: the next `n` submits after `skip` more (B3, or wherever the world is handed an
/// intent), the next advance (B3), and the reads of the journal after the next advance that commits (`skip` more,
/// then `count` fail: the first after the commit is the composition's at B4, the next the narrative's at B5).
#[derive(Default)]
struct Faults {
    submits: Option<(u32, u32)>,
    advances: u32,
    reads_after_commit: Option<(u32, u32)>,
    reads: Option<(u32, u32)>,
    /// What failed, in order; what the world took and what it was asked to cancel.
    failed: Vec<String>,
    taken: Vec<String>,
    cancelled: Vec<String>,
}

struct FaultyWorld {
    world: edict::World,
    faults: Rc<RefCell<Faults>>,
}

fn down(what: &str) -> NexusError {
    NexusError::new(ErrorCode::ProviderUnavailable, format!("the world is down ({what})"))
}

/// Takes one from a `(skip, count)` fault: true when this call is to fail.
fn take(fault: &mut Option<(u32, u32)>) -> bool {
    match fault {
        Some((skip, _)) if *skip > 0 => {
            *skip -= 1;
            false
        }
        Some((_, count)) if *count > 0 => {
            *count -= 1;
            if *count == 0 {
                *fault = None;
            }
            true
        }
        _ => false,
    }
}

impl Provider for FaultyWorld {
    fn describe(&self) -> nexus::ServiceDescriptor {
        Provider::describe(&self.world)
    }
    fn get_frontier(&self, scope: &str) -> nexus::Result<nexus::Frontier> {
        Provider::get_frontier(&self.world, scope)
    }
    fn query_at(&self, frontier: Option<&nexus::Frontier>, query: &Value, observer: &Observer) -> nexus::Result<nexus::provider::ProjectionPage> {
        Provider::query_at(&self.world, frontier, query, observer)
    }
    fn read_events(&self, scope: &str, after: nexus::Cursor, through: Option<nexus::Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> nexus::Result<nexus::provider::EventPage> {
        let mut f = self.faults.borrow_mut();
        if take(&mut f.reads) {
            f.failed.push(format!("read {scope} after {after}"));
            return Err(down("read"));
        }
        drop(f);
        Provider::read_events(&self.world, scope, after, through, filter, observer, limit)
    }
    fn validate(&self, intent: &nexus::Intent) -> nexus::Result<nexus::provider::ValidationResult> {
        Provider::validate(&self.world, intent)
    }
    fn submit(&mut self, intent: &nexus::Intent) -> nexus::Result<nexus::Receipt> {
        let mut f = self.faults.borrow_mut();
        if take(&mut f.submits) {
            f.failed.push(format!("submit {}", intent.operation_id));
            return Err(down("submit"));
        }
        f.taken.push(intent.operation_id.clone());
        drop(f);
        Provider::submit(&mut self.world, intent)
    }
    fn status(&self, operation_id: &str) -> nexus::Result<nexus::Receipt> {
        Provider::status(&self.world, operation_id)
    }
    fn cancel(&mut self, operation_id: &str, reason: &str) -> nexus::Result<nexus::Receipt> {
        self.faults.borrow_mut().cancelled.push(operation_id.to_string());
        Provider::cancel(&mut self.world, operation_id, reason)
    }
}

impl nexus::Advance for FaultyWorld {
    fn advance_to(&mut self, target: Tick, budget: usize) -> nexus::Result<nexus::Frontier> {
        {
            let mut f = self.faults.borrow_mut();
            if f.advances > 0 {
                f.advances -= 1;
                f.failed.push(format!("advance to {target}"));
                return Err(down("advance"));
            }
        }
        let frontier = nexus::Advance::advance_to(&mut self.world, target, budget)?;
        let mut f = self.faults.borrow_mut();
        if let Some(armed) = f.reads_after_commit.take() {
            f.reads = Some(armed);
        }
        Ok(frontier)
    }
}

impl nexus::Checkpoint for FaultyWorld {
    fn state_hash(&self) -> String {
        nexus::Checkpoint::state_hash(&self.world)
    }
    fn export_checkpoint(&self) -> nexus::Result<Value> {
        nexus::Checkpoint::export_checkpoint(&self.world)
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> nexus::Result<()> {
        nexus::Checkpoint::restore_checkpoint(&mut self.world, checkpoint)
    }
}

impl HostWorld for FaultyWorld {}

/// The reference session over EDICT's world behind the fault-injecting wrapper.
fn open_faulty() -> (Session, Rc<RefCell<Faults>>) {
    let mut pkg = edict::WorldPackage::from_value(&json::parse(&std::fs::read_to_string(format!("{EXPORT}/{WORLD_ID}.edictpack.json")).unwrap()).unwrap()).unwrap();
    pkg.seed = 1;
    let faults = Rc::new(RefCell::new(Faults::default()));
    let world = FaultyWorld { world: pkg.instantiate(false).unwrap(), faults: faults.clone() };
    let mut s = Session::open(EXPORT, WORLD_ID, 1, Some(Box::new(world)), &[CHECK.to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();
    (s, faults)
}

/// Each committed world event's operation and type, in order: an operation committed twice, or a leg of one without the
/// others, shows here.
fn committed(s: &Session) -> Vec<(String, String)> {
    world_events(s).iter().map(|e| (text(e, "correlation_id"), text(e, "type"))).collect()
}

/// SYS-08, second sentence: "Failure injection at barriers leaves no partial commitments."
///
/// The reference run over EDICT's world behind a wrapper that fails where the test asks, one fault a run.
///
/// - B4: after the world has committed a tick, the composition's read of it fails. The tick stands whole at the world
///   (exactly the uninterrupted tick's events, no more, no fewer) with the agency's decisions committed beside it, and
///   the narrative is as it was; stepped again, the run is the uninterrupted one at every tick to 10 (report, state hashes, journals, balances).
/// - B3: the world's advance fails with the host's commands, the reserve's contraction and the agency's intents
///   queued; or the world takes the tick's first intent and refuses the second. The tick fails; every intent the world
///   took in it is cancelled; nothing of the tick is committed (the events, the balances); the world did not advance;
///   the agency and the narrative are as they were before the tick (their state hashes). The composition cancels each
///   under NEXUS's withdraw reason (`nexus::contract::WITHDRAW_REASON`, "tick aborted"): the world answers it
///   `cancelled` and forgets it, so the operation id is free again. Stepped again, the agency, its decisions restored
///   (I-08), offers each withdrawn operation again under the same id, and the world takes it as a new operation (NEXUS
///   §9: a duplicate is answered from its receipt; a withdrawn operation has none). The retried tick is the
///   uninterrupted run's tick (its report, the events committed and the balances), and so is every tick after it to 10,
///   with each withdrawn operation committed once. To tick 10, nothing is committed twice, each transfer is committed
///   with all its legs or none, and the conserved total holds.
/// - B5: the narrative's read fails at the tick the response is committed. The development evaluates nothing that
///   tick and asks the world for its change once, a tick later.
#[test]
fn sys08_failure_injection_at_barriers_leaves_no_partial_commitment() {
    // The uninterrupted run over the same wrapper, no fault armed; the wrapper changes nothing.
    let (mut u, _) = open_faulty();
    let mut steady = BTreeMap::new();
    while u.tick() < 10 {
        let t = u.tick() + 1;
        checkpoint_inputs(&mut u, t);
        let r = u.step_tick(t, 1000).unwrap();
        steady.insert(t, boundary(&u, &r));
    }
    let mut plain = open();
    while plain.tick() < 10 {
        let t = plain.tick() + 1;
        checkpoint_inputs(&mut plain, t);
        plain.step_tick(t, 1000).unwrap();
    }
    assert_eq!(u.state_hashes(), plain.state_hashes(), "the wrapper passes every call to EDICT's world unchanged");
    let events_of = |b: &(Value, Value, Vec<Value>, Vec<Value>, BTreeMap<String, i64>)| b.3.iter().map(|e| (text(e, "correlation_id"), text(e, "type"))).collect::<Vec<_>>();

    // B4: the read after the commit.
    let (mut s, faults) = open_faulty();
    while s.tick() < 10 {
        let t = s.tick() + 1;
        checkpoint_inputs(&mut s, t);
        if t == 7 {
            faults.borrow_mut().reads_after_commit = Some((0, 1));
            let before = s.state_hashes();
            let err = s.step_tick(t, 1000).err().expect("the failed read fails the tick");
            assert_eq!(err.code, ErrorCode::ProviderUnavailable, "{err}");
            // NEXUS's composition: "An error from then on (the commit, B4, B5, B6) returns with the record committed and
            // the agency not aborted: the world's tick stands." The agency's decisions are committed with the world's
            // tick; it has not been shown the tick, and the narrative has not evaluated it.
            assert_eq!(s.state_hashes().get("narrative"), before.get("narrative"), "the narrative is as it was before the tick");
            assert_eq!(s.world_frontier().unwrap().tick, t, "the world's commit stands whole");
            assert_eq!(committed(&s), events_of(&steady[&t]), "exactly the uninterrupted tick's events are committed, no more, no fewer");
        }
        let r = s.step_tick(t, 1000).unwrap();
        let mut now = boundary(&s, &r);
        let mut then = steady[&t].clone();
        if t == 7 {
            // The decisions went out and were committed in the attempt whose read failed. The report of the retry
            // does not list them again; everything else it says is the uninterrupted tick's.
            for (report, offered) in [(&mut now.0, 0), (&mut then.0, 2)] {
                let Value::Map(m) = report else { panic!("a report is a map") };
                let submitted = m.insert("submitted".into(), Value::Null).unwrap();
                assert_eq!(submitted.as_list().map(<[Value]>::len), Some(offered), "{submitted:?}");
            }
        }
        assert_eq!(now, then, "tick {t}: the run is the uninterrupted one: {:?}", difference(&now.0, &then.0, "report"));
    }
    assert_eq!(faults.borrow().failed.len(), 1, "the fault fired: {:?}", faults.borrow().failed);

    // B3: the advance fails at the alert's tick; the world refuses the second intent of the first tick.
    for (at, fault) in [(4, "advance"), (2, "submit")] {
        let (mut s, faults) = open_faulty();
        while s.tick() < 10 {
            let t = s.tick() + 1;
            checkpoint_inputs(&mut s, t);
            if t != at {
                s.step_tick(t, 1000).unwrap();
                continue;
            }
            match fault {
                "advance" => faults.borrow_mut().advances = 1,
                _ => faults.borrow_mut().submits = Some((1, 1)),
            }
            let before = (s.state_hashes(), committed(&s), balances(&s), faults.borrow().taken.len());
            let err = s.step_tick(t, 1000).err().unwrap_or_else(|| panic!("the {fault} fault fails tick {t}"));
            assert_eq!(err.code, ErrorCode::ProviderUnavailable, "{err}");
            let f = faults.borrow();
            let taken: Vec<String> = f.taken[before.3..].to_vec();
            assert!(!taken.is_empty(), "{fault}: the world took the agency's intents before the fault: {:?}", f.taken);
            assert_eq!(f.cancelled, taken, "{fault}: every intent the world took in the tick is cancelled");
            assert_eq!(f.failed.len(), 1, "{:?}", f.failed);
            drop(f);
            let hashes = s.state_hashes();
            assert_eq!((hashes.get("agency"), hashes.get("narrative")), (before.0.get("agency"), before.0.get("narrative")), "{fault}: the agency and the narrative are as they were before the tick");
            assert_eq!((committed(&s), balances(&s)), (before.1, before.2), "{fault}: nothing of the tick is committed");
            assert_eq!(s.world_frontier().unwrap().tick, t - 1, "{fault}: the world did not advance");

            let r = s.step_tick(t, 1000).unwrap();
            let cancelled = faults.borrow().cancelled.clone();
            let now = boundary(&s, &r);
            assert_eq!((&now.0, &now.3, &now.4), (&steady[&t].0, &steady[&t].3, &steady[&t].4), "{fault}: the retried tick {t} is the uninterrupted run's (report, events committed, balances): {:?}", difference(&now.0, &steady[&t].0, "report"));
            let offered: Vec<String> = list(&r, "submitted").iter().map(|x| text(x.get("receipt").unwrap(), "operation_id")).filter(|op| cancelled.contains(op)).collect();
            assert_eq!(offered.len(), cancelled.len(), "{fault}: the agency offers each withdrawn operation again under its id: {offered:?} / {cancelled:?}");
            for op in &cancelled {
                let x = list(&r, "submitted").iter().find(|x| &text(x.get("receipt").unwrap(), "operation_id") == op).cloned().unwrap();
                assert_ne!(text(x.get("receipt").unwrap(), "message"), "tick aborted", "{fault}: {op} offered again is a new operation, not the withdrawn one's receipt: {x:?}");
            }
            // m1's work at the retried tick, the work the fault aborted, is committed once.
            let m1_work: Vec<String> = acts(&steady[&t].0).into_iter().filter(|a| a.actor == "individual:m1" && a.status == "completed").map(|a| a.id).collect();
            if fault == "advance" {
                assert!(!m1_work.is_empty(), "{fault}: m1 works at tick {t} in the uninterrupted run: {:?}", acts(&steady[&t].0).iter().map(|a| (&a.actor, &a.action, &a.status)).collect::<Vec<_>>());
                assert!(m1_work.iter().all(|op| cancelled.contains(op)), "{fault}: and that work was aborted with the tick: {m1_work:?} / {cancelled:?}");
            }
            let of_op = |events: &[(String, String)], op: &str| events.iter().filter(|(c, _)| c == op).cloned().collect::<Vec<_>>();
            for op in &m1_work {
                let mine = of_op(&committed(&s), op);
                assert_eq!(mine, of_op(&events_of(&steady[&t]), op), "{fault}: m1's work {op} commits what it commits in the uninterrupted run");
                assert!(!mine.is_empty() && mine.iter().collect::<BTreeSet<_>>().len() == mine.len(), "{fault}: once, each of its events once: {mine:?}");
            }
            // From the retried tick on, the run is the uninterrupted one.
            while s.tick() < 10 {
                let t = s.tick() + 1;
                checkpoint_inputs(&mut s, t);
                let r = s.step_tick(t, 1000).unwrap();
                let now = boundary(&s, &r);
                assert_eq!((&now.0, &now.3, &now.4), (&steady[&t].0, &steady[&t].3, &steady[&t].4), "{fault}: tick {t} after the retry is the uninterrupted run's: {:?}", difference(&now.0, &steady[&t].0, "report"));
            }
            for op in &m1_work {
                assert_eq!(of_op(&committed(&s), op), of_op(&events_of(&steady[&10]), op), "{fault}: m1's work {op} is committed once to tick 10, as in the uninterrupted run");
            }
        }
        let mut ops: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut legs: BTreeMap<String, usize> = BTreeMap::new();
        for (op, ty) in committed(&s).into_iter().filter(|(op, _)| !op.is_empty()) {
            if ty == "resource.transferred" {
                *legs.entry(op).or_default() += 1;
            } else {
                *ops.entry((op, ty)).or_default() += 1;
            }
        }
        assert!(ops.values().all(|n| *n == 1), "{fault}: every operation committed once: {ops:?}");
        let mut counts: Vec<usize> = legs.values().copied().collect();
        counts.sort();
        assert_eq!(counts, [1, 3, 3], "{fault}: each transfer committed once, with all its legs (the contraction, the expansion, the tick-9 transfer): {legs:?}");
        assert_eq!(balances(&s).values().sum::<i64>(), 21, "{fault}: the conserved total holds");
    }

    // B5: the narrative's read fails at the tick the response is committed.
    let (mut n, faults) = open_faulty();
    let mut reports = BTreeMap::new();
    while n.tick() < 10 {
        let t = n.tick() + 1;
        checkpoint_inputs(&mut n, t);
        if t == 5 {
            faults.borrow_mut().reads_after_commit = Some((1, 1));
        }
        reports.insert(t, n.step_tick(t, 1000).unwrap());
    }
    assert_eq!(faults.borrow().failed.len(), 1, "{:?}", faults.borrow().failed);
    assert_eq!(epoch_events(&reports[&5]), 0, "the narrative read nothing at tick 5");
    // The ticks at which the development sent a request to the world (a routed entry with its `outcome`; the world's
    // answer comes back in a later tick's `routed_requests` with its `status`).
    let routed = |r: &BTreeMap<Tick, Value>| r.iter().filter(|(_, x)| list(x, "routed_requests").iter().any(|q| q.get("outcome").is_some())).map(|(t, _)| *t).collect::<Vec<_>>();
    let steady_reports: BTreeMap<Tick, Value> = steady.iter().map(|(t, b)| (*t, b.0.clone())).collect();
    assert_eq!(routed(&steady_reports), [5], "uninterrupted, the development asks at the response's tick");
    assert_eq!(routed(&reports), [6], "after the failed read, it evaluated nothing at tick 5 and asks once, at tick 6");
    let checks = |s: &Session| committed(s).iter().filter(|(op, _)| op.contains(":request:")).count();
    assert_eq!((checks(&n), checks(&u)), (1, 1), "the change is committed once in each run");
    assert_eq!(attr(&n, "site:north", "checked"), Value::Bool(true));
}

fn epoch_events(r: &Value) -> i64 {
    r.get("narrative_epoch").and_then(|e| e.get("events_processed")).and_then(Value::as_int).unwrap_or(-1)
}

// ======================================================================================================= SYS-09

/// The heap the test process holds, and the most it has held since the last `reset_peak` (SYS-09's memory measure;
/// in a run of the ignored tests alone, the workload's).
struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let now = HELD.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        HELD.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            if new_size >= layout.size() {
                let now = HELD.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size - layout.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                HELD.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        p
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The SYS-09 reference workload: the reference fixture over 500 ticks (2 to 501), one tick a step, budget 1000, with
/// the host's inputs recurring so that every part keeps working: before each tick `t`, when `t mod 20` is 4 an alert at
/// a site (north and south in turn: the world's attribute and the witnessed event at place A), when it is 10 both
/// sites pending again (the world's attribute and the public `example:reopen`: the lead believes them pending and the
/// crew directs members to them); when `t mod 10` is 3 the reserve contracted (exact
/// preservation, r1 protected) and when it is 7 expanded (seed `t`). Returns each tick's step time in microseconds, the
/// changes of representation completed, the responses and the work committed, and the session.
fn sys09_workload() -> (Vec<u128>, usize, usize, usize, Session) {
    let mut s = open();
    let (mut times, mut completed, mut responses, mut work) = (Vec::new(), 0, 0, 0);
    while s.tick() < 501 {
        let t = s.tick() + 1;
        let site = if (t / 20) % 2 == 0 { "site:north" } else { "site:south" };
        match t % 20 {
            4 => {
                cmd(&mut s, &format!(r#"{{"type":"core:set_attr","params":{{"entity":"{site}","key":"alert","value":true}}}}"#));
                cmd(&mut s, &format!(r#"{{"type":"core:emit","params":{{"event_type":"example:alert","payload":{{"place":"place:a","site":"{site}"}}}}}}"#));
            }
            10 => {
                for x in ["site:north", "site:south"] {
                    cmd(&mut s, &format!(r#"{{"type":"core:set_attr","params":{{"entity":"{x}","key":"pending","value":true}}}}"#));
                    cmd(&mut s, &format!(r#"{{"type":"core:emit","params":{{"event_type":"example:reopen","payload":{{"site":"{x}"}}}}}}"#));
                }
            }
            _ => {}
        }
        match t % 10 {
            3 => {
                s.contract_cohort(&contraction("exact_preservation")).unwrap();
            }
            7 => {
                s.expand_cohort(&json::parse(&format!(r#"{{"cohort":"{COHORT}","seed":{t}}}"#)).unwrap()).unwrap();
            }
            _ => {}
        }
        let started = Instant::now();
        let r = s.step_tick(t, 1000).unwrap();
        times.push(started.elapsed().as_micros());
        completed += transitions(&r).iter().filter(|x| x.1 == "completed").count();
        responses += of_type(list(&r, "world_events"), "example:respond").len();
        work += of_type(list(&r, "world_events"), "example:work").len();
    }
    (times, completed, responses, work, s)
}

/// SYS-09's budget (`BUDGETS.md`, `## SYS-09`): 1.5 times the baseline measured in release on the lane's machine
/// (median 6,525 µs, 95th percentile 12,117 µs, worst 18,179 µs, peak heap 20,273,289 bytes; the specification gives
/// no number).
const SYS09_MEDIAN_US: u128 = 9_788;
const SYS09_P95_US: u128 = 18_176;
const SYS09_WORST_US: u128 = 27_269;
const SYS09_PEAK_BYTES: usize = 30_409_934;

/// SYS-09: "The reference workload meets approved resource and latency budgets."
///
/// The reference workload (`sys09_workload`) in release: the median, 95th-percentile and worst tick and the peak heap
/// of the process are within the budget recorded in `BUDGETS.md` under `## SYS-09`. The run is checked to have done
/// its work (every change of representation completed, each alert answered, the conserved total kept), so a budget
/// is not met by a run that did less. Ignored by default; run by
/// `cargo test --release --all-features --test system_acceptance -- --ignored --nocapture`.
#[test]
#[ignore = "release budget: cargo test --release --all-features --test system_acceptance -- --ignored --nocapture"]
fn sys09_the_reference_workload_meets_its_latency_and_memory_budget() {
    assert!(!cfg!(debug_assertions), "SYS-09's budget is for the release build");
    PEAK.store(HELD.load(Ordering::Relaxed), Ordering::Relaxed);
    let before = HELD.load(Ordering::Relaxed);
    let (mut times, completed, responses, work, s) = sys09_workload();
    let peak = PEAK.load(Ordering::Relaxed);
    let held = HELD.load(Ordering::Relaxed);
    assert_eq!(times.len(), 500);
    assert_eq!(completed, 100, "50 contractions and 50 expansions completed");
    assert_eq!(responses, 25, "each of the 25 alerts answered once");
    assert!(work >= 50, "both reopened sites worked in each of the 25 reopenings: {work}");
    assert_eq!(balances(&s).values().sum::<i64>(), 21, "the conserved total kept");
    let save = json::encode(&s.save().unwrap()).len();
    let total: u128 = times.iter().sum();
    times.sort();
    let (median, p95, worst) = (times[times.len() / 2], times[times.len() * 95 / 100], times[times.len() - 1]);
    println!(
        "SYS-09 ticks {} total {total} us; median {median} us, p95 {p95} us, worst {worst} us; peak heap {peak} bytes (at start {before}, at end {held}); save {save} bytes; world events {}; changes of representation {completed}, responses {responses}, work {work}",
        times.len(),
        world_events(&s).len()
    );
    assert!(median <= SYS09_MEDIAN_US, "median {median} us over the budget {SYS09_MEDIAN_US} us");
    assert!(p95 <= SYS09_P95_US, "95th percentile {p95} us over the budget {SYS09_P95_US} us");
    assert!(worst <= SYS09_WORST_US, "worst tick {worst} us over the budget {SYS09_WORST_US} us");
    assert!(peak <= SYS09_PEAK_BYTES, "peak heap {peak} bytes over the budget {SYS09_PEAK_BYTES} bytes");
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
    // The folder is what `scribe export` writes today, file for file: the import lock under its one name, `cng.lock`
    // (SCRIBE 4 and 16 step 1; scribe 25a4153), and no copy under the old one (rule 2).
    let expected: Vec<String> = ["blackaxiom.manifest.json", "cng.lock", &format!("{WORLD_ID}.actorbindings.json"), &format!("{WORLD_ID}.animuspack.json"), &format!("{WORLD_ID}.cngb"), &format!("{WORLD_ID}.cngpack.json"), &format!("{WORLD_ID}.edictpack.json"), &format!("{WORLD_ID}.symbols.json")].iter().map(|f| f.to_string()).collect();
    assert_eq!(files, expected, "the export's files are SCRIBE's, the lock named cng.lock and no blackaxiom.lock.json");
    let read = |name: &str| json::parse(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap();
    let lock = read("cng.lock");
    assert_eq!((text(&lock, "package"), lock.get("packages")), ("example:reference".to_string(), Some(&Value::List(Vec::new()))), "the lock pins the package and its imports (none): {lock:?}");

    // NEXUS: the manifest, each definition's hash, the vocabulary.
    let manifest = read("blackaxiom.manifest.json");
    let defs = manifest.get("definitions").and_then(Value::as_map).unwrap().clone();
    assert_eq!(defs.keys().map(|k| k.to_string()).collect::<BTreeSet<_>>(), BTreeSet::from([format!("{WORLD_ID}.actorbindings.json"), format!("{WORLD_ID}.animuspack.json"), format!("{WORLD_ID}.cngpack.json"), format!("{WORLD_ID}.edictpack.json"), format!("{WORLD_ID}.symbols.json")]));
    let parsed = nexus::content::ContentManifest::from_value(&manifest).unwrap();
    let pack_id = parsed.pack_id.clone();
    assert_eq!(pack_id, "example:reference");
    let mut registry = nexus::content::ContentRegistry::new();
    registry.add(parsed).unwrap();
    assert_eq!(registry.resolve().unwrap().len(), 1, "no dependency left unresolved");
    let mut contents: BTreeMap<nexus::Text, Value> = BTreeMap::new();
    for name in defs.keys() {
        contents.insert(name.clone(), read(name));
    }
    registry.validate_definitions(&pack_id, &contents).unwrap();
    let mut tampered = contents.clone();
    tampered.insert(format!("{WORLD_ID}.edictpack.json").into(), Value::map([("changed", true.into())]));
    assert_eq!(registry.validate_definitions(&pack_id, &tampered).unwrap_err().code, ErrorCode::InvalidSchema, "the manifest pins each file");
    let symbols = read(&format!("{WORLD_ID}.symbols.json"));
    assert_eq!(text(&symbols, "format"), "blackaxiom.symbols");
    let mut vocabulary = nexus::vocabulary::Vocabulary::new();
    vocabulary.add_file(&symbols).unwrap();
    use nexus::vocabulary::SymbolKind;
    for (kind, name) in [
        (SymbolKind::Event, "example:work"),
        (SymbolKind::Event, "example:alert"),
        (SymbolKind::Action, "action:respond"),
        (SymbolKind::Resource, "example:credit"),
        (SymbolKind::Predicate, "directed_to"),
        (SymbolKind::EntityType, "example:site"),
        (SymbolKind::AuthorityScope, "example:rework_assigned_executes"),
    ] {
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

/// SYS-R04.T2 (NEXUS §8, §17; I-06):
/// `Session::query_as`, `Session::events_as`, and `Session::provider_events_as` enforce observer-scoped
/// access on player/client channels (refusing `Observer::unrestricted` and empty observer ids with
/// `NOT_AUTHORISED`) and never disclose concealed world facts, unwitnessed events, or confidential narrative
/// nodes/events to unauthorized observers, while disclosing them to observers carrying the required policy or
/// witness identity.
#[test]
fn sys_r04_t2_observer_scoped_session_queries_and_journals_never_disclose_restricted_state() {
    // Prepare a temp copy of the reference export with a confidential narrative node beside a public node.
    let dir = std::env::temp_dir().join("ba-sys-r04-t2-observer-scope");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(EXPORT).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
        }
    }
    let mut cng = json::parse(&std::fs::read_to_string(dir.join("reference.cngpack.json")).unwrap()).unwrap();
    let secret_graph = json::parse(
        r#"{
          "arcs": ["main"], "edges": [], "obligations": [], "roles": [], "version": 1,
          "nodes": [
            {
              "arc_id": "main", "id": "example:secret_plot", "kind": "narrative", "priority": 10, "roles": [],
              "visibility_policy": "policy:council_only",
              "eligibility": {"op": "lit", "value": "true"},
              "start_effects": [],
              "outcomes": [{"id": "plotted", "order": 1, "when": {"op": "lit", "value": "true"}, "effects": []}]
            },
            {
              "arc_id": "main", "id": "example:public_notice", "kind": "narrative", "priority": 5, "roles": [],
              "visibility_policy": "public",
              "eligibility": {"op": "lit", "value": "true"},
              "start_effects": [],
              "outcomes": [{"id": "posted", "order": 1, "when": {"op": "lit", "value": "true"}, "effects": []}]
            }
          ]
        }"#,
    )
    .unwrap();
    if let Value::Map(ref mut m) = cng {
        if let Some(Value::Map(ref mut graphs)) = m.get_mut("graphs") {
            graphs.insert("example:classified".into(), secret_graph);
        }
    }
    std::fs::write(dir.join("reference.cngpack.json"), json::encode(&cng)).unwrap();

    let dir_str = dir.to_str().unwrap();
    let mut s = Session::open(
        dir_str,
        "reference",
        1,
        None,
        &["example:check".into(), "example:classified".into()],
    )
    .unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();

    // Assert a public fact and a concealed fact, and raise the witnessed alert at ALERT_AT.
    s.submit(&json::parse(r#"{"id":"host:pub_fact","type":"core:assert_fact","params":{"id":"fact:public_bulletin","subject":"site:north","predicate":"bulletin","value":"open","visibility":"public"}}"#).unwrap()).unwrap();
    s.submit(&json::parse(r#"{"id":"host:sec_fact","type":"core:assert_fact","params":{"id":"fact:secret_vault","subject":"site:north","predicate":"vault_code","value":"alpha-9","visibility":"policy:secret_fact"}}"#).unwrap()).unwrap();
    while s.tick() < 7 {
        let t = s.tick() + 1;
        inputs(&mut s, t, Alert::Raised);
        s.step_tick(t, 1000).unwrap();
    }

    // 1. Player/client scoped surface refuses unrestricted or empty observers (NEXUS §8, §17).
    let unrestricted = Observer::unrestricted("host:game");
    let empty_id = Observer::scoped("", &[]);
    assert_eq!(s.query_as("world", &Value::map([("kind", "facts".into())]), &unrestricted).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.events_as(0, 1000, &unrestricted).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.provider_events_as("narrative", 0, 1000, &unrestricted).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.query_as("world", &Value::map([("kind", "facts".into())]), &empty_id).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.events_as(0, 1000, &empty_id).unwrap_err().code, ErrorCode::NotAuthorised);

    // 2. Concealed world facts: unauthorized observer never sees `fact:secret_vault`; authorized observer does.
    let outsider = Observer::scoped("player:outsider", &[]);
    let secret_reader = Observer::scoped("player:insider", &["policy:secret_fact"]);
    let facts_query = Value::map([("kind", "facts".into()), ("subject", "site:north".into())]);
    let outsider_facts = json::encode(&s.query_as("world", &facts_query, &outsider).unwrap());
    let insider_facts = json::encode(&s.query_as("world", &facts_query, &secret_reader).unwrap());
    assert!(outsider_facts.contains("public_bulletin") || outsider_facts.contains("bulletin"), "public fact visible: {outsider_facts}");
    assert!(!outsider_facts.contains("vault_code") && !outsider_facts.contains("alpha-9"), "concealed fact leaked to outsider: {outsider_facts}");
    assert!(insider_facts.contains("vault_code") && insider_facts.contains("alpha-9"), "concealed fact visible to authorized observer: {insider_facts}");

    // 3. Witnessed world events: w1 witnessed `example:alert`, w2 did not.
    let w1_events = s.events_as(0, 10_000, &Observer::scoped("individual:w1", &[])).unwrap();
    let w2_events = s.events_as(0, 10_000, &Observer::scoped("individual:w2", &[])).unwrap();
    let alert_ids = |page: &Value| -> Vec<String> {
        page.get("events").and_then(Value::as_list).unwrap().iter()
            .filter(|e| e.get("type").and_then(Value::as_str) == Some("example:alert"))
            .filter_map(|e| e.get("event_id").and_then(Value::as_str).map(str::to_string))
            .collect()
    };
    assert_eq!(alert_ids(&w1_events).len(), 1, "witness w1 reads example:alert via Session::events_as");
    assert!(alert_ids(&w2_events).is_empty(), "non-witness w2 never sees example:alert via Session::events_as");
    assert_eq!(
        w1_events.get("next_cursor"),
        w2_events.get("next_cursor"),
        "filtered cursor advances identically without false gap"
    );

    // 4. Confidential narrative nodes & narrative journal events: hidden from outsider, visible to council.
    let council = Observer::scoped("player:council", &["policy:council_only"]);
    let outsider_narr_state = json::encode(&s.query_as("narrative", &Value::Null, &outsider).unwrap());
    let council_narr_state = json::encode(&s.query_as("narrative", &Value::Null, &council).unwrap());
    assert!(outsider_narr_state.contains("example:public_notice"), "public narrative node visible: {outsider_narr_state}");
    assert!(!outsider_narr_state.contains("example:secret_plot"), "confidential narrative node leaked in query_as: {outsider_narr_state}");
    assert!(council_narr_state.contains("example:secret_plot"), "confidential narrative node visible to council: {council_narr_state}");

    let outsider_narr_events = json::encode(&s.provider_events_as("narrative", 0, 10_000, &outsider).unwrap());
    let council_narr_events = json::encode(&s.provider_events_as("narrative", 0, 10_000, &council).unwrap());
    assert!(outsider_narr_events.contains("posted"), "public narrative events visible: {outsider_narr_events}");
    assert!(
        !outsider_narr_events.contains("plotted")
            && !outsider_narr_events.contains("policy:council_only")
            && !outsider_narr_events.contains("example:secret_plot"),
        "confidential narrative events leaked in provider_events_as: {outsider_narr_events}"
    );
    assert!(
        council_narr_events.contains("plotted") && council_narr_events.contains("policy:council_only"),
        "confidential narrative events visible to council: {council_narr_events}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// NX-R01.T3 (NEXUS §5, §10, §11, §14, §20):
/// End-to-end causal (`cause_event_ids`) and correlation (`correlation_id`) trace through `Session`:
/// world event (`example:alert`) -> agency decision (`goal.selected`/`plan.generated`/`intent.dispatched`) ->
/// committed world action (`example:respond`) -> narrative epoch/request (`example:rework_assigned` &
/// `example:alert_brief`) -> coordinator journal (`tick_committed`, `receipt_delivered`, `request_routed`,
/// `request_answered`) -> presentation acknowledgment (`core:acknowledge_disclosure` / `disclosure.acknowledged`).
#[test]
fn nx_r01_t3_end_to_end_correlation_and_causal_references_trace_across_world_agency_narrative_coordinator_and_presentation() {
    let dir = std::env::temp_dir().join("ba-nx-r01-t3-causal-trace");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(EXPORT).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
        }
    }
    let mut cng = json::parse(&std::fs::read_to_string(dir.join("reference.cngpack.json")).unwrap()).unwrap();
    let brief_graph = json::parse(
        r#"{
          "arcs": ["main"], "edges": [], "obligations": [], "roles": [], "version": 1,
          "nodes": [
            {
              "arc_id": "main", "id": "example:brief_alert", "kind": "disclose", "priority": 10, "roles": [],
              "eligibility": {"op": "event_matched", "event_type": "example:respond", "scope": "global", "consume": "brief_scope"},
              "start_effects": [{"type": "request_disclosure", "audience": "audience:command", "content": "example:respond_brief", "parameters": {}}],
              "outcomes": [{"id": "briefed", "order": 1, "when": {"op": "request_result_is", "value": "completed"}, "effects": []}]
            }
          ]
        }"#,
    )
    .unwrap();
    if let Value::Map(ref mut m) = cng {
        if let Some(Value::Map(ref mut graphs)) = m.get_mut("graphs") {
            graphs.insert("example:alert_brief".into(), brief_graph);
        }
    }
    std::fs::write(dir.join("reference.cngpack.json"), json::encode(&cng)).unwrap();

    let dir_str = dir.to_str().unwrap();
    let mut s = Session::open(
        dir_str,
        "reference",
        1,
        None,
        &["example:check".into(), "example:rework_assigned".into(), "example:alert_brief".into()],
    )
    .unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.register_oracle_provider(ORACLE).unwrap();

    let mut reports = BTreeMap::new();
    while s.tick() < 8 {
        let t = s.tick() + 1;
        if t == ALERT_AT {
            cmd(&mut s, r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"pending","value":true}}"#);
        }
        inputs(&mut s, t, Alert::Raised);
        reports.insert(t, s.step_tick(t, 1000).unwrap());
    }

    let causes_of = |ev: &Value| -> Vec<String> {
        ev.get("cause_event_ids")
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };

    // 1. World event: `example:alert`.
    let world_evs = list(&s.provider_events("world", 0, 10_000).unwrap(), "events").to_vec();
    let alert_ev = world_evs
        .iter()
        .find(|e| text(e, "type") == "example:alert")
        .expect("committed example:alert event");
    let alert_event_id = text(alert_ev, "event_id");
    assert!(!alert_event_id.is_empty());
    assert!(!text(alert_ev, "correlation_id").is_empty(), "world alert event carries correlation_id");

    // 2. Agency decision journal: `agent:w1` decision events (`plan.generated` / `plan.grounded`) carry
    //    non-empty correlation_id and cause_event_ids linking back to `alert_event_id`.
    let agency_evs = list(&s.provider_events("agency", 0, 10_000).unwrap(), "events").to_vec();
    let w1_planned = agency_evs
        .iter()
        .find(|e| text(e, "actor_id") == "agent:w1" && text(e, "type") == "plan.generated")
        .expect("agent:w1 plan.generated in agency journal");
    assert!(!text(w1_planned, "correlation_id").is_empty(), "agency plan.generated carries correlation_id");
    let w1_causes_all: Vec<String> = agency_evs
        .iter()
        .filter(|e| text(e, "actor_id") == "agent:w1")
        .flat_map(causes_of)
        .collect();
    assert!(
        w1_causes_all.iter().any(|c| c == &alert_event_id),
        "agency decision journal must trace cause_event_ids back to {alert_event_id}: {w1_causes_all:?}"
    );

    // 3. Committed world action: `example:respond` correlated to the agency's dispatched intent id.
    let respond_ev = world_evs
        .iter()
        .find(|e| text(e, "type") == "example:respond")
        .expect("committed example:respond event");
    let respond_event_id = text(respond_ev, "event_id");
    let respond_intent_id = text(respond_ev, "correlation_id");
    assert!(!respond_intent_id.is_empty(), "committed world action retains agency intent correlation_id");
    assert!(
        all_acts(&reports).iter().any(|(_, a)| a.id == respond_intent_id && a.action == "example:respond"),
        "world event correlation_id matches submitted agency intent id"
    );

    // 4. Coordinator journal via `Session::provider_events("coordinator", ...)`:
    //    `tick_committed` and `receipt_delivered` carry agency causal refs & correlation_id,
    //    `request_routed` and `request_answered` trace narrative request correlation_id and committed world events.
    let coord_evs = list(&s.provider_events("coordinator", 0, 10_000).unwrap(), "events").to_vec();
    let respond_tick = respond_ev.get("tick").and_then(Value::as_int).unwrap();
    let tick_commit = coord_evs
        .iter()
        .find(|e| text(e, "type") == "coordinator.tick_committed" && e.get("tick").and_then(Value::as_int) == Some(respond_tick))
        .expect("coordinator.tick_committed for respond tick");
    assert!(
        !causes_of(tick_commit).is_empty(),
        "coordinator.tick_committed must carry agency intent cause_event_ids: {tick_commit:?}"
    );
    let receipt_deliv = coord_evs
        .iter()
        .find(|e| {
            text(e, "type") == "coordinator.receipt_delivered"
                && e.get("payload").and_then(|p| p.get("operation_id")).and_then(Value::as_str) == Some(respond_intent_id.as_str())
        })
        .expect("coordinator.receipt_delivered for respond intent");
    assert!(!text(receipt_deliv, "correlation_id").is_empty(), "receipt_delivered retains correlation_id");
    assert!(!causes_of(receipt_deliv).is_empty(), "receipt_delivered retains cause_event_ids: {receipt_deliv:?}");

    let req_routed = coord_evs
        .iter()
        .find(|e| text(e, "type") == "coordinator.request_routed")
        .expect("coordinator.request_routed for narrative world request");
    let routed_corr = text(req_routed, "correlation_id");
    let routed_op_id = req_routed
        .get("payload")
        .and_then(|p| p.get("operation_id"))
        .and_then(Value::as_str)
        .expect("request_routed carries operation_id")
        .to_string();
    assert!(!routed_corr.is_empty(), "request_routed carries correlation_id");
    let req_answered = coord_evs
        .iter()
        .find(|e| text(e, "type") == "coordinator.request_answered" && text(e, "correlation_id") == routed_corr)
        .expect("coordinator.request_answered matching routed correlation_id");
    let work_ev = world_evs
        .iter()
        .find(|e| text(e, "correlation_id") == routed_op_id)
        .expect("committed world event correlated to narrative request operation_id");
    let work_event_id = text(work_ev, "event_id");
    assert!(
        causes_of(req_answered).iter().any(|c| c == &work_event_id),
        "coordinator.request_answered must cite committed world event {work_event_id}: {req_answered:?}"
    );

    // 5. Narrative journal: occurrence & request events carry correlation_id and cause_event_ids citing `respond_event_id`.
    let narr_evs = list(&s.provider_events("narrative", 0, 10_000).unwrap(), "events").to_vec();
    assert!(
        narr_evs.iter().any(|e| !text(e, "correlation_id").is_empty() && causes_of(e).iter().any(|c| c == &respond_event_id)),
        "narrative journal must retain correlation_id and cite {respond_event_id} in cause_event_ids"
    );

    // 6. Presentation acknowledgment: acknowledge the disclosure request through Session::report_outcome and
    //    verify correlation_id and cause_event_ids on the presentation acknowledgment & narrative journal.
    let disc_req = s
        .host_requests()
        .as_list()
        .unwrap()
        .iter()
        .find(|r| text(r, "target_adapter") == "disclosure")
        .cloned()
        .expect("disclosure request emitted by example:alert_brief");
    let disc_req_id = text(&disc_req, "request_id");
    let disc_occ_id = text(&disc_req, "occurrence_id");
    let ack = s.report_outcome(&disc_req_id, true, "OK").unwrap();
    assert_eq!(text(&ack, "input"), "core:acknowledge_disclosure");
    assert!(!text(&ack, "correlation_id").is_empty(), "presentation acknowledgment must retain correlation_id: {ack:?}");
    assert!(!causes_of(&ack).is_empty(), "presentation acknowledgment must carry cause_event_ids: {ack:?}");

    let narr_evs_after = list(&s.provider_events("narrative", 0, 10_000).unwrap(), "events").to_vec();
    let disc_ack_ev = narr_evs_after
        .iter()
        .find(|e| text(e, "type") == "disclosure.acknowledged")
        .expect("disclosure.acknowledged in narrative journal");
    assert_eq!(text(disc_ack_ev, "correlation_id"), disc_occ_id, "disclosure.acknowledged correlates to occurrence");

    let _ = std::fs::remove_dir_all(&dir);
}

/// SYS-R03.T6 (NEXUS §7, §10, §13, §18, §19; AUTH-001, AUTH-005):
/// Running an integrated session (EDICT + ANIMUS + ORACLE + OMEN) across 5 distinct seeds (`[1, 7, 17, 42, 99]`)
/// with seeded `statistical_redistribution` cohort expansion, delegation, narrative developments, and mid-run
/// save/load preserves every system and domain invariant on every seed — resource conservation, protected
/// individual balance, non-negative balances, single-holder lease & decision-authority exclusivity, strictly
/// monotonic acyclic causal journals, valid SHA-256 state hashes, and per-seed save/load parity — without
/// requiring identical histories across distinct seeds.
#[test]
fn sys_r03_t6_multiple_session_seeds_preserve_all_system_and_domain_invariants() {
    let accounts = [
        "account:pool:reserve",
        "account:individual:r1",
        "account:individual:r2",
        "account:individual:r3",
    ];
    let balance = |s: &Session, acct: &str| -> i64 {
        let q = nexus::BalanceQuery { account: acct.into(), resource: CREDIT.into() }.to_value();
        let page = s.query("world", &q).unwrap();
        let item = page.get("items").and_then(Value::as_list).unwrap().first().unwrap();
        nexus::Balance::from_value(item).unwrap().balance
    };
    let total_credit = |s: &Session| -> i64 {
        accounts.iter().map(|a| balance(s, a)).sum()
    };
    let is_sha256 = |h: &str| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit());

    let assert_journals_monotonic_and_acyclic = |s: &Session, seed: u64| {
        for target in ["world", "agency", "narrative", "coordinator"] {
            let evs = list(&s.provider_events(target, 0, 100_000).unwrap(), "events").to_vec();
            let mut prev_seq = 0i64;
            let mut prev_tick = i64::MIN;
            for ev in &evs {
                let seq = ev.get("sequence").and_then(Value::as_int).unwrap_or(-1);
                let tick = ev.get("tick").and_then(Value::as_int).unwrap_or(-1);
                let eid = text(ev, "event_id");
                let ety = text(ev, "type");
                assert!(seq > prev_seq, "seed {seed} {target} journal sequence not strictly increasing: {seq} <= {prev_seq}");
                assert!(tick >= prev_tick, "seed {seed} {target} journal tick regressed: {tick} < {prev_tick}");
                assert!(!eid.is_empty() && !ety.is_empty(), "seed {seed} {target} event lacks id/type: {ev:?}");
                let causes: Vec<String> = ev
                    .get("cause_event_ids")
                    .and_then(Value::as_list)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                assert!(!causes.contains(&eid), "seed {seed} {target} self-causal cycle on {eid}");
                prev_seq = seq;
                prev_tick = tick;
            }
        }
    };

    let assert_authority_and_leases_exclusive = |s: &Session, seed: u64| {
        let kernel = s.animus_kernel().unwrap();
        let ownership = s.ownership();
        let grants = ownership.as_list().unwrap();
        for actor in kernel.agents.keys() {
            // Every active actor has at most one active execution lease with positive epoch.
            let lease = kernel.fidelity.leases.current(actor).expect("actor holds execution lease");
            assert!(lease.active && lease.epoch >= 1 && !lease.holder.is_empty(), "seed {seed} {actor}: invalid lease {lease:?}");
            // Decision authority exclusivity (AUTH-005): exactly one decision controller grant per actor.
            let dec_grants: Vec<&Value> = grants
                .iter()
                .filter(|g| {
                    g.get("family").and_then(Value::as_str) == Some(nexus::ownership::family::DECISIONS)
                        && g.get("authority").and_then(Value::as_str) == Some("decision")
                        && g.get("partition").and_then(Value::as_str) == Some(actor.as_str())
                })
                .collect();
            assert_eq!(dec_grants.len(), 1, "seed {seed} {actor}: expected 1 decision controller grant, got {dec_grants:?}");
        }
    };

    let seeds = [1u64, 7, 17, 42, 99];
    let mut distinct_world_hashes = BTreeSet::new();
    let mut distinct_allocations = BTreeSet::new();

    for seed in seeds {
        let mut s = Session::open(
            EXPORT,
            WORLD_ID,
            seed,
            None,
            &["example:check".into(), "example:rework_assigned".into()],
        )
        .unwrap();
        s.set_action_route("performs").unwrap();
        s.perceive_setup().unwrap();
        s.register_oracle_provider(ORACLE).unwrap();

        let initial_total = total_credit(&s);
        let initial_r1 = balance(&s, "account:individual:r1");
        assert!(initial_total > 0 && initial_r1 > 0);

        // Contract reserve cohort with statistical_redistribution protecting agent:r1.
        let c_req = json::parse(
            r#"{"cohort":"cohort:reserve","members":["agent:r1","agent:r2","agent:r3"],"account":"account:pool:reserve","resources":["example:credit"],"protected":["agent:r1"],"policy":"statistical_redistribution"}"#,
        )
        .unwrap();
        s.contract_cohort(&c_req).unwrap();

        // Step ticks 2..=5 (completing contraction, raising alert, running delegation & narrative).
        for t in 2..=5 {
            if t == ALERT_AT {
                cmd(&mut s, r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"pending","value":true}}"#);
            }
            inputs(&mut s, t, Alert::Raised);
            s.step_tick(t, 1000).unwrap();
            assert_eq!(total_credit(&s), initial_total, "seed {seed} tick {t}: credit conserved");
            for a in accounts {
                assert!(balance(&s, a) >= 0, "seed {seed} tick {t} {a}: non-negative balance");
            }
        }

        // Expand cohort using the run's seed (giving seed-dependent unprotected allocations while conserving total!).
        let expand_res = s
            .expand_cohort(&Value::map([("cohort", "cohort:reserve".into()), ("seed", (seed as i64).into())]))
            .unwrap();
        distinct_allocations.insert(json::encode(expand_res.get("allocations").unwrap()));

        // Mid-run save/load parity check on this seed.
        let save = s.save().unwrap();
        let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save, None, false).unwrap();
        assert_eq!(loaded.state_hashes(), s.state_hashes(), "seed {seed}: immediate load parity");

        for t in 6..=9 {
            s.step_tick(t, 1000).unwrap();
            loaded.step_tick(t, 1000).unwrap();
            assert_eq!(total_credit(&s), initial_total, "seed {seed} tick {t}: credit conserved after expansion");
            assert_eq!(balance(&s, "account:individual:r1"), initial_r1, "seed {seed} tick {t}: protected r1 balance exact");
            for a in accounts {
                assert!(balance(&s, a) >= 0, "seed {seed} tick {t} {a}: non-negative balance");
            }
        }

        // Verify exact save/load parity, valid SHA-256 hashes, authority/lease exclusivity, and monotonic causal journals.
        assert_eq!(loaded.state_hashes(), s.state_hashes(), "seed {seed}: continued load parity");
        let hmap = s.state_hashes();
        for comp in ["world", "agency", "narrative"] {
            let h = hmap.get(comp).and_then(Value::as_str).unwrap_or_default();
            assert!(is_sha256(h), "seed {seed} {comp}: valid SHA-256 hash, got {h:?}");
        }
        distinct_world_hashes.insert(hmap.get("world").and_then(Value::as_str).unwrap().to_string());
        assert_authority_and_leases_exclusive(&s, seed);
        assert_journals_monotonic_and_acyclic(&s, seed);
    }

    // Confirm seeds genuinely varied outcomes/allocations without violating any invariant.
    assert!(
        distinct_allocations.len() >= 2 && distinct_world_hashes.len() >= 2,
        "distinct seeds must produce distinct histories while preserving invariants: allocs={}, hashes={}",
        distinct_allocations.len(),
        distinct_world_hashes.len()
    );
}



