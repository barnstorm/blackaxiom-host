//! One authored pattern, and the lives it makes (blackaxiom-sdk/examples/ferry, whose export is tests/fixtures/ferry).
//! The content names nobody. Everyone here is created while the world runs, and each of twenty skippers is helped by one
//! carrier and, by that same carrier's deed, another skipper is harmed. Three years of ordinary crossings later each
//! skipper repays the one who helped it and spoils the cargo of the one who harmed it. That holds across save and load,
//! and whatever number of other people's favours lies waiting beside them.
#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::Session;
use nexus::{json, Value};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const EXPORT: &str = "tests/fixtures/ferry/dist";
const WORLD: &str = "ferry";
const SKIPPERS: usize = 20;
const YEARS: i64 = 3;

fn skipper(k: usize) -> String {
    format!("individual:skipper{:02}", k % SKIPPERS)
}

fn carrier(k: usize) -> String {
    format!("individual:carrier{:02}", k % SKIPPERS)
}

struct Life {
    s: Session,
    /// How long each day of the last year took on which the host gave no command.
    quiet: Vec<Duration>,
    granted: BTreeSet<(String, String)>,
    sabotaged: BTreeSet<(String, String)>,
}

fn promotions() -> Vec<Value> {
    let bindings = json::parse(&std::fs::read_to_string(format!("{EXPORT}/ferry.actorbindings.json")).unwrap()).unwrap();
    bindings.get("promotions").and_then(Value::as_list).unwrap().to_vec()
}

impl Life {
    fn new() -> Life {
        let mut s = Session::open(EXPORT, WORLD, 1, None, &[]).unwrap();
        s.set_action_route("performs").unwrap();
        s.set_promotion_rules(&promotions()).unwrap();
        Life { s, quiet: Vec::new(), granted: BTreeSet::new(), sabotaged: BTreeSet::new() }
    }

