use crate::{
    db::DbPool,
    integrations::ProviderRegistry,
    lang::Lang,
    models::{AutomationRule, NewAutomationRule, RuleExecution},
    schema::{automation_rules, devices, homes, rule_executions, user_integrations},
    services::{
        automation_engine::AutomationEngine,
        homes::HomeAccess,
        premium,
        presence::{EmptyHomes, MAX_AWAY_HOURS},
        rule_assistant::{self, AssistantError, DailyLimit, DeviceInfo, Draft},
        schedule_computation::{ScheduleComputationService, parse_time_of_day, window_specs},
    },
};
use actix_web::{HttpRequest, HttpResponse, Responder, delete, get, post, put, web};
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::sync::Arc;

/// Check the config keys the schedule computation reads, so a typo is rejected
/// instead of being silently replaced by a default (e.g. the whole day).
/// A rule's name is shown in lists and notifications: some text, not a novel
fn valid_name(name: &str) -> bool {
    (1..=80).contains(&name.trim().chars().count())
}

fn validate_rule_config(rule_type: &str, config: &JsonValue) -> Result<(), String> {
    if !config.is_object() {
        return Err("config must be a JSON object".to_string());
    }

    if let Some(hours) = config.get("cheapest_hours") {
        match hours.as_i64() {
            Some(1..=24) => {}
            _ => return Err("cheapest_hours must be an integer between 1 and 24".to_string()),
        }
    }

    if let Some(threshold) = config.get("price_threshold")
        && !threshold.is_number()
    {
        return Err("price_threshold must be a number (€/kWh)".to_string());
    }

    for key in ["time_range_start", "time_range_end"] {
        if let Some(value) = config.get(key)
            && value.as_str().and_then(parse_time_of_day).is_none()
        {
            return Err(format!("{} must be a time in HH:MM format", key));
        }
    }

    if rule_type == "cheapest_hours"
        && config.get("time_range_start").is_some() != config.get("time_range_end").is_some()
    {
        return Err("time_range_start and time_range_end must be set together".to_string());
    }

    if let Some(stop) = config.get("stop_when_done")
        && !stop.is_boolean()
    {
        return Err("stop_when_done must be true or false".to_string());
    }

    if let Some(only_home) = config.get("only_home")
        && !only_home.is_boolean()
    {
        return Err("only_home must be true or false".to_string());
    }
    // How long nobody has to be at home before the rule pauses
    if let Some(hours) = config.get("away_hours")
        && !hours
            .as_i64()
            .is_some_and(|h| (0..=MAX_AWAY_HOURS).contains(&h))
    {
        return Err(format!(
            "away_hours must be an integer between 0 and {}",
            MAX_AWAY_HOURS
        ));
    }

    // A one-off rule; "once_date" is set by the server when it is armed
    if let Some(once) = config.get("once") {
        if !once.is_boolean() {
            return Err("once must be true or false".to_string());
        }
        if once.as_bool() == Some(true) && rule_type == "manual" {
            return Err("a manual rule cannot be one-off".to_string());
        }
    }
    if let Some(date) = config.get("once_date")
        && date
            .as_str()
            .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .is_none()
    {
        return Err("once_date must be a date in YYYY-MM-DD format".to_string());
    }

    validate_goal(rule_type, config)?;
    validate_windows(config)
}

/// "goal": "deadline" is a cheapest_hours rule with one window that ends at
/// the time the device must be ready; the app shows it as its own rule kind.
fn validate_goal(rule_type: &str, config: &JsonValue) -> Result<(), String> {
    match config.get("goal").map(|g| g.as_str()) {
        None => Ok(()),
        Some(Some("deadline")) => {
            let windows = config
                .get("windows")
                .and_then(|w| w.as_array())
                .map_or(0, |w| w.len());
            if rule_type != "cheapest_hours"
                || windows != 1
                || config.get("cheapest_hours").is_none()
            {
                return Err(
                    "a deadline rule needs cheapest_hours and exactly one window".to_string(),
                );
            }
            Ok(())
        }
        _ => Err("goal must be \"deadline\"".to_string()),
    }
}

