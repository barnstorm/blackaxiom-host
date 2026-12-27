//! Session-level history controls. Each engine still owns its queue and eviction policy.
use super::*;

#[cfg(feature = "animus")]
const DEFAULT_AGENCY_EVENTS: usize = 4096;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Retention {
    world_ticks: Option<u64>,
    agency_ticks: Option<u64>,
    agency_events: Option<usize>,
    agency_receipts: Option<usize>,
    coordinator_events: Option<usize>,
    max_selection_traces: usize,
    max_activation_trace: usize,
    max_journal_events: usize,
    max_concurrent_instances: usize,
}

impl Retention {
    pub(super) fn parse(value: &Value) -> Result<Self> {
        let map = value.as_map().ok_or_else(|| bad("history_retention must be an object"))?;
        if map.keys().any(|k| !matches!(k.as_str(), "world_ticks" | "agency_ticks" |
            "agency_events" | "agency_receipts" | "coordinator_events" | "max_selection_traces" |
            "max_activation_trace" | "max_journal_events" | "max_concurrent_instances")) {
            return Err(bad("unknown history retention field"));
        }
        let ticks = |key| match value.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Int(n)) if *n >= 0 => Ok(Some(*n as u64)),
            _ => Err(bad(format!("{key} must be null or a non-negative tick count"))),
        };
        let count = |key, min: usize| -> Result<Option<usize>> {
            match value.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Int(n)) if *n >= min as i64 =>
                    usize::try_from(*n).map(Some).map_err(|_| bad(format!("{key} exceeds platform capacity"))),
                _ => Err(bad(format!("{key} must be null or an integer of at least {min}"))),
            }
        };
        Ok(Self {
            world_ticks: ticks("world_ticks")?,
            agency_ticks: ticks("agency_ticks")?,
            agency_events: count("agency_events", 1)?,
            agency_receipts: count("agency_receipts", 0)?,
            coordinator_events: count("coordinator_events", 1)?,
            max_selection_traces: count("max_selection_traces", 1)?.unwrap_or_default(),
            max_activation_trace: count("max_activation_trace", 1)?.unwrap_or_default(),
            max_journal_events: count("max_journal_events", 2)?.unwrap_or_default(),
            max_concurrent_instances: count("max_concurrent_instances", 1)?.unwrap_or_default(),
        })
    }

    pub(super) fn value(self) -> Value {
        let counts = [
            ("agency_events", self.agency_events.unwrap_or_default()),
            ("coordinator_events", self.coordinator_events.unwrap_or_default()),
            ("max_selection_traces", self.max_selection_traces),
            ("max_activation_trace", self.max_activation_trace),
            ("max_journal_events", self.max_journal_events),
            ("max_concurrent_instances", self.max_concurrent_instances),
        ];
        Value::map([
            ("world_ticks", self.world_ticks.map_or(Value::Null, |n| Value::Int(n as i64))),
            ("agency_ticks", self.agency_ticks.map_or(Value::Null, |n| Value::Int(n as i64))),
        ].into_iter().chain(self.agency_receipts.map(|n| ("agency_receipts", Value::Int(n as i64))))
            .chain(counts.into_iter().filter(|(_, n)| *n > 0).map(|(k, n)| (k, Value::Int(n as i64)))))
    }
}

impl Session {
    pub(super) fn retention(&self) -> Retention {
        #[cfg(feature = "edict")]
        let world_ticks = match &self.world.kind {
            WorldKind::Edict(w) => w.history_retention(),
            WorldKind::Host(_) => None,
        };
        #[cfg(not(feature = "edict"))]
        let world_ticks = None;
        #[cfg(feature = "animus")]
        let agency_ticks = self.agency.as_ref().and_then(|a| a.kernel.cfg.journal_retention_ticks).map(|n| n as u64);
        #[cfg(not(feature = "animus"))]
        let agency_ticks = None;
        let policy = Retention { world_ticks, agency_ticks, coordinator_events: self.coordinator_events, agency_receipts: self.agency_receipts, ..Default::default() };
        #[cfg(feature = "animus")]
        let policy = Retention {
            agency_events: self.agency.as_ref().map(|a| a.kernel.max_event_log).filter(|&n| n != DEFAULT_AGENCY_EVENTS),
            ..policy
        };
        #[cfg(feature = "omen")]
        if let Some(domain) = &self.narrative {
            let limits = &domain.cfg.limits;
            return Retention {
                max_selection_traces: limits.max_selection_traces,
                max_activation_trace: limits.max_activation_trace,
                max_journal_events: limits.max_journal_events,
                max_concurrent_instances: limits.max_concurrent_instances,
                ..policy
            };
        }
        policy
    }

