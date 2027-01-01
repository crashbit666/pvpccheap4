//! The state of the devices, kept up to date apart from the requests.
//!
//! A screen that lists devices must never wait for a plug: one that is off
//! the network takes seconds to give up on. So the list reads what is stored,
//! and this service keeps that fresh in two ways:
//!
//!  - providers that hear their devices (Meross over its broker) report every
//!    change as it happens, whoever made it, on a connection kept open;
//!  - while somebody is looking, the devices of their integrations are asked
//!    in the background, all at once, and the answer is there for the next look.

use crate::db::DbPool;
use crate::integrations::{DeviceState, ProviderError, ProviderRegistry, StateEvent};
use crate::models::{Device, UserIntegration};
use crate::schema::{devices, user_integrations};
use crate::services::credentials;
use diesel::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};

/// The devices of an integration are not asked again sooner than this
const CHECK_EVERY: Duration = Duration::from_secs(8);
/// How often the connections that hear the devices are looked after
const WATCH_EVERY: Duration = Duration::from_secs(60);

struct Check {
    running: bool,
    /// The devices that answered last time have answered this time too: what
    /// is still out is a device already known not to answer
    settled: bool,
    finished_at: Option<Instant>,
    /// Counts the checks finished, for whoever waits for the one in course
    done: watch::Sender<u64>,
}

pub struct LiveState {
    pool: DbPool,
    registry: ProviderRegistry,
    /// Whether each device answered the last time it was asked, or said so itself
    reachable: Mutex<HashMap<i32, bool>>,
    checks: Mutex<HashMap<i32, Check>>,
}

impl LiveState {
    /// The registry must be the one the events come from
    pub fn new(pool: DbPool, registry: ProviderRegistry) -> Arc<Self> {
        Arc::new(Self {
            pool,
            registry,
            reachable: Mutex::new(HashMap::new()),
            checks: Mutex::new(HashMap::new()),
        })
    }