/// Check the "windows" list: valid times, no overlaps, and per-window hours that fit.
fn validate_windows(config: &JsonValue) -> Result<(), String> {
    const MAX_WINDOWS: usize = 8;

    if let Some(distribution) = config.get("distribution")
        && !matches!(distribution.as_str(), Some("total") | Some("per_window"))
    {
        return Err("distribution must be \"total\" or \"per_window\"".to_string());
    }

    let Some(list) = config.get("windows") else {
        return Ok(());
    };
    let Some(list) = list.as_array() else {
        return Err("windows must be a list".to_string());
    };
    if list.len() > MAX_WINDOWS {
        return Err(format!("At most {} windows", MAX_WINDOWS));
    }
    for (i, w) in list.iter().enumerate() {
        for key in ["start", "end"] {
            if w.get(key)
                .and_then(|v| v.as_str())
                .and_then(parse_time_of_day)
                .is_none()
            {
                return Err(format!(
                    "Window {}: {} must be a time in HH:MM format",
                    i + 1,
                    key
                ));
            }
        }
        if let Some(hours) = w.get("hours")
            && !matches!(hours.as_i64(), Some(1..=24))
        {
            return Err(format!(
                "Window {}: hours must be an integer between 1 and 24",
                i + 1
            ));
        }
    }

    let specs = window_specs(config);
    let per_window = config.get("distribution").and_then(|d| d.as_str()) == Some("per_window");
    let mut used = [false; 24];
    for (i, spec) in specs.iter().enumerate() {
        let hours = spec.hours_of_day();
        if hours.iter().any(|h| used[*h as usize]) {
            return Err(format!("Window {} overlaps another window", i + 1));
        }
        hours.iter().for_each(|h| used[*h as usize] = true);
        if per_window && let Some(n) = spec.hours.filter(|n| *n > hours.len()) {
            return Err(format!(
                "Window {} lasts {} h and cannot hold {} h",
                i + 1,
                hours.len(),
                n
            ));
        }
    }

    Ok(())
}

/// Turn off the devices that their rules switched on for the current hour,
/// used before the devices themselves are removed.
pub(crate) async fn release_devices(
    pool: &web::Data<DbPool>,
    registry: &web::Data<ProviderRegistry>,
    device_ids: &[i32],
) {
    let rule_ids: Vec<i32> = match pool.get() {
        Ok(mut conn) => automation_rules::table
            .filter(automation_rules::device_id.eq_any(device_ids))
            .select(automation_rules::id)
            .load(&mut conn)
            .unwrap_or_default(),
        Err(_) => return,
    };
    for rule_id in rule_ids {
        release_device(pool, registry, rule_id).await;
    }
}

/// Turn off a rule's device if the rule switched it on for the current hour,
/// used when the rule stops applying (disabled or about to be deleted).
async fn release_device(
    pool: &web::Data<DbPool>,
    registry: &web::Data<ProviderRegistry>,
    rule_id: i32,
) {
    let engine =
        AutomationEngine::new(pool.get_ref().clone(), Arc::new(registry.get_ref().clone()));
    if let Some(result) = engine.release_device_for_rule(rule_id).await
        && !result.success
    {
        log::warn!(
            "Could not turn off device of rule {}: {:?}",
            rule_id,
            result.error_message
        );
    }
}

// ============================================================================
// Request/Response DTOs
// ============================================================================

#[derive(Deserialize)]
pub struct CreateRuleRequest {
    pub device_id: i32,
    pub name: String,
    pub rule_type: String,
    pub action: String,
    pub config: JsonValue,
    #[serde(default)]
    pub is_enabled: Option<bool>,
    #[serde(default)]
    pub priority: Option<i32>,
}

#[derive(Deserialize)]
pub struct UpdateRuleRequest {
    pub name: Option<String>,
    pub rule_type: Option<String>,
    pub action: Option<String>,
    pub config: Option<JsonValue>,
    pub is_enabled: Option<bool>,
    pub priority: Option<i32>,
}

#[derive(Serialize)]
pub struct RuleResponse {
    pub id: i32,
    pub home_id: i32,
    pub device_id: i32,
    pub device_name: String,
    pub name: String,
    pub rule_type: String,
    pub action: String,
    pub config: JsonValue,
    pub is_enabled: bool,
    pub priority: i32,
    pub created_at: String,
    pub updated_at: String,
    pub last_triggered_at: Option<String>,
    /// "only_home" and nobody is at home right now
    pub paused: bool,
}

