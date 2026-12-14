//! `stream:` of an endpoint: a route that answers as server-sent events (`text/event-stream`)
//! instead of one body. The events are written in the config and sent one `interval` apart.

use super::{Deserialize, Duration, JsonSchema};

/// Most events one `events:` list may hold.
pub const MAX_EVENTS: usize = 1000;
/// Most events one response sends in all (`events` times `repeat`).
pub const MAX_SENT: u64 = 10_000;
/// Longest gap between two events.
pub const MAX_INTERVAL: Duration = Duration::from_secs(3600);
/// The gap when `interval:` is left out.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(1);

/// An endpoint that streams server-sent events. Answers `Content-Type: text/event-stream`; a
/// failure (chaos, a pinned `error`) answers as it does for any route, before the first event.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StreamConfig {
    /// The events, sent in order (1 to 1000).
    pub events: Vec<EventConfig>,
    /// The gap between two events (0 to 1h). Absent = 1s. The first event goes out at once.
    #[serde(default, with = "humantime_serde")]
    #[schemars(schema_with = "crate::schema::duration_text")]
    pub interval: Option<Duration>,
    /// How many times the list is sent, 1 to 10000 (`events` times `repeat` is at most 10000).
    /// Absent = 1. The stream ends after the last event.
    pub repeat: Option<u32>,
}

/// One server-sent event.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventConfig {
    /// The event name (`event:` line). Absent = an unnamed message.
    pub event: Option<String>,
    /// The `id:` line a client sends back as `Last-Event-ID`. Absent = none.
    pub id: Option<String>,
    /// The payload: a string is sent as is (several lines become several `data:` lines), anything
    /// else as one line of JSON.
    pub data: serde_json::Value,
}

impl StreamConfig {
    /// The gap between events.
    #[must_use]
    pub fn gap(&self) -> Duration {
        self.interval.unwrap_or(DEFAULT_INTERVAL)
    }

    /// Times the list is sent.
    #[must_use]
    pub fn times(&self) -> u32 {
        self.repeat.unwrap_or(1)
    }

    /// Checks the ranges.
    ///
    /// # Errors
    /// A message saying which rule failed, led by the field.
    pub fn check(&self) -> Result<(), (&'static str, String)> {
        if self.events.is_empty() || self.events.len() > MAX_EVENTS {
            return Err(("events", format!("events: needs 1 to {MAX_EVENTS} events")));
        }
        if self.gap() > MAX_INTERVAL {
            return Err(("interval", "interval: at most 1h".into()));
        }
        if !(1..=10_000).contains(&self.times()) {
            return Err(("repeat", "repeat: 1 to 10000".into()));
        }
        let sent = self.events.len() as u64 * u64::from(self.times());
        if sent > MAX_SENT {
            return Err((
                "repeat",
                format!("repeat: {sent} events in all; at most {MAX_SENT}"),
            ));
        }
        for (i, e) in self.events.iter().enumerate() {
            for (field, v) in [("event", &e.event), ("id", &e.id)] {
                if v.as_deref()
                    .is_some_and(|s| s.is_empty() || s.contains(['\n', '\r']))
                {
                    return Err(("events", format!("events[{i}].{field}: one non-empty line")));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(yaml: &str) -> StreamConfig {
        serde_yaml_ng::from_str(yaml).expect("parses")
    }

    #[test]
    fn a_stream_reads_with_its_defaults() {
        let s = cfg("events: [{ data: hi }]");
        assert_eq!(s.gap(), DEFAULT_INTERVAL);
        assert_eq!(s.times(), 1);
        assert!(s.check().is_ok());
    }

    #[test]
    fn interval_reads_as_a_duration() {
        assert_eq!(
            cfg("events: [{ data: 1 }]\ninterval: 250ms").gap(),
            Duration::from_millis(250)
        );
    }

    #[test]
    fn an_empty_list_is_refused() {
        assert_eq!(cfg("events: []").check().unwrap_err().0, "events");
    }

    #[test]
    fn too_many_events_in_all_are_refused() {
        let s = cfg("events: [{ data: 1 }, { data: 2 }]\nrepeat: 6000");
        assert_eq!(s.check().unwrap_err().0, "repeat");
    }

    #[test]
    fn an_interval_over_an_hour_is_refused() {
        let s = cfg("events: [{ data: 1 }]\ninterval: 2h");
        assert_eq!(s.check().unwrap_err().0, "interval");
    }

    #[test]
    fn a_multiline_event_name_is_refused() {
        let s = cfg("events: [{ event: \"a\\nb\", data: 1 }]");
        assert_eq!(s.check().unwrap_err().0, "events");
    }

    #[test]
    fn an_unknown_field_is_refused() {
        assert!(serde_yaml_ng::from_str::<StreamConfig>("events: []\nloop: true").is_err());
    }
}
