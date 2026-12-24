use crate::models::{FarmTargets, RangeTarget, TelemetryApiResponse};
use crate::pump_safety::{ONLINE_WINDOW_MS, SERVER_CLOCK_SKEW_MS};
use crate::relative_time::parse_timestamp_ms;

pub const CLIENT_CLOCK_SKEW_MS: f64 = 60_000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricStatus {
    pub state: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
}

pub fn is_timestamp_online_server(timestamp: Option<&str>, now_ms: f64) -> bool {
    let Some(ts) = timestamp.and_then(parse_timestamp_ms) else {
        return false;
    };
    let age = now_ms - ts;
    ts.is_finite() && age >= -SERVER_CLOCK_SKEW_MS && age < ONLINE_WINDOW_MS
}

pub fn is_telemetry_online(payload: Option<&TelemetryApiResponse>, now_ms: f64) -> bool {
    let Some(res) = payload else {
        return false;
    };
    if !res.is_online || res.telemetry.is_none() {
        return false;
    }
    let ts_str = res
        .timestamp
        .as_deref()
        .or_else(|| res.telemetry.as_ref().and_then(|t| t.timestamp.as_deref()));
    let Some(ts) = ts_str.and_then(parse_timestamp_ms) else {
        return false;
    };
    let age = now_ms - ts;
    ts.is_finite() && age >= -CLIENT_CLOCK_SKEW_MS && age < ONLINE_WINDOW_MS
}

pub fn target_range(key: &str, targets: &FarmTargets) -> Option<RangeTarget> {
    match key {
        "ph" => Some(targets.ph),
        "tds" => Some(targets.tds),
        _ => None,
    }
}

pub fn metric_state(key: &str, value: Option<f64>, online: bool, targets: &FarmTargets) -> MetricStatus {
    if !online {
        return MetricStatus {
            state: "offline",
            label: "ไม่พบข้อมูล",
            icon: "sensors_off",
        };
    }
    let Some(v) = value.filter(|n| n.is_finite()) else {
        return MetricStatus {
            state: "unknown",
            label: "ไม่ทราบข้อมูล",
            icon: "sensors_off",
        };
    };
    if let Some(range) = target_range(key, targets) {
        if v < range.min || v > range.max {
            return MetricStatus {
                state: "warning",
                label: "ควรแก้ไข",
                icon: "warning",
            };
        }
    }
    MetricStatus {
        state: "normal",
        label: "ปกติ",
        icon: "check_circle",
    }
}

pub fn relay_value_from_json(value: &serde_json::Value) -> i32 {
    if let Some(b) = value.as_bool() {
        return if b { 1 } else { 0 };
    }
    if let Some(n) = value.as_i64() {
        return if n == 1 { 1 } else { 0 };
    }
    if let Some(f) = value.as_f64() {
        return if (f - 1.0).abs() < f64::EPSILON { 1 } else { 0 };
    }
    if let Some(s) = value.as_str() {
        let lower = s.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "1" | "on" | "true") {
            return 1;
        }
    }
    0
}

pub fn parse_requested_relay(value: &serde_json::Value) -> Option<i32> {
    if let Some(b) = value.as_bool() {
        return Some(if b { 1 } else { 0 });
    }
    if let Some(n) = value.as_i64() {
        return match n {
            1 => Some(1),
            0 => Some(0),
            _ => None,
        };
    }
    if let Some(s) = value.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" => Some(1),
            "0" | "off" | "false" => Some(0),
            _ => None,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ActualRelays, DesiredRelays, FarmSettings, Telemetry};

    fn sample_response(ts: Option<&str>, is_online: bool) -> TelemetryApiResponse {
        TelemetryApiResponse {
            success: true,
            telemetry: Some(Telemetry {
                temp: 25.0,
                humidity: 65.0,
                water_temp: 22.0,
                light: None,
                light_adc: None,
                light_lux: None,
                ph: 6.0,
                tds: 700.0,
                relay1_actual: 1,
                relay2_actual: None,
                water_flow_lpm: None,
                water_level_pct: Some(75.0),
                timestamp: ts.map(str::to_string),
            }),
            desired: DesiredRelays { relay1: 1, relay2: 0 },
            actual: ActualRelays {
                relay1: Some(1),
                relay2: None,
            },
            is_online,
            timestamp: ts.map(str::to_string),
            server_time: None,
            pump_plan: None,
        }
    }

    #[test]
    fn telemetry_goes_offline_at_20_second_boundary() {
        let ts = "2026-11-26T00:00:00.000Z";
        let received_at = parse_timestamp_ms(ts).unwrap();
        let res = sample_response(Some(ts), true);

        assert!(is_telemetry_online(Some(&res), received_at + ONLINE_WINDOW_MS - 1.0));
        assert!(!is_telemetry_online(Some(&res), received_at + ONLINE_WINDOW_MS));
        assert!(!is_telemetry_online(Some(&sample_response(Some(ts), false)), received_at));
        assert!(!is_telemetry_online(Some(&sample_response(Some("invalid"), true)), received_at));
    }

    #[test]
    fn metric_state_checks_target_ranges() {
        let targets = FarmSettings::default().targets;
        assert_eq!(metric_state("ph", Some(6.0), true, &targets).state, "normal");
        assert_eq!(metric_state("ph", Some(4.9), true, &targets).state, "warning");
        assert_eq!(metric_state("tds", Some(380.0), true, &targets).state, "warning");
        assert_eq!(metric_state("temp", Some(29.0), true, &targets).state, "normal");
        assert_eq!(metric_state("ph", Some(6.0), false, &targets).state, "offline");
        assert_eq!(metric_state("ph", None, true, &targets).state, "unknown");
    }
}