impl RuleResponse {
    fn new(rule: AutomationRule, device_name: String, empty: &EmptyHomes) -> Self {
        let paused = empty.pauses(&rule);
        RuleResponse {
            id: rule.id,
            home_id: rule.home_id,
            device_id: rule.device_id,
            device_name,
            name: rule.name,
            rule_type: rule.rule_type,
            action: rule.action,
            config: rule.config,
            is_enabled: rule.is_enabled,
            priority: rule.priority,
            created_at: rule.created_at.to_string(),
            updated_at: rule.updated_at.to_string(),
            last_triggered_at: rule.last_triggered_at.map(|t| t.to_string()),
            paused,
        }
    }
}

#[derive(Serialize)]
pub struct ExecutionResponse {
    pub id: i32,
    pub rule_id: i32,
    pub executed_at: String,
    pub action_taken: String,
    pub success: bool,
    pub error_message: Option<String>,
    pub price_at_execution: Option<f64>,
}

// ============================================================================
// Endpoints
// ============================================================================

/// List all automation rules of the home
#[get("")]
pub async fn list_rules(pool: web::Data<DbPool>, home: HomeAccess) -> impl Responder {
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Get rules with device names
    let results: Vec<(AutomationRule, String)> = match automation_rules::table
        .inner_join(devices::table)
        .filter(automation_rules::home_id.eq(home.home_id))
        .select((AutomationRule::as_select(), devices::name))
        .order((automation_rules::priority.asc(), automation_rules::id.asc())) // id breaks ties: stable list
        .load(&mut conn)
    {
        Ok(r) => r,
        Err(_) => return HttpResponse::InternalServerError().body("Error fetching rules"),
    };

    let empty = EmptyHomes::load(&mut conn);
    let response: Vec<RuleResponse> = results
        .into_iter()
        .map(|(rule, device_name)| RuleResponse::new(rule, device_name, &empty))
        .collect();

    HttpResponse::Ok().json(response)
}

/// Get a specific rule by ID
#[get("/{rule_id}")]
pub async fn get_rule(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    path: web::Path<i32>,
) -> impl Responder {
    let rule_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    let result: Option<(AutomationRule, String)> = automation_rules::table
        .inner_join(devices::table)
        .filter(automation_rules::id.eq(rule_id))
        .filter(automation_rules::home_id.eq(home.home_id))
        .select((AutomationRule::as_select(), devices::name))
        .first(&mut conn)
        .optional()
        .unwrap_or(None);

    match result {
        Some((rule, device_name)) => {
            let empty = EmptyHomes::load(&mut conn);
            HttpResponse::Ok().json(RuleResponse::new(rule, device_name, &empty))
        }
        None => HttpResponse::NotFound().body("Rule not found"),
    }
}

/// Create a new automation rule
#[post("")]
pub async fn create_rule(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    body: web::Json<CreateRuleRequest>,
) -> impl Responder {
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Validate rule_type
    let valid_types = [
        "price_threshold",
        "cheapest_hours",
        "time_schedule",
        "manual",
    ];
    if !valid_types.contains(&body.rule_type.as_str()) {
        return HttpResponse::BadRequest().body(format!(
            "Invalid rule_type. Must be one of: {:?}",
            valid_types
        ));
    }

    // Validate action
    let valid_actions = ["turn_on", "turn_off", "toggle"];
    if !valid_actions.contains(&body.action.as_str()) {
        return HttpResponse::BadRequest().body(format!(
            "Invalid action. Must be one of: {:?}",
            valid_actions
        ));
    }

    if let Err(e) = validate_rule_config(&body.rule_type, &body.config) {
        return HttpResponse::BadRequest().body(e);
    }
    if !valid_name(&body.name) {
        return HttpResponse::BadRequest().body("The name must have between 1 and 80 characters");
    }

    // The device has to be in this home
    let device_in_home = devices::table
        .filter(devices::id.eq(body.device_id))
        .filter(devices::home_id.eq(home.home_id))
        .select(devices::id)
        .first::<i32>(&mut conn)
        .is_ok();

    if !device_in_home {
        return HttpResponse::NotFound().body("Device not found");
    }

    // The free plan has a few rules, among all the owner's homes; more need
    // their paid plan, which covers everybody in the home
    if !premium::user_has_premium(&mut conn, home.owner_id) {
        let owned = homes::table
            .filter(homes::owner_id.eq(home.owner_id))
            .select(homes::id);
        let rules: i64 = automation_rules::table
            .filter(automation_rules::home_id.eq_any(owned))
            .count()
            .get_result(&mut conn)
            .unwrap_or(0);
        if rules >= premium::FREE_RULES {
            return HttpResponse::PaymentRequired()
                .body(format!("The free plan has {} rules", premium::FREE_RULES));
        }
    }

    // Create the rule
    let new_rule = NewAutomationRule {
        home_id: home.home_id,
        device_id: body.device_id,
        name: body.name.clone(),
        rule_type: body.rule_type.clone(),
        action: body.action.clone(),
        config: body.config.clone(),
        is_enabled: body.is_enabled.unwrap_or(true),
        priority: body.priority.unwrap_or(100),
    };

    match diesel::insert_into(automation_rules::table)
        .values(&new_rule)
        .get_result::<AutomationRule>(&mut conn)
    {
        Ok(rule) => {
            // Compute schedules for this new rule; a pick for the current hour is
            // executed by the cron's per-minute job
            let schedule_service = ScheduleComputationService::new(pool.get_ref().clone());
            if let Err(e) = schedule_service.arm_once(rule.id) {
                log::warn!("Failed to arm one-off rule {}: {}", rule.id, e);
            }
            if let Err(e) = schedule_service.refresh_rule(rule.id) {
                log::warn!("Failed to compute schedule for new rule {}: {}", rule.id, e);
            }

            // With "once_date" filled in
            let rule = automation_rules::table
                .find(rule.id)
                .first::<AutomationRule>(&mut conn)
                .unwrap_or(rule);
            HttpResponse::Created().json(rule)
        }
        Err(e) => HttpResponse::InternalServerError().body(format!("Failed to create rule: {}", e)),
    }
}

