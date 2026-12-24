//! Floor's prices, read from `prices.toml`, and what a period's usage costs under them.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// The prices built into floord.
pub const BUILT_IN: &str = include_str!("prices.toml");

/// Meters that are billed. A priced line whose meter isn't here shows as not counted yet and
/// costs nothing, whatever `billing.usage` has for it: function CPU is measured already
/// (`floor_functions`), and starts to cost when it's added here.
pub const COUNTED: [&str; 7] = [
    "function_calls",
    "device_messages",
    "realtime_messages",
    "data_out_bytes",
    "active_devices",
    "database_bytes",
    "file_bytes",
];

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Prices {
    pub currency: String,
    pub free: Free,
    pub paid: Paid,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Free {
    pub projects: i64,
    pub caps: Vec<Cap>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Cap {
    pub meter: String,
    pub limit: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Paid {
    pub base: f64,
    pub default_spend_limit: f64,
    pub grace_days: i64,
    pub past_due_days: i64,
    pub notify_at: Vec<i32>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Line {
    pub meter: String,
    pub label: String,
    pub included: i64,
    pub price: f64,
    pub per: i64,
    pub unit: String,
    #[serde(default)]
    pub level: bool,
}

impl Prices {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let p: Prices = toml::from_str(text)?;
        anyhow::ensure!(p.paid.base >= 0.0, "paid.base can't be negative");
        for l in &p.paid.lines {
            anyhow::ensure!(l.per > 0, "{}: per must be above 0", l.meter);
            anyhow::ensure!(
                l.price >= 0.0 && l.included >= 0,
                "{}: no negative prices",
                l.meter
            );
        }
        Ok(p)
    }

    pub fn base_cents(&self) -> i64 {
        cents(self.paid.base)
    }

    pub fn default_limit_cents(&self) -> i64 {
        cents(self.paid.default_spend_limit)
    }

    /// Which meters add up over days, and which take the period's highest day.
    pub fn is_level(&self, meter: &str) -> bool {
        self.paid.lines.iter().any(|l| l.meter == meter && l.level)
            || matches!(meter, "active_devices" | "database_bytes" | "file_bytes")
    }

    /// The bill for `used` (meter → quantity over the period): one line each, in cents.
    pub fn bill(&self, used: &HashMap<String, i64>, paid: bool) -> Bill {
        let lines: Vec<BillLine> = self
            .paid
            .lines
            .iter()
            .map(|l| {
                let used = used.get(&l.meter).copied().unwrap_or(0);
                let over = (used - l.included).max(0);
                let counted = COUNTED.contains(&l.meter.as_str());
                let cost = if paid && counted {
                    cents(over as f64 / l.per as f64 * l.price)
                } else {
                    0
                };
                BillLine {
                    meter: l.meter.clone(),
                    label: l.label.clone(),
                    used,
                    included: l.included,
                    price: l.price,
                    per: l.per,
                    unit: l.unit.clone(),
                    cost_cents: cost,
                    counted,
                }
            })
            .collect();
        let usage_cents = lines.iter().map(|l| l.cost_cents).sum();
        let base_cents = if paid { self.base_cents() } else { 0 };
        Bill {
            base_cents,
            usage_cents,
            total_cents: base_cents + usage_cents,
            lines,
        }
    }

    /// The bill under a team's spend limit: usage past the limit is shown, never charged.
    pub fn bill_within(
        &self,
        used: &HashMap<String, i64>,
        paid: bool,
        limit_cents: Option<i64>,
    ) -> Bill {
        let mut b = self.bill(used, paid);
        if let Some(l) = limit_cents {
            b.total_cents = b.base_cents + b.usage_cents.min(l);
        }
        b
    }

    /// Free's caps reached or near: meter, used, limit.
    pub fn caps(&self, used: &HashMap<String, i64>) -> Vec<CapUse> {
        self.free
            .caps
            .iter()
            .map(|c| CapUse {
                meter: c.meter.clone(),
                label: self
                    .paid
                    .lines
                    .iter()
                    .find(|l| l.meter == c.meter)
                    .map(|l| l.label.clone())
                    .unwrap_or_else(|| c.meter.clone()),
                used: used.get(&c.meter).copied().unwrap_or(0),
                limit: c.limit,
            })
            .collect()
    }
}

fn cents(dollars: f64) -> i64 {
    (dollars * 100.0).round() as i64
}

#[derive(Debug, Clone, Serialize)]
pub struct Bill {
    pub base_cents: i64,
    /// Usage past the allowances: what counts toward the spend limit.
    pub usage_cents: i64,
    /// What the team pays: the base, and usage up to its spend limit.
    pub total_cents: i64,
    pub lines: Vec<BillLine>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BillLine {
    pub meter: String,
    pub label: String,
    pub used: i64,
    pub included: i64,
    pub price: f64,
    pub per: i64,
    pub unit: String,
    pub cost_cents: i64,
    /// Whether floord counts this yet.
    pub counted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CapUse {
    pub meter: String,
    pub label: String,
    pub used: i64,
    pub limit: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_prices_parse() {
        let p = Prices::parse(BUILT_IN).unwrap();
        assert_eq!(p.base_cents(), 500);
        assert_eq!(p.default_limit_cents(), 5000);
        assert!(p.paid.lines.iter().any(|l| l.meter == "function_calls"));
    }

    #[test]
    fn usage_past_the_allowance_is_billed() {
        let p = Prices::parse(BUILT_IN).unwrap();
        let used = HashMap::from([
            ("function_calls".to_owned(), 22_400_000),
            ("active_devices".to_owned(), 214),
            ("device_messages".to_owned(), 5_000_000),
        ]);
        let b = p.bill(&used, true);
        let line = |m: &str| b.lines.iter().find(|l| l.meter == m).unwrap().cost_cents;
        // 12.4M past 10M at $0.30 per 1M.
        assert_eq!(line("function_calls"), 372);
        // 114 past 100 at $0.03.
        assert_eq!(line("active_devices"), 342);
        // Inside the allowance.
        assert_eq!(line("device_messages"), 0);
        assert_eq!(b.usage_cents, 714);
        assert_eq!(b.total_cents, 1214);
        // Measured, and not billed yet.
        let cpu = HashMap::from([("function_cpu_ms".to_owned(), 900_000_000)]);
        assert_eq!(p.bill(&cpu, true).usage_cents, 0);
        // Free pays nothing.
        assert_eq!(p.bill(&used, false).total_cents, 0);
    }
}
