use crate::{
    db::DbPool,
    integrations::{ProviderError, ProviderRegistry},
    models::{Device, UserIntegration},
    schema::{automation_rules, devices, user_integrations},
    services::{
        credentials,
        homes::{HomeAccess, access, default_home},
        live_state::LiveState,
        power_monitor,
        schedule_computation::ScheduleComputationService,
    },
};
use actix_web::{HttpResponse, Responder, delete, get, post, web};
use diesel::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub struct DeviceResponse {
    pub id: i32,
    pub integration_id: i32,
    pub external_id: String,
    pub name: String,
    pub device_type: String,
    pub is_managed: bool,
    pub provider_name: String,
    /// Device on/off state - defaults to false since we don't query real state on list
    /// The actual state is determined by controlling the device
    pub is_on: bool,
    /// Watts the appliance draws when on (set by the user), for the savings
    pub power_watts: Option<i32>,
    /// The plug reports its power, so the savings use what it measures
    pub measures_power: bool,
    /// Whether the plug answered the last time it was asked: false when it (or
    /// its cloud) did not, and `is_on` is then the last known state. Absent
    /// while nobody has asked yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reachable: Option<bool>,
}

#[derive(Deserialize)]
pub struct SyncDevicesRequest {
    pub integration_id: i32,
}

#[derive(Deserialize)]
pub struct ListDevicesQuery {
    /// If true, query real device states from providers (slower but accurate)
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Deserialize)]
pub struct DeviceActionRequest {
    pub action: String, // "turn_on" or "turn_off"
}

#[derive(Deserialize)]
pub struct UpdateDeviceRequest {
    pub is_managed: Option<bool>,
    pub name: Option<String>,
    /// Watts when on; 0 clears it
    pub power_watts: Option<i32>,
    /// Moves the device, with its rules, to another home of the same owner
    pub home_id: Option<i32>,
}

/// How long the list waits for states being read in the background
const FRESH_STATE_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// List all the devices of the home
/// Query params:
///   - refresh: if true, fetch real device states from providers (slower but accurate)
#[get("")]
pub async fn list_devices(
    pool: web::Data<DbPool>,
    live: web::Data<LiveState>,
    home: HomeAccess,
    query: web::Query<ListDevicesQuery>,
) -> impl Responder {
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // The integrations the devices of this home come from
    let in_home = devices::table
        .filter(devices::home_id.eq(home.home_id))
        .select(devices::integration_id);
    let integrations: Vec<UserIntegration> = match user_integrations::table
        .filter(user_integrations::id.eq_any(in_home))
        .filter(user_integrations::is_active.eq(true))
        .load(&mut conn)
    {
        Ok(i) => i,
        Err(_) => return HttpResponse::InternalServerError().body("Error fetching integrations"),
    };

    if integrations.is_empty() {
        return HttpResponse::Ok().json(Vec::<DeviceResponse>::new());
    }

    // The devices are never asked from here: a plug that is off the network
    // takes seconds to give up on. The states are kept fresh in the background
    // and this waits only the moment a healthy home needs to answer.
    if query.refresh {
        drop(conn);
        live.clone()
            .into_inner()
            .refresh(&integrations, FRESH_STATE_WAIT)
            .await;
        conn = match pool.get() {
            Ok(c) => c,
            Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
        };
    }

    let user_integration_ids: Vec<i32> = integrations.iter().map(|i| i.id).collect();

    // Get all devices for these integrations with provider names
    let results: Vec<(Device, String)> = match devices::table
        .inner_join(user_integrations::table)
        .filter(devices::integration_id.eq_any(&user_integration_ids))
        .filter(devices::home_id.eq(home.home_id))
        .order(devices::id.asc()) // stable order, or switches move around in the app
        .select((Device::as_select(), user_integrations::provider_name))
        .load(&mut conn)
    {
        Ok(d) => d,
        Err(_) => return HttpResponse::InternalServerError().body("Error fetching devices"),
    };

    let response: Vec<DeviceResponse> = results
        .into_iter()
        .map(|(device, provider_name)| DeviceResponse {
            id: device.id,
            integration_id: device.integration_id,
            external_id: device.external_id,
            name: device.name,
            device_type: device.device_type,
            is_managed: device.is_managed,
            provider_name,
            is_on: device.is_on,
            power_watts: device.power_watts,
            measures_power: device.measures_power == Some(true),
            // Known from the last time it was asked, whoever asked: the app
            // must not lose the "does not answer" note between two refreshes
            reachable: live.reachable(device.id),
        })
        .collect();

    HttpResponse::Ok().json(response)
}