#[derive(Deserialize)]
pub struct DraftRuleRequest {
    pub text: String,
}

/// Asked when the model's rule does not pass the checks
fn draft_not_valid(lang: Lang) -> &'static str {
    lang.pick(
        "No n'he sabut fer una regla vàlida. Prova de dir-ho d'una altra manera, \
         per exemple: «carrega el patinet 4 hores abans de les 8».",
        "No he sabido hacer una regla válida. Prueba a decirlo de otra manera, \
         por ejemplo: «carga el patinete 4 horas antes de las 8».",
        "I couldn't make a valid rule from that. Try saying it another way, \
         for example: \"charge the scooter for 4 hours before 8 am\".",
    )
}

/// Checks the model's rule as if the user had typed it, and that it uses
/// one of their devices
fn check_draft(draft: &Draft, devices: &[DeviceInfo]) -> Result<(), String> {
    let device = devices
        .iter()
        .find(|d| Some(d.id) == draft.device_id)
        .ok_or("unknown device")?;
    let rule_type = draft.rule_type.as_deref().ok_or("no rule_type")?;
    if !["price_threshold", "cheapest_hours", "time_schedule"].contains(&rule_type) {
        return Err(format!("rule_type {}", rule_type));
    }
    // The app's form only makes rules that switch the device on
    if draft.action.as_deref() != Some("turn_on") {
        return Err("action".to_string());
    }
    let config = draft.config.as_ref().ok_or("no config")?;
    validate_rule_config(rule_type, config)?;
    if config.get("stop_when_done").and_then(|s| s.as_bool()) == Some(true)
        && !device.measures_power
    {
        return Err("stop_when_done on a plug that does not measure".to_string());
    }
    Ok(())
}

