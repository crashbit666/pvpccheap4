//! What a Spanish electricity bill adds to the energy: its taxes and the
//! fixed part, paid for having the supply whether it is used or not.
//!
//! Every figure here is set by law and changes from time to time (the fixed
//! part, every January). Sources:
//! - Electricity tax: Ley 38/1992, art. 99 (5.11269632 %), the whole of Spain.
//! - IVA 21 % (Peninsula and Balearics). IGIC (Canaries): 0 % on the
//!   electricity of a home of up to 10 kW, 3 % otherwise. IPSI (Ceuta and
//!   Melilla): 1 % on electricity (their tax ordinances).
//! - Power term of 2.0TD: tolls (CNMC resolution of 23/12/2026,
//!   BOE-A-2026-27471) plus charges (Orden TED/1395/2026, BOE-A-2026-27419),
//!   the same in every territory.
//! - Retail margin of the PVPC: 3.113 €/kW a year (Orden ETU/1948/2016).
//! - Financing of the social bonus: 0.024688 € a day since 26/6/2026; the
//!   order for 2027 was not out when this was written.
//! - Meter rental: 0.02663 € a day (single-phase smart meter).
//!
//! - Social bonus (RD 897/2017): a discount on the PVPC before taxes, on all
//!   the power term and on the energy up to a yearly limit that depends on
//!   the household. 42.5 % (vulnerable) and 57.5 % (severe) until 31/1/2027
//!   (Real Decreto-ley 49/2026), 35 % and 50 % after it unless it is extended
//!   again.
//!
//! The values of 2026 and the way they add up were checked against a real
//! PVPC bill of November 2026 (see the tests).

use crate::services::tariff::Kind;
use crate::zones::Zone;
use chrono::NaiveDate;
use serde::Serialize;

/// The power used for the fixed part until the home sets its own, kW
pub const DEFAULT_POWER_KW: f64 = 4.6;
/// 2.0TD, the tariff of homes, goes up to 15 kW
pub const MAX_POWER_KW: f64 = 15.0;

const ELECTRICITY_TAX: f64 = 0.051_126_963_2;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Taxes {
    /// Electricity tax, on the energy and the power
    pub electricity: f64,
    /// The general tax of the territory, charged on top of the electricity tax
    pub vat: f64,
    /// "iva", "igic" or "ipsi"
    pub vat_name: &'static str,
    /// The meter rental pays the general tax at its own rate
    #[serde(skip)]
    pub meter_vat: f64,
}

impl Taxes {
    /// What a price before taxes is multiplied by
    pub fn factor(&self) -> f64 {
        (1.0 + self.electricity) * (1.0 + self.vat)
    }
}

/// The taxes of a zone; None outside Spain, where we do not know them
pub fn taxes(zone: &Zone, power_kw: Option<f64>) -> Option<Taxes> {
    if !zone.is_spain() {
        return None;
    }
    let (vat, vat_name, meter_vat) = match zone.code {
        "canarias" if power_kw.is_some_and(|kw| kw > 10.0) => (0.03, "igic", 0.07),
        "canarias" => (0.0, "igic", 0.07),
        "ceuta" | "melilla" => (0.01, "ipsi", 0.04),
        _ => (0.21, "iva", 0.21),
    };
    Some(Taxes {
        electricity: ELECTRICITY_TAX,
        vat,
        vat_name,
        meter_vat,
    })
}

/// The yearly energy the social bonus covers, kWh, by household: without
/// minors, with one (or pensioners on the minimum pension), with two, and
/// large families
pub const SOCIAL_LIMITS_KWH: [i32; 4] = [1587, 2222, 2698, 4761];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SocialLevel {
    Vulnerable,
    Severe,
}

/// The social bonus of a home
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Social {
    pub level: SocialLevel,
    /// Yearly energy with discount, kWh
    pub limit_kwh: i32,
    /// What the home uses in a year, when its owner has said it
    pub yearly_kwh: Option<f64>,
}

