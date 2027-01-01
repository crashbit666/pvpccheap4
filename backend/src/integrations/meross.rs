use super::{
    DeviceActionResult, DeviceCapabilities, DeviceState, DiscoveredDevice, ProviderError,
    SmartHomeProvider,
};
use async_trait::async_trait;
use log::{debug, error, info, warn};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

use super::meross_mqtt::MerossMqttClient;

// Meross API constants
const MEROSS_SECRET: &str = "23x17ahWarFH6w29";
const MEROSS_API_EU: &str = "https://iotx-eu.meross.com";
const MEROSS_API_US: &str = "https://iotx-us.meross.com";
const MEROSS_API_AP: &str = "https://iotx-ap.meross.com";

// Request/Response structures for Meross API
#[derive(Serialize)]
struct MerossRequest {
    params: String,
    sign: String,
    timestamp: i64,
    nonce: String,
}

#[derive(Deserialize, Debug)]
struct MerossResponse<T> {
    #[serde(rename = "apiStatus")]
    api_status: i32,
    data: Option<T>,
    info: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
struct MerossLoginData {
    userid: String,
    token: String,
    key: String,
    #[serde(rename = "mqttDomain", default)]
    mqtt_domain: Option<String>,
    #[serde(flatten)]
    _extra: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Deserialize, Debug, Clone)]
struct MerossDeviceData {
    uuid: String,
    #[serde(rename = "devName")]
    dev_name: String,
    #[serde(rename = "deviceType")]
    device_type: String,
    // Allow any other fields we don't care about
    #[serde(flatten)]
    _extra: std::collections::HashMap<String, serde_json::Value>,
}

/// A connection unused this long is closed. Longer than an hour, so the
/// hourly rules keep it open; the power readings use it every 5 minutes.
const IDLE_CONNECTION: Duration = Duration::from_secs(70 * 60);

