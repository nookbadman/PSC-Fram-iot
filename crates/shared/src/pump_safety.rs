use crate::relative_time::parse_timestamp_ms;

pub const ONLINE_WINDOW_MS: f64 = 20_000.0;
pub const SERVER_CLOCK_SKEW_MS: f64 = 5_000.0;

pub fn pump_enable_block_reason(
    timestamp: Option<&str>,
    water_level_pct: Option<f64>,
    minimum_water_level: f64,
    now_ms: f64,
    online_window_ms: f64,
) -> Option<&'static str> {
    let ts_ms = timestamp.and_then(parse_timestamp_ms);
    let Some(ts) = ts_ms else {
        return Some("DEVICE_OFFLINE");
    };
    let age = now_ms - ts;
    if !ts.is_finite() || age < -SERVER_CLOCK_SKEW_MS || age >= online_window_ms {
        return Some("DEVICE_OFFLINE");
    }

    match water_level_pct {
        Some(level) if level.is_finite() => {
            if level < minimum_water_level {
                Some("WATER_LEVEL_LOW")
            } else {
                None
            }
        }
        _ => Some("WATER_LEVEL_UNAVAILABLE"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pump_start_safety_blocks_offline_missing_and_low_water() {
        let now = parse_timestamp_ms("2026-11-29T04:00:00.000Z").unwrap();
        let stale = "2026-11-29T03:59:40.000Z";
        let recent = "2026-11-29T03:59:59.000Z";

        assert_eq!(
            pump_enable_block_reason(Some(stale), Some(80.0), 30.0, now, ONLINE_WINDOW_MS),
            Some("DEVICE_OFFLINE")
        );
        assert_eq!(
            pump_enable_block_reason(Some(recent), None, 30.0, now, ONLINE_WINDOW_MS),
            Some("WATER_LEVEL_UNAVAILABLE")
        );
        assert_eq!(
            pump_enable_block_reason(Some(recent), Some(29.9), 30.0, now, ONLINE_WINDOW_MS),
            Some("WATER_LEVEL_LOW")
        );
        assert_eq!(
            pump_enable_block_reason(Some(recent), Some(30.0), 30.0, now, ONLINE_WINDOW_MS),
            None
        );
    }
}
