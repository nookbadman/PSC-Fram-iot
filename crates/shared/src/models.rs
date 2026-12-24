use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PublicUser {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub picture: String,
    pub role: String,
    pub status: String,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Telemetry {
    pub temp: f64,
    pub humidity: f64,
    pub water_temp: f64,
    pub light: Option<f64>,
    pub light_adc: Option<f64>,
    pub light_lux: Option<f64>,
    pub ph: f64,
    pub tds: f64,
    pub relay1_actual: i32,
    pub relay2_actual: Option<i32>,
    pub water_flow_lpm: Option<f64>,
    pub water_level_pct: Option<f64>,
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DesiredRelays {
    pub relay1: i32,
    pub relay2: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActualRelays {
    pub relay1: Option<i32>,
    pub relay2: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TelemetryApiResponse {
    pub success: bool,
    pub telemetry: Option<Telemetry>,
    pub desired: DesiredRelays,
    pub actual: ActualRelays,
    #[serde(rename = "isOnline")]
    pub is_online: bool,
    pub timestamp: Option<String>,
    #[serde(rename = "serverTime")]
    pub server_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pump_plan: Option<crate::ai_command::StoredPumpPlan>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct RangeTarget {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct FarmTargets {
    pub ph: RangeTarget,
    pub tds: RangeTarget,
    pub water_flow_lpm: RangeTarget,
    pub light_lux: RangeTarget,
    pub water_level_min_pct: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct FarmSettings {
    pub targets: FarmTargets,
}

impl Default for FarmSettings {
    fn default() -> Self {
        Self {
            targets: FarmTargets {
                ph: RangeTarget { min: 5.5, max: 6.5 },
                tds: RangeTarget {
                    min: 560.0,
                    max: 840.0,
                },
                water_flow_lpm: RangeTarget { min: 3.0, max: 6.0 },
                light_lux: RangeTarget {
                    min: 12_000.0,
                    max: 25_000.0,
                },
                water_level_min_pct: 30.0,
            },
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PartialRangeTarget {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PartialFarmTargets {
    pub ph: Option<PartialRangeTarget>,
    pub tds: Option<PartialRangeTarget>,
    pub water_flow_lpm: Option<PartialRangeTarget>,
    pub light_lux: Option<PartialRangeTarget>,
    pub water_level_min_pct: Option<f64>,
}

impl PartialFarmTargets {
    pub fn is_empty(&self) -> bool {
        self.ph.is_none()
            && self.tds.is_none()
            && self.water_flow_lpm.is_none()
            && self.light_lux.is_none()
            && self.water_level_min_pct.is_none()
    }
}

fn validate_range(range: RangeTarget, label: &str, min_allowed: f64, max_allowed: f64) -> Result<RangeTarget, String> {
    if !range.min.is_finite()
        || !range.max.is_finite()
        || range.min < min_allowed
        || range.max > max_allowed
        || range.min >= range.max
    {
        return Err(format!("{label} range is invalid"));
    }
    Ok(range)
}

pub fn validate_farm_settings(settings: FarmSettings) -> Result<FarmSettings, String> {
    let t = settings.targets;
    let ph = validate_range(t.ph, "pH", 0.0, 14.0)?;
    let tds = validate_range(t.tds, "TDS", 0.0, 100_000.0)?;
    let water_flow_lpm = validate_range(t.water_flow_lpm, "water flow", 0.0, 100_000.0)?;
    let light_lux = validate_range(t.light_lux, "light", 0.0, 1_000_000.0)?;
    if !t.water_level_min_pct.is_finite() || t.water_level_min_pct < 0.0 || t.water_level_min_pct > 100.0 {
        return Err("Minimum water level must be from 0 to 100 percent".to_string());
    }
    Ok(FarmSettings {
        targets: FarmTargets {
            ph,
            tds,
            water_flow_lpm,
            light_lux,
            water_level_min_pct: t.water_level_min_pct,
        },
    })
}

pub fn merge_and_validate_settings(
    current: FarmSettings,
    patch: &PartialFarmTargets,
) -> Result<FarmSettings, String> {
    let merge_range = |base: RangeTarget, part: Option<&PartialRangeTarget>| -> RangeTarget {
        match part {
            Some(p) => RangeTarget {
                min: p.min.unwrap_or(base.min),
                max: p.max.unwrap_or(base.max),
            },
            None => base,
        }
    };

    let merged = FarmSettings {
        targets: FarmTargets {
            ph: merge_range(current.targets.ph, patch.ph.as_ref()),
            tds: merge_range(current.targets.tds, patch.tds.as_ref()),
            water_flow_lpm: merge_range(
                current.targets.water_flow_lpm,
                patch.water_flow_lpm.as_ref(),
            ),
            light_lux: merge_range(current.targets.light_lux, patch.light_lux.as_ref()),
            water_level_min_pct: patch
                .water_level_min_pct
                .unwrap_or(current.targets.water_level_min_pct),
        },
    };
    validate_farm_settings(merged)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SensorHistoryRow {
    pub hour_bucket: String,
    pub avg_temp: Option<f64>,
    pub avg_humidity: Option<f64>,
    pub avg_water_temp: Option<f64>,
    pub avg_ph: Option<f64>,
    pub avg_tds: Option<f64>,
    pub avg_light_adc: Option<f64>,
    pub avg_light_lux: Option<f64>,
    pub avg_water_flow_lpm: Option<f64>,
    pub avg_water_level_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogEntry {
    pub id: i64,
    pub category: String,
    pub action: String,
    pub time: String,
    pub timestamp: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_validate_and_merge() {
        let defaults = FarmSettings::default();
        assert_eq!(validate_farm_settings(defaults), Ok(defaults));

        let invalid = PartialFarmTargets {
            ph: Some(PartialRangeTarget {
                min: Some(7.0),
                max: Some(6.0),
            }),
            tds: None,
            water_flow_lpm: None,
            light_lux: None,
            water_level_min_pct: None,
        };
        assert!(merge_and_validate_settings(defaults, &invalid).is_err());

        let valid = PartialFarmTargets {
            ph: None,
            tds: None,
            water_flow_lpm: None,
            light_lux: None,
            water_level_min_pct: Some(25.0),
        };
        let merged = merge_and_validate_settings(defaults, &valid).expect("valid patch");
        assert_eq!(merged.targets.water_level_min_pct, 25.0);
        assert_eq!(merged.targets.ph.min, 5.5);
    }
}
