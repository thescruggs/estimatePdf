//! Drawing scales: `1/8in=1ft`, `1"=20'`, `1/4"=1'-0"`, `1:100`.

use serde::{Deserialize, Serialize};

use crate::{Result, TakeoffError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    In,
    Ft,
    Mm,
    Cm,
    M,
}

impl Unit {
    pub fn meters(self) -> f64 {
        match self {
            Unit::In => 0.0254,
            Unit::Ft => 0.3048,
            Unit::Mm => 0.001,
            Unit::Cm => 0.01,
            Unit::M => 1.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Unit::In => "in",
            Unit::Ft => "ft",
            Unit::Mm => "mm",
            Unit::Cm => "cm",
            Unit::M => "m",
        }
    }

    pub fn parse(s: &str) -> Option<Unit> {
        match s.trim().to_ascii_lowercase().as_str() {
            "in" | "inch" | "inches" | "\"" => Some(Unit::In),
            "ft" | "foot" | "feet" | "'" => Some(Unit::Ft),
            "mm" => Some(Unit::Mm),
            "cm" => Some(Unit::Cm),
            "m" | "meter" | "meters" | "metre" | "metres" => Some(Unit::M),
            _ => None,
        }
    }
}

/// One point (1/72 in) on the sheet is `meters_per_point` in the real world; results are
/// reported in `unit`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub meters_per_point: f64,
    pub unit: Unit,
}

const POINT: f64 = 0.0254 / 72.0;

fn invalid(s: &str, why: &str) -> TakeoffError {
    TakeoffError::Invalid(format!(
        "scale '{s}': {why} (examples: 1/8in=1ft, 1\"=20', 1:100)"
    ))
}

fn number(s: &str) -> Option<f64> {
    let v = match s.split_once('/') {
        Some((n, d)) => {
            let d: f64 = d.parse().ok()?;
            if d == 0.0 {
                return None;
            }
            n.parse::<f64>().ok()? / d
        }
        None => s.parse().ok()?,
    };
    v.is_finite().then_some(v)
}

/// A length such as `1/8in`, `1 1/2"`, `20ft`, `1'-0"` or `50mm`, in metres, with the unit it
/// was mostly written in. A bare number takes `default`.
pub fn parse_length(s: &str, default: Unit) -> Option<(f64, Unit)> {
    // A dash joins feet and inches (1'-0"); a leading one is a minus sign, and no length is.
    if s.trim_start().starts_with('-') {
        return None;
    }
    let s = s
        .replace('\'', " ft ")
        .replace('"', " in ")
        .replace('-', " ");
    let mut tokens: Vec<String> = Vec::new();
    for c in s.chars() {
        let class = |c: char| {
            if c.is_ascii_digit() || c == '.' || c == '/' {
                1
            } else if c.is_alphabetic() {
                2
            } else {
                0
            }
        };
        match (class(c), tokens.last_mut()) {
            (0, _) => tokens.push(String::new()),
            (k, Some(last)) if !last.is_empty() && last.chars().next().map(class) == Some(k) => {
                last.push(c)
            }
            _ => tokens.push(c.to_string()),
        }
    }
    let mut total = 0.0;
    let mut pending: Option<f64> = None;
    let mut first_unit = None;
    for t in tokens.iter().filter(|t| !t.is_empty()) {
        if let Some(u) = Unit::parse(t) {
            total += pending.take()? * u.meters();
            first_unit.get_or_insert(u);
        } else {
            let v = number(t)?;
            // "1 1/2" is a mixed fraction.
            pending = Some(match pending {
                Some(whole) if t.contains('/') => whole + v,
                Some(_) => return None,
                None => v,
            });
        }
    }
    if let Some(v) = pending {
        // A bare number after feet is inches (5' 6); after anything else it is a mistake.
        let unit = match first_unit {
            None => default,
            Some(Unit::Ft | Unit::In) => Unit::In,
            Some(_) => return None,
        };
        total += v * unit.meters();
        first_unit.get_or_insert(default);
    }
    (total.is_finite() && total > 0.0).then_some((total, first_unit?))
}

impl Scale {
    /// Unscaled: lengths are reported as measured on the sheet.
    pub fn sheet(unit: Unit) -> Scale {
        Scale {
            meters_per_point: POINT,
            unit,
        }
    }

    /// Parse a scale. `paper=real` forms report in the real side's unit; `1:N` ratios report in
    /// `ratio_unit`.
    pub fn parse(s: &str, ratio_unit: Unit) -> Result<Scale> {
        if let Some((paper, real)) = s.split_once('=') {
            let (paper, _) = parse_length(paper, Unit::In)
                .ok_or_else(|| invalid(s, "can't read the sheet length"))?;
            let (real, unit) = parse_length(real, Unit::Ft)
                .ok_or_else(|| invalid(s, "can't read the real length"))?;
            return Ok(Scale {
                meters_per_point: real / paper * POINT,
                unit,
            });
        }
        if let Some((one, n)) = s.split_once(':') {
            let one = number(one.trim())
                .filter(|v| *v > 0.0)
                .ok_or_else(|| invalid(s, "can't read the ratio"))?;
            let n = number(n.trim())
                .filter(|v| *v > 0.0)
                .ok_or_else(|| invalid(s, "can't read the ratio"))?;
            return Ok(Scale {
                meters_per_point: n / one * POINT,
                unit: ratio_unit,
            });
        }
        Err(invalid(s, "expected paper=real or 1:N"))
    }

    pub fn with_unit(self, unit: Unit) -> Scale {
        Scale { unit, ..self }
    }

    /// Convert a sheet length in points to a real length in [`Scale::unit`].
    pub fn real(&self, points: f64) -> f64 {
        points * self.meters_per_point / self.unit.meters()
    }
}
