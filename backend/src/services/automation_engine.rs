use crate::{
    db::DbPool,
    integrations::{DeviceState, ProviderError, ProviderRegistry},
    models::{
        AutomationRule, ExecutionStatus, NewRuleExecution, RuleAction, ScheduledExecution,
        UpdateScheduledExecution,
    },
    schema::{automation_rules, devices, rule_executions, scheduled_executions, user_integrations},
    services::{presence::EmptyHomes, tariff::Tariff},
};
use chrono::{NaiveDateTime, Timelike};
use diesel::prelude::*;
use log::{error, info, warn};
use serde_json::Value as JsonValue;
use std::sync::Arc;

/// Result of evaluating a rule
#[derive(Debug, Clone)]
pub struct RuleEvaluation {
    pub rule_id: i32,
    pub should_trigger: bool,
    pub action: RuleAction,
    pub reason: String,
}

/// Result of executing a rule action
#[derive(Debug, Clone)]
pub struct ExecutionResult {
    pub rule_id: i32,
    pub success: bool,
    pub error_message: Option<String>,
    pub price_at_execution: Option<f64>,
    pub device_state_before: Option<JsonValue>,
    pub device_state_after: Option<JsonValue>,
}

/// Rows that do not keep a device on: the hour was missed, or it is paused
/// because nobody is at home
const NOT_HOLDING: [&str; 2] = ["missed", "away"];

/// Whether a paused rule still has to switch its device off, from its last
/// order (action, success): it did not end in a successful switch-off
fn needs_release(last: Option<&(String, bool)>) -> bool {
    last.is_some_and(|(action, success)| !(action == "turn_off" && *success))
}

/// Minutes to wait after each failed attempt before the next one; after the
/// last, the action is given up as failed. Half an hour in all: long enough
/// for a plug cloud to come back, short enough to warn the user in time.
const RETRY_DELAYS_MIN: [i64; 7] = [1, 1, 2, 3, 5, 8, 10];

/// How long to wait after the `failures`-th failed attempt, None to give up
fn retry_delay(failures: usize) -> Option<chrono::Duration> {
    RETRY_DELAYS_MIN
        .get(failures.checked_sub(1)?)
        .map(|minutes| chrono::Duration::minutes(*minutes))
}

/// The automation engine that evaluates and executes rules
pub struct AutomationEngine {
    pool: DbPool,
    provider_registry: Arc<ProviderRegistry>,
}

impl AutomationEngine {
    pub fn new(pool: DbPool, provider_registry: Arc<ProviderRegistry>) -> Self {
        Self {
            pool,
            provider_registry,
        }
    }

    /// What the home pays in the hour of `now`
    fn get_current_price(&self, now: &NaiveDateTime, home_id: i32) -> Option<f64> {
        let mut conn = self.pool.get().ok()?;
        Tariff::of_home(&mut conn, home_id)
            .at(&mut conn, *now)
            .ok()
            .flatten()
    }

    /// Execute a rule action on the device
    async fn execute_rule(
        &self,
        rule: &AutomationRule,
        evaluation: &RuleEvaluation,
        current_price: Option<f64>,
    ) -> ExecutionResult {
        let mut conn = match self.pool.get() {
            Ok(c) => c,
            Err(e) => {
                return ExecutionResult {
                    rule_id: rule.id,
                    success: false,
                    error_message: Some(format!("Database connection error: {}", e)),
                    price_at_execution: current_price,
                    device_state_before: None,
                    device_state_after: None,
                };
            }
        };

        // Get device and integration info
        let device_info: Option<(i32, String, String, String)> = devices::table
            .inner_join(user_integrations::table)
            .filter(devices::id.eq(rule.device_id))
            .select((
                user_integrations::id,
                devices::external_id,
                user_integrations::provider_name,
                user_integrations::credentials_json,
            ))
            .first(&mut conn)
            .optional()
            .unwrap_or(None);

        // The device may take seconds to answer: no database connection is
        // held while it is asked and told
        drop(conn);

        let (integration_id, external_id, provider_name, credentials_json) = match device_info {
            Some(info) => info,
            None => {
                return ExecutionResult {
                    rule_id: rule.id,
                    success: false,
                    error_message: Some("Device or integration not found".to_string()),
                    price_at_execution: current_price,
                    device_state_before: None,
                    device_state_after: None,
                };
            }
        };

        // Get the provider
        let provider = match self.provider_registry.get(&provider_name) {
            Some(p) => p,
            None => {
                return ExecutionResult {
                    rule_id: rule.id,
                    success: false,
                    error_message: Some(format!("Provider '{}' not found", provider_name)),
                    price_at_execution: current_price,
                    device_state_before: None,
                    device_state_after: None,
                };
            }
        };

        // Parse credentials
        let mut credentials: JsonValue =
            match crate::services::credentials::decrypt(&credentials_json) {
                Ok(c) => c,
                Err(e) => {
                    return ExecutionResult {
                        rule_id: rule.id,
                        success: false,
                        error_message: Some(format!("Invalid credentials: {}", e)),
                        price_at_execution: current_price,
                        device_state_before: None,
                        device_state_after: None,
                    };
                }
            };

        // Get device state before action
        let state_before = provider
            .get_device_state(&credentials, &external_id)
            .await
            .ok();

        // Execute the action (with automatic token refresh on auth failure)
        let action_result = self
            .execute_action_with_retry(
                &provider,
                &mut credentials,
                &external_id,
                &evaluation.action,
                &state_before,
                integration_id,
            )
            .await;

        match action_result {
            Ok(result) => {
                let mut conn = self.pool.get().ok();

                // Update last_triggered_at
                let now = crate::time::now_naive();
                if let Some(conn) = conn.as_mut() {
                    diesel::update(
                        automation_rules::table.filter(automation_rules::id.eq(rule.id)),
                    )
                    .set(automation_rules::last_triggered_at.eq(Some(now)))
                    .execute(conn)
                    .ok();
                }

                // Keep the cached device state in step with what we just did
                let is_on =
                    result
                        .new_state
                        .as_ref()
                        .map(|s| s.is_on)
                        .or(match evaluation.action {
                            RuleAction::TurnOn => Some(true),
                            RuleAction::TurnOff => Some(false),
                            RuleAction::Toggle => None,
                        });
                if let (true, Some(is_on), Some(conn)) = (result.success, is_on, conn.as_mut()) {
                    diesel::update(devices::table.filter(devices::id.eq(rule.device_id)))
                        .set(devices::is_on.eq(is_on))
                        .execute(conn)
                        .ok();
                }

                ExecutionResult {
                    rule_id: rule.id,
                    success: result.success,
                    error_message: result.message,
                    price_at_execution: current_price,
                    device_state_before: state_before.and_then(|s| serde_json::to_value(s).ok()),
                    device_state_after: result.new_state.and_then(|s| serde_json::to_value(s).ok()),
                }
            }
            Err(e) => ExecutionResult {
                rule_id: rule.id,
                success: false,
                error_message: Some(e.to_string()),
                price_at_execution: current_price,
                device_state_before: state_before.and_then(|s| serde_json::to_value(s).ok()),
                device_state_after: None,
            },
        }
    }