/// Meross answers in a second or two; a hung request must not hold a worker
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// The client for the Meross cloud: with a time limit, and without following
/// redirects, so a request can only ever reach the host it was sent to.
fn http_client() -> Client {
    Client::builder()
        .timeout(HTTP_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
}

/// Whether `host` (with an optional port) is a machine of the Meross cloud.
/// The MQTT broker comes in the login answer and is stored: it is checked
/// before every connection, so stored data can never aim the server elsewhere.
pub(crate) fn is_meross_host(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or_default();
    let port_ok = match host.split_once(':') {
        Some((_, port)) => port.parse::<u16>().is_ok(),
        None => true,
    };
    port_ok
        && name.ends_with(".meross.com")
        && name.len() > ".meross.com".len()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

pub struct MerossProvider {
    client: Client,
    /// One open MQTT connection per account, instead of one per command
    connections: Mutex<HashMap<String, (Arc<MerossMqttClient>, Instant)>>,
    /// One connection attempt per account at a time
    connecting: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Where the state changes the plugs push are reported
    events: Option<super::StateEvents>,
}

impl Default for MerossProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MerossProvider {
    pub fn new() -> Self {
        Self::with_events(None)
    }

    pub fn with_events(events: Option<super::StateEvents>) -> Self {
        Self {
            client: http_client(),
            connections: Mutex::new(HashMap::new()),
            connecting: Mutex::new(HashMap::new()),
            events,
        }
    }

    /// The account's open MQTT connection, connecting when there is none, it
    /// dropped or the credentials changed. Idle connections are closed.
    async fn mqtt(&self, credentials: &Value) -> Result<Arc<MerossMqttClient>, ProviderError> {
        let account = connection_key(credentials)?;

        let (cached, idle) = {
            let mut connections = self.connections.lock().await;
            let now = Instant::now();
            let idle: Vec<_> = connections
                .iter()
                .filter(|(key, (_, used))| **key != account && now - *used > IDLE_CONNECTION)
                .map(|(key, _)| key.clone())
                .collect();
            let idle: Vec<_> = idle
                .iter()
                .filter_map(|key| connections.remove(key))
                .map(|(c, _)| c)
                .collect();
            let cached = connections.get_mut(&account).map(|(client, used)| {
                *used = now;
                client.clone()
            });
            (cached, idle)
        };
        if !idle.is_empty() {
            let open = self.connections.lock().await;
            self.connecting
                .lock()
                .await
                .retain(|key, _| *key == account || open.contains_key(key));
        }
        for client in idle {
            debug!("Closing an idle Meross MQTT connection");
            let _ = client.disconnect().await;
        }

        if let Some(client) = cached
            && client.is_connected().await
        {
            return Ok(client);
        }

        // Several requests that find no connection wait for the same one
        // instead of opening one each and closing the others' under them
        let gate = self
            .connecting
            .lock()
            .await
            .entry(account.clone())
            .or_default()
            .clone();
        let _connecting = gate.lock().await;
        let opened_meanwhile = self
            .connections
            .lock()
            .await
            .get(&account)
            .map(|(client, _)| client.clone());
        if let Some(client) = opened_meanwhile {
            if client.is_connected().await {
                return Ok(client);
            }
            debug!("Meross MQTT connection dropped, reconnecting");
        }

        let mut client =
            MerossMqttClient::from_credentials(credentials)?.with_events(self.events.clone());
        client.connect().await?;
        let client = Arc::new(client);
        let previous = self
            .connections
            .lock()
            .await
            .insert(account, (client.clone(), Instant::now()));
        if let Some((previous, _)) = previous {
            let _ = previous.disconnect().await;
        }
        Ok(client)
    }

    /// Generate a random nonce (16 alphanumeric characters)
    fn generate_nonce() -> String {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};

        let hasher = RandomState::new().build_hasher();
        let seed = hasher.finish();

        const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let mut nonce = String::with_capacity(16);
        let mut value = seed;

        for _ in 0..16 {
            nonce.push(CHARS[(value % 36) as usize] as char);
            value /= 36;
            if value == 0 {
                value = seed.wrapping_mul(31);
            }
        }

        nonce
    }

    /// Get current timestamp in milliseconds
    fn get_timestamp() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    /// Calculate MD5 signature for Meross API
    fn calculate_sign(timestamp: i64, nonce: &str, params_base64: &str) -> String {
        let sign_string = format!("{}{}{}{}", MEROSS_SECRET, timestamp, nonce, params_base64);
        let digest = md5::compute(sign_string.as_bytes());
        // Must be lowercase hex
        format!("{:x}", digest)
    }

    /// Build a Meross API request
    fn build_request<T: Serialize>(params: &T) -> MerossRequest {
        let params_json = serde_json::to_string(params).unwrap_or_else(|_| "{}".to_string());
        let params_base64 = base64_encode(&params_json);
        let timestamp = Self::get_timestamp();
        let nonce = Self::generate_nonce();
        let sign = Self::calculate_sign(timestamp, &nonce, &params_base64);

        MerossRequest {
            params: params_base64,
            sign,
            timestamp,
            nonce,
        }
    }

    /// Try login against a specific regional endpoint
    async fn try_login_endpoint(
        &self,
        base_url: &str,
        email: &str,
        password: &str,
    ) -> Result<MerossLoginData, ProviderError> {
        let url = format!("{}/v1/Auth/signIn", base_url);

        #[derive(Serialize)]
        struct LoginParams {
            email: String,
            password: String,
        }

        let params = LoginParams {
            email: email.to_string(),
            password: password.to_string(),
        };

        let request = Self::build_request(&params);

        debug!("Attempting Meross login to: {}", base_url);

        let response = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("vender", "Meross")
            .header("AppVersion", "1.3.0")
            .header("AppLanguage", "EN")
            .header("User-Agent", "okhttp/3.6.0")
            .json(&request)
            .send()
            .await
            .map_err(|e| ProviderError::ConnectionError(e.to_string()))?;

        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::ConnectionError(format!(
                "HTTP error: {}",
                status
            )));
        }

        // Get raw response text for debugging
        let response_text = response
            .text()
            .await
            .map_err(|e| ProviderError::Unknown(format!("Failed to read response: {}", e)))?;

        // The body carries the session token and MQTT key: never log it
        let meross_response: MerossResponse<MerossLoginData> = serde_json::from_str(&response_text)
            .map_err(|e| {
                ProviderError::Unknown(format!("Failed to parse login response: {}", e))
            })?;
        debug!(
            "Meross login response: apiStatus={}",
            meross_response.api_status
        );

        // Meross uses api_status 0 for success
        if meross_response.api_status != 0 {
            let error_msg = meross_response
                .info
                .unwrap_or_else(|| "Unknown error".to_string());
            return Err(ProviderError::AuthenticationFailed(format!(
                "API error {}: {}",
                meross_response.api_status, error_msg
            )));
        }

        meross_response
            .data
            .ok_or_else(|| ProviderError::AuthenticationFailed("No data in response".to_string()))
    }

    /// Get device list from Meross API
    async fn get_device_list(
        &self,
        base_url: &str,
        token: &str,
    ) -> Result<Vec<MerossDeviceData>, ProviderError> {
        let url = format!("{}/v1/Device/devList", base_url);

        // Empty params for device list
        let params: serde_json::Map<String, Value> = serde_json::Map::new();
        let request = Self::build_request(&params);

        let response = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Basic {}", token))
            .header("vender", "Meross")
            .header("AppVersion", "1.3.0")
            .header("AppLanguage", "EN")
            .header("User-Agent", "okhttp/3.6.0")
            .json(&request)
            .send()
            .await
            .map_err(|e| ProviderError::ConnectionError(e.to_string()))?;

        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::ConnectionError(format!(
                "HTTP error: {}",
                status
            )));
        }

        // Get raw response text for debugging
        let response_text = response
            .text()
            .await
            .map_err(|e| ProviderError::Unknown(format!("Failed to read response: {}", e)))?;

        // The body can hold anything the far end sent: never log it nor return it
        let meross_response: MerossResponse<Vec<MerossDeviceData>> =
            serde_json::from_str(&response_text)
                .map_err(|e| ProviderError::Unknown(format!("Failed to parse response: {}", e)))?;

        if meross_response.api_status != 0 {
            let error_msg = meross_response
                .info
                .unwrap_or_else(|| "Unknown error".to_string());
            return Err(ProviderError::AuthenticationFailed(format!(
                "API error {}: {}",
                meross_response.api_status, error_msg
            )));
        }

        Ok(meross_response.data.unwrap_or_default())
    }

    /// The regional endpoint the account logged in at. Only the known Meross
    /// endpoints are ever used, whatever the stored credentials say.
    fn get_api_url(credentials: &Value) -> String {
        let stored = credentials.get("api_base_url").and_then(|v| v.as_str());
        [MEROSS_API_EU, MEROSS_API_US, MEROSS_API_AP]
            .into_iter()
            .find(|endpoint| stored == Some(*endpoint))
            .unwrap_or(MEROSS_API_EU)
            .to_string()
    }

    /// Perform a fresh login (used by both login and refresh_credentials)
    async fn do_fresh_login(&self, credentials: &Value) -> Result<Value, ProviderError> {
        let email = credentials
            .get("email")
            .and_then(|v| v.as_str())
            .ok_or(ProviderError::InvalidCredentials)?;
        let password = credentials
            .get("password")
            .and_then(|v| v.as_str())
            .ok_or(ProviderError::InvalidCredentials)?;

        info!("Meross login attempt");

        // Try each regional endpoint until one works
        let endpoints = [MEROSS_API_EU, MEROSS_API_US, MEROSS_API_AP];
        let mut last_error = ProviderError::Unknown("No endpoints tried".to_string());

        for endpoint in endpoints {
            match self.try_login_endpoint(endpoint, email, password).await {
                Ok(login_data) => {
                    info!("Meross login successful via {}", endpoint);
                    // Include email and password so we can refresh later
                    return Ok(serde_json::json!({
                        "token": login_data.token,
                        "key": login_data.key,
                        "user_id": login_data.userid,
                        "email": email,
                        "password": password,
                        "api_base_url": endpoint,
                        "mqtt_domain": login_data.mqtt_domain
                    }));
                }
                Err(e) => {
                    debug!("Meross login failed at {}: {}", endpoint, e);
                    last_error = e;
                }
            }
        }

        error!("Meross login failed on all endpoints");
        Err(last_error)
    }
}

