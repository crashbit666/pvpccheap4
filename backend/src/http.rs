//! HTTP clients for the services the server calls (prices, mail, Google Play,
//! the rule assistant). Every one has a time limit: a far end that stalls must
//! fail the call, never hang the hourly run or a request for good.

use std::time::Duration;

/// Enough for any of them to answer; none is expected to take this long
const TIMEOUT: Duration = Duration::from_secs(30);
/// The rule assistant waits for a model to write its answer
const SLOW_TIMEOUT: Duration = Duration::from_secs(90);

fn build(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()
        .unwrap_or_default()
}

pub fn client() -> reqwest::Client {
    build(TIMEOUT)
}

pub fn slow_client() -> reqwest::Client {
    build(SLOW_TIMEOUT)
}