    fn tell(&mut self, command: &str, params: &[(&'static str, &str)]) {
        let params = Value::map(params.iter().map(|(k, v)| (*k, Value::from(*v))));
        let receipt = self.s.submit(&Value::map([("type", command.into()), ("params", params)])).unwrap();
        assert_ne!(receipt.get("status").and_then(Value::as_str), Some("rejected"), "{command}: {receipt:?}");
    }

    fn day(&mut self) -> Duration {
        let start = Instant::now();
        let report = self.s.step_tick(self.s.tick() + 1, 100_000).unwrap();
        let took = start.elapsed();
        for e in report.get("world_events").and_then(Value::as_list).unwrap() {
            let of = |k: &str| e.get("payload").and_then(|p| p.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
            match e.get("type").and_then(Value::as_str) {
                Some("ferry:grant_passage") => _ = self.granted.insert((of("skipper"), of("carrier"))),
                Some("ferry:sabotage") => _ = self.sabotaged.insert((of("by"), of("target"))),
                _ => {}
            }
        }
        took
    }

    /// Everybody arrives, and then each carrier stands aside for one skipper at another's cost. `dormant` more favours
    /// are done between people who have nothing to do with them.
    fn begin(&mut self, dormant: usize, deeds: bool) {
        let create = |life: &mut Life, id: &str| life.tell("core:create_individual", &[("id", id), ("display_name", id)]);
        for k in 0..SKIPPERS {
            create(self, &skipper(k));
            create(self, &carrier(k));
        }
        create(self, "individual:passer");
        create(self, "individual:unlucky");
        self.day();
        for k in 0..SKIPPERS {
            self.tell("ferry:take_licence", &[("skipper", &skipper(k))]);
        }
        self.day();
        if deeds {
            for k in 0..SKIPPERS {
                self.tell("ferry:stand_aside", &[("giver", &carrier(k)), ("receiver", &skipper(k)), ("loser", &skipper(k + 1))]);
            }
        }
        self.day();
        for batch in (0..dormant).collect::<Vec<_>>().chunks(500) {
            for i in batch {
                create(self, &format!("individual:giver{i}"));
                create(self, &format!("individual:taker{i}"));
            }
            self.day();
            for i in batch {
                self.tell("ferry:stand_aside", &[("giver", &format!("individual:giver{i}")), ("receiver", &format!("individual:taker{i}")), ("loser", "individual:unlucky")]);
            }
            self.day();
        }
    }

    /// Ordinary days: once a week each ferry has a berth and a passer-by asks for it.
    fn live(&mut self, until: i64) {
        while self.s.tick() < until {
            let busy = self.s.tick() % 7 == 0;
            if busy {
                for k in 0..SKIPPERS {
                    self.tell("ferry:open_berth", &[("skipper", &skipper(k))]);
                    self.tell("ferry:ask_passage", &[("carrier", "individual:passer"), ("skipper", &skipper(k))]);
                }
            }
            let took = self.day();
            if !busy && self.s.tick() > until - 365 {
                self.quiet.push(took);
            }
        }
    }

    /// The carriers come back, each to the skipper it helped and the one it harmed.
    fn meet_again(&mut self) {
        // The last passer-by is served first: who asks before the carriers come has the berth that was open then.
        for _ in 0..7 {
            self.day();
        }
        self.granted.clear();
        for k in 0..SKIPPERS {
            self.tell("ferry:open_berth", &[("skipper", &skipper(k))]);
            for who in ["individual:passer", &carrier(k), &carrier(k + SKIPPERS - 1)] {
                self.tell("ferry:ask_passage", &[("carrier", who), ("skipper", &skipper(k))]);
            }
        }
        for _ in 0..8 {
            self.day();
        }
    }

    fn reload(self) -> Life {
        let save = json::parse(&json::encode(&self.s.save().unwrap())).unwrap();
        let (mut s, _) = Session::load(EXPORT, WORLD, &save, None, false).unwrap();
        s.set_promotion_rules(&promotions()).unwrap();
        Life { s, ..self }
    }

    /// How many stories have asked the game to show a friendship.
    fn friendships(&self) -> usize {
        self.s.narrative_requests().iter().filter(|r| r.get("action_type").and_then(Value::as_str) == Some("ferry:show_friendship")).count()
    }
}

fn repaid() -> BTreeSet<(String, String)> {
    (0..SKIPPERS).map(|k| (skipper(k), carrier(k))).collect()
}

fn answered() -> BTreeSet<(String, String)> {
    (0..SKIPPERS).map(|k| (skipper(k + 1), carrier(k))).collect()
}

#[test]
fn people_nobody_wrote_remember_each_other_for_years_and_act_on_it() {
    let end = YEARS * 365;
    let mut life = Life::new();
    life.begin(50, true);
    life.live(end / 2);
    let mut again = Life::new();
    again.begin(50, true);
    again.live(end / 2);
    let mut again = again.reload();
    life.live(end);
    again.live(end);
    let held = life.s.animus_kernel().unwrap().beliefs.get("agent:skipper00").unwrap();
    assert_eq!(held.episode_count(), 64, "its episodes have long been filled by ordinary crossings");
    assert!(!held.episodes().iter().any(|e| e.subject == carrier(0)), "and none of them is of the favour");
    assert!(life.sabotaged.is_empty(), "nobody has met again yet");
    life.meet_again();
    again.meet_again();
    assert_eq!(life.granted, repaid(), "each carries the one who helped it, and not the passer-by it has known for years");
    assert_eq!(life.sabotaged, answered(), "and answers the one whose deed cost it");
    assert_eq!((&again.granted, &again.sabotaged), (&life.granted, &life.sabotaged));
    assert_eq!(again.s.state_hashes(), life.s.state_hashes(), "the life that was saved and loaded is the same life");

    // One of them stands aside a second time: that one story goes on, and no other.
    assert_eq!(life.friendships(), 0);
    life.tell("ferry:stand_aside", &[("giver", &carrier(3)), ("receiver", &skipper(3)), ("loser", "individual:passer")]);
    for _ in 0..3 {
        life.day();
    }
    assert_eq!(life.friendships(), 1);
}

#[test]
fn without_the_deeds_nobody_is_favoured_and_nobody_is_harmed() {
    let mut life = Life::new();
    life.begin(0, false);
    life.live(YEARS * 365);
    life.meet_again();
    assert!(life.sabotaged.is_empty(), "{:?}", life.sabotaged);
    assert_eq!(life.granted.len(), SKIPPERS, "every berth is filled all the same");
    assert_ne!(life.granted, repaid());
}

#[test]
#[ignore = "release measurement: cargo test --release --test years_of_life -- --ignored --nocapture"]
fn other_peoples_favours_change_nothing_and_cost_little() {
    for dormant in [0, 100, 1_000, 10_000] {
        let start = Instant::now();
        let mut life = Life::new();
        life.begin(dormant, true);
        let begun = start.elapsed();
        life.live(life.s.tick() + 365);
        let lived = start.elapsed() - begun;
        life.meet_again();
        assert_eq!((&life.granted, &life.sabotaged), (&repaid(), &answered()), "{dormant}");
        assert_eq!(life.friendships(), 0);
        life.quiet.sort();
        let save = json::encode(&life.s.save().unwrap()).len();
        eprintln!("dormant={dormant} begun={begun:?} year={lived:?} quiet_day_median={:?} p95={:?} save_bytes={save}", life.quiet[life.quiet.len() / 2], life.quiet[life.quiet.len() * 95 / 100]);
    }
}