impl Social {
    /// None without the bonus ("none", or a level we do not know)
    pub fn new(level: &str, limit_kwh: Option<i32>, yearly_kwh: Option<f64>) -> Option<Self> {
        let level = match level {
            "vulnerable" => SocialLevel::Vulnerable,
            "severe" => SocialLevel::Severe,
            _ => return None,
        };
        Some(Self {
            level,
            limit_kwh: limit_kwh
                .filter(|l| SOCIAL_LIMITS_KWH.contains(l))
                .unwrap_or(SOCIAL_LIMITS_KWH[0]),
            yearly_kwh: yearly_kwh.filter(|kwh| *kwh > 0.0),
        })
    }

    pub fn level_name(&self) -> &'static str {
        match self.level {
            SocialLevel::Vulnerable => "vulnerable",
            SocialLevel::Severe => "severe",
        }
    }

    /// The discount in force on a day
    pub fn rate(&self, day: NaiveDate) -> f64 {
        let reinforced = NaiveDate::from_ymd_opt(2027, 1, 31).is_some_and(|end| day <= end);
        match (self.level, reinforced) {
            (SocialLevel::Vulnerable, true) => 0.425,
            (SocialLevel::Severe, true) => 0.575,
            (SocialLevel::Vulnerable, false) => 0.35,
            (SocialLevel::Severe, false) => 0.50,
        }
    }

    /// How much of the energy has the discount: all of it while the home
    /// uses less than the limit (or has not said what it uses). Bills spread
    /// the limit over the energy the same way.
    pub fn share(&self) -> f64 {
        match self.yearly_kwh {
            Some(kwh) => (self.limit_kwh as f64 / kwh).min(1.0),
            None => 1.0,
        }
    }

    /// The part of each kWh the bonus takes off, before taxes
    pub fn energy_discount(&self, day: NaiveDate) -> f64 {
        self.rate(day) * self.share()
    }
}

/// The regulated prices of the fixed part since a date
struct Regulated {
    from: (i32, u32, u32),
    /// Tolls plus charges of the power, €/kW a year: peak-and-flat and valley
    power_p1: f64,
    power_p2: f64,
    /// Retail margin of the PVPC, €/kW a year
    retail_margin: f64,
    /// Financing of the social bonus, € a day
    social: f64,
    /// Meter rental, € a day
    meter: f64,
}

/// In time order. Add a row when the regulator publishes new values.
const REGULATED: [Regulated; 2] = [
    Regulated {
        from: (2026, 6, 26),
        power_p1: 27.704413,
        power_p2: 0.725423,
        retail_margin: 3.113,
        social: 0.024688,
        meter: 0.02663,
    },
    Regulated {
        from: (2027, 1, 1),
        power_p1: 23.054645 + 4.194775,
        power_p2: 0.431288 + 0.269775,
        retail_margin: 3.113,
        social: 0.024688,
        meter: 0.02663,
    },
];

fn regulated(day: NaiveDate) -> &'static Regulated {
    REGULATED
        .iter()
        .rev()
        .find(|r| NaiveDate::from_ymd_opt(r.from.0, r.from.1, r.from.2).is_some_and(|d| d <= day))
        .unwrap_or(&REGULATED[0])
}

/// The fixed part of a day, in euros
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FixedCosts {
    /// Tolls and charges of the contracted power
    pub power: f64,
    /// What the PVPC retailer earns per kW (0 with another tariff, whose
    /// retailer sets its own price for the power)
    pub retail_margin: f64,
    /// Financing of the social bonus (PVPC)
    pub social: f64,
    pub meter: f64,
    /// What the social bonus takes off the power and the margin
    pub discount: f64,
    pub taxes: f64,
    pub total: f64,
}

