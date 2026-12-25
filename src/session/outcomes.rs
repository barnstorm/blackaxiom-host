//! The action outcomes a session keeps (NEXUS §19), each intent's once, the newest up to a limit.

use nexus::Value;
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, Default)]
pub(super) struct OutcomeLog {
    records: VecDeque<Value>,
    /// How many of the records kept are of each intent, so that a new one is compared with none of them.
    intents: BTreeMap<String, usize>,
    /// How many of the oldest records were let go under the limit.
    evicted: u64,
}

impl OutcomeLog {
    /// The log a save holds: its records and the count of those let go before.
    pub(super) fn restored(records: Vec<Value>, evicted: u64, limit: usize) -> OutcomeLog {
        let mut log = OutcomeLog { evicted, ..OutcomeLog::default() };
        for record in records {
            log.keep(record);
        }
        log.trim(limit);
        log
    }

    #[cfg_attr(not(feature = "animus"), allow(dead_code))]
    /// Adds `record` unless its intent's outcome is already kept.
    pub(super) fn push(&mut self, record: Value, limit: usize) {
        if intent(&record).is_some_and(|id| self.intents.contains_key(id)) {
            return;
        }
        self.keep(record);
        self.trim(limit);
    }

    /// Lets go of the oldest records past `limit`.
    pub(super) fn trim(&mut self, limit: usize) {
        while self.records.len() > limit {
            let Some(oldest) = self.records.pop_front() else { break };
            self.evicted = self.evicted.saturating_add(1);
            if let Some(id) = intent(&oldest) {
                if let Some(n) = self.intents.get_mut(id) {
                    *n -= 1;
                    if *n == 0 {
                        self.intents.remove(id);
                    }
                }
            }
        }
    }

    pub(super) fn evicted(&self) -> u64 {
        self.evicted
    }

    pub(super) fn to_value(&self) -> Value {
        Value::List(self.records.iter().cloned().collect())
    }

    fn keep(&mut self, record: Value) {
        if let Some(id) = intent(&record) {
            *self.intents.entry(id.to_string()).or_default() += 1;
        }
        self.records.push_back(record);
    }
}

fn intent(record: &Value) -> Option<&str> {
    record.get("intent").and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, n: i64) -> Value {
        Value::map([("intent", id.into()), ("n", n.into())])
    }

    #[test]
    fn an_intent_is_kept_once_until_it_is_let_go() {
        let mut log = OutcomeLog::default();
        for (id, n) in [("a", 1), ("b", 2), ("a", 3)] {
            log.push(record(id, n), 2);
        }
        assert_eq!(log.to_value(), Value::List(vec![record("a", 1), record("b", 2)]));
        log.push(record("c", 4), 2);
        assert_eq!((log.evicted(), log.to_value()), (1, Value::List(vec![record("b", 2), record("c", 4)])));
        // `a` is no longer kept, so a new outcome of it is news.
        log.push(record("a", 5), 2);
        assert_eq!((log.evicted(), log.to_value()), (2, Value::List(vec![record("c", 4), record("a", 5)])));
        let mut back = OutcomeLog::restored(vec![record("c", 4), record("a", 5), record("a", 6)], 2, 2);
        assert_eq!((back.evicted(), back.to_value()), (3, Value::List(vec![record("a", 5), record("a", 6)])));
        back.push(record("a", 7), 2);
        assert_eq!(back.to_value(), Value::List(vec![record("a", 5), record("a", 6)]));
    }
}
