//! Stories that wait on a relationship, over EDICT's world as a session composes it: one label space, OMEN reading
//! the world through NEXUS's provider contract. A story sleeps until the value it reads changes, whether a command or
//! decay changes it, and the one story about that pair is the one that wakes.
#![cfg(all(feature = "edict", feature = "omen"))]

use edict::{Content, World, WorldConfig};
use nexus::{Intent, NarrativeRunner, Observer, Provider, Status, Value};
use omen::{CondExpr, ContentPack, DomainConfig, GraphDef, NodeDef, NodeKind, OmenDomain, OutcomeDef, RoleDef, RoleMode, TriBool};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

struct Town {
    world: World,
    story: OmenDomain,
    commands: usize,
    /// Why the last epoch left nodes unselected, and how many for each reason.
    waiting: BTreeMap<String, usize>,
}

/// The same world, offering only what every world must: it answers for types by list, and counts the lists read.
struct ListsOnly<'a>(&'a World, Cell<usize>);

impl Provider for ListsOnly<'_> {
    fn describe(&self) -> nexus::ServiceDescriptor {
        self.0.describe()
    }
    fn get_frontier(&self, scope: &str) -> nexus::Result<nexus::Frontier> {
        self.0.get_frontier(scope)
    }
    fn query_at(&self, at: Option<&nexus::Frontier>, query: &Value, observer: &Observer) -> nexus::Result<nexus::provider::ProjectionPage> {
        if query.get("kind").and_then(Value::as_str) == Some("entities_of_type") {
            self.1.set(self.1.get() + 1);
        }
        self.0.query_at(at, query, observer)
    }
    fn read_events(&self, scope: &str, after: nexus::Cursor, through: Option<nexus::Cursor>, filter: &nexus::EventFilter, observer: &Observer, limit: usize) -> nexus::Result<nexus::provider::EventPage> {
        Provider::read_events(self.0, scope, after, through, filter, observer, limit)
    }
}

fn command(id: usize, kind: &str, params: Value) -> Intent {
    Intent::from_value(&Value::map([("operation_id", format!("c:{id}").into()), ("issuer_id", "host:test".into()), ("action_type", kind.into()), ("schema_version", 1.into()), ("parameters", params)])).unwrap()
}

impl Town {
    /// `pairs` pairs of people, each with a story that begins once the first resents the second by 60 or more.
    fn new(pairs: usize) -> Town {
        let wire = nexus::Wire::open(nexus::Labels::default());
        let mut world = World::create(WorldConfig::new("world:town", 7), Content::default()).unwrap();
        Provider::join_wire(&mut world, &wire);
        let mut graph = GraphDef::new("example:feud", 1);
        let mut node = NodeDef::new("example:feud_begins", "arc", NodeKind::Observe);
        for name in ["example:holder", "example:target"] {
            let mut role = RoleDef::dynamic(name, "individual");
            role.mode = RoleMode::Context(name.into());
            role.replacement_allowed = false;
            graph.add_role(role);
            node.roles.push(name.into());
        }
        node.eligibility = CondExpr::RelationshipAtLeast { source_role: "example:holder".into(), target_role: "example:target".into(), dimension: "resentment".into(), min_value: 60 };
        node.outcomes = vec![OutcomeDef { id: "done".into(), when: CondExpr::Lit(TriBool::True), order: Some(1), effects: vec![] }];
        graph.add_node(node);
        graph.completion_condition = CondExpr::Lit(TriBool::False);
        let mut pack = ContentPack::new("example:town", "1");
        pack.add_graph(graph);
        let mut story = OmenDomain::create_domain(DomainConfig::new("dom:town", &world.describe().instance_id, 1), pack, &world.describe().capabilities).unwrap();
        NarrativeRunner::join_wire(&mut story, &wire);
        let mut town = Town { world, story, commands: 0, waiting: BTreeMap::new() };
        town.tell("core:define_dimension", Value::map([("name", "resentment".into()), ("min", 0.into()), ("max", 100.into()), ("initial", 0.into()), ("decay", 0.into())]));
        town.tell("core:define_dimension", Value::map([("name", "mood".into()), ("min", 0.into()), ("max", 100.into()), ("initial", 0.into()), ("decay", 1.into())]));
        for i in 0..pairs {
            for side in ["a", "b"] {
                let id = format!("person:{side}{i}");
                town.tell("core:create_individual", Value::map([("id", id.as_str().into()), ("display_name", id.as_str().into())]));
            }
        }
        town.world.step().unwrap();
        for i in 0..pairs {
            let context = BTreeMap::from([("example:holder".into(), format!("person:a{i}").into()), ("example:target".into(), format!("person:b{i}").into())]);
            town.story.instantiate_graph("example:feud", context, &format!("start:{i}")).unwrap();
        }
        town
    }

    fn tell(&mut self, kind: &str, params: Value) {
        self.commands += 1;
        self.world.submit_command(&command(self.commands, kind, params)).unwrap();
    }

