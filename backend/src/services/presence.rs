//! Rules with "only_home" in their config are paused while every registered
//! phone of the account is away. The phones find out themselves (geofence)
//! and only report home or away: the server never knows where they are.

use crate::{models::AutomationRule, schema::phones};
use diesel::prelude::*;
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;

pub fn only_home(config: &JsonValue) -> bool {
    config.get("only_home").and_then(JsonValue::as_bool) == Some(true)
}

/// Accounts with registered phones, all of them away. An account without
/// phones is not here: nobody can tell, so its rules run as usual.
fn empty_homes(phones: Vec<(i32, bool)>) -> Vec<i32> {
    let mut anyone: BTreeMap<i32, bool> = BTreeMap::new();
    for (user_id, at_home) in phones {
        *anyone.entry(user_id).or_default() |= at_home;
    }
    anyone
        .into_iter()
        .filter_map(|(user_id, home)| (!home).then_some(user_id))
        .collect()
}

/// The accounts whose "only_home" rules are paused right now
pub struct EmptyHomes(Vec<i32>);

impl EmptyHomes {
    pub fn load(conn: &mut PgConnection) -> Self {
        let phones = phones::table
            .select((phones::user_id, phones::at_home))
            .load(conn)
            .unwrap_or_else(|e| {
                log::error!("Could not read the phones, no rule is paused: {}", e);
                vec![]
            });
        Self(empty_homes(phones))
    }

    pub fn users(&self) -> &[i32] {
        &self.0
    }

    pub fn pauses(&self, rule: &AutomationRule) -> bool {
        only_home(&rule.config) && self.0.contains(&rule.user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_empty_homes() {
        // 1: one of two at home; 2: both away; 3: away; users without phones never appear
        let phones = vec![
            (1, false),
            (1, true),
            (2, false),
            (3, false),
            (2, false),
            (4, true),
        ];
        assert_eq!(empty_homes(phones), vec![2, 3]);
        assert!(empty_homes(vec![]).is_empty());
    }

    #[test]
    fn test_only_home() {
        assert!(only_home(&json!({"only_home": true})));
        assert!(!only_home(&json!({"only_home": false})));
        assert!(!only_home(&json!({})));
    }
}