    /// Current overrides. Omitted event counts and null tick windows use engine defaults.
    pub fn retention_policy(&self) -> Value {
        self.retention().value()
    }

    /// Change just the supplied fields. Null restores that engine's default.
    /// The OMEN instance cap prevents new starts without discarding live work.
    pub fn set_retention_policy(&mut self, changes: &Value) -> Result<Value> {
        let updates = changes.as_map().ok_or_else(|| bad("retention policy must be a dictionary"))?;
        let Value::Map(mut merged) = self.retention_policy() else { unreachable!() };
        merged.extend(updates.iter().map(|(key, value)| (key.clone(), value.clone())));
        let policy = Retention::parse(&Value::Map(merged))?;
        self.rec_input("set_retention_policy", || changes.clone(), |s| s.apply_retention(policy))
    }

    #[cfg(feature = "omen")]
    pub(super) fn narrative_compacted_through(&self) -> Option<u64> {
        let first = self.narrative.as_ref()?.journal.first()?;
        if first.event_type != "diagnostic.journal_compacted" { return None; }
        u64::try_from(first.payload.get("through_sequence")?.as_int()?).ok()
    }

    /// Non-negative tick windows for EDICT history and the ANIMUS closed-intent journal.
    /// None keeps future history indefinitely. Increasing a window cannot recover evicted records.
    /// The setting is recorded, saved and restored. Host worlds manage their own history.
    pub fn set_history_retention(&mut self, world_ticks: Option<u64>, agency_ticks: Option<u64>) -> Result<Value> {
        let policy = Retention { world_ticks, agency_ticks, ..self.retention() };
        if [world_ticks, agency_ticks].into_iter().flatten().any(|n| n > i64::MAX as u64) {
            return Err(bad("history windows must be non-negative signed tick counts"));
        }
        self.rec_input("set_history_retention", || policy.value(), |s| s.apply_retention(policy))
    }