    fn feel(&mut self, from: &str, to: &str, dimension: &str, value: i64) {
        self.tell("core:set_dimension", Value::map([("from", from.into()), ("to", to.into()), ("dimension", dimension.into()), ("value", value.into())]));
    }

    /// A tick of the world and the narrative's epoch on it: `(stories begun, candidates evaluated)`.
    fn tick(&mut self) -> (i64, usize) {
        self.world.step().unwrap();
        assert_eq!(self.world.command_status(&format!("c:{}", self.commands)).unwrap().status, Status::Completed);
        self.epoch()
    }

    fn epoch(&mut self) -> (i64, usize) {
        let result = self.story.run_epoch(&self.world, &Observer::unrestricted("omen"), 64).unwrap();
        self.told(&result)
    }

    fn told(&mut self, result: &Value) -> (i64, usize) {
        self.waiting.clear();
        for left in result.get("deferred").and_then(Value::as_list).unwrap() {
            *self.waiting.entry(left.get("reason").and_then(Value::as_str).unwrap().to_string()).or_default() += 1;
        }
        (result.get("occurrences_selected").and_then(Value::as_int).unwrap(), self.story.last_epoch_work().nodes_evaluated)
    }

    fn began(&self) -> Vec<(String, String)> {
        let named = |o: &omen::Occurrence, role: &str| o.bindings[role][0].to_string();
        self.story.instances.values().flat_map(|i| i.occurrences.values()).map(|o| (named(o, "example:holder"), named(o, "example:target"))).collect()
    }
}

#[test]
fn a_story_waiting_on_a_relationship_sleeps_until_that_relationship_changes() {
    let mut town = Town::new(40);
    assert_eq!(town.tick(), (0, 40), "each story is read once when it starts");
    for _ in 0..5 {
        assert_eq!(town.tick(), (0, 0), "nothing changed, nothing is read");
        assert_eq!(town.waiting.values().collect::<Vec<_>>(), [&40], "what waits is still reported, for one reason");
    }
    // Sixty ticks of a feeling fading between a pair no story asks about it.
    town.feel("person:a1", "person:b1", "mood", 50);
    for _ in 0..60 {
        assert_eq!(town.tick(), (0, 0));
    }
    town.feel("person:b7", "person:a7", "resentment", 90);
    assert_eq!(town.tick(), (0, 0), "the other way round is another relationship");
    town.feel("person:a7", "person:b7", "resentment", 59);
    assert_eq!(town.tick(), (0, 1), "read, and it falls short");
    town.feel("person:a7", "person:b7", "resentment", 60);
    let (begun, read) = town.tick();
    assert_eq!(begun, 1);
    assert!(read <= 2, "{read}");
    assert_eq!((town.waiting.len(), town.waiting["REPEAT_EXHAUSTED"]), (2, 1), "the story that began waits for another reason: {:?}", town.waiting);
    assert_eq!(town.began(), [("person:a7".to_string(), "person:b7".to_string())]);

    // Saved and loaded, both the world and the narrative begin a new history, and miss nothing.
    town.feel("person:a3", "person:b3", "resentment", 75);
    town.world.step().unwrap();
    let (world, story) = (town.world.export_checkpoint(), town.story.export_checkpoint());
    nexus::Checkpoint::restore_checkpoint(&mut town.world, &world).unwrap();
    town.story.restore_checkpoint(&story).unwrap();
    assert_eq!(town.epoch().0, 1);
    let mut began = town.began();
    began.sort();
    assert_eq!(began, [("person:a3".to_string(), "person:b3".to_string()), ("person:a7".to_string(), "person:b7".to_string())]);
    assert_eq!(town.tick(), (0, 0), "and sleeps again");
}

/// A world of the game's own that offers no change feed and no answer about one entity is served in full, and its list
/// of a type is read once in an epoch, not once for each role.
#[test]
fn a_world_that_only_lists_its_types_is_asked_for_each_list_once_an_epoch() {
    let mut town = Town::new(12);
    for (feeling, begun) in [(0, 0), (80, 1), (0, 0)] {
        if feeling > 0 {
            town.feel("person:a4", "person:b4", "resentment", feeling);
        }
        town.world.step().unwrap();
        let world = ListsOnly(&town.world, Cell::new(0));
        let result = town.story.run_epoch(&world, &Observer::unrestricted("omen"), 64).unwrap();
        assert_eq!(result.get("occurrences_selected").and_then(Value::as_int), Some(begun));
        assert!(world.1.get() <= 1, "{} lists read", world.1.get());
    }
    assert_eq!(town.began(), [("person:a4".to_string(), "person:b4".to_string())]);
}

