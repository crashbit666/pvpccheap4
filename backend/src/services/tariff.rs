//! What a user pays each hour, built from the price series in the database.
//!
//! Series (prices.series):
//! - "<zone>": the PVPC of a Spanish zone (ESIOS), by hour
//! - "spot-es": the Iberian day-ahead market (ESIOS), in 15-minute slots
//! - "tolls-<zone>": tolls and charges of the 2.0TD tariff of a Spanish zone
//!   (REE), by hour, so an indexed tariff follows its peak and off-peak periods
//! - "spot-<zone>": the day-ahead market of a European zone (ENTSO-E)
//! - "pvpcmarket-<zone>": how much of a Spanish zone's PVPC is the market (REE)
//! - "system-<zone>": the system costs of the hour in a Spanish zone (REE):
//!   adjustment services, capacity payments and the operators. The PVPC
//!   includes them; an indexed tariff adds them to the market price.
//!
//! Each row covers `minutes` from its timestamp. Rules switch devices by whole
//! hours, so shorter slots are averaged into their hour; an hour counts only
//! when every series covers all of it.
//!
//! In Spain the price of an hour includes the taxes of the bill
//! (services::bill), so it is what each kWh really costs. Elsewhere it is the
//! market price and the margin, without network fees or taxes.

use crate::schema::{homes, prices};
use crate::services::bill::{self, Social, Taxes};
use crate::zones::{Market, Zone};
use chrono::{Duration, NaiveDate, NaiveDateTime, Timelike};
use diesel::prelude::*;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// Spain's regulated price
    Pvpc,
    /// The day-ahead market price (plus, in Spain, the tolls of the hour)
    /// and the retailer's margin
    Indexed,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pvpc" => Some(Self::Pvpc),
            "indexed" => Some(Self::Indexed),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pvpc => "pvpc",
            Self::Indexed => "indexed",
        }
    }
}

/// The highest margin accepted, €/kWh: anything above is a typing mistake
pub const MAX_MARGIN: f64 = 1.0;

/// One hour of a tariff, in engine (Madrid) time
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HourPrice {
    pub hour: NaiveDateTime,
    /// €/kWh
    pub price: f64,
}

/// What the price of an hour is made of, €/kWh
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HourParts {
    pub hour: NaiveDateTime,
    /// The electricity in the market
    pub market: f64,
    /// The other costs of supplying it: adjustment services, capacity
    /// payments and, in the PVPC, its adjustment term and the retailer's cost
    pub system: f64,
    /// Tolls and charges of the hour (Spain; 0 elsewhere)
    pub tolls: f64,
    /// What the retailer adds to an indexed tariff
    pub margin: f64,
    pub taxes: f64,
}

