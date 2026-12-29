//! A day of one device, hour by hour: the price, whether a rule had it on,
//! the power its plug measured and what that energy cost. The app draws it.
//! Times are the user's local time; the database is in engine time.

use crate::{
    db::DbPool,
    schema::{
        automation_rules, devices, power_readings, rule_executions, scheduled_executions,
        user_integrations,
    },
    services::{
        auth::Claims,
        tariff::{Tariff, hours_between, start_of_hour},
    },
};
use actix_web::{HttpResponse, Responder, get, web};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How far back the readings are kept (power_monitor::KEEP_DAYS)
const MAX_DAYS_BACK: i64 = 400;

#[derive(Deserialize)]
pub struct HistoryQuery {
    /// Local day (YYYY-MM-DD); default today. Tomorrow shows what is planned.
    pub date: Option<NaiveDate>,
}

/// What the rules did with the device in an hour
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HourState {
    /// A rule switched it on
    On,
    /// A rule will switch it on (the hour has not come yet)
    Planned,
    /// A rule had to switch it on and could not
    Failed,
    /// Not switched on: the appliance had already finished
    Done,
    /// Not switched on: nobody was at home
    Away,
    Off,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct HourPoint {
    /// Start of the hour, local time
    pub hour: NaiveDateTime,
    /// €/kWh of the user's tariff; None before the price is published
    pub price: Option<f64>,
    pub state: HourState,
    /// Average of the plug's readings in the hour
    pub avg_watts: Option<f64>,
    /// kWh used: measured, else the power the user set; None when unknown
    pub energy_kwh: Option<f64>,
    pub cost_eur: Option<f64>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct PowerPoint {
    pub at: NaiveDateTime,
    pub watts: f32,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct HistoryEvent {
    pub at: NaiveDateTime,
    pub rule_name: String,
    /// turn_on or turn_off
    pub action: String,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct DeviceHistory {
    pub device_id: i32,
    pub device_name: String,
    pub date: NaiveDate,
    pub power_watts: Option<i32>,
    pub hours: Vec<HourPoint>,
    pub readings: Vec<PowerPoint>,
    pub events: Vec<HistoryEvent>,
    pub hours_on: usize,
    /// Hours on whose energy comes from the plug's readings
    pub measured_hours: usize,
    pub energy_kwh: Option<f64>,
    pub cost_eur: Option<f64>,
    /// Average €/kWh of the hours on
    pub avg_price_paid: Option<f64>,
    /// Average €/kWh of the whole day
    pub avg_price_day: Option<f64>,
    /// What the same energy would have cost at the day's average, minus the cost
    pub saved_eur: Option<f64>,
}

/// Scheduled hours of the device: (hour, expected action, status)
type Slot = (NaiveDateTime, String, String);

/// An execution: (when, rule name, action, success, error)
type Execution = (NaiveDateTime, String, String, bool, Option<String>);

#[get("/{device_id}/history")]
pub async fn get_device_history(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<i32>,
    query: web::Query<HistoryQuery>,
) -> impl Responder {
    let device_id = path.into_inner();
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let Ok((name, power_watts)) = devices::table
        .inner_join(user_integrations::table)
        .filter(devices::id.eq(device_id))
        .filter(user_integrations::user_id.eq(user_id))
        .select((devices::name, devices::power_watts))
        .first::<(String, Option<i32>)>(&mut conn)
    else {
        return HttpResponse::NotFound().body("Device not found");
    };

    let tariff = Tariff::of_user(&mut conn, user_id);
    let zone = tariff.zone;
    let today = zone.now().date();
    let date = query.date.unwrap_or(today);
    if date > today + Duration::days(1) || date < today - Duration::days(MAX_DAYS_BACK) {
        return HttpResponse::BadRequest().body("date out of range");
    }
    let (start, end) = tariff.local_day(date);

    let slots: Vec<Slot> = match scheduled_executions::table
        .inner_join(automation_rules::table)
        .filter(automation_rules::device_id.eq(device_id))
        .filter(scheduled_executions::scheduled_hour.ge(start))
        .filter(scheduled_executions::scheduled_hour.lt(end))
        .select((
            scheduled_executions::scheduled_hour,
            scheduled_executions::expected_action,
            scheduled_executions::status,
        ))
        .load(&mut conn)
    {
        Ok(rows) => rows,
        Err(_) => return HttpResponse::InternalServerError().body("Error loading schedule"),
    };
    let executions: Vec<Execution> = match rule_executions::table
        .inner_join(automation_rules::table)
        .filter(automation_rules::device_id.eq(device_id))
        .filter(rule_executions::executed_at.ge(start))
        .filter(rule_executions::executed_at.lt(end))
        .order(rule_executions::executed_at.asc())
        .select((
            rule_executions::executed_at,
            automation_rules::name,
            rule_executions::action_taken,
            rule_executions::success,
            rule_executions::error_message,
        ))
        .load(&mut conn)
    {
        Ok(rows) => rows,
        Err(_) => return HttpResponse::InternalServerError().body("Error loading executions"),
    };
    let readings: Vec<(NaiveDateTime, f32)> = match power_readings::table
        .filter(power_readings::device_id.eq(device_id))
        .filter(power_readings::measured_at.ge(start))
        .filter(power_readings::measured_at.lt(end))
        .order(power_readings::measured_at.asc())
        .select((power_readings::measured_at, power_readings::watts))
        .load(&mut conn)
    {
        Ok(rows) => rows,
        Err(_) => return HttpResponse::InternalServerError().body("Error loading power readings"),
    };
    let prices: HashMap<NaiveDateTime, f64> = match tariff.hourly(&mut conn, start, end) {
        Ok(rows) => rows.into_iter().map(|p| (p.hour, p.price)).collect(),
        Err(_) => return HttpResponse::InternalServerError().body("Error loading prices"),
    };

    let mut history = compute_history(
        hours_between(start, end).collect(),
        &prices,
        &slots,
        &readings,
        power_watts,
    );
    // Everything above is in engine time; the app sees the user's
    for h in &mut history.hours {
        h.hour = zone.to_local(h.hour);
    }
    for r in &mut history.readings {
        r.at = zone.to_local(r.at);
    }
    history.events = executions
        .into_iter()
        .map(|(at, rule_name, action, success, error)| HistoryEvent {
            at: zone.to_local(at),
            rule_name,
            action,
            // The engine stores "Device turned on" as the message of a success
            error: if success { None } else { error },
            success,
        })
        .collect();
    history.device_id = device_id;
    history.device_name = name;
    history.date = date;
    HttpResponse::Ok().json(history)
}

fn round(value: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (value * factor).round() / factor
}

/// What the schedule says about an hour: a switch-on wins over a switch-off
fn hour_state(slots: &[Slot], hour: NaiveDateTime) -> HourState {
    let mut state = HourState::Off;
    for (_, action, status) in slots.iter().filter(|(h, ..)| *h == hour) {
        if action != "turn_on" {
            continue;
        }
        let this = match status.as_str() {
            "executed" | "executing" | "retrying" => HourState::On,
            "pending" => HourState::Planned,
            "failed" | "missed" => HourState::Failed,
            "done" => HourState::Done,
            "away" => HourState::Away,
            _ => continue,
        };
        // On > Planned > Failed > Away > Done
        let rank = |s: HourState| match s {
            HourState::On => 5,
            HourState::Planned => 4,
            HourState::Failed => 3,
            HourState::Away => 2,
            HourState::Done => 1,
            HourState::Off => 0,
        };
        if rank(this) > rank(state) {
            state = this;
        }
    }
    state
}

/// The day in engine time; the caller moves the times to the user's zone
fn compute_history(
    hours: Vec<NaiveDateTime>,
    prices: &HashMap<NaiveDateTime, f64>,
    slots: &[Slot],
    readings: &[(NaiveDateTime, f32)],
    power_watts: Option<i32>,
) -> DeviceHistory {
    let mut per_hour: HashMap<NaiveDateTime, (f64, usize)> = HashMap::new();
    for (at, watts) in readings {
        let e = per_hour.entry(start_of_hour(*at)).or_default();
        e.0 += f64::from(*watts);
        e.1 += 1;
    }

    let points: Vec<HourPoint> = hours
        .into_iter()
        .map(|hour| {
            let price = prices.get(&hour).copied();
            let state = hour_state(slots, hour);
            let avg_watts = per_hour
                .get(&hour)
                .map(|(sum, n)| round(sum / *n as f64, 0));
            // Readings only exist while the plug is on; without them, an hour
            // on uses the power the user set
            let energy_kwh = match (avg_watts, state) {
                (Some(w), _) => Some(w / 1000.0),
                (None, HourState::On) => power_watts.map(|w| f64::from(w) / 1000.0),
                (None, HourState::Planned) => None,
                (None, _) => Some(0.0),
            };
            let cost_eur = energy_kwh.zip(price).map(|(e, p)| round(e * p, 4));
            HourPoint {
                hour,
                price: price.map(|p| round(p, 5)),
                state,
                avg_watts,
                energy_kwh: energy_kwh.map(|e| round(e, 3)),
                cost_eur,
            }
        })
        .collect();

    let on: Vec<&HourPoint> = points.iter().filter(|p| p.state == HourState::On).collect();
    let day_prices: Vec<f64> = points.iter().filter_map(|p| p.price).collect();
    let avg_price_day =
        (!day_prices.is_empty()).then(|| day_prices.iter().sum::<f64>() / day_prices.len() as f64);
    let paid: Vec<f64> = on.iter().filter_map(|p| p.price).collect();
    let avg_price_paid = (!paid.is_empty()).then(|| paid.iter().sum::<f64>() / paid.len() as f64);

    // Energy and cost of every hour that used some, on by a rule or not
    let used: Vec<&HourPoint> = points
        .iter()
        .filter(|p| p.energy_kwh.is_some_and(|e| e > 0.0))
        .collect();
    let complete = on.iter().all(|p| p.energy_kwh.is_some());
    let energy_kwh: Option<f64> =
        (complete && !used.is_empty()).then(|| used.iter().filter_map(|p| p.energy_kwh).sum());
    let cost_eur: Option<f64> = energy_kwh
        .is_some()
        .then(|| used.iter().filter_map(|p| p.cost_eur).sum());
    let reference: Option<f64> = avg_price_day.and_then(|avg| {
        energy_kwh.map(|_| {
            used.iter()
                .filter_map(|p| p.energy_kwh)
                .map(|e| e * avg)
                .sum::<f64>()
        })
    });

    DeviceHistory {
        device_id: 0,
        device_name: String::new(),
        date: NaiveDate::default(),
        power_watts,
        hours_on: on.len(),
        measured_hours: on.iter().filter(|p| p.avg_watts.is_some()).count(),
        energy_kwh: energy_kwh.map(|e| round(e, 3)),
        cost_eur: cost_eur.map(|c| round(c, 2)),
        avg_price_paid: avg_price_paid.map(|p| round(p, 4)),
        avg_price_day: avg_price_day.map(|p| round(p, 4)),
        saved_eur: reference.zip(cost_eur).map(|(r, c)| round(r - c, 2)),
        hours: points,
        readings: readings
            .iter()
            .map(|(at, watts)| PowerPoint {
                at: *at,
                watts: *watts,
            })
            .collect(),
        events: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(hour: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 29)
            .unwrap()
            .and_hms_opt(hour, 0, 0)
            .unwrap()
    }

    fn slot(hour: u32, action: &str, status: &str) -> Slot {
        (h(hour), action.to_string(), status.to_string())
    }

    /// Hours 0-3 at 0.10, 0.20, 0.30, 0.40 (average 0.25)
    fn prices() -> HashMap<NaiveDateTime, f64> {
        HashMap::from([(h(0), 0.10), (h(1), 0.20), (h(2), 0.30), (h(3), 0.40)])
    }

    fn hours() -> Vec<NaiveDateTime> {
        (0..4).map(h).collect()
    }

    #[test]
    fn test_states_from_the_schedule() {
        let slots = vec![
            slot(0, "turn_on", "executed"),
            slot(1, "turn_on", "failed"),
            slot(1, "turn_on", "executed"), // a second rule did switch it on
            slot(2, "turn_on", "done"),
            slot(3, "turn_off", "executed"),
        ];
        assert_eq!(hour_state(&slots, h(0)), HourState::On);
        assert_eq!(hour_state(&slots, h(1)), HourState::On);
        assert_eq!(hour_state(&slots, h(2)), HourState::Done);
        assert_eq!(hour_state(&slots, h(3)), HourState::Off);
        assert_eq!(
            hour_state(&[slot(3, "turn_on", "pending")], h(3)),
            HourState::Planned
        );
    }

    #[test]
    fn test_measured_energy_and_saving() {
        let slots = vec![
            slot(0, "turn_on", "executed"),
            slot(1, "turn_on", "executed"),
        ];
        // Hour 0 drew 2 kW all along, hour 1 half the time (0 W once hot)
        let readings = vec![
            (h(0), 2000.0),
            (h(0) + Duration::minutes(30), 2000.0),
            (h(1), 2000.0),
            (h(1) + Duration::minutes(30), 0.0),
        ];
        let d = compute_history(hours(), &prices(), &slots, &readings, None);
        assert_eq!(d.hours_on, 2);
        assert_eq!(d.measured_hours, 2);
        assert_eq!(d.hours[0].avg_watts, Some(2000.0));
        assert_eq!(d.hours[1].energy_kwh, Some(1.0));
        assert_eq!(d.hours[2].energy_kwh, Some(0.0));
        assert_eq!(d.energy_kwh, Some(3.0));
        // 2 kWh × 0.10 + 1 kWh × 0.20
        assert_eq!(d.cost_eur, Some(0.4));
        assert_eq!(d.avg_price_paid, Some(0.15));
        assert_eq!(d.avg_price_day, Some(0.25));
        // 3 kWh at the average 0.25 = 0.75
        assert_eq!(d.saved_eur, Some(0.35));
        assert_eq!(d.readings.len(), 4);
    }

    #[test]
    fn test_typed_power_without_readings() {
        let slots = vec![slot(0, "turn_on", "executed")];
        let d = compute_history(hours(), &prices(), &slots, &[], Some(1500));
        assert_eq!(d.hours[0].energy_kwh, Some(1.5));
        assert_eq!(d.hours[0].cost_eur, Some(0.15));
        assert_eq!(d.measured_hours, 0);
        assert_eq!(d.energy_kwh, Some(1.5));
    }

    #[test]
    fn test_unknown_power_gives_no_euros() {
        let slots = vec![slot(0, "turn_on", "executed")];
        let d = compute_history(hours(), &prices(), &slots, &[], None);
        assert_eq!(d.hours[0].energy_kwh, None);
        assert_eq!(d.energy_kwh, None);
        assert_eq!(d.cost_eur, None);
        assert_eq!(d.saved_eur, None);
        assert_eq!(d.avg_price_paid, Some(0.1));
    }

    #[test]
    fn test_hour_without_price() {
        let slots = vec![slot(0, "turn_on", "pending")];
        let mut p = prices();
        p.remove(&h(0));
        let d = compute_history(hours(), &p, &slots, &[], Some(1000));
        assert_eq!(d.hours[0].state, HourState::Planned);
        assert_eq!(d.hours[0].price, None);
        assert_eq!(d.hours[0].energy_kwh, None);
        assert_eq!(d.hours_on, 0);
        assert_eq!(d.energy_kwh, None);
        assert_eq!(d.avg_price_day, Some(0.3));
    }
}