    /// Execute an action with automatic token refresh on authentication failure
    async fn execute_action_with_retry(
        &self,
        provider: &std::sync::Arc<dyn crate::integrations::SmartHomeProvider>,
        credentials: &mut JsonValue,
        external_id: &str,
        action: &RuleAction,
        state_before: &Option<DeviceState>,
        integration_id: i32,
    ) -> Result<crate::integrations::DeviceActionResult, ProviderError> {
        // First attempt
        let first_result = self
            .execute_single_action(provider, credentials, external_id, action, state_before)
            .await;

        match &first_result {
            Err(ProviderError::AuthenticationFailed(_))
            | Err(ProviderError::InvalidCredentials) => {
                // Token might be expired - try to refresh
                warn!(
                    "Authentication failed, attempting to refresh credentials for integration {}",
                    integration_id
                );

                match provider.refresh_credentials(credentials).await {
                    Ok(new_credentials) => {
                        info!("Credentials refreshed successfully, updating database");

                        // Update credentials in database
                        if let Err(e) =
                            self.update_integration_credentials(integration_id, &new_credentials)
                        {
                            error!("Failed to update credentials in database: {}", e);
                        }

                        // Update local credentials and retry
                        *credentials = new_credentials;
                        self.execute_single_action(
                            provider,
                            credentials,
                            external_id,
                            action,
                            state_before,
                        )
                        .await
                    }
                    Err(e) => {
                        error!("Failed to refresh credentials: {}", e);
                        Err(ProviderError::AuthenticationFailed(format!(
                            "Token expired and refresh failed: {}",
                            e
                        )))
                    }
                }
            }
            _ => first_result,
        }
    }

    /// Execute a single action without retry
    async fn execute_single_action(
        &self,
        provider: &std::sync::Arc<dyn crate::integrations::SmartHomeProvider>,
        credentials: &JsonValue,
        external_id: &str,
        action: &RuleAction,
        state_before: &Option<DeviceState>,
    ) -> Result<crate::integrations::DeviceActionResult, ProviderError> {
        match action {
            RuleAction::TurnOn => provider.turn_on(credentials, external_id).await,
            RuleAction::TurnOff => provider.turn_off(credentials, external_id).await,
            RuleAction::Toggle => {
                if state_before.as_ref().map(|s| s.is_on).unwrap_or(false) {
                    provider.turn_off(credentials, external_id).await
                } else {
                    provider.turn_on(credentials, external_id).await
                }
            }
        }
    }

    /// Update integration credentials in the database
    fn update_integration_credentials(
        &self,
        integration_id: i32,
        new_credentials: &JsonValue,
    ) -> Result<(), String> {
        let mut conn = self.pool.get().map_err(|e| e.to_string())?;

        let credentials_str = crate::services::credentials::encrypt(new_credentials);

        diesel::update(user_integrations::table.filter(user_integrations::id.eq(integration_id)))
            .set(user_integrations::credentials_json.eq(credentials_str))
            .execute(&mut conn)
            .map_err(|e| format!("Failed to update credentials: {}", e))?;

        info!("Updated credentials for integration {}", integration_id);
        Ok(())
    }

    /// Log an execution to the database
    fn log_execution(&self, result: &ExecutionResult, evaluation: &RuleEvaluation) {
        let mut conn = match self.pool.get() {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to get connection for logging: {}", e);
                return;
            }
        };

        let new_execution = NewRuleExecution {
            rule_id: result.rule_id,
            action_taken: evaluation.action.as_str().to_string(),
            success: result.success,
            error_message: result.error_message.clone(),
            price_at_execution: result.price_at_execution,
            device_state_before: result.device_state_before.clone(),
            device_state_after: result.device_state_after.clone(),
        };