/// Turns a rule written in plain words into a draft the app shows filled in.
/// Nothing is saved. Paid feature.
#[post("/draft")]
pub async fn draft_rule(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    limit: web::Data<DailyLimit>,
    home: HomeAccess,
    body: web::Json<DraftRuleRequest>,
) -> impl Responder {
    let text = body.text.trim();
    if text.is_empty() || text.chars().count() > rule_assistant::MAX_TEXT_CHARS {
        return HttpResponse::BadRequest().body(format!(
            "text must have between 1 and {} characters",
            rule_assistant::MAX_TEXT_CHARS
        ));
    }

    let (devices, local_now): (Vec<DeviceInfo>, _) = {
        let Ok(mut conn) = pool.get() else {
            return HttpResponse::InternalServerError().body("Database connection error");
        };
        if !premium::user_has_premium(&mut conn, home.owner_id) {
            return HttpResponse::PaymentRequired()
                .body("Rules written in plain words need the paid plan");
        }
        let local_now = crate::zones::of_home(&mut conn, home.home_id).now();
        let devices = devices::table
            .inner_join(user_integrations::table)
            .filter(devices::home_id.eq(home.home_id))
            .filter(user_integrations::is_active.eq(true))
            .select((devices::id, devices::name, devices::measures_power))
            .load::<(i32, String, Option<bool>)>(&mut conn)
            .unwrap_or_default()
            .into_iter()
            .map(|(id, name, measures)| DeviceInfo {
                id,
                name,
                measures_power: measures == Some(true),
            })
            .collect();
        (devices, local_now)
    };
    if devices.is_empty() {
        return HttpResponse::BadRequest().body("No devices");
    }
    if !rule_assistant::is_configured() {
        return HttpResponse::ServiceUnavailable()
            .body("Rules written in plain words are not available");
    }
    if !limit.take(home.user_id, crate::time::today()) {
        return HttpResponse::TooManyRequests().body("Daily limit reached");
    }

    let lang = Lang::of(&req);
    let draft = match rule_assistant::draft_rule(text, &devices, lang, local_now).await {
        Ok(draft) => draft,
        Err(AssistantError::NotConfigured) => {
            return HttpResponse::ServiceUnavailable()
                .body("Rules written in plain words are not available");
        }
        Err(AssistantError::Service(e)) => {
            log::warn!("Rule draft failed for user {}: {}", home.user_id, e);
            return HttpResponse::BadGateway().body("The assistant did not answer");
        }
    };
    if draft.question.is_some() {
        return HttpResponse::Ok().json(Draft {
            question: draft.question,
            ..Default::default()
        });
    }
    if let Err(e) = check_draft(&draft, &devices) {
        log::info!("Rule draft for user {} not valid: {}", home.user_id, e);
        return HttpResponse::Ok().json(Draft {
            question: Some(draft_not_valid(lang).to_string()),
            ..Default::default()
        });
    }
    HttpResponse::Ok().json(draft)
}

/// Update an existing rule
#[put("/{rule_id}")]
pub async fn update_rule(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    home: HomeAccess,
    path: web::Path<i32>,
    body: web::Json<UpdateRuleRequest>,
) -> impl Responder {
    let rule_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Verify rule exists and belongs to user
    let current_rule_type = match automation_rules::table
        .filter(automation_rules::id.eq(rule_id))
        .filter(automation_rules::home_id.eq(home.home_id))
        .select(automation_rules::rule_type)
        .first::<String>(&mut conn)
    {
        Ok(t) => t,
        Err(_) => return HttpResponse::NotFound().body("Rule not found"),
    };

    if body.name.as_deref().is_some_and(|name| !valid_name(name)) {
        return HttpResponse::BadRequest().body("The name must have between 1 and 80 characters");
    }

    // Validate rule_type if provided
    if let Some(ref rule_type) = body.rule_type {
        let valid_types = [
            "price_threshold",
            "cheapest_hours",
            "time_schedule",
            "manual",
        ];
        if !valid_types.contains(&rule_type.as_str()) {
            return HttpResponse::BadRequest().body("Invalid rule_type");
        }
    }

    // Validate action if provided
    if let Some(ref action) = body.action {
        let valid_actions = ["turn_on", "turn_off", "toggle"];
        if !valid_actions.contains(&action.as_str()) {
            return HttpResponse::BadRequest().body("Invalid action");
        }
    }

    if let Some(ref config) = body.config {
        let rule_type = body.rule_type.as_deref().unwrap_or(&current_rule_type);
        if let Err(e) = validate_rule_config(rule_type, config) {
            return HttpResponse::BadRequest().body(e);
        }
    }

    // Build update query
    let now = crate::time::now_naive();

    // Update each field if provided
    if let Some(ref name) = body.name {
        diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
            .set(automation_rules::name.eq(name))
            .execute(&mut conn)
            .ok();
    }

    if let Some(ref rule_type) = body.rule_type {
        diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
            .set(automation_rules::rule_type.eq(rule_type))
            .execute(&mut conn)
            .ok();
    }

    if let Some(ref action) = body.action {
        diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
            .set(automation_rules::action.eq(action))
            .execute(&mut conn)
            .ok();
    }

    if let Some(ref config) = body.config {
        diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
            .set(automation_rules::config.eq(config))
            .execute(&mut conn)
            .ok();
    }

    if let Some(is_enabled) = body.is_enabled {
        diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
            .set(automation_rules::is_enabled.eq(is_enabled))
            .execute(&mut conn)
            .ok();
    }

    if let Some(priority) = body.priority {
        diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
            .set(automation_rules::priority.eq(priority))
            .execute(&mut conn)
            .ok();
    }

    // Update the updated_at timestamp
    diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
        .set(automation_rules::updated_at.eq(now))
        .execute(&mut conn)
        .ok();

    // Recompute schedules if config, enabled status, or rule type changed
    let should_recompute = body.config.is_some()
        || body.is_enabled.is_some()
        || body.rule_type.is_some()
        || body.action.is_some();

    if should_recompute {
        let schedule_service = ScheduleComputationService::new(pool.get_ref().clone());
        // Edited or enabled again: a one-off rule applies to the next window
        if (body.config.is_some() || body.is_enabled == Some(true))
            && let Err(e) = schedule_service.arm_once(rule_id)
        {
            log::warn!("Failed to arm one-off rule {}: {}", rule_id, e);
        }
        if let Err(e) = schedule_service.refresh_rule(rule_id) {
            log::warn!("Failed to recompute schedule for rule {}: {}", rule_id, e);
        }
    }

    if body.is_enabled == Some(false) {
        // The plug may take its time: no database connection is held meanwhile
        drop(conn);
        release_device(&pool, &registry, rule_id).await;
        conn = match pool.get() {
            Ok(c) => c,
            Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
        };
    }

    // Return updated rule
    match automation_rules::table
        .find(rule_id)
        .first::<AutomationRule>(&mut conn)
    {
        Ok(rule) => HttpResponse::Ok().json(rule),
        Err(_) => HttpResponse::InternalServerError().body("Error fetching updated rule"),
    }
}