/// Sync devices from a provider integration
#[post("/sync")]
pub async fn sync_devices(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    home: HomeAccess,
    body: web::Json<SyncDevicesRequest>,
) -> impl Responder {
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Get the integration and verify it belongs to this user
    let integration: UserIntegration = match user_integrations::table
        .filter(user_integrations::id.eq(body.integration_id))
        .filter(user_integrations::user_id.eq(home.user_id))
        .first(&mut conn)
    {
        Ok(i) => i,
        Err(_) => return HttpResponse::NotFound().body("Integration not found"),
    };

    // New devices go to this home, or to the user's own when it is somebody else's
    let new_devices_home = if home.is_owner() {
        home.home_id
    } else {
        match default_home(&mut conn, home.user_id) {
            Ok(id) => id,
            Err(_) => return HttpResponse::InternalServerError().body("Error loading homes"),
        }
    };

    // Get the provider
    let provider = match registry.get(&integration.provider_name) {
        Some(p) => p,
        None => {
            return HttpResponse::BadRequest()
                .body(format!("Unknown provider: {}", integration.provider_name));
        }
    };

    // Parse stored credentials
    let credentials: serde_json::Value = match credentials::decrypt(&integration.credentials_json) {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Invalid stored credentials"),
    };

    // No database connection is held while the provider is called
    drop(conn);

    // First, login to get a fresh token (login() alone would reuse the stored one,
    // so a revoked token could never be replaced from the app)
    let session = match provider.refresh_credentials(&credentials).await {
        Ok(s) => s,
        Err(e) => {
            log::warn!(
                "Fresh login failed for integration {}: {}, using stored session",
                integration.id,
                e
            );
            match provider.login(&credentials).await {
                Ok(s) => s,
                Err(e) => {
                    return HttpResponse::BadRequest()
                        .body(format!("Failed to authenticate: {}", e));
                }
            }
        }
    };

    // List devices from the provider
    let discovered = provider.list_devices(&session).await;

    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Update stored credentials with session data (contains user_id, key, mqtt_domain needed for MQTT)
    let updated_credentials = credentials::encrypt(&session);
    log::info!(
        "Updating credentials for integration {}: has user_id={}, has key={}, has mqtt_domain={}",
        integration.id,
        session.get("user_id").is_some(),
        session.get("key").is_some(),
        session.get("mqtt_domain").is_some()
    );
    match diesel::update(user_integrations::table.filter(user_integrations::id.eq(integration.id)))
        .set(user_integrations::credentials_json.eq(&updated_credentials))
        .execute(&mut conn)
    {
        Ok(rows) => log::info!("Updated {} rows with new credentials", rows),
        Err(e) => log::error!("Failed to update credentials with session data: {}", e),
    }

    let discovered = match discovered {
        Ok(d) => d,
        Err(e) => {
            return HttpResponse::InternalServerError()
                .body(format!("Failed to list devices: {}", e));
        }
    };

    // Sync to database
    let mut synced_count = 0;
    let mut new_count = 0;

    for mut device in discovered {
        // The name comes from the plug's cloud: kept to a sensible length
        if device.name.chars().count() > 100 {
            device.name = device.name.chars().take(100).collect();
        }
        // Check if device already exists
        let existing: Option<Device> = devices::table
            .filter(devices::integration_id.eq(integration.id))
            .filter(devices::external_id.eq(&device.external_id))
            .first(&mut conn)
            .optional()
            .unwrap_or(None);

        if existing.is_some() {
            // Update existing device name if changed
            diesel::update(
                devices::table
                    .filter(devices::integration_id.eq(integration.id))
                    .filter(devices::external_id.eq(&device.external_id)),
            )
            .set(devices::name.eq(&device.name))
            .execute(&mut conn)
            .ok();
            synced_count += 1;
        } else {
            // Insert new device
            diesel::insert_into(devices::table)
                .values((
                    devices::integration_id.eq(integration.id),
                    devices::home_id.eq(new_devices_home),
                    devices::external_id.eq(&device.external_id),
                    devices::name.eq(&device.name),
                    devices::device_type.eq(&device.device_type),
                    devices::is_managed.eq(false), // Default to not managed
                ))
                .execute(&mut conn)
                .ok();
            new_count += 1;
            synced_count += 1;
        }
    }

    HttpResponse::Ok().json(serde_json::json!({
        "synced": synced_count,
        "new": new_count,
        "message": format!("Synced {} devices ({} new)", synced_count, new_count)
    }))
}