/// What a home of `power_kw` pays a day before using any energy; None
/// outside Spain
pub fn fixed_costs(
    zone: &Zone,
    kind: Kind,
    power_kw: f64,
    social: Option<Social>,
    day: NaiveDate,
) -> Option<FixedCosts> {
    let taxes = taxes(zone, Some(power_kw))?;
    let r = regulated(day);
    let days = if day.leap_year() { 366.0 } else { 365.0 };
    let pvpc = kind == Kind::Pvpc;
    let power = (r.power_p1 + r.power_p2) * power_kw / days;
    let retail_margin = if pvpc {
        r.retail_margin * power_kw / days
    } else {
        0.0
    };
    let financing = if pvpc { r.social } else { 0.0 };
    let discount = match social {
        Some(s) if pvpc => (power + retail_margin) * s.rate(day),
        _ => 0.0,
    };
    let supply = power + retail_margin + financing - discount;
    let total = supply * taxes.factor() + r.meter * (1.0 + taxes.meter_vat);
    Some(FixedCosts {
        power,
        retail_margin,
        social: financing,
        meter: r.meter,
        discount,
        taxes: total - supply - r.meter,
        total,
    })
}

/// The date the regulated prices in use started
pub fn regulated_from(day: NaiveDate) -> NaiveDate {
    let r = regulated(day);
    NaiveDate::from_ymd_opt(r.from.0, r.from.1, r.from.2).unwrap_or(day)
}