/// Delete a rule
#[delete("/{rule_id}")]
pub async fn delete_rule(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    home: HomeAccess,
    path: web::Path<i32>,
) -> impl Responder {
    let rule_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Verify rule exists and belongs to user
    let rule_exists = automation_rules::table
        .filter(automation_rules::id.eq(rule_id))
        .filter(automation_rules::home_id.eq(home.home_id))
        .select(automation_rules::id)
        .first::<i32>(&mut conn)
        .is_ok();

    if !rule_exists {
        return HttpResponse::NotFound().body("Rule not found");
    }

    // Turn the device off first if this rule has it on right now
    // (the execution log cascades away with the rule). The plug may take its
    // time: no database connection is held meanwhile.
    drop(conn);
    release_device(&pool, &registry, rule_id).await;
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Delete rule (executions will cascade)
    match diesel::delete(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
        .execute(&mut conn)
    {
        Ok(_) => HttpResponse::Ok().json(serde_json::json!({"deleted": true})),
        Err(_) => HttpResponse::InternalServerError().body("Failed to delete rule"),
    }
}

/// Toggle a rule's enabled status
#[post("/{rule_id}/toggle")]
pub async fn toggle_rule(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    home: HomeAccess,
    path: web::Path<i32>,
) -> impl Responder {
    let rule_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Get current rule
    let (mut rule, device_name): (AutomationRule, String) = match automation_rules::table
        .inner_join(devices::table)
        .filter(automation_rules::id.eq(rule_id))
        .filter(automation_rules::home_id.eq(home.home_id))
        .select((AutomationRule::as_select(), devices::name))
        .first(&mut conn)
    {
        Ok(r) => r,
        Err(_) => return HttpResponse::NotFound().body("Rule not found"),
    };

    // Toggle enabled status
    let new_status = !rule.is_enabled;
    let now = crate::time::now_naive();

    diesel::update(automation_rules::table.filter(automation_rules::id.eq(rule_id)))
        .set((
            automation_rules::is_enabled.eq(new_status),
            automation_rules::updated_at.eq(now),
        ))
        .execute(&mut conn)
        .ok();

    // Recompute schedules: enabled rules get their hours, disabled ones lose the pending ones
    let schedule_service = ScheduleComputationService::new(pool.get_ref().clone());
    if new_status && let Err(e) = schedule_service.arm_once(rule_id) {
        log::warn!("Failed to arm one-off rule {}: {}", rule_id, e);
    }
    if let Err(e) = schedule_service.refresh_rule(rule_id) {
        log::warn!(
            "Failed to recompute schedule for toggled rule {}: {}",
            rule_id,
            e
        );
    }

    if !new_status {
        // The plug may take its time: no database connection is held meanwhile
        drop(conn);
        release_device(&pool, &registry, rule_id).await;
        conn = match pool.get() {
            Ok(c) => c,
            Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
        };
    }

    // The app reads the whole rule back (Response<Rule>), not just the new status
    rule.is_enabled = new_status;
    rule.updated_at = now;
    let empty = EmptyHomes::load(&mut conn);
    HttpResponse::Ok().json(RuleResponse::new(rule, device_name, &empty))
}

/// Get execution history for a rule
#[get("/{rule_id}/executions")]
pub async fn get_rule_executions(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    path: web::Path<i32>,
    query: web::Query<PaginationQuery>,
) -> impl Responder {
    let rule_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Verify rule belongs to user
    let rule_exists = automation_rules::table
        .filter(automation_rules::id.eq(rule_id))
        .filter(automation_rules::home_id.eq(home.home_id))
        .select(automation_rules::id)
        .first::<i32>(&mut conn)
        .is_ok();

    if !rule_exists {
        return HttpResponse::NotFound().body("Rule not found");
    }

    let limit = query.limit.unwrap_or(50).min(100);
    let offset = query.offset.unwrap_or(0);
    let zone = crate::zones::of_home(&mut conn, home.home_id);

    let executions: Vec<RuleExecution> = match rule_executions::table
        .filter(rule_executions::rule_id.eq(rule_id))
        .order(rule_executions::executed_at.desc())
        .limit(limit as i64)
        .offset(offset as i64)
        .load(&mut conn)
    {
        Ok(e) => e,
        Err(_) => return HttpResponse::InternalServerError().body("Error fetching executions"),
    };

    let response: Vec<ExecutionResponse> = executions
        .into_iter()
        .map(|e| ExecutionResponse {
            id: e.id,
            rule_id: e.rule_id,
            executed_at: zone.to_local(e.executed_at).to_string(),
            action_taken: e.action_taken,
            success: e.success,
            error_message: e.error_message,
            price_at_execution: e.price_at_execution,
        })
        .collect();

    HttpResponse::Ok().json(response)
}

#[derive(Deserialize)]
pub struct PaginationQuery {
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_rule_request_deserialization() {
        let json = r#"{
            "device_id": 1,
            "name": "Night heating",
            "rule_type": "cheapest_hours",
            "action": "turn_on",
            "config": {"hours_needed": 3, "window_start": "00:00", "window_end": "08:00"}
        }"#;
        let request: CreateRuleRequest = serde_json::from_str(json).unwrap();
        assert_eq!(request.device_id, 1);
        assert_eq!(request.name, "Night heating");
        assert_eq!(request.rule_type, "cheapest_hours");
    }

    #[test]
    fn test_update_rule_request_partial() {
        let json = r#"{"is_enabled": false}"#;
        let request: UpdateRuleRequest = serde_json::from_str(json).unwrap();
        assert_eq!(request.is_enabled, Some(false));
        assert!(request.name.is_none());
    }

    #[test]
    fn test_pagination_query_defaults() {
        let json = r#"{}"#;
        let query: PaginationQuery = serde_json::from_str(json).unwrap();
        assert!(query.limit.is_none());
        assert!(query.offset.is_none());
    }

    #[test]
    fn test_validate_only_home() {
        use serde_json::json;
        let ok = |c| validate_rule_config("cheapest_hours", &c).is_ok();
        assert!(ok(
            serde_json::json!({"cheapest_hours": 4, "only_home": true})
        ));
        assert!(!ok(
            serde_json::json!({"cheapest_hours": 4, "only_home": "yes"})
        ));
        assert!(ok(
            serde_json::json!({"cheapest_hours": 4, "only_home": true, "away_hours": 24})
        ));
        for hours in [json!(-1), json!(169), json!("24"), json!(1.5)] {
            assert!(!ok(
                serde_json::json!({"cheapest_hours": 4, "only_home": true, "away_hours": hours})
            ));
        }
    }

    #[test]
    fn test_validate_once() {
        let ok = |t, c| validate_rule_config(t, &c).is_ok();
        assert!(ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "once": true})
        ));
        assert!(ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "once": true, "once_date": "2026-10-23"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "once": "yes"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "once_date": "demà"})
        ));
        assert!(!ok("manual", serde_json::json!({"once": true})));
    }

    #[test]
    fn test_check_draft() {
        let devices = vec![
            DeviceInfo {
                id: 1,
                name: "Patinet".to_string(),
                measures_power: false,
            },
            DeviceInfo {
                id: 2,
                name: "Termo".to_string(),
                measures_power: true,
            },
        ];
        let draft = |device: i32, rule_type: &str, config: JsonValue| Draft {
            device_id: Some(device),
            rule_type: Some(rule_type.to_string()),
            action: Some("turn_on".to_string()),
            config: Some(config),
            ..Default::default()
        };
        let ok = |d: Draft| check_draft(&d, &devices).is_ok();
        assert!(ok(draft(
            1,
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4})
        )));
        assert!(ok(draft(
            2,
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 2, "stop_when_done": true})
        )));
        // Someone else's device, a plug that does not measure, a bad config, manual
        assert!(!ok(draft(
            9,
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4})
        )));
        assert!(!ok(draft(
            1,
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "stop_when_done": true})
        )));
        assert!(!ok(draft(
            1,
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 40})
        )));
        assert!(!ok(draft(1, "manual", serde_json::json!({}))));
    }

    #[test]
    fn test_validate_stop_when_done() {
        let ok = |c| validate_rule_config("cheapest_hours", &c).is_ok();
        assert!(ok(
            serde_json::json!({"cheapest_hours": 4, "stop_when_done": true})
        ));
        assert!(ok(
            serde_json::json!({"cheapest_hours": 4, "stop_when_done": false})
        ));
        assert!(!ok(
            serde_json::json!({"cheapest_hours": 4, "stop_when_done": "yes"})
        ));
    }

    #[test]
    fn test_validate_deadline_goal() {
        let ok = |t: &str, c: JsonValue| validate_rule_config(t, &c).is_ok();
        let window = serde_json::json!([{"start": "20:00", "end": "08:00"}]);
        assert!(ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "windows": window, "distribution": "total", "goal": "deadline"})
        ));
        // Needs exactly one window and a number of hours
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "goal": "deadline"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"windows": window, "goal": "deadline"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 2, "goal": "deadline",
                "windows": [{"start": "08:00", "end": "10:00"}, {"start": "20:00", "end": "22:00"}]})
        ));
        assert!(!ok(
            "time_schedule",
            serde_json::json!({"windows": window, "goal": "deadline"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 4, "windows": window, "goal": "other"})
        ));
    }

    #[test]
    fn test_validate_rule_config() {
        let ok = |t: &str, c: JsonValue| validate_rule_config(t, &c).is_ok();

        assert!(ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 6})
        ));
        assert!(ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 6, "time_range_start": "19:00", "time_range_end": "07:00"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 0})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": "6"})
        ));
        assert!(!ok(
            "cheapest_hours",
            serde_json::json!({"cheapest_hours": 6, "time_range_start": "19:00"})
        ));
        assert!(!ok(
            "time_schedule",
            serde_json::json!({"time_range_start": "7h30"})
        ));
        assert!(ok(
            "price_threshold",
            serde_json::json!({"price_threshold": 0.12})
        ));
        assert!(!ok(
            "price_threshold",
            serde_json::json!({"price_threshold": "0,12"})
        ));
        assert!(ok("manual", serde_json::json!({})));

        let windows = |w: JsonValue, distribution: &str| serde_json::json!({"cheapest_hours": 3, "windows": w, "distribution": distribution});
        assert!(ok(
            "cheapest_hours",
            windows(
                serde_json::json!([
                    {"start": "14:00", "end": "16:00", "hours": 1},
                    {"start": "20:00", "end": "06:00", "hours": 4}
                ]),
                "per_window"
            )
        ));
        // Overlap (15:00 in both)
        assert!(!ok(
            "cheapest_hours",
            windows(
                serde_json::json!([
                    {"start": "14:00", "end": "16:00"}, {"start": "15:00", "end": "18:00"}
                ]),
                "total"
            )
        ));
        // Overlap across midnight
        assert!(!ok(
            "cheapest_hours",
            windows(
                serde_json::json!([
                    {"start": "22:00", "end": "02:00"}, {"start": "01:00", "end": "03:00"}
                ]),
                "total"
            )
        ));
        // 3 h do not fit in a 2 h window
        assert!(!ok(
            "cheapest_hours",
            windows(
                serde_json::json!([
                    {"start": "14:00", "end": "16:00", "hours": 3}
                ]),
                "per_window"
            )
        ));
        assert!(!ok(
            "cheapest_hours",
            windows(
                serde_json::json!([{"start": "14h", "end": "16:00"}]),
                "total"
            )
        ));
        assert!(!ok(
            "cheapest_hours",
            windows(serde_json::json!([]), "random")
        ));
        assert!(!ok("manual", serde_json::json!([])));
    }
}