/// Simple base64 encoding without external dependency
fn base64_encode(input: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let bytes = input.as_bytes();
    let mut result = String::new();

    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);

        result.push(ALPHABET[(b0 >> 2) as usize] as char);
        result.push(ALPHABET[((b0 & 0x03) << 4 | b1 >> 4) as usize] as char);

        if chunk.len() > 1 {
            result.push(ALPHABET[((b1 & 0x0F) << 2 | b2 >> 6) as usize] as char);
        } else {
            result.push('=');
        }

        if chunk.len() > 2 {
            result.push(ALPHABET[(b2 & 0x3F) as usize] as char);
        } else {
            result.push('=');
        }
    }

    result
}

#[async_trait]
impl SmartHomeProvider for MerossProvider {
    fn provider_name(&self) -> &'static str {
        "meross"
    }

    fn display_name(&self) -> &'static str {
        "Meross Smart Home"
    }

    /// Only the email and the password come from the user: the session (token,
    /// key, endpoint, MQTT broker) is what Meross answers at login, never
    /// something a client can hand in.
    fn user_credentials(&self, credentials: &Value) -> Value {
        let mut own = serde_json::Map::new();
        for field in ["email", "password"] {
            if let Some(value) = credentials.get(field).filter(|v| v.is_string()) {
                own.insert(field.to_string(), value.clone());
            }
        }
        Value::Object(own)
    }

    async fn login(&self, credentials: &Value) -> Result<Value, ProviderError> {
        // Check if we already have valid session credentials (token, key, user_id)
        // If so, return them directly without re-authenticating
        if credentials.get("token").and_then(|v| v.as_str()).is_some()
            && credentials.get("key").and_then(|v| v.as_str()).is_some()
            && credentials
                .get("user_id")
                .and_then(|v| v.as_str())
                .is_some()
        {
            debug!("Meross: Using existing session credentials");
            return Ok(credentials.clone());
        }

        // Perform fresh login
        self.do_fresh_login(credentials).await
    }

    async fn refresh_credentials(&self, credentials: &Value) -> Result<Value, ProviderError> {
        info!("Meross: Refreshing credentials (forcing new login)");
        // Force a fresh login even if we have existing tokens
        self.do_fresh_login(credentials).await
    }

    async fn list_devices(
        &self,
        credentials: &Value,
    ) -> Result<Vec<DiscoveredDevice>, ProviderError> {
        let token = credentials.get("token").and_then(|v| v.as_str()).ok_or(
            ProviderError::AuthenticationFailed("No token provided".to_string()),
        )?;

        let api_url = Self::get_api_url(credentials);

        info!("Meross listing devices from {}", api_url);

        let devices = self.get_device_list(&api_url, token).await?;

        let discovered: Vec<DiscoveredDevice> = devices
            .into_iter()
            .map(|d| {
                // Determine device type from Meross deviceType
                let device_type = match d.device_type.as_str() {
                    t if t.starts_with("mss") => "switch", // Smart plugs
                    t if t.starts_with("msl") => "light",  // Smart lights
                    t if t.starts_with("msg") => "garage", // Garage door
                    t if t.starts_with("mts") => "thermostat",
                    _ => "unknown",
                };

                DiscoveredDevice {
                    external_id: d.uuid,
                    name: d.dev_name,
                    device_type: device_type.to_string(),
                }
            })
            .collect();

        info!("Meross found {} devices", discovered.len());
        Ok(discovered)
    }

    async fn get_device_state(
        &self,
        credentials: &Value,
        external_id: &str,
    ) -> Result<DeviceState, ProviderError> {
        // Validate we have required credentials
        credentials.get("token").and_then(|v| v.as_str()).ok_or(
            ProviderError::AuthenticationFailed("No token provided".to_string()),
        )?;

        match self.mqtt(credentials).await {
            Ok(mqtt_client) => mqtt_client.get_state(external_id).await,
            Err(e) => {
                // An unknown state is an error, not "off": callers keep the cached state
                warn!("Meross MQTT connection failed for get_device_state: {}", e);
                Err(e)
            }
        }
    }

    async fn supports_power_reading(
        &self,
        credentials: &Value,
        external_id: &str,
    ) -> Result<bool, ProviderError> {
        self.mqtt(credentials)
            .await?
            .supports_electricity(external_id)
            .await
    }

    async fn read_power(
        &self,
        credentials: &Value,
        external_id: &str,
    ) -> Result<f32, ProviderError> {
        self.mqtt(credentials).await?.get_power(external_id).await
    }

    async fn turn_on(
        &self,
        credentials: &Value,
        external_id: &str,
    ) -> Result<DeviceActionResult, ProviderError> {
        info!("Meross turn_on called for device: {}", external_id);

        // Validate we have required credentials
        credentials.get("token").and_then(|v| v.as_str()).ok_or(
            ProviderError::AuthenticationFailed("No token provided".to_string()),
        )?;

        match self.mqtt(credentials).await {
            Ok(mqtt_client) => {
                let result = mqtt_client.turn_on(external_id, 0).await;
                info!("Meross turn_on result: {:?}", result);
                result
            }
            Err(e @ ProviderError::AuthenticationFailed(_)) => Err(e),
            Err(e) => {
                error!("Meross MQTT connection failed for turn_on: {}", e);
                Ok(DeviceActionResult {
                    success: false,
                    message: Some(format!("MQTT connection failed: {}", e)),
                    new_state: None,
                })
            }
        }
    }

    async fn turn_off(
        &self,
        credentials: &Value,
        external_id: &str,
    ) -> Result<DeviceActionResult, ProviderError> {
        info!("Meross turn_off called for device: {}", external_id);

        // Validate we have required credentials
        credentials.get("token").and_then(|v| v.as_str()).ok_or(
            ProviderError::AuthenticationFailed("No token provided".to_string()),
        )?;

        match self.mqtt(credentials).await {
            Ok(mqtt_client) => {
                let result = mqtt_client.turn_off(external_id, 0).await;
                info!("Meross turn_off result: {:?}", result);
                result
            }
            Err(e @ ProviderError::AuthenticationFailed(_)) => Err(e),
            Err(e) => {
                error!("Meross MQTT connection failed for turn_off: {}", e);
                Ok(DeviceActionResult {
                    success: false,
                    message: Some(format!("MQTT connection failed: {}", e)),
                    new_state: None,
                })
            }
        }
    }

    fn pushes_state(&self) -> bool {
        self.events.is_some()
    }

    async fn watch(&self, credentials: &Value) -> Result<(), ProviderError> {
        self.mqtt(credentials).await.map(|_| ())
    }

    fn get_capabilities(&self) -> DeviceCapabilities {
        DeviceCapabilities {
            can_toggle: true,
            can_dim: false,
            can_set_temperature: false,
            can_read_consumption: true, // Meross plugs can read power
        }
    }
}