        if let Err(e) = diesel::insert_into(rule_executions::table)
            .values(&new_execution)
            .execute(&mut conn)
        {
            error!("Failed to log execution: {}", e);
        }
    }

    // =========================================================================
    // Scheduled Execution Methods
    // =========================================================================

    /// Execute all scheduled actions for the current hour
    /// Also turn off devices that are NOT scheduled for the current hour (inverse action)
    pub async fn execute_current_hour(&self) -> Vec<ExecutionResult> {
        let mut results = Vec::new();
        let now = crate::time::now_naive();
        let current_hour_start = now.date().and_hms_opt(now.hour(), 0, 0).unwrap();

        let mut conn = match self.pool.get() {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to get connection: {}", e);
                return results;
            }
        };

        // Rules paused because nobody is at home leave this hour as "away"
        let empty = EmptyHomes::load(&mut conn);
        self.pause_current_hour(&mut conn, &empty);

        // Get pending scheduled executions for current hour
        let pending_executions: Vec<(ScheduledExecution, AutomationRule)> =
            scheduled_executions::table
                .inner_join(automation_rules::table)
                .filter(scheduled_executions::scheduled_hour.eq(current_hour_start))
                .filter(scheduled_executions::status.eq(ExecutionStatus::Pending.as_str()))
                .filter(automation_rules::is_enabled.eq(true))
                .select((ScheduledExecution::as_select(), AutomationRule::as_select()))
                .load(&mut conn)
                .unwrap_or_default();

        info!(
            "Found {} pending scheduled executions for hour {}",
            pending_executions.len(),
            current_hour_start
        );

        // Rules and devices scheduled for this hour, whatever the status: an execution
        // already done (e.g. before a cron restart) or being retried must not be undone
        // by the inverse turn-off below.
        let (scheduled_rule_ids, scheduled_device_ids): (Vec<i32>, Vec<i32>) =
            scheduled_executions::table
                .inner_join(automation_rules::table)
                .filter(scheduled_executions::scheduled_hour.eq(current_hour_start))
                .filter(scheduled_executions::status.ne(ExecutionStatus::Away.as_str()))
                .select((automation_rules::id, automation_rules::device_id))
                .load::<(i32, i32)>(&mut conn)
                .unwrap_or_default()
                .into_iter()
                .unzip();

        // Execute scheduled actions (turn on)
        for (scheduled, rule) in pending_executions {
            if let Some(result) = self.claim_and_execute(&scheduled, &rule).await {
                results.push(result);
            }
        }

        // Find rules that should turn OFF (not scheduled for current hour but have "turn_on" action).
        // Skip devices that another rule keeps on this hour.
        let mut rules_to_turn_off: Vec<AutomationRule> = automation_rules::table
            .filter(automation_rules::is_enabled.eq(true))
            .filter(automation_rules::action.eq("turn_on"))
            .filter(automation_rules::id.ne_all(&scheduled_rule_ids))
            .filter(automation_rules::device_id.ne_all(&scheduled_device_ids))
            .load(&mut conn)
            .unwrap_or_default();

        // A one-off rule is disabled the moment its window ends: its device is
        // still on from the hour before and nothing else would switch it off
        let previous_hour = current_hour_start - chrono::Duration::hours(1);
        let ended_once: Vec<AutomationRule> = automation_rules::table
            .inner_join(scheduled_executions::table)
            .filter(automation_rules::is_enabled.eq(false))
            .filter(automation_rules::action.eq("turn_on"))
            .filter(automation_rules::device_id.ne_all(&scheduled_device_ids))
            .filter(scheduled_executions::scheduled_hour.eq(previous_hour))
            .filter(scheduled_executions::status.ne_all(NOT_HOLDING))
            .select(AutomationRule::as_select())
            .load(&mut conn)
            .unwrap_or_default();
        rules_to_turn_off.extend(
            ended_once
                .into_iter()
                .filter(|rule| crate::services::schedule_computation::is_once(&rule.config)),
        );

        // For each rule not scheduled this hour, turn off the device (once per device)
        let mut turned_off_devices: Vec<i32> = Vec::new();
        for rule in rules_to_turn_off {
            // Paused rules send nothing but the switch-off of `release_paused_rules`
            if turned_off_devices.contains(&rule.device_id) || empty.pauses(&rule) {
                continue;
            }
            // Only rules that plan hours switch off outside them. The hour
            // before counts too: at midnight, a device left on by yesterday's
            // last hour is switched off even if today has no hour at all
            // (no price under the threshold, or no prices yet).
            let today_start = now.date().and_hms_opt(0, 0, 0).unwrap();
            let today_end = now.date().and_hms_opt(23, 59, 59).unwrap();

            let has_schedule_today: bool = scheduled_executions::table
                .filter(scheduled_executions::rule_id.eq(rule.id))
                .filter(scheduled_executions::scheduled_hour.ge(today_start.min(previous_hour)))
                .filter(scheduled_executions::scheduled_hour.le(today_end))
                .select(scheduled_executions::id)
                .first::<i32>(&mut conn)
                .is_ok();

            // Only turn off if this rule has scheduled executions (it's an automated rule)
            if has_schedule_today {
                info!(
                    "Rule {} not scheduled for hour {}, turning off device {}",
                    rule.id, current_hour_start, rule.device_id
                );

                let current_price = self.get_current_price(&now, rule.home_id);
                let evaluation = RuleEvaluation {
                    rule_id: rule.id,
                    should_trigger: true,
                    action: RuleAction::TurnOff,
                    reason: format!("Not scheduled for hour {} - auto turn off", now.hour()),
                };

                turned_off_devices.push(rule.device_id);
                let result = self.execute_rule(&rule, &evaluation, current_price).await;
                self.log_execution(&result, &evaluation);
                results.push(result);
            }
        }

        results
    }

    /// Execute a specific scheduled execution
    async fn execute_scheduled_execution(
        &self,
        scheduled: &ScheduledExecution,
        rule: &AutomationRule,
    ) -> ExecutionResult {
        let current_price = self.get_current_price(&crate::time::now_naive(), rule.home_id);
        let action = RuleAction::parse(&scheduled.expected_action).unwrap_or(RuleAction::TurnOn);

        let evaluation = RuleEvaluation {
            rule_id: rule.id,
            should_trigger: true,
            action: action.clone(),
            reason: format!("Scheduled execution for hour {}", scheduled.scheduled_hour),
        };

        // Execute the action
        let result = self.execute_rule(rule, &evaluation, current_price).await;

        // Log the execution to rule_executions
        self.log_execution(&result, &evaluation);

        // Update the scheduled_execution status
        self.update_scheduled_status(scheduled.id, &result).await;

        result
    }

    /// Update the status of a scheduled execution based on result
    async fn update_scheduled_status(&self, scheduled_id: i32, result: &ExecutionResult) {
        let mut conn = match self.pool.get() {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to get connection for status update: {}", e);
                return;
            }
        };

        let now = crate::time::now_naive();

        if result.success {
            // Mark as executed
            let update = UpdateScheduledExecution {
                status: Some(ExecutionStatus::Executed.as_str().to_string()),
                executed_at: Some(now),
                execution_id: None, // TODO: get the execution_id from log
                retry_count: None,
                last_retry_at: None,
                next_retry_at: Some(None),
            };

            diesel::update(
                scheduled_executions::table.filter(scheduled_executions::id.eq(scheduled_id)),
            )
            .set(&update)
            .execute(&mut conn)
            .ok();
        } else {
            // Get current retry count
            let current: Option<ScheduledExecution> = scheduled_executions::table
                .filter(scheduled_executions::id.eq(scheduled_id))
                .first(&mut conn)
                .optional()
                .unwrap_or(None);

            if let Some(sched) = current {
                let new_retry_count = sched.retry_count + 1;

                let delay = retry_delay(new_retry_count.max(1) as usize);
                // Out of attempts: failed. Otherwise again later, further apart each time
                let update = UpdateScheduledExecution {
                    status: Some(
                        if delay.is_some() {
                            ExecutionStatus::Retrying
                        } else {
                            ExecutionStatus::Failed
                        }
                        .as_str()
                        .to_string(),
                    ),
                    executed_at: None,
                    execution_id: None,
                    retry_count: Some(new_retry_count),
                    last_retry_at: Some(now),
                    next_retry_at: Some(delay.map(|d| now + d)),
                };

                diesel::update(
                    scheduled_executions::table.filter(scheduled_executions::id.eq(scheduled_id)),
                )
                .set(&update)
                .execute(&mut conn)
                .ok();
            }
        }
    }

    /// Retry failed scheduled executions that are due
    pub async fn retry_failed_executions(&self) -> Vec<ExecutionResult> {
        let mut results = Vec::new();
        let now = crate::time::now_naive();

        let mut conn = match self.pool.get() {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to get connection: {}", e);
                return results;
            }
        };

        // Executions due now: retries whose time has come, and pending hours of
        // the current hour (e.g. a rule created or enabled in the middle of it,
        // or paused until somebody came back home)
        let current_hour = crate::time::current_hour();
        let retrying_executions: Vec<(ScheduledExecution, AutomationRule)> =
            scheduled_executions::table
                .inner_join(automation_rules::table)
                .filter(automation_rules::is_enabled.eq(true))
                .filter(
                    scheduled_executions::status
                        .eq(ExecutionStatus::Retrying.as_str())
                        .and(scheduled_executions::next_retry_at.le(now))
                        .or(scheduled_executions::status
                            .eq_any([
                                ExecutionStatus::Pending.as_str(),
                                ExecutionStatus::Away.as_str(),
                            ])
                            .and(scheduled_executions::scheduled_hour.eq(current_hour))),
                )
                .select((ScheduledExecution::as_select(), AutomationRule::as_select()))
                .load(&mut conn)
                .unwrap_or_default();
        let empty = EmptyHomes::load(&mut conn);
        let retrying_executions: Vec<_> = retrying_executions
            .into_iter()
            .filter(|(s, rule)| s.scheduled_hour < current_hour || !empty.pauses(rule))
            .collect();

        if !retrying_executions.is_empty() {
            info!("Found {} executions to retry", retrying_executions.len());
        }

        for (scheduled, rule) in retrying_executions {
            // Check if the hour has passed - if so, mark as missed
            let current_hour = now.date().and_hms_opt(now.hour(), 0, 0).unwrap();
            if scheduled.scheduled_hour < current_hour {
                // Hour has passed, mark as missed
                let update = UpdateScheduledExecution {
                    status: Some(ExecutionStatus::Missed.as_str().to_string()),
                    executed_at: None,
                    execution_id: None,
                    retry_count: None,
                    last_retry_at: Some(now),
                    next_retry_at: Some(None),
                };

                diesel::update(
                    scheduled_executions::table.filter(scheduled_executions::id.eq(scheduled.id)),
                )
                .set(&update)
                .execute(&mut conn)
                .ok();

                warn!(
                    "Scheduled execution {} for rule {} marked as missed - hour passed",
                    scheduled.id, rule.id
                );
            } else if let Some(result) = self.claim_and_execute(&scheduled, &rule).await {
                results.push(result);
            }
        }

        results.extend(self.retry_failed_turn_offs().await);
        results
    }

    /// Execute a scheduled hour unless another runner already took it. The row is
    /// moved to "executing" atomically, so the hourly and per-minute jobs (or two
    /// overlapping per-minute passes) never send the same command twice.
    async fn claim_and_execute(
        &self,
        scheduled: &ScheduledExecution,
        rule: &AutomationRule,
    ) -> Option<ExecutionResult> {
        let mut conn = self.pool.get().ok()?;
        let claimed = diesel::update(
            scheduled_executions::table
                .filter(scheduled_executions::id.eq(scheduled.id))
                .filter(scheduled_executions::status.eq_any([
                    ExecutionStatus::Pending.as_str(),
                    ExecutionStatus::Retrying.as_str(),
                    ExecutionStatus::Away.as_str(),
                ])),
        )
        .set(scheduled_executions::status.eq(ExecutionStatus::Executing.as_str()))
        .execute(&mut conn)
        .unwrap_or(0);

        if claimed == 0 {
            return None;
        }
        Some(self.execute_scheduled_execution(scheduled, rule).await)
    }

    /// Turn a rule's device off if the rule switched it on for the current hour
    /// and no other enabled rule keeps it on. Used when a rule is disabled or
    /// about to be deleted. Returns None when nothing had to be done.
    pub async fn release_device_for_rule(&self, rule_id: i32) -> Option<ExecutionResult> {
        let mut conn = self.pool.get().ok()?;
        let current_hour = crate::time::current_hour();

        let rule: AutomationRule = automation_rules::table
            .find(rule_id)
            .first(&mut conn)
            .ok()?;
        if rule.action != "turn_on" {
            return None;
        }

        let switched_on_now = scheduled_executions::table
            .filter(scheduled_executions::rule_id.eq(rule.id))
            .filter(scheduled_executions::scheduled_hour.eq(current_hour))
            .filter(scheduled_executions::status.eq_any(["executed", "executing", "retrying"]))
            .select(scheduled_executions::id)
            .first::<i32>(&mut conn)
            .is_ok();
        if !switched_on_now {
            return None;
        }

        let kept_on_by_other_rule = scheduled_executions::table
            .inner_join(automation_rules::table)
            .filter(automation_rules::device_id.eq(rule.device_id))
            .filter(automation_rules::id.ne(rule.id))
            .filter(automation_rules::is_enabled.eq(true))
            .filter(scheduled_executions::scheduled_hour.eq(current_hour))
            .filter(scheduled_executions::status.ne_all(NOT_HOLDING))
            .select(scheduled_executions::id)
            .first::<i32>(&mut conn)
            .is_ok();
        if kept_on_by_other_rule {
            return None;
        }

        info!(
            "Rule {} no longer applies, turning off device {}",
            rule.id, rule.device_id
        );
        let evaluation = RuleEvaluation {
            rule_id: rule.id,
            should_trigger: true,
            action: RuleAction::TurnOff,
            reason: "Rule disabled or deleted - turn off".to_string(),
        };
        drop(conn);
        let current_price = self.get_current_price(&crate::time::now_naive(), rule.home_id);
        let result = self.execute_rule(&rule, &evaluation, current_price).await;
        self.log_execution(&result, &evaluation);
        Some(result)
    }

    /// The rules paused because nobody is at home
    fn paused_rules(conn: &mut PgConnection, empty: &EmptyHomes) -> Vec<AutomationRule> {
        let homes = empty.homes();
        if homes.is_empty() {
            return vec![];
        }
        automation_rules::table
            .filter(automation_rules::is_enabled.eq(true))
            .filter(automation_rules::home_id.eq_any(homes))
            .select(AutomationRule::as_select())
            .load(conn)
            .unwrap_or_default()
            .into_iter()
            .filter(|rule| empty.pauses(rule))
            .collect()
    }

    /// Leaves the current hour of the paused rules as "away", also when it had
    /// already switched the device on: if somebody comes back within the hour,
    /// the per-minute job runs it (again).
    fn pause_current_hour(
        &self,
        conn: &mut PgConnection,
        empty: &EmptyHomes,
    ) -> Vec<AutomationRule> {
        let rules = Self::paused_rules(conn, empty);
        let ids: Vec<i32> = rules.iter().map(|r| r.id).collect();
        let paused = diesel::update(
            scheduled_executions::table
                .filter(scheduled_executions::rule_id.eq_any(&ids))
                .filter(scheduled_executions::scheduled_hour.eq(crate::time::current_hour()))
                .filter(
                    scheduled_executions::status
                        .eq_any([
                            ExecutionStatus::Pending.as_str(),
                            ExecutionStatus::Retrying.as_str(),
                        ])
                        .or(scheduled_executions::status
                            .eq(ExecutionStatus::Executed.as_str())
                            .and(
                                scheduled_executions::expected_action
                                    .eq(RuleAction::TurnOn.as_str()),
                            )),
                ),
        )
        .set((
            scheduled_executions::status.eq(ExecutionStatus::Away.as_str()),
            scheduled_executions::retry_count.eq(0),
            scheduled_executions::next_retry_at.eq(None::<NaiveDateTime>),
        ))
        .execute(conn);
        match paused {
            Ok(n) if n > 0 => info!("Nobody at home: {} rules paused this hour", n),
            Ok(_) => {}
            Err(e) => error!("Failed to pause the rules of empty homes: {}", e),
        }
        rules
    }

    /// Everybody left home: switch off what the paused rules had on. Run every
    /// minute; once a device is off, nothing else is sent until somebody is back.
    pub async fn release_paused_rules(&self) -> Vec<ExecutionResult> {
        const MAX_ATTEMPTS_PER_HOUR: i64 = 5;
        let mut results = Vec::new();
        let Ok(mut conn) = self.pool.get() else {
            return results;
        };
        let current_hour = crate::time::current_hour();
        let empty = EmptyHomes::load(&mut conn);

        for rule in self.pause_current_hour(&mut conn, &empty) {
            if rule.action != RuleAction::TurnOn.as_str() {
                continue;
            }
            let last: Option<(String, bool)> = rule_executions::table
                .filter(rule_executions::rule_id.eq(rule.id))
                .order(rule_executions::executed_at.desc())
                .select((rule_executions::action_taken, rule_executions::success))
                .first(&mut conn)
                .optional()
                .unwrap_or(None);
            if !needs_release(last.as_ref()) {
                continue;
            }
            let failed_this_hour: i64 = rule_executions::table
                .filter(rule_executions::rule_id.eq(rule.id))
                .filter(rule_executions::executed_at.ge(current_hour))
                .filter(rule_executions::action_taken.eq(RuleAction::TurnOff.as_str()))
                .filter(rule_executions::success.eq(false))
                .count()
                .get_result(&mut conn)
                .unwrap_or(0);
            if failed_this_hour >= MAX_ATTEMPTS_PER_HOUR {
                continue;
            }
            // Another rule that is not paused wants it on
            let kept_on = scheduled_executions::table
                .inner_join(automation_rules::table)
                .filter(automation_rules::device_id.eq(rule.device_id))
                .filter(automation_rules::is_enabled.eq(true))
                .filter(scheduled_executions::scheduled_hour.eq(current_hour))
                .filter(scheduled_executions::status.ne_all(NOT_HOLDING))
                .select(AutomationRule::as_select())
                .load(&mut conn)
                .unwrap_or_default()
                .iter()
                .any(|other| !empty.pauses(other));
            if kept_on {
                continue;
            }

            info!(
                "Nobody at home: rule {} paused, turning off device {}",
                rule.id, rule.device_id
            );
            let evaluation = RuleEvaluation {
                rule_id: rule.id,
                should_trigger: true,
                action: RuleAction::TurnOff,
                reason: "Nobody at home - turn off".to_string(),
            };
            let current_price = self.get_current_price(&crate::time::now_naive(), rule.home_id);
            let result = self.execute_rule(&rule, &evaluation, current_price).await;
            self.log_execution(&result, &evaluation);
            results.push(result);
        }
        results
    }

    /// Retry the hourly inverse turn-off when it failed, spaced as any other retry.
    async fn retry_failed_turn_offs(&self) -> Vec<ExecutionResult> {
        const MAX_ATTEMPTS: usize = RETRY_DELAYS_MIN.len() + 1;
        let mut results = Vec::new();
        let Ok(mut conn) = self.pool.get() else {
            return results;
        };
        let current_hour = crate::time::current_hour();
        let empty = EmptyHomes::load(&mut conn);

        // Turn-offs logged this hour, newest first
        let now = crate::time::now_naive();
        let attempts: Vec<(i32, bool, NaiveDateTime)> = rule_executions::table
            .filter(rule_executions::executed_at.ge(current_hour))
            .filter(rule_executions::action_taken.eq(RuleAction::TurnOff.as_str()))
            .order(rule_executions::executed_at.desc())
            .select((
                rule_executions::rule_id,
                rule_executions::success,
                rule_executions::executed_at,
            ))
            .load(&mut conn)
            .unwrap_or_default();

        let mut seen: Vec<i32> = Vec::new();
        for (rule_id, success, last_attempt) in &attempts {
            if seen.contains(rule_id) {
                continue;
            }
            seen.push(*rule_id);
            let tries = attempts.iter().filter(|(id, _, _)| id == rule_id).count();
            if *success {
                continue;
            }
            match retry_delay(tries) {
                Some(delay) if now - *last_attempt >= delay => {}
                _ => continue, // not yet, or given up
            }

            // Only while the rule is still enabled (or is a one-off that just
            // ended, disabled with its device still on) and not scheduled now
            let Ok(rule) = automation_rules::table
                .find(rule_id)
                .first::<AutomationRule>(&mut conn)
            else {
                continue;
            };
            if !rule.is_enabled && !crate::services::schedule_computation::is_once(&rule.config) {
                continue;
            }
            if empty.pauses(&rule) {
                continue; // release_paused_rules takes care of it
            }
            let scheduled_now = scheduled_executions::table
                .inner_join(automation_rules::table)
                .filter(automation_rules::device_id.eq(rule.device_id))
                .filter(scheduled_executions::scheduled_hour.eq(current_hour))
                .filter(scheduled_executions::status.ne_all(NOT_HOLDING))
                .select(scheduled_executions::id)
                .first::<i32>(&mut conn)
                .is_ok();
            if scheduled_now {
                continue;
            }

            warn!(
                "Retrying turn-off of device {} (attempt {})",
                rule.device_id,
                tries + 1
            );
            let evaluation = RuleEvaluation {
                rule_id: rule.id,
                should_trigger: true,
                action: RuleAction::TurnOff,
                reason: format!(
                    "Retry of failed auto turn off ({}/{})",
                    tries + 1,
                    MAX_ATTEMPTS
                ),
            };
            let current_price = self.get_current_price(&crate::time::now_naive(), rule.home_id);
            let result = self.execute_rule(&rule, &evaluation, current_price).await;
            self.log_execution(&result, &evaluation);
            results.push(result);
        }

        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_retries_are_spaced_and_end() {
        // After the first failures, a minute; later further apart; then give up
        assert_eq!(retry_delay(0), None);
        assert_eq!(retry_delay(1), Some(chrono::Duration::minutes(1)));
        assert_eq!(retry_delay(5), Some(chrono::Duration::minutes(5)));
        assert_eq!(retry_delay(7), Some(chrono::Duration::minutes(10)));
        assert_eq!(retry_delay(8), None);
        // All of them fit in the hour they belong to
        assert!(RETRY_DELAYS_MIN.iter().sum::<i64>() <= 30);
    }
    use serde_json::json;

    #[test]
    fn test_rule_evaluation_struct() {
        let eval = RuleEvaluation {
            rule_id: 1,
            should_trigger: true,
            action: RuleAction::TurnOn,
            reason: "Test reason".to_string(),
        };
        assert!(eval.should_trigger);
        assert_eq!(eval.action, RuleAction::TurnOn);
    }

    #[test]
    fn test_needs_release() {
        let order = |action: &str, success| Some((action.to_string(), success));
        assert!(needs_release(order("turn_on", true).as_ref()));
        // It may have reached the plug even if the answer did not come back
        assert!(needs_release(order("turn_on", false).as_ref()));
        assert!(needs_release(order("turn_off", false).as_ref()));
        // Already off (somebody may have switched it on by hand since)
        assert!(!needs_release(order("turn_off", true).as_ref()));
        assert!(!needs_release(None));
    }

    #[test]
    fn test_execution_result_struct() {
        let result = ExecutionResult {
            rule_id: 1,
            success: true,
            error_message: None,
            price_at_execution: Some(0.15),
            device_state_before: None,
            device_state_after: Some(json!({"is_on": true})),
        };
        assert!(result.success);
        assert_eq!(result.price_at_execution, Some(0.15));
    }

    use crate::{
        integrations::{DeviceActionResult, DiscoveredDevice, SmartHomeProvider},
        schema::{homes, phones, users},
    };
    use std::sync::Mutex;

    /// A plug that keeps the orders it gets; `broken` makes them fail
    #[derive(Default)]
    struct FakePlug {
        orders: Mutex<Vec<&'static str>>,
        broken: Mutex<bool>,
    }

    impl FakePlug {
        fn order(&self, order: &'static str, is_on: bool) -> DeviceActionResult {
            self.orders.lock().unwrap().push(order);
            let success = !*self.broken.lock().unwrap();
            DeviceActionResult {
                success,
                message: None,
                new_state: success.then_some(DeviceState {
                    is_on,
                    brightness: None,
                    temperature: None,
                    power_consumption_watts: None,
                }),
            }
        }

        fn take(&self) -> Vec<&'static str> {
            std::mem::take(&mut *self.orders.lock().unwrap())
        }
    }

    #[async_trait::async_trait]
    impl SmartHomeProvider for FakePlug {
        fn provider_name(&self) -> &'static str {
            "fake"
        }
        fn display_name(&self) -> &'static str {
            "Fake"
        }
        async fn login(&self, credentials: &JsonValue) -> Result<JsonValue, ProviderError> {
            Ok(credentials.clone())
        }
        async fn list_devices(
            &self,
            _: &JsonValue,
        ) -> Result<Vec<DiscoveredDevice>, ProviderError> {
            Ok(vec![])
        }
        async fn get_device_state(
            &self,
            _: &JsonValue,
            _: &str,
        ) -> Result<DeviceState, ProviderError> {
            Err(ProviderError::Timeout)
        }
        async fn turn_on(
            &self,
            _: &JsonValue,
            _: &str,
        ) -> Result<DeviceActionResult, ProviderError> {
            Ok(self.order("on", true))
        }
        async fn turn_off(
            &self,
            _: &JsonValue,
            _: &str,
        ) -> Result<DeviceActionResult, ProviderError> {
            Ok(self.order("off", false))
        }
    }

    /// Everybody leaves and somebody comes back within the hour. Needs an
    /// empty database: TEST_DATABASE_URL=... cargo test -- --ignored
    #[actix_web::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn test_rules_pause_while_nobody_is_home() {
        let pool = crate::db::init_pool(&std::env::var("TEST_DATABASE_URL").unwrap());
        let mut conn = pool.get().unwrap();
        diesel::delete(users::table).execute(&mut conn).unwrap();
        let user: i32 = diesel::insert_into(users::table)
            .values((
                users::username.eq("home-test"),
                users::password_hash.eq("x"),
            ))
            .returning(users::id)
            .get_result(&mut conn)
            .unwrap();
        let home: i32 = diesel::insert_into(homes::table)
            .values(homes::owner_id.eq(user))
            .returning(homes::id)
            .get_result(&mut conn)
            .unwrap();
        let integration: i32 = diesel::insert_into(user_integrations::table)
            .values((
                user_integrations::user_id.eq(user),
                user_integrations::provider_name.eq("fake"),
                user_integrations::credentials_json
                    .eq(crate::services::credentials::encrypt(&json!({}))),
            ))
            .returning(user_integrations::id)
            .get_result(&mut conn)
            .unwrap();
        let mut add_rule = |only_home: bool| -> (i32, i32) {
            let device: i32 = diesel::insert_into(devices::table)
                .values((
                    devices::integration_id.eq(integration),
                    devices::home_id.eq(home),
                    // One plug per rule: an integration has each device once
                    devices::external_id.eq(format!("plug-{}", only_home)),
                    devices::name.eq("Plug"),
                    devices::device_type.eq("switch"),
                ))
                .returning(devices::id)
                .get_result(&mut conn)
                .unwrap();
            let rule: i32 = diesel::insert_into(automation_rules::table)
                .values((
                    automation_rules::home_id.eq(home),
                    automation_rules::device_id.eq(device),
                    automation_rules::name.eq("Rule"),
                    automation_rules::rule_type.eq("time_schedule"),
                    automation_rules::action.eq("turn_on"),
                    automation_rules::config.eq(json!({"only_home": only_home})),
                ))
                .returning(automation_rules::id)
                .get_result(&mut conn)
                .unwrap();
            diesel::insert_into(scheduled_executions::table)
                .values((
                    scheduled_executions::rule_id.eq(rule),
                    scheduled_executions::scheduled_hour.eq(crate::time::current_hour()),
                    scheduled_executions::expected_action.eq("turn_on"),
                    scheduled_executions::status.eq("pending"),
                ))
                .execute(&mut conn)
                .unwrap();
            (rule, device)
        };
        let (rule, device) = add_rule(true);

        let status = |rule: i32| -> String {
            scheduled_executions::table
                .filter(scheduled_executions::rule_id.eq(rule))
                .select(scheduled_executions::status)
                .first(&mut pool.get().unwrap())
                .unwrap()
        };
        let phone = |id: &str, at_home: bool| {
            let away_since = (!at_home).then(crate::time::now_naive);
            diesel::insert_into(phones::table)
                .values((
                    phones::home_id.eq(home),
                    phones::user_id.eq(user),
                    phones::installation_id.eq(id),
                    phones::name.eq(id),
                    phones::at_home.eq(at_home),
                    phones::seen_at.eq(crate::time::now_naive()),
                    phones::away_since.eq(away_since),
                ))
                .on_conflict((phones::home_id, phones::installation_id))
                .do_update()
                .set((
                    phones::at_home.eq(at_home),
                    phones::away_since.eq(away_since),
                ))
                .execute(&mut pool.get().unwrap())
                .unwrap();
        };
        let plug = Arc::new(FakePlug::default());
        let mut registry = ProviderRegistry::new();
        registry.register(plug.clone());
        let engine = AutomationEngine::new(pool.clone(), Arc::new(registry));
        // What the cron does every minute
        let minute = async || {
            engine.release_paused_rules().await;
            engine.retry_failed_executions().await;
        };

        // No phones registered: the rule runs as always
        engine.execute_current_hour().await;
        assert_eq!(plug.take(), ["on"]);

        // One of the two phones leaves: nothing changes
        phone("a", false);
        phone("b", true);
        minute().await;
        assert!(plug.take().is_empty());
        assert_eq!(status(rule), "executed");

        // The last one leaves: off, retried when it fails, and then silence
        phone("b", false);
        *plug.broken.lock().unwrap() = true;
        minute().await;
        assert_eq!(plug.take(), ["off"]);
        assert_eq!(status(rule), "away");
        *plug.broken.lock().unwrap() = false;
        minute().await;
        assert_eq!(plug.take(), ["off"]);
        minute().await;
        engine.execute_current_hour().await;
        assert!(plug.take().is_empty());

        // Somebody is back within the hour: on again
        phone("a", true);
        minute().await;
        assert_eq!(plug.take(), ["on"]);
        assert_eq!(status(rule), "executed");

        // A rule that waits 24 h goes on when they leave, and stops the next day
        let away_hours = |hours: i64| {
            diesel::update(automation_rules::table.find(rule))
                .set(automation_rules::config.eq(json!({"only_home": true, "away_hours": hours})))
                .execute(&mut pool.get().unwrap())
                .unwrap();
        };
        away_hours(24);
        phone("a", false);
        minute().await;
        assert!(plug.take().is_empty());
        assert_eq!(status(rule), "executed");
        diesel::update(phones::table)
            .set(phones::away_since.eq(crate::time::now_naive() - chrono::Duration::hours(25)))
            .execute(&mut pool.get().unwrap())
            .unwrap();
        minute().await;
        assert_eq!(plug.take(), ["off"]);
        assert_eq!(status(rule), "away");
        away_hours(0);
        phone("a", true);
        minute().await;
        assert_eq!(plug.take(), ["on"]);

        // Another rule of the same device that does not need anybody keeps it on
        let (other, other_device) = add_rule(false);
        diesel::update(automation_rules::table.find(other))
            .set(automation_rules::device_id.eq(device))
            .execute(&mut pool.get().unwrap())
            .unwrap();
        assert_ne!(device, other_device);
        minute().await;
        assert_eq!(plug.take(), ["on"]);
        phone("a", false);
        minute().await;
        assert!(plug.take().is_empty());
        assert_eq!(
            (status(rule).as_str(), status(other).as_str()),
            ("away", "executed")
        );
    }
}