    /// Starts hearing the devices: applies what they tell and keeps the
    /// connections of every account open
    pub fn start(self: &Arc<Self>, mut events: mpsc::UnboundedReceiver<StateEvent>) {
        let live = self.clone();
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                live.apply_event(&event);
            }
        });
        let live = self.clone();
        tokio::spawn(async move {
            loop {
                live.watch_accounts().await;
                tokio::time::sleep(WATCH_EVERY).await;
            }
        });
    }

    /// Whether the device answered last time; None when nobody has asked yet
    pub fn reachable(&self, device_id: i32) -> Option<bool> {
        self.reachable.lock().unwrap().get(&device_id).copied()
    }

    /// Notes that the device just did, or failed to do, what it was told
    pub fn note_reachable(&self, device_id: i32, reachable: bool) {
        self.set_reachable(device_id, None, reachable);
    }

    /// Asks the devices of these integrations in the background and waits for
    /// the answers at most `wait`. A healthy home answers well within it. A
    /// device already known not to answer is still asked, but nobody waits for it.
    pub async fn refresh(self: &Arc<Self>, integrations: &[UserIntegration], wait: Duration) {
        let mut waiting = Vec::new();
        for integration in integrations {
            let mut checks = self.checks.lock().unwrap();
            let check = checks.entry(integration.id).or_insert_with(|| Check {
                running: false,
                settled: false,
                finished_at: None,
                done: watch::channel(0).0,
            });
            let fresh = check
                .finished_at
                .is_some_and(|at| at.elapsed() < CHECK_EVERY);
            if !check.running && !fresh {
                check.running = true;
                check.settled = false;
                let live = self.clone();
                let integration = integration.clone();
                tokio::spawn(async move {
                    let id = integration.id;
                    live.check(integration).await;
                    let mut checks = live.checks.lock().unwrap();
                    if let Some(check) = checks.get_mut(&id) {
                        check.running = false;
                        check.settled = true;
                        check.finished_at = Some(Instant::now());
                        check.done.send_modify(|n| *n += 1);
                    }
                });
            }
            if check.running && !check.settled {
                waiting.push(check.done.subscribe());
            }
        }
        let all = async {
            for mut done in waiting {
                let _ = done.changed().await;
            }
        };
        let _ = tokio::time::timeout(wait, all).await;
    }

    /// Asks every device of the integration at once and stores what each says
    async fn check(self: &Arc<Self>, integration: UserIntegration) {
        let Some(provider) = self.registry.get(&integration.provider_name) else {
            return;
        };
        let found: Vec<Device> = match self.pool.get() {
            Ok(mut conn) => devices::table
                .filter(devices::integration_id.eq(integration.id))
                .select(Device::as_select())
                .load(&mut conn)
                .unwrap_or_default(),
            Err(_) => return,
        };
        if found.is_empty() {
            return;
        }
        let session = match credentials::decrypt(&integration.credentials_json) {
            Ok(credentials) => provider.login(&credentials).await,
            Err(e) => Err(ProviderError::Unknown(e.to_string())),
        };
        let session = match session {
            Ok(session) => session,
            Err(e) => {
                log::warn!(
                    "Integration {} could not sign in to read its devices: {}",
                    integration.id,
                    e
                );
                for device in &found {
                    self.set_reachable(device.id, Some(&device.name), false);
                }
                return;
            }
        };

        // One call for the whole account, when the provider has it
        let ids: Vec<String> = found.iter().map(|d| d.external_id.clone()).collect();
        if let Some(states) = provider.get_device_states(&session, &ids).await {
            for (external_id, state) in states {
                if let Some(device) = found.iter().find(|d| d.external_id == external_id) {
                    self.store(device, state);
                }
            }
            return;
        }

        // Otherwise every device at once, each stored as soon as it answers.
        // Which ones are awaited is decided once: what the devices tell
        // meanwhile must not change the count.
        let expected: Vec<bool> = found
            .iter()
            .map(|device| self.reachable(device.id) != Some(false))
            .collect();
        let mut awaited = expected.iter().filter(|awaited| **awaited).count();
        if awaited == 0 {
            self.settle(integration.id);
        }
        let mut asking = tokio::task::JoinSet::new();
        for (device, was_expected) in found.into_iter().zip(expected) {
            let provider = provider.clone();
            let session = session.clone();
            let live = self.clone();
            asking.spawn(async move {
                let state = provider
                    .get_device_state(&session, &device.external_id)
                    .await;
                live.store(&device, state);
                was_expected
            });
        }
        while let Some(answered) = asking.join_next().await {
            if matches!(answered, Ok(true)) {
                awaited -= 1;
                if awaited == 0 {
                    self.settle(integration.id);
                }
            }
        }
    }

    /// Lets go whoever waits for this integration's check
    fn settle(&self, integration_id: i32) {
        if let Some(check) = self.checks.lock().unwrap().get_mut(&integration_id) {
            check.settled = true;
            check.done.send_modify(|n| *n += 1);
        }
    }

    /// Stores what a device answered when asked
    fn store(&self, device: &Device, state: Result<DeviceState, ProviderError>) {
        match state {
            Ok(state) => {
                if state.is_on != device.is_on {
                    self.store_is_on(device.id, state.is_on);
                }
                self.set_reachable(device.id, Some(&device.name), true);
            }
            Err(e) => {
                log::debug!("Device {} did not say its state: {}", device.id, e);
                self.set_reachable(device.id, Some(&device.name), false);
            }
        }
    }

    /// Opens, or finds open, the connection of every account whose provider
    /// hears its devices
    async fn watch_accounts(&self) {
        let accounts: Vec<UserIntegration> = match self.pool.get() {
            Ok(mut conn) => {
                let with_devices = devices::table.select(devices::integration_id);
                user_integrations::table
                    .filter(user_integrations::is_active.eq(true))
                    .filter(user_integrations::id.eq_any(with_devices))
                    .load(&mut conn)
                    .unwrap_or_default()
            }
            Err(_) => return,
        };
        for account in accounts {
            let Some(provider) = self.registry.get(&account.provider_name) else {
                continue;
            };
            if !provider.pushes_state() {
                continue;
            }
            let Ok(credentials) = credentials::decrypt(&account.credentials_json) else {
                continue;
            };
            // Stale credentials are renewed by whoever next commands a device;
            // until then there is nothing to hear on this account
            if let Err(e) = provider.watch(&credentials).await {
                log::debug!("Integration {} is not being heard: {}", account.id, e);
            }
        }
    }

    /// Stores what a device told on its own
    fn apply_event(&self, event: &StateEvent) {
        let Ok(mut conn) = self.pool.get() else {
            return;
        };
        let of_provider = user_integrations::table
            .filter(user_integrations::provider_name.eq(event.provider))
            .select(user_integrations::id);
        let known: Vec<(i32, String, bool)> = devices::table
            .filter(devices::external_id.eq(&event.external_id))
            .filter(devices::integration_id.eq_any(of_provider))
            .select((devices::id, devices::name, devices::is_on))
            .load(&mut conn)
            .unwrap_or_default();
        drop(conn);
        for (id, name, was_on) in known {
            if let Some(is_on) = event.is_on
                && is_on != was_on
            {
                log::info!(
                    "Device {} says it is now {}",
                    id,
                    if is_on { "on" } else { "off" }
                );
                self.store_is_on(id, is_on);
            }
            if let Some(reachable) = event.reachable {
                self.set_reachable(id, Some(&name), reachable);
            }
        }
    }

    fn store_is_on(&self, device_id: i32, is_on: bool) {
        if let Ok(mut conn) = self.pool.get() {
            let _ = diesel::update(devices::table.filter(devices::id.eq(device_id)))
                .set(devices::is_on.eq(is_on))
                .execute(&mut conn);
        }
    }

    /// Says it in the log only when it changes: a plug left unplugged for
    /// days is one line, not one every few seconds
    fn set_reachable(&self, device_id: i32, name: Option<&str>, reachable: bool) {
        let before = self.reachable.lock().unwrap().insert(device_id, reachable);
        if before == Some(reachable) || (before.is_none() && reachable) {
            return;
        }
        let name = name.unwrap_or("?");
        if reachable {
            log::info!("Device {} ({}) answers again", device_id, name);
        } else {
            log::warn!("Device {} ({}) does not answer", device_id, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> Arc<LiveState> {
        // A pool that is never asked for a connection in these tests
        let manager = diesel::r2d2::ConnectionManager::<diesel::PgConnection>::new(
            "postgres://nobody@127.0.0.1:1/none",
        );
        let pool = diesel::r2d2::Pool::builder()
            .max_size(1)
            .build_unchecked(manager);
        LiveState::new(pool, ProviderRegistry::new())
    }

    #[test]
    fn test_reachable_is_unknown_until_somebody_asks() {
        let live = live();
        assert_eq!(live.reachable(7), None);
        live.note_reachable(7, false);
        assert_eq!(live.reachable(7), Some(false));
        live.note_reachable(7, true);
        assert_eq!(live.reachable(7), Some(true));
        assert_eq!(live.reachable(8), None);
    }

    #[tokio::test]
    async fn test_refresh_of_nothing_returns_at_once() {
        let live = live();
        let started = Instant::now();
        live.refresh(&[], Duration::from_secs(5)).await;
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