impl HourParts {
    pub fn total(&self) -> f64 {
        self.market + self.system + self.tolls + self.margin + self.taxes
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tariff {
    pub zone: &'static Zone,
    pub kind: Kind,
    /// €/kWh added to every hour of an indexed tariff
    pub margin: f64,
    /// Contracted power of the home, when its owner has set it
    pub power_kw: Option<f64>,
    /// The social bonus of the home (PVPC only)
    pub social: Option<Social>,
}

pub fn spot_series(zone: &Zone) -> String {
    match zone.market {
        Market::Spain { .. } => "spot-es".to_string(),
        Market::Entsoe { .. } => format!("spot-{}", zone.code),
    }
}

pub fn tolls_series(zone: &Zone) -> String {
    format!("tolls-{}", zone.code)
}

pub fn pvpc_market_series(zone: &Zone) -> String {
    format!("pvpcmarket-{}", zone.code)
}

pub fn system_series(zone: &Zone) -> String {
    format!("system-{}", zone.code)
}

impl Tariff {
    /// None for a combination we cannot price (the PVPC outside Spain)
    pub fn new(zone: &'static Zone, kind: Kind, margin: f64) -> Option<Self> {
        if kind == Kind::Pvpc && !zone.is_spain() || !(0.0..=MAX_MARGIN).contains(&margin) {
            return None;
        }
        Some(Self {
            zone,
            kind,
            margin: if kind == Kind::Pvpc { 0.0 } else { margin },
            power_kw: None,
            social: None,
        })
    }

    /// What a zone shows to someone without an account: the PVPC in Spain,
    /// the bare market price elsewhere
    pub fn default_for(zone: &'static Zone) -> Self {
        let kind = if zone.is_spain() {
            Kind::Pvpc
        } else {
            Kind::Indexed
        };
        Self {
            zone,
            kind,
            margin: 0.0,
            power_kw: None,
            social: None,
        }
    }

    pub fn of_home(conn: &mut PgConnection, home_id: i32) -> Self {
        type Row = (
            String,
            String,
            f64,
            Option<f64>,
            String,
            Option<i32>,
            Option<f64>,
        );
        let row: Option<Row> = homes::table
            .find(home_id)
            .select((
                homes::zone,
                homes::tariff,
                homes::tariff_margin,
                homes::power_kw,
                homes::social_bonus,
                homes::social_limit_kwh,
                homes::yearly_kwh,
            ))
            .first(conn)
            .ok();
        let Some((zone, kind, margin, power_kw, bonus, limit_kwh, yearly_kwh)) = row else {
            return Self::default_for(crate::zones::get(crate::zones::DEFAULT));
        };
        let zone = crate::zones::get(&zone);
        let tariff = Kind::parse(&kind)
            .and_then(|kind| Self::new(zone, kind, margin))
            .unwrap_or_else(|| Self::default_for(zone));
        // Only the PVPC can carry the social bonus
        let social = (tariff.kind == Kind::Pvpc)
            .then(|| Social::new(&bonus, limit_kwh, yearly_kwh))
            .flatten();
        Self {
            power_kw,
            social,
            ..tariff
        }
    }

    /// The taxes on each kWh; None where we do not know them (outside Spain)
    pub fn taxes(&self) -> Option<Taxes> {
        bill::taxes(self.zone, self.power_kw)
    }

    /// The series added together to price an hour
    pub fn series(&self) -> Vec<String> {
        match (self.kind, self.zone.market) {
            (Kind::Pvpc, _) => vec![self.zone.code.to_string()],
            (Kind::Indexed, Market::Spain { .. }) => {
                vec![spot_series(self.zone), tolls_series(self.zone)]
            }
            (Kind::Indexed, Market::Entsoe { .. }) => vec![spot_series(self.zone)],
        }
    }

    /// Engine-time span [start, end) of a day in the zone's local time
    pub fn local_day(&self, date: NaiveDate) -> (NaiveDateTime, NaiveDateTime) {
        let midnight = date.and_hms_opt(0, 0, 0).unwrap();
        (
            self.zone.to_engine(midnight),
            self.zone.to_engine(midnight + Duration::days(1)),
        )
    }

    /// Prices of the hours in [start, end) (engine time) that have every
    /// series, in time order
    pub fn hourly(
        &self,
        conn: &mut PgConnection,
        start: NaiveDateTime,
        end: NaiveDateTime,
    ) -> QueryResult<Vec<HourPrice>> {
        Ok(self
            .parts(conn, start, end)?
            .into_iter()
            .map(|p| HourPrice {
                hour: p.hour,
                price: p.total(),
            })
            .collect())
    }

    /// What the price of each hour in [start, end) is made of
    pub fn parts(
        &self,
        conn: &mut PgConnection,
        start: NaiveDateTime,
        end: NaiveDateTime,
    ) -> QueryResult<Vec<HourParts>> {
        let mut series = self.series();
        if self.zone.is_spain() {
            for extra in [
                tolls_series(self.zone),
                pvpc_market_series(self.zone),
                system_series(self.zone),
            ] {
                if !series.contains(&extra) {
                    series.push(extra);
                }
            }
        }
        let rows: Vec<(NaiveDateTime, String, f64, i16)> = prices::table
            .filter(prices::series.eq_any(&series))
            .filter(prices::timestamp.ge(start))
            .filter(prices::timestamp.lt(end))
            .select((
                prices::timestamp,
                prices::series,
                prices::price,
                prices::minutes,
            ))
            .load(conn)?;
        Ok(self.split(&rows))
    }

    /// The parts of each hour from rows of (start, series, €/kWh, minutes).
    ///
    /// The PVPC already includes its tolls, its market part and the system
    /// costs: those series only tell how much of it each one is (an hour
    /// that lacks one keeps its price, in fewer parts). An indexed tariff
    /// is the market, the tolls and the margin, plus the system costs of
    /// the hours that have them.
    pub(crate) fn split(&self, rows: &[(NaiveDateTime, String, f64, i16)]) -> Vec<HourParts> {
        let spain = self.zone.is_spain();
        let by_hour = |series: String| -> BTreeMap<NaiveDateTime, f64> {
            if !spain {
                return BTreeMap::new();
            }
            combine(rows, &[series], 0.0)
                .into_iter()
                .map(|p| (p.hour, p.price))
                .collect()
        };
        let tolls = by_hour(tolls_series(self.zone));
        let pvpc_market = by_hour(pvpc_market_series(self.zone));
        let system = by_hour(system_series(self.zone));
        let tax_rate = self.taxes().map_or(0.0, |t| t.factor() - 1.0);
        combine(rows, &self.series(), 0.0)
            .into_iter()
            .map(|p| {
                let tolls = tolls.get(&p.hour).copied().unwrap_or(0.0);
                let (market, system) = match self.kind {
                    Kind::Pvpc => {
                        let energy = p.price - tolls;
                        let market = pvpc_market.get(&p.hour).map_or(energy, |m| m.min(energy));
                        (market, energy - market)
                    }
                    Kind::Indexed => (p.price - tolls, system.get(&p.hour).copied().unwrap_or(0.0)),
                };
                // The social bonus takes a share off the energy before taxes
                let keep = 1.0
                    - self
                        .social
                        .map_or(0.0, |s| s.energy_discount(p.hour.date()));
                let (market, system, tolls) = (market * keep, system * keep, tolls * keep);
                HourParts {
                    hour: p.hour,
                    market,
                    system,
                    tolls,
                    margin: self.margin,
                    taxes: (market + system + tolls + self.margin) * tax_rate,
                }
            })
            .collect()
    }

    /// The prices of a local day, in time order
    pub fn day(&self, conn: &mut PgConnection, date: NaiveDate) -> QueryResult<Vec<HourPrice>> {
        let (start, end) = self.local_day(date);
        self.hourly(conn, start, end)
    }

    /// Price of the hour that contains `t` (engine time)
    pub fn at(&self, conn: &mut PgConnection, t: NaiveDateTime) -> QueryResult<Option<f64>> {
        let hour = start_of_hour(t);
        Ok(self
            .hourly(conn, hour, hour + Duration::hours(1))?
            .first()
            .map(|p| p.price))
    }

    /// True when every hour of [start, end) has its price
    pub fn complete(
        &self,
        conn: &mut PgConnection,
        start: NaiveDateTime,
        end: NaiveDateTime,
    ) -> QueryResult<bool> {
        let have = self.hourly(conn, start, end)?;
        Ok(hours_between(start, end).all(|h| have.iter().any(|p| p.hour == h)))
    }
}

pub fn start_of_hour(t: NaiveDateTime) -> NaiveDateTime {
    t.date().and_hms_opt(t.hour(), 0, 0).unwrap()
}

/// The hours of [start, end) that happen in Madrid (no spring-forward hour)
pub fn hours_between(
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> impl Iterator<Item = NaiveDateTime> {
    let first = start_of_hour(start);
    let first = if first < start {
        first + Duration::hours(1)
    } else {
        first
    };
    std::iter::successors(Some(first), |h| Some(*h + Duration::hours(1)))
        .take_while(move |h| *h < end)
        .filter(|h| crate::time::exists(*h))
}

/// Hourly prices from rows of (start, series, €/kWh, minutes): each series
/// is averaged over its slots in the hour (weighted by length), the series
/// are added up and the margin on top. Hours a series does not fully cover
/// are left out.
pub(crate) fn combine(
    rows: &[(NaiveDateTime, String, f64, i16)],
    series: &[String],
    margin: f64,
) -> Vec<HourPrice> {
    // hour -> series -> (sum of price × minutes, minutes)
    let mut hours: BTreeMap<NaiveDateTime, BTreeMap<&str, (f64, i64)>> = BTreeMap::new();
    for (t, s, price, minutes) in rows {
        let e = hours
            .entry(start_of_hour(*t))
            .or_default()
            .entry(s.as_str())
            .or_default();
        e.0 += price * *minutes as f64;
        e.1 += *minutes as i64;
    }
    hours
        .into_iter()
        .filter_map(|(hour, by_series)| {
            let mut total = margin;
            for s in series {
                let (sum, minutes) = by_series.get(s.as_str())?;
                if *minutes < 60 {
                    return None;
                }
                total += sum / *minutes as f64;
            }
            Some(HourPrice { hour, price: total })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zones::get;

    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 10, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn test_series() {
        let t = |zone, kind| Tariff::new(get(zone), kind, 0.01).map(|t| t.series());
        assert_eq!(
            t("canarias", Kind::Pvpc),
            Some(vec!["canarias".to_string()])
        );
        assert_eq!(
            t("ceuta", Kind::Indexed),
            Some(vec!["spot-es".to_string(), "tolls-ceuta".to_string()])
        );
        assert_eq!(t("fi", Kind::Indexed), Some(vec!["spot-fi".to_string()]));
        assert_eq!(t("fi", Kind::Pvpc), None);
        assert!(Tariff::new(get("peninsula"), Kind::Indexed, 2.0).is_none());
        // The PVPC has no margin
        assert_eq!(
            Tariff::new(get("peninsula"), Kind::Pvpc, 0.05)
                .unwrap()
                .margin,
            0.0
        );
    }

    #[test]
    fn test_combine_quarters_and_tolls() {
        let series = vec!["spot-es".to_string(), "tolls-peninsula".to_string()];
        let mut rows = vec![(at(24, 10, 0), "tolls-peninsula".to_string(), 0.0975, 60)];
        for (q, p) in [0.04, 0.05, 0.06, 0.05].iter().enumerate() {
            rows.push((at(24, 10, 15 * q as u32), "spot-es".to_string(), *p, 15));
        }
        // 11:00 has the market price but no tolls yet, 12:00 only half an hour
        rows.push((at(24, 11, 0), "spot-es".to_string(), 0.05, 60));
        rows.push((at(24, 12, 0), "spot-es".to_string(), 0.05, 15));
        rows.push((at(24, 12, 15), "spot-es".to_string(), 0.05, 15));
        rows.push((at(24, 12, 0), "tolls-peninsula".to_string(), 0.0975, 60));
        let prices = combine(&rows, &series, 0.01);
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].hour, at(24, 10, 0));
        assert!((prices[0].price - (0.05 + 0.0975 + 0.01)).abs() < 1e-9);
    }

    #[test]
    fn test_split_pvpc_and_indexed() {
        let rows = vec![
            (at(24, 10, 0), "peninsula".to_string(), 0.20, 60),
            (at(24, 10, 0), "tolls-peninsula".to_string(), 0.09, 60),
            (at(24, 10, 0), "spot-es".to_string(), 0.05, 60),
            // An hour whose tolls have not arrived: the PVPC still has its price
            (at(24, 11, 0), "peninsula".to_string(), 0.10, 60),
            (at(24, 11, 0), "spot-es".to_string(), 0.05, 60),
        ];
        let factor = 1.0511269632 * 1.21;
        let pvpc = Tariff::default_for(get("peninsula")).split(&rows);
        assert_eq!(pvpc.len(), 2);
        // Without the market part, all the energy counts as market
        assert!((pvpc[0].market - 0.11).abs() < 1e-9);
        assert_eq!(pvpc[0].system, 0.0);
        assert!((pvpc[0].tolls - 0.09).abs() < 1e-9);
        assert!((pvpc[0].total() - 0.20 * factor).abs() < 1e-9);
        assert_eq!(pvpc[1].tolls, 0.0);
        assert!((pvpc[1].total() - 0.10 * factor).abs() < 1e-9);

        // Indexed: market + tolls + margin, and the taxes on all of it
        let indexed = Tariff::new(get("peninsula"), Kind::Indexed, 0.01)
            .unwrap()
            .split(&rows);
        assert_eq!(indexed.len(), 1);
        assert!((indexed[0].market - 0.05).abs() < 1e-9);
        assert!((indexed[0].total() - 0.15 * factor).abs() < 1e-9);

        // With REE's parts: they split the PVPC without changing it, and
        // an indexed tariff pays the system costs on top of the market
        let mut rows = rows;
        rows.push((at(24, 10, 0), "pvpcmarket-peninsula".to_string(), 0.07, 60));
        rows.push((at(24, 10, 0), "system-peninsula".to_string(), 0.02, 60));
        let pvpc = Tariff::default_for(get("peninsula")).split(&rows);
        assert!((pvpc[0].market - 0.07).abs() < 1e-9);
        assert!((pvpc[0].system - 0.04).abs() < 1e-9);
        assert!((pvpc[0].total() - 0.20 * factor).abs() < 1e-9);
        let indexed = Tariff::new(get("peninsula"), Kind::Indexed, 0.01)
            .unwrap()
            .split(&rows);
        assert!((indexed[0].system - 0.02).abs() < 1e-9);
        assert!((indexed[0].total() - 0.17 * factor).abs() < 1e-9);

        // The social bonus: 42.5 % off a third of the energy, taxes after it
        let bonus = Tariff {
            social: Social::new("vulnerable", Some(1587), Some(4761.0)),
            ..Tariff::default_for(get("peninsula"))
        };
        let discounted = bonus.split(&rows);
        let keep = 1.0 - 0.425 / 3.0;
        assert!((discounted[0].total() - 0.20 * keep * factor).abs() < 1e-9);

        // The Canaries pay no IGIC on a home's electricity, only the electricity tax
        let rows = vec![(at(24, 10, 0), "canarias".to_string(), 0.20, 60)];
        let canarias = Tariff::default_for(get("canarias")).split(&rows);
        assert!((canarias[0].total() - 0.20 * 1.0511269632).abs() < 1e-9);

        // Outside Spain: the market price and the margin, no taxes
        let rows = vec![(at(24, 10, 0), "spot-fi".to_string(), 0.05, 60)];
        let fi = Tariff::new(get("fi"), Kind::Indexed, 0.01)
            .unwrap()
            .split(&rows);
        assert_eq!(fi[0].taxes, 0.0);
        assert!((fi[0].total() - 0.06).abs() < 1e-9);
    }

    #[test]
    fn test_local_day() {
        let date = NaiveDate::from_ymd_opt(2026, 10, 24).unwrap();
        let canarias = Tariff::default_for(get("canarias"));
        assert_eq!(canarias.local_day(date), (at(24, 1, 0), at(25, 1, 0)));
        let finland = Tariff::default_for(get("fi"));
        assert_eq!(finland.local_day(date), (at(23, 23, 0), at(24, 23, 0)));
    }

    #[test]
    fn test_hours_between_skips_spring_forward() {
        let day = |d| {
            NaiveDate::from_ymd_opt(2026, 3, d)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
        };
        assert_eq!(hours_between(day(29), day(30)).count(), 23);
        assert_eq!(
            hours_between(at(24, 10, 30), at(24, 13, 0)).collect::<Vec<_>>(),
            vec![at(24, 11, 0), at(24, 12, 0)]
        );
    }
}
