//! Rules with "only_home" in their config are paused while every registered
//! phone of the account is away; with "away_hours", only once they have all
//! been away that long (e.g. 24: holidays, not a day out). The phones find out
//! themselves (geofence) and only report home or away: the server never knows
//! where they are.

use crate::{models::AutomationRule, schema::phones};
use chrono::{Duration, NaiveDateTime};
use diesel::prelude::*;
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;

/// Longest wait a rule can ask for: a week
pub const MAX_AWAY_HOURS: i64 = 168;

/// How long the home must be empty before the rule pauses; None when the rule
/// runs whether there is somebody or not
fn pause_after(config: &JsonValue) -> Option<Duration> {
    if config.get("only_home").and_then(JsonValue::as_bool) != Some(true) {
        return None;
    }
    let hours = config
        .get("away_hours")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0);
    Some(Duration::hours(hours.clamp(0, MAX_AWAY_HOURS)))
}

/// The accounts whose registered phones are all away, and since when the last
/// one is. `phones`: (user, away since, None at home). An account without
/// phones is not here: nobody can tell, so its rules run as usual.
fn empty_homes(phones: Vec<(i32, Option<NaiveDateTime>)>) -> BTreeMap<i32, NaiveDateTime> {
    let mut homes: BTreeMap<i32, Option<NaiveDateTime>> = BTreeMap::new();
    for (user_id, away_since) in phones {
        homes
            .entry(user_id)
            .and_modify(|last| *last = last.zip(away_since).map(|(a, b)| a.max(b)))
            .or_insert(away_since);
    }
    homes
        .into_iter()
        .filter_map(|(user_id, since)| Some((user_id, since?)))
        .collect()
}

/// The accounts with nobody at home right now
pub struct EmptyHomes {
    since: BTreeMap<i32, NaiveDateTime>,
    now: NaiveDateTime,
}

impl EmptyHomes {
    pub fn load(conn: &mut PgConnection) -> Self {
        let phones = phones::table
            .select((phones::user_id, phones::away_since))
            .load(conn)
            .unwrap_or_else(|e| {
                log::error!("Could not read the phones, no rule is paused: {}", e);
                vec![]
            });
        Self {
            since: empty_homes(phones),
            now: crate::time::now_naive(),
        }
    }

    pub fn users(&self) -> Vec<i32> {
        self.since.keys().copied().collect()
    }

    pub fn pauses(&self, rule: &AutomationRule) -> bool {
        self.pauses_config(rule.user_id, &rule.config)
    }

    fn pauses_config(&self, user_id: i32, config: &JsonValue) -> bool {
        match (pause_after(config), self.since.get(&user_id)) {
            (Some(wait), Some(since)) => *since + wait <= self.now,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(hour: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 29)
            .unwrap()
            .and_hms_opt(hour, 0, 0)
            .unwrap()
    }

    #[test]
    fn test_empty_homes() {
        // 1: one of two at home; 2: both away; 3: at home. Users without phones never appear
        let phones = vec![
            (1, Some(at(8))),
            (1, None),
            (2, Some(at(9))),
            (2, Some(at(11))),
            (2, Some(at(10))),
            (3, None),
            (1, Some(at(9))),
        ];
        // Empty since the last one left
        assert_eq!(empty_homes(phones), BTreeMap::from([(2, at(11))]));
        assert!(empty_homes(vec![]).is_empty());
    }

    #[test]
    fn test_pauses_after_the_hours_of_the_rule() {
        let left = at(8);
        let homes = |hours: i64| EmptyHomes {
            since: BTreeMap::from([(1, left)]),
            now: left + Duration::hours(hours),
        };
        let heater = json!({"only_home": true});
        let boiler = json!({"only_home": true, "away_hours": 24});
        assert!(homes(0).pauses_config(1, &heater));
        assert!(!homes(0).pauses_config(1, &boiler));
        assert!(!homes(23).pauses_config(1, &boiler));
        assert!(homes(24).pauses_config(1, &boiler));
        // Somebody at home, or a rule that does not care
        assert!(!homes(99).pauses_config(2, &boiler));
        assert!(!homes(99).pauses_config(1, &json!({"away_hours": 24})));
        assert!(!homes(99).pauses_config(1, &json!({"only_home": false})));
    }
}