/// Control a device (turn on/off)
#[post("/{device_id}/control")]
pub async fn control_device(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    live: web::Data<LiveState>,
    home: HomeAccess,
    path: web::Path<i32>,
    body: web::Json<DeviceActionRequest>,
) -> impl Responder {
    let device_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Get device with integration info, verify ownership
    let (device, integration): (Device, UserIntegration) = match devices::table
        .inner_join(user_integrations::table)
        .filter(devices::id.eq(device_id))
        .filter(devices::home_id.eq(home.home_id))
        .select((Device::as_select(), UserIntegration::as_select()))
        .first(&mut conn)
    {
        Ok(d) => d,
        Err(_) => return HttpResponse::NotFound().body("Device not found"),
    };

    // A plug that does not answer takes seconds to give up on: no database
    // connection is held meanwhile
    drop(conn);

    // Get provider
    let provider = match registry.get(&integration.provider_name) {
        Some(p) => p,
        None => return HttpResponse::InternalServerError().body("Provider not available"),
    };

    // Parse credentials and login
    let credentials: serde_json::Value = match credentials::decrypt(&integration.credentials_json) {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Invalid stored credentials"),
    };

    let session = match provider.login(&credentials).await {
        Ok(s) => s,
        Err(e) => return HttpResponse::BadRequest().body(format!("Authentication failed: {}", e)),
    };

    // Execute action
    let turn_on = match body.action.as_str() {
        "turn_on" => true,
        "turn_off" => false,
        _ => return HttpResponse::BadRequest().body("Invalid action. Use 'turn_on' or 'turn_off'"),
    };
    let run = |session: serde_json::Value| {
        let provider = provider.clone();
        let external_id = device.external_id.clone();
        async move {
            if turn_on {
                provider.turn_on(&session, &external_id).await
            } else {
                provider.turn_off(&session, &external_id).await
            }
        }
    };

    let mut result = run(session.clone()).await;

    // Stale token or key: log in again, store the new session and retry once
    if let Err(ProviderError::AuthenticationFailed(_) | ProviderError::InvalidCredentials) = result
    {
        log::warn!(
            "Authentication failed for integration {}, refreshing credentials",
            integration.id
        );
        match provider.refresh_credentials(&session).await {
            Ok(new_session) => {
                if let Ok(mut conn) = pool.get() {
                    let _ = diesel::update(
                        user_integrations::table.filter(user_integrations::id.eq(integration.id)),
                    )
                    .set(user_integrations::credentials_json.eq(credentials::encrypt(&new_session)))
                    .execute(&mut conn);
                }
                result = run(new_session).await;
            }
            Err(e) => log::error!(
                "Failed to refresh credentials for integration {}: {}",
                integration.id,
                e
            ),
        }
    }

    match result {
        Ok(action_result) => {
            // Update cached is_on state in database if action was successful
            if action_result.success {
                let is_on = action_result
                    .new_state
                    .as_ref()
                    .map(|s| s.is_on)
                    .unwrap_or(turn_on);
                if let Ok(mut conn) = pool.get() {
                    let _ = diesel::update(devices::table.filter(devices::id.eq(device_id)))
                        .set(devices::is_on.eq(is_on))
                        .execute(&mut conn);
                }
                // It just did what it was told
                live.note_reachable(device_id, true);
                log::info!("Updated device {} is_on state to {}", device_id, is_on);
            }
            HttpResponse::Ok().json(action_result)
        }
        Err(e) => HttpResponse::InternalServerError().body(format!("Action failed: {}", e)),
    }
}