    pub(super) fn apply_retention(&mut self, policy: Retention) -> Result<Value> {
        if policy.agency_receipts.is_some() && matches!(self.world.kind, WorldKind::Host(_)) {
            return Err(NexusError::new(ErrorCode::MissingCapability, "agency receipt retention requires EDICT"));
        }
        if (policy.agency_ticks.is_some() || policy.agency_events.is_some() || policy.agency_receipts.is_some()) && self.slots.agency.is_none() {
            return Err(NexusError::new(ErrorCode::MissingCapability, "agency retention requires ANIMUS"));
        }
        if self.slots.narrative.is_none() && [policy.max_selection_traces, policy.max_activation_trace,
            policy.max_journal_events, policy.max_concurrent_instances].into_iter().any(|n| n != 0) {
            return Err(NexusError::new(ErrorCode::MissingCapability, "narrative retention requires OMEN"));
        }
        self.pin_story_frontier()?;
        match &mut self.world.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => w.set_history_retention(policy.world_ticks)?,
            WorldKind::Host(_) if policy.world_ticks.is_some() => {
                return Err(NexusError::new(ErrorCode::MissingCapability, "a host world owns its own history retention"));
            }
            WorldKind::Host(_) => {}
        }
        #[cfg(feature = "animus")]
        if let Some(a) = &mut self.agency {
            a.kernel.cfg.journal_retention_ticks = policy.agency_ticks.map(|n| n as Tick);
            a.kernel.max_event_log = policy.agency_events.unwrap_or(DEFAULT_AGENCY_EVENTS);
            while a.kernel.event_log.len() > a.kernel.max_event_log {
                a.kernel.event_log.pop_front();
            }
        }
        #[cfg(feature = "omen")]
        if let Some(domain) = &mut self.narrative {
            let limits = &mut domain.cfg.limits;
            limits.max_selection_traces = policy.max_selection_traces;
            limits.max_activation_trace = policy.max_activation_trace;
            limits.max_journal_events = policy.max_journal_events;
            limits.max_concurrent_instances = policy.max_concurrent_instances;
        }
        self.composition.set_journal_retention(policy.coordinator_events.unwrap_or(nexus::compose::JOURNAL_RETENTION))?;
        self.coordinator_events = policy.coordinator_events;
        self.agency_receipts = policy.agency_receipts;
        Ok(self.retention_policy())
    }

    /// B4 is the acknowledgement boundary. A synthetic refusal, a pending
    /// status query or a host command is never grounds to forget an answer.
    #[cfg(all(feature = "edict", feature = "animus"))]
    pub(super) fn acknowledge_agency(&mut self, report: &TickReport) -> Result<()> {
        let (Some(keep), Some(a), WorldKind::Edict(w)) =
            (self.agency_receipts, &self.agency, &mut self.world.kind) else { return Ok(()) };
        let instance = &a.kernel.cfg.instance_id;
        let deferred = self.composition.deferred_intents();
        let pending = a.kernel.outstanding_intents();
        let unissued = pending.iter().map(|i| i.intent_id.as_str())
            .chain(deferred.iter().map(|i| i.operation_id.as_str()))
            .filter(|id| !w.state().receipts.contains_key(id))
            .chain(a.host_intents.keys().map(|id| id.as_str()))
            .filter(|id| edict::state::receipt_sequence(id).is_some())
            .map(str::to_owned).collect::<std::collections::BTreeSet<_>>();
        let ids = report.final_receipts.iter().chain(&report.submitted_receipts).filter_map(|r| {
            let id = &r.operation_id;
            let (prefix, _) = edict::state::receipt_sequence(id)?;
            if prefix != "intent." && !prefix.strip_prefix(instance).is_some_and(|rest|
                rest.starts_with(":goal:") || rest.starts_with(":belief:") || rest.starts_with(":beliefs:")) { return None; }
            if unissued.contains(id) { return None; }
            if !r.status.is_terminal() || w.state().receipts.get(id)?.receipt != *r { return None; }
            Some(id.clone())
        }).collect::<Vec<_>>();
        w.acknowledge_receipts_with_pending(&ids, keep, &unissued.into_iter().collect::<Vec<_>>())
    }

    /// An unfinished epoch still reads the previous world even after the next commit.
    pub(super) fn pin_story_frontier(&mut self) -> Result<()> {
        #[cfg(all(feature = "edict", feature = "omen"))]
        if let WorldKind::Edict(w) = &mut self.world.kind {
            let frontier = self.narrative.as_ref().and_then(|n| n.pending_frontier());
            w.pin_frontier(frontier.as_ref())?;
        }
        Ok(())
    }

    /// Deferred work reported by the agency at its last logical tick.
    pub fn actor_backlog(&self) -> Result<Value> {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            let (oldest, missed) = a.kernel.decision_backlog();
            return Ok(Value::map([
                ("oldest_due_decision_tick", oldest.map_or(Value::Null, Value::Int)),
                ("missed_decision_windows", Value::Int(missed as i64)),
                ("decision_starvation_risk", (missed != 0).into()),
                ("deferred_events", Value::Int(a.kernel.deferred_events() as i64)),
                ("deferred_observations", Value::Int(a.kernel.deferred_observations() as i64)),
                ("oldest_age_ticks", a.kernel.oldest_deferred_age().map_or(Value::Null, Value::Int)),
            ]));
        }
        Err(NexusError::new(ErrorCode::MissingCapability, "there is no agency in this session"))
    }
}