/// The toll period of each hour of a day, from its tolls: "peak", "flat" or
/// "valley". A day with a single level (weekends and holidays) is all valley.
pub fn periods(tolls: &[f64]) -> Vec<&'static str> {
    let mut levels: Vec<f64> = Vec::new();
    for t in tolls {
        if !levels.iter().any(|l| (l - t).abs() < 1e-6) {
            levels.push(*t);
        }
    }
    levels.sort_by(|a, b| a.total_cmp(b));
    let (Some(low), Some(high)) = (levels.first().copied(), levels.last().copied()) else {
        return Vec::new();
    };
    tolls
        .iter()
        .map(|t| {
            if (t - low).abs() < 1e-6 {
                "valley"
            } else if (t - high).abs() < 1e-6 {
                "peak"
            } else {
                "flat"
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zones::get;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, 15).unwrap()
    }

    #[test]
    fn test_taxes_by_zone() {
        let t = |zone, power| taxes(get(zone), power).map(|t| (t.vat_name, t.vat));
        assert_eq!(t("peninsula", None), Some(("iva", 0.21)));
        assert_eq!(t("balears", None), Some(("iva", 0.21)));
        assert_eq!(t("canarias", None), Some(("igic", 0.0)));
        assert_eq!(t("canarias", Some(10.0)), Some(("igic", 0.0)));
        assert_eq!(t("canarias", Some(11.5)), Some(("igic", 0.03)));
        assert_eq!(t("melilla", None), Some(("ipsi", 0.01)));
        assert_eq!(t("fr", None), None);
        let factor = taxes(get("peninsula"), None).unwrap().factor();
        assert!((factor - 1.271863625).abs() < 1e-6);
    }

    #[test]
    fn test_fixed_costs_of_the_pvpc() {
        let c = fixed_costs(get("peninsula"), Kind::Pvpc, 4.6, None, day()).unwrap();
        // 27.950483 €/kW a year of tolls and charges, 3.113 of margin
        assert!((c.power * 365.0 - 27.950483 * 4.6).abs() < 1e-6);
        assert!((c.retail_margin * 365.0 - 3.113 * 4.6).abs() < 1e-6);
        let supply = c.power + c.retail_margin + c.social;
        let expected = supply * 1.0511269632 * 1.21 + 0.02663 * 1.21;
        assert!((c.total - expected).abs() < 1e-9);
        assert!((c.power + c.retail_margin + c.social + c.meter + c.taxes - c.total).abs() < 1e-9);
        // 16.85 € for 30 days
        assert!((c.total * 30.0 - 16.85).abs() < 0.01, "{}", c.total * 30.0);
    }

    /// A real PVPC bill: 5.5 kW, 32 days of November 2026
    #[test]
    fn test_fixed_costs_match_a_real_bill() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
        let c = fixed_costs(get("peninsula"), Kind::Pvpc, 5.5, None, day).unwrap();
        let cents = |x: f64| (x * 32.0 * 100.0).round() / 100.0;
        assert_eq!(cents(c.power), 13.71); // 13.36 + 0.35
        assert_eq!(cents(c.retail_margin), 1.50);
        assert_eq!(cents(c.social), 0.79);
        assert_eq!(cents(c.meter), 0.85);
        // The bill: electricity tax on power, energy and social bonus, then
        // 21 % on all of it and the meter
        let (energy, bill): (f64, f64) = (138.67, 197.75);
        let variable = energy * taxes(get("peninsula"), None).unwrap().factor();
        assert!((c.total * 32.0 + variable - bill).abs() < 0.02);
    }

    #[test]
    fn test_fixed_costs_elsewhere() {
        // Another retailer sets its own margin: only what the law fixes
        let c = fixed_costs(get("peninsula"), Kind::Indexed, 4.6, None, day()).unwrap();
        assert_eq!((c.retail_margin, c.social), (0.0, 0.0));
        // The Canaries: no IGIC on the supply, 7 % on the meter
        let c = fixed_costs(get("canarias"), Kind::Pvpc, 4.6, None, day()).unwrap();
        let supply = c.power + c.retail_margin + c.social;
        assert!((c.total - supply * 1.0511269632 - 0.02663 * 1.07).abs() < 1e-9);
        assert!(fixed_costs(get("pt"), Kind::Indexed, 4.6, None, day()).is_none());
    }

    #[test]
    fn test_social_bonus() {
        let jan = NaiveDate::from_ymd_opt(2027, 1, 31).unwrap();
        let feb = NaiveDate::from_ymd_opt(2027, 2, 1).unwrap();
        assert!(Social::new("none", Some(1587), None).is_none());
        let s = Social::new("vulnerable", Some(2222), Some(4444.0)).unwrap();
        assert_eq!((s.rate(jan), s.rate(feb)), (0.425, 0.35));
        // Half the energy is over the limit: half the discount
        assert_eq!(s.share(), 0.5);
        assert_eq!(s.energy_discount(jan), 0.2125);
        let severe = Social::new("severe", Some(999), None).unwrap();
        // A limit that is not one of the four, no yearly use: the lowest, all covered
        assert_eq!((severe.limit_kwh, severe.share()), (1587, 1.0));
        assert_eq!((severe.rate(jan), severe.rate(feb)), (0.575, 0.50));

        // The fixed part: the discount is on the power and the margin
        let plain = fixed_costs(get("peninsula"), Kind::Pvpc, 4.6, None, jan).unwrap();
        let bonus = fixed_costs(get("peninsula"), Kind::Pvpc, 4.6, Some(s), jan).unwrap();
        assert!((bonus.discount - (plain.power + plain.retail_margin) * 0.425).abs() < 1e-9);
        let factor = taxes(get("peninsula"), None).unwrap().factor();
        assert!((plain.total - bonus.total - bonus.discount * factor).abs() < 1e-9);
        let parts = bonus.power + bonus.retail_margin + bonus.social + bonus.meter - bonus.discount;
        assert!((parts + bonus.taxes - bonus.total).abs() < 1e-9);
        // Another tariff has no bonus
        let indexed = fixed_costs(get("peninsula"), Kind::Indexed, 4.6, Some(s), jan).unwrap();
        assert_eq!(indexed.discount, 0.0);
    }

    #[test]
    fn test_periods() {
        assert_eq!(
            periods(&[0.003, 0.03, 0.09, 0.03, 0.003]),
            vec!["valley", "flat", "peak", "flat", "valley"]
        );
        assert_eq!(periods(&[0.003, 0.003]), vec!["valley", "valley"]);
        assert!(periods(&[]).is_empty());
    }
}