/// Get device state
#[get("/{device_id}/state")]
pub async fn get_device_state(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    home: HomeAccess,
    path: web::Path<i32>,
) -> impl Responder {
    let device_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Get device with integration
    let (device, integration): (Device, UserIntegration) = match devices::table
        .inner_join(user_integrations::table)
        .filter(devices::id.eq(device_id))
        .filter(devices::home_id.eq(home.home_id))
        .select((Device::as_select(), UserIntegration::as_select()))
        .first(&mut conn)
    {
        Ok(d) => d,
        Err(_) => return HttpResponse::NotFound().body("Device not found"),
    };
    drop(conn);

    let provider = match registry.get(&integration.provider_name) {
        Some(p) => p,
        None => return HttpResponse::InternalServerError().body("Provider not available"),
    };

    let credentials: serde_json::Value = match credentials::decrypt(&integration.credentials_json) {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Invalid stored credentials"),
    };

    let session = match provider.login(&credentials).await {
        Ok(s) => s,
        Err(e) => return HttpResponse::BadRequest().body(format!("Authentication failed: {}", e)),
    };

    match provider
        .get_device_state(&session, &device.external_id)
        .await
    {
        Ok(state) => HttpResponse::Ok().json(state),
        Err(e) => HttpResponse::InternalServerError().body(format!("Failed to get state: {}", e)),
    }
}

/// How long the appliance runs before it finishes, learnt from the power
/// its plug measured, and the hours a rule should give it
#[get("/{device_id}/usage")]
pub async fn get_device_usage(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    path: web::Path<i32>,
) -> impl Responder {
    let device_id = path.into_inner();
    let owned = match pool.get() {
        Ok(mut conn) => devices::table
            .filter(devices::id.eq(device_id))
            .filter(devices::home_id.eq(home.home_id))
            .select(devices::id)
            .first::<i32>(&mut conn)
            .is_ok(),
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };
    if !owned {
        return HttpResponse::NotFound().body("Device not found");
    }
    match power_monitor::device_usage(&pool, device_id) {
        Ok(usage) => HttpResponse::Ok().json(usage),
        Err(e) => HttpResponse::InternalServerError().body(e),
    }
}

/// Update device settings (e.g., is_managed flag)
#[post("/{device_id}")]
pub async fn update_device(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    path: web::Path<i32>,
    body: web::Json<UpdateDeviceRequest>,
) -> impl Responder {
    let device_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // The device has to be in this home
    let device_exists = devices::table
        .filter(devices::id.eq(device_id))
        .filter(devices::home_id.eq(home.home_id))
        .select(devices::id)
        .first::<i32>(&mut conn)
        .is_ok();

    if !device_exists {
        return HttpResponse::NotFound().body("Device not found");
    }

    if let Some(target) = body.home_id.filter(|id| *id != home.home_id) {
        if let Err(response) = home.owner_only() {
            return response;
        }
        let own_target =
            matches!(access(&mut conn, home.user_id, target), Ok(Some(h)) if h.is_owner());
        if !own_target {
            return HttpResponse::NotFound().body("Home not found");
        }
        // The rules follow their device (foreign key), and their hours are
        // picked again with the prices and clock of the new home
        if diesel::update(devices::table.find(device_id))
            .set(devices::home_id.eq(target))
            .execute(&mut conn)
            .is_err()
        {
            return HttpResponse::InternalServerError().body("Error moving the device");
        }
        let rule_ids: Vec<i32> = automation_rules::table
            .filter(automation_rules::device_id.eq(device_id))
            .select(automation_rules::id)
            .load(&mut conn)
            .unwrap_or_default();
        ScheduleComputationService::new(pool.get_ref().clone()).reschedule(&rule_ids);
    }

    // Update fields
    if let Some(is_managed) = body.is_managed {
        diesel::update(devices::table.filter(devices::id.eq(device_id)))
            .set(devices::is_managed.eq(is_managed))
            .execute(&mut conn)
            .ok();
    }

    if let Some(watts) = body.power_watts {
        if !(0..=100_000).contains(&watts) {
            return HttpResponse::BadRequest().body("power_watts must be between 0 and 100000");
        }
        diesel::update(devices::table.filter(devices::id.eq(device_id)))
            .set(devices::power_watts.eq((watts > 0).then_some(watts)))
            .execute(&mut conn)
            .ok();
    }

    if let Some(ref name) = body.name {
        diesel::update(devices::table.filter(devices::id.eq(device_id)))
            .set(devices::name.eq(name))
            .execute(&mut conn)
            .ok();
    }

    // Return updated device
    let updated: Device = match devices::table.find(device_id).first(&mut conn) {
        Ok(d) => d,
        Err(_) => return HttpResponse::InternalServerError().body("Error fetching updated device"),
    };

    HttpResponse::Ok().json(updated)
}