#[test]
#[ignore = "release measurement: cargo test --release --test dormant_relationships -- --ignored --nocapture"]
fn dormant_relationships_cost_nothing_at_scale() {
    for pairs in [100, 1_000, 10_000] {
        let start = Instant::now();
        let mut town = Town::new(pairs);
        let setup = start.elapsed();
        let start = Instant::now();
        town.tick();
        let first = start.elapsed();
        let mut samples = Vec::new();
        for _ in 0..20 {
            town.world.step().unwrap();
            let start = Instant::now();
            let result = town.story.run_epoch(&town.world, &Observer::unrestricted("omen"), 64).unwrap();
            samples.push(start.elapsed());
            assert_eq!(result.get("deferred").and_then(Value::as_list).map(<[Value]>::len), Some(pairs));
            assert_eq!(town.story.last_epoch_work().nodes_evaluated, 0);
        }
        samples.sort();
        town.feel("person:a51", "person:b51", "resentment", 60);
        town.world.step().unwrap();
        let start = Instant::now();
        let result = town.story.run_epoch(&town.world, &Observer::unrestricted("omen"), 64).unwrap();
        let changed = start.elapsed();
        let (begun, read) = town.told(&result);
        assert_eq!((town.waiting.values().sum::<usize>(), town.waiting["REPEAT_EXHAUSTED"]), (pairs, 1));
        assert_eq!((begun, town.began()), (1, vec![("person:a51".to_string(), "person:b51".to_string())]));
        assert!(read <= 2, "{read}");
        eprintln!("pairs={pairs} setup={setup:?} first={first:?} idle_median={:?} idle_max={:?} one_change={changed:?} read={read}", samples[10], samples[19]);
    }
}

/// Each epoch measurement starts after the world step. Keep participant and report
/// checks outside the measured region, including traversal of deferred reasons.
fn measured_epoch(town: &mut Town, detailed: bool, selected: usize, evaluations: usize) -> Duration {
    town.world.step().unwrap();
    let observer = Observer::unrestricted("omen");
    let start = Instant::now();
    let result = town.story.run_epoch(&town.world, &observer, 64).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(result.get("occurrences_selected").and_then(Value::as_int), Some(selected as i64));
    assert_eq!(town.story.last_epoch_work().nodes_evaluated, evaluations);
    if detailed {
        let deferred = result.get("deferred").and_then(Value::as_list).unwrap();
        assert_eq!(deferred.len(), town.story.instances.len());
    } else {
        assert!(result.get("deferred").is_none());
    }
    elapsed
}

/// One fresh town per change. A burst never inherits warmed paths from a single change.
fn relationship_sample(pairs: usize, detailed: bool, quiet_epochs: usize, changes: usize) -> [Duration; 4] {
    let start = Instant::now();
    let mut town = Town::new(pairs);
    let setup = start.elapsed();
    town.story.set_report_deferred(detailed);
    let first = measured_epoch(&mut town, detailed, 0, pairs);
    let mut quiet = Duration::ZERO;
    for _ in 0..quiet_epochs {
        quiet = measured_epoch(&mut town, detailed, 0, 0);
    }
    let mut expected = Vec::new();
    for i in 51..51 + changes {
        let pair = (format!("person:a{i}"), format!("person:b{i}"));
        town.feel(&pair.0, &pair.1, "resentment", 60);
        expected.push(pair);
    }
    let changed = measured_epoch(&mut town, detailed, changes, 2 * changes);
    let mut actual = town.began();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
    [setup, first, quiet, changed]
}

#[test]
fn compact_and_detailed_reports_wake_the_same_pairs() {
    for detailed in [true, false] {
        for changes in [1, 16] {
            relationship_sample(80, detailed, 1, changes);
        }
    }
}

/// Compare first-use and warmed epochs with identical inputs in both modes. Alternate
/// which mode runs first. Print raw nanoseconds and nearest-rank p95 for each series.
#[test]
#[ignore = "cargo test --release --test dormant_relationships matched_reports -- --ignored --nocapture"]
fn matched_reports() {
    const PAIRS: usize = 10_000;
    const SAMPLES: usize = 20;
    for quiet in [1, 20] {
        for changes in [1, 16] {
            let mut samples = [Vec::new(), Vec::new()];
            for i in 0..SAMPLES {
                for detailed in [i % 2 == 0, i % 2 != 0] {
                    let ns = relationship_sample(PAIRS, detailed, quiet, changes).map(|t| t.as_nanos());
                    samples[detailed as usize].push(ns);
                    eprintln!("sample={i} detailed={detailed} quiet_epochs={quiet} changes={changes} setup_first_quiet_changed_ns={ns:?}");
                }
            }
            for detailed in [true, false] {
                for (col, stage) in ["setup", "first", "quiet", "changed"].iter().enumerate() {
                    let mut values: Vec<_> = samples[detailed as usize].iter().map(|row| row[col]).collect();
                    values.sort_unstable();
                    let median = (values[SAMPLES / 2 - 1] + values[SAMPLES / 2]) / 2;
                    let p95 = values[(95 * SAMPLES).div_ceil(100) - 1];
                    let worst = values[SAMPLES - 1];
                    let nodes = [0, PAIRS, 0, 2 * changes][col];
                    eprintln!("pairs={PAIRS} detailed={detailed} quiet_epochs={quiet} changes={changes} stage={stage} nodes={nodes} n={SAMPLES} median_ns={median} p95_ns={p95} worst_ns={worst}");
                }
            }
        }
    }
}