/// Identifies the account's MQTT session: a new key (credentials refreshed)
/// gets a new connection
fn connection_key(credentials: &Value) -> Result<String, ProviderError> {
    let field = |name: &str| {
        credentials
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    if field("user_id").is_empty() || field("key").is_empty() {
        return Err(ProviderError::AuthenticationFailed(
            "Missing MQTT credentials".to_string(),
        ));
    }
    let key_hash = md5::compute(field("key").as_bytes());
    Ok(format!(
        "{}@{}#{:x}",
        field("user_id"),
        field("mqtt_domain"),
        key_hash
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_connection_key_changes_with_the_key() {
        let creds = |key: &str| serde_json::json!({ "user_id": "42", "key": key, "mqtt_domain": "mqtt-eu-5.meross.com" });
        let first = connection_key(&creds("a")).unwrap();
        assert_eq!(first, connection_key(&creds("a")).unwrap());
        assert_ne!(first, connection_key(&creds("b")).unwrap());
        // The key itself is not kept in the map
        assert!(!first.contains("#a"));
        assert!(connection_key(&serde_json::json!({ "user_id": "42" })).is_err());
    }

    #[test]
    fn test_provider_name() {
        let provider = MerossProvider::new();
        assert_eq!(provider.provider_name(), "meross");
    }

    #[test]
    fn test_display_name() {
        let provider = MerossProvider::new();
        assert_eq!(provider.display_name(), "Meross Smart Home");
    }

    #[test]
    fn test_capabilities() {
        let provider = MerossProvider::new();
        let caps = provider.get_capabilities();

        assert!(caps.can_toggle);
        assert!(caps.can_read_consumption);
        assert!(!caps.can_dim);
        assert!(!caps.can_set_temperature);
    }

    #[test]
    fn test_base64_encode() {
        // Test base64 encoding
        assert_eq!(base64_encode("hello"), "aGVsbG8=");
        assert_eq!(base64_encode(""), "");
        assert_eq!(base64_encode("a"), "YQ==");
        assert_eq!(base64_encode("ab"), "YWI=");
        assert_eq!(base64_encode("abc"), "YWJj");
    }

    #[test]
    fn test_generate_nonce() {
        let nonce1 = MerossProvider::generate_nonce();
        let nonce2 = MerossProvider::generate_nonce();

        // Nonce should be 16 characters
        assert_eq!(nonce1.len(), 16);
        assert_eq!(nonce2.len(), 16);

        // All characters should be alphanumeric
        assert!(nonce1.chars().all(|c| c.is_ascii_alphanumeric()));
    }

    #[test]
    fn test_calculate_sign() {
        // Test MD5 signature calculation
        let timestamp = 1234567890i64;
        let nonce = "ABCDEFGHIJKLMNOP";
        let params = "eyJ0ZXN0IjoidmFsdWUifQ=="; // {"test":"value"} in base64

        let sign = MerossProvider::calculate_sign(timestamp, nonce, params);

        // Sign should be a 32-character hex string
        assert_eq!(sign.len(), 32);
        assert!(sign.chars().all(|c| c.is_ascii_hexdigit()));
        // Should be lowercase
        assert_eq!(sign, sign.to_lowercase());
    }

    #[test]
    fn test_build_request() {
        #[derive(Serialize)]
        struct TestParams {
            email: String,
        }

        let params = TestParams {
            email: "test@example.com".to_string(),
        };

        let request = MerossProvider::build_request(&params);

        // Request should have all required fields
        assert!(!request.params.is_empty());
        assert_eq!(request.sign.len(), 32);
        assert_eq!(request.nonce.len(), 16);
        assert!(request.timestamp > 0);
    }

    #[test]
    fn test_get_api_url_default() {
        let credentials = serde_json::json!({});
        let url = MerossProvider::get_api_url(&credentials);
        assert_eq!(url, MEROSS_API_EU);
    }

    #[test]
    fn test_get_api_url_only_known_endpoints() {
        let stored =
            |url: &str| MerossProvider::get_api_url(&serde_json::json!({ "api_base_url": url }));
        assert_eq!(stored(MEROSS_API_US), MEROSS_API_US);
        assert_eq!(stored(MEROSS_API_AP), MEROSS_API_AP);
        // Anything else, wherever it came from, is not followed
        assert_eq!(stored("https://custom.meross.com"), MEROSS_API_EU);
        assert_eq!(stored("http://169.254.169.254"), MEROSS_API_EU);
        assert_eq!(stored("http://pvp-db:5432"), MEROSS_API_EU);
    }

    #[test]
    fn test_user_credentials_keep_only_what_the_user_types() {
        let provider = MerossProvider::new();
        let sent = serde_json::json!({
            "email": "a@b.cat",
            "password": "secret",
            "token": "t",
            "key": "k",
            "user_id": "1",
            "api_base_url": "http://127.0.0.1:8080",
            "mqtt_domain": "127.0.0.1:5432"
        });
        assert_eq!(
            provider.user_credentials(&sent),
            serde_json::json!({ "email": "a@b.cat", "password": "secret" })
        );
        assert_eq!(
            provider.user_credentials(&serde_json::json!(null)),
            serde_json::json!({})
        );
    }

    #[test]
    fn test_is_meross_host() {
        assert!(is_meross_host("mqtt-eu-5.meross.com"));
        assert!(is_meross_host("mqtt-us.meross.com:2001"));
        for bad in [
            "127.0.0.1",
            "pvp-db:5432",
            "meross.com.evil.test",
            "evil.test/.meross.com",
            "a@b.meross.com",
            ".meross.com",
            "mqtt.meross.com:notaport",
            "",
        ] {
            assert!(!is_meross_host(bad), "{bad}");
        }
    }

    #[actix_rt::test]
    async fn test_login_missing_email() {
        let provider = MerossProvider::new();
        let credentials = serde_json::json!({
            "password": "test_password"
        });

        let result = provider.login(&credentials).await;

        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::InvalidCredentials
        ));
    }

    #[actix_rt::test]
    async fn test_login_missing_password() {
        let provider = MerossProvider::new();
        let credentials = serde_json::json!({
            "email": "test@example.com"
        });

        let result = provider.login(&credentials).await;

        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::InvalidCredentials
        ));
    }

    #[actix_rt::test]
    async fn test_list_devices_missing_token() {
        let provider = MerossProvider::new();
        let credentials = serde_json::json!({});

        let result = provider.list_devices(&credentials).await;

        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::AuthenticationFailed(_)
        ));
    }

    #[actix_rt::test]
    async fn test_turn_on_missing_token() {
        let provider = MerossProvider::new();
        let credentials = serde_json::json!({});

        let result = provider.turn_on(&credentials, "device_123").await;

        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::AuthenticationFailed(_)
        ));
    }

    #[actix_rt::test]
    async fn test_turn_off_missing_token() {
        let provider = MerossProvider::new();
        let credentials = serde_json::json!({});

        let result = provider.turn_off(&credentials, "device_123").await;

        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::AuthenticationFailed(_)
        ));
    }

    #[actix_rt::test]
    async fn test_get_device_state_missing_token() {
        let provider = MerossProvider::new();
        let credentials = serde_json::json!({});

        let result = provider.get_device_state(&credentials, "device_123").await;

        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::AuthenticationFailed(_)
        ));
    }

    #[actix_rt::test]
    async fn test_turn_on_requires_mqtt_credentials() {
        let provider = MerossProvider::new();
        // Missing user_id and key required for MQTT
        let credentials = serde_json::json!({
            "token": "some_token"
        });

        let result = provider.turn_on(&credentials, "device_123").await;

        // Should return Err because MQTT credentials (user_id, key) are missing
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::AuthenticationFailed(_)
        ));
    }

    #[actix_rt::test]
    async fn test_turn_off_requires_mqtt_credentials() {
        let provider = MerossProvider::new();
        // Missing user_id and key required for MQTT
        let credentials = serde_json::json!({
            "token": "some_token"
        });

        let result = provider.turn_off(&credentials, "device_123").await;

        // Should return Err because MQTT credentials (user_id, key) are missing
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ProviderError::AuthenticationFailed(_)
        ));
    }

    #[actix_rt::test]
    async fn test_get_device_state_errors_on_connection_failure() {
        let provider = MerossProvider::new();
        // Credentials with MQTT info but will fail to connect
        let credentials = serde_json::json!({
            "token": "some_token",
            "user_id": "test_user",
            "key": "test_key",
            "mqtt_domain": "invalid.domain.test"
        });

        let result = provider.get_device_state(&credentials, "device_123").await;

        // A broker that is not Meross's is never contacted, and an unknown
        // state is an error, not "off": callers keep the cached state
        assert!(matches!(result, Err(ProviderError::ConnectionError(_))));
    }

    #[test]
    fn test_default_trait() {
        let provider = MerossProvider::default();
        assert_eq!(provider.provider_name(), "meross");
    }
}