/// Delete a device
#[delete("/{device_id}")]
pub async fn delete_device(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    home: HomeAccess,
    path: web::Path<i32>,
) -> impl Responder {
    let device_id = path.into_inner();
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // The device has to be in this home
    let device_exists = devices::table
        .filter(devices::id.eq(device_id))
        .filter(devices::home_id.eq(home.home_id))
        .select(devices::id)
        .first::<i32>(&mut conn)
        .is_ok();

    if !device_exists {
        return HttpResponse::NotFound().body("Device not found");
    }

    if let Err(response) = home.owner_only() {
        return response;
    }

    // Don't leave it on if one of its rules switched it on this hour. The
    // plug may take its time: no database connection is held meanwhile.
    drop(conn);
    super::rules::release_devices(&pool, &registry, &[device_id]).await;
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(_) => return HttpResponse::InternalServerError().body("Database connection error"),
    };

    // Delete device
    match diesel::delete(devices::table.filter(devices::id.eq(device_id))).execute(&mut conn) {
        Ok(_) => HttpResponse::Ok().json(serde_json::json!({"deleted": true})),
        Err(_) => HttpResponse::InternalServerError().body("Failed to delete device"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plug that answers at once and one that never does
    struct TwoPlugs {
        ok_is_on: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl crate::integrations::SmartHomeProvider for TwoPlugs {
        fn provider_name(&self) -> &'static str {
            "fake"
        }
        fn display_name(&self) -> &'static str {
            "Fake"
        }
        async fn login(
            &self,
            credentials: &serde_json::Value,
        ) -> Result<serde_json::Value, ProviderError> {
            Ok(credentials.clone())
        }
        async fn list_devices(
            &self,
            _credentials: &serde_json::Value,
        ) -> Result<Vec<crate::integrations::DiscoveredDevice>, ProviderError> {
            Ok(Vec::new())
        }
        async fn get_device_state(
            &self,
            _credentials: &serde_json::Value,
            external_id: &str,
        ) -> Result<crate::integrations::DeviceState, ProviderError> {
            if external_id == "dead" {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                return Err(ProviderError::Timeout);
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            Ok(crate::integrations::DeviceState {
                is_on: self.ok_is_on.load(std::sync::atomic::Ordering::SeqCst),
                brightness: None,
                temperature: None,
                power_consumption_watts: None,
            })
        }
        async fn turn_on(
            &self,
            _credentials: &serde_json::Value,
            _external_id: &str,
        ) -> Result<crate::integrations::DeviceActionResult, ProviderError> {
            Err(ProviderError::Timeout)
        }
        async fn turn_off(
            &self,
            _credentials: &serde_json::Value,
            _external_id: &str,
        ) -> Result<crate::integrations::DeviceActionResult, ProviderError> {
            Err(ProviderError::Timeout)
        }
    }

    /// The list never waits for a plug that does not answer, and shows what
    /// the plugs tell on their own
    #[actix_web::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn test_a_dead_plug_keeps_nobody_waiting() {
        use crate::integrations::StateEvent;
        use crate::schema::users;
        use crate::services::{auth::create_jwt, rule_assistant::DailyLimit};
        use actix_web::{App, test};
        use serde_json::{Value, json};
        use std::sync::{Arc, atomic::Ordering};
        use std::time::{Duration, Instant};

        let pool = crate::db::init_pool(&std::env::var("TEST_DATABASE_URL").unwrap());
        let mut conn = pool.get().unwrap();
        diesel::delete(users::table).execute(&mut conn).unwrap();

        let plugs = Arc::new(TwoPlugs {
            ok_is_on: std::sync::atomic::AtomicBool::new(true),
        });
        let mut registry = ProviderRegistry::new();
        registry.register(plugs.clone());
        let live = LiveState::new(pool.clone(), registry.clone());
        let (events, heard) = tokio::sync::mpsc::unbounded_channel();
        live.start(heard);

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(pool.clone()))
                .app_data(web::Data::new(registry))
                .app_data(web::Data::from(live))
                .app_data(web::Data::new(DailyLimit::default()))
                .configure(crate::api::config),
        )
        .await;
        let call = async |method: &str, user: i32, path: &str, body: Value| -> Value {
            let req = test::TestRequest::default()
                .method(method.parse().unwrap())
                .uri(path)
                .peer_addr("127.0.0.1:1".parse().unwrap())
                .insert_header((
                    "Authorization",
                    format!("Bearer {}", create_jwt(user, 0).unwrap()),
                ))
                .set_json(body)
                .to_request();
            let response = test::call_service(&app, req).await;
            assert!(
                response.status().is_success(),
                "{} {}",
                path,
                response.status()
            );
            serde_json::from_slice(&test::read_body(response).await).unwrap_or(Value::Null)
        };
        let user = call(
            "POST",
            0,
            "/api/auth/register",
            json!({"username": "anna", "password": "12345678"}),
        )
        .await["id"]
            .as_i64()
            .unwrap() as i32;
        let home = call("GET", user, "/api/homes", json!(null)).await[0]["id"]
            .as_i64()
            .unwrap() as i32;
        let integration: i32 = diesel::insert_into(user_integrations::table)
            .values((
                user_integrations::user_id.eq(user),
                user_integrations::provider_name.eq("fake"),
                user_integrations::credentials_json.eq(credentials::encrypt(&json!({}))),
            ))
            .returning(user_integrations::id)
            .get_result(&mut conn)
            .unwrap();
        for id in ["ok", "dead"] {
            diesel::insert_into(devices::table)
                .values((
                    devices::integration_id.eq(integration),
                    devices::home_id.eq(home),
                    devices::external_id.eq(id),
                    devices::name.eq(id),
                    devices::device_type.eq("switch"),
                    devices::is_managed.eq(true),
                ))
                .execute(&mut conn)
                .unwrap();
        }
        drop(conn);
        let by_id = |list: &Value, id: &str| -> Value {
            list.as_array()
                .unwrap()
                .iter()
                .find(|d| d["external_id"] == id)
                .unwrap()
                .clone()
        };

        // Nobody knows yet which plug is dead: the first look waits its
        // moment and no more, and already has what the healthy plug said
        let started = Instant::now();
        let list = call("GET", user, "/api/devices?refresh=true", json!(null)).await;
        let took = started.elapsed();
        assert!(
            took < Duration::from_millis(2500),
            "first look took {:?}",
            took
        );
        assert_eq!(by_id(&list, "ok")["is_on"], true);
        assert_eq!(by_id(&list, "ok")["reachable"], true);
        assert_eq!(by_id(&list, "dead")["reachable"], Value::Null);

        // Once the dead plug has been given up on, the list says so
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let started = Instant::now();
        let list = call("GET", user, "/api/devices?refresh=true", json!(null)).await;
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(by_id(&list, "dead")["reachable"], false);
        assert_eq!(by_id(&list, "ok")["reachable"], true);

        // Later looks ask again, and wait only for the plug that answers
        tokio::time::sleep(Duration::from_secs(9)).await;
        plugs.ok_is_on.store(false, Ordering::SeqCst);
        let started = Instant::now();
        let list = call("GET", user, "/api/devices?refresh=true", json!(null)).await;
        let took = started.elapsed();
        assert!(
            took < Duration::from_millis(800),
            "later look took {:?}",
            took
        );
        assert_eq!(by_id(&list, "ok")["is_on"], false);
        assert_eq!(by_id(&list, "dead")["reachable"], false);

        // What a plug tells on its own is there without anybody asking
        events
            .send(StateEvent {
                provider: "fake",
                external_id: "ok".to_string(),
                is_on: Some(true),
                reachable: Some(true),
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let list = call("GET", user, "/api/devices", json!(null)).await;
        assert_eq!(by_id(&list, "ok")["is_on"], true);
    }

    #[test]
    fn test_device_action_request_deserialization() {
        let json = r#"{"action": "turn_on"}"#;
        let request: DeviceActionRequest = serde_json::from_str(json).unwrap();
        assert_eq!(request.action, "turn_on");
    }

    #[test]
    fn test_sync_devices_request_deserialization() {
        let json = r#"{"integration_id": 5}"#;
        let request: SyncDevicesRequest = serde_json::from_str(json).unwrap();
        assert_eq!(request.integration_id, 5);
    }

    #[test]
    fn test_update_device_request_deserialization() {
        let json = r#"{"is_managed": true, "name": "New Name"}"#;
        let request: UpdateDeviceRequest = serde_json::from_str(json).unwrap();
        assert_eq!(request.is_managed, Some(true));
        assert_eq!(request.name, Some("New Name".to_string()));
    }

    #[test]
    fn test_update_device_request_partial() {
        let json = r#"{"is_managed": false}"#;
        let request: UpdateDeviceRequest = serde_json::from_str(json).unwrap();
        assert_eq!(request.is_managed, Some(false));
        assert!(request.name.is_none());
    }
}
