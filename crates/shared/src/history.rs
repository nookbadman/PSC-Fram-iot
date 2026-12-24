use crate::models::SensorHistoryRow;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryMetric {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub precision: usize,
}

pub const HISTORY_METRICS: &[HistoryMetric] = &[
    HistoryMetric {
        key: "ph",
        label: "pH",
        unit: "pH",
        precision: 2,
    },
    HistoryMetric {
        key: "tds",
        label: "TDS",
        unit: "ppm",
        precision: 0,
    },
    HistoryMetric {
        key: "temp",
        label: "อุณหภูมิอากาศ",
        unit: "°C",
        precision: 1,
    },
    HistoryMetric {
        key: "humidity",
        label: "ความชื้น",
        unit: "%",
        precision: 1,
    },
    HistoryMetric {
        key: "water_temp",
        label: "อุณหภูมิน้ำ",
        unit: "°C",
        precision: 1,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryPoint {
    pub timestamp: String,
    pub value: f64,
}

pub fn find_history_metric(key: &str) -> Option<&'static HistoryMetric> {
    HISTORY_METRICS.iter().find(|m| m.key == key)
}

pub fn build_history_series(rows: &[SensorHistoryRow], metric_key: &str) -> Vec<HistoryPoint> {
    let Some(_) = find_history_metric(metric_key) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let val = match metric_key {
                "ph" => row.avg_ph,
                "tds" => row.avg_tds,
                "temp" => row.avg_temp,
                "humidity" => row.avg_humidity,
                "water_temp" => row.avg_water_temp,
                _ => None,
            }?;
            if val.is_finite() {
                Some(HistoryPoint {
                    timestamp: row.hour_bucket.clone(),
                    value: val,
                })
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_series_for_all_five_metrics() {
        let row = SensorHistoryRow {
            hour_bucket: "2026-11-29 10:00".to_string(),
            avg_ph: Some(6.1),
            avg_tds: Some(720.0),
            avg_temp: Some(26.4),
            avg_humidity: Some(67.0),
            avg_water_temp: Some(22.5),
            avg_light_adc: None,
            avg_light_lux: None,
            avg_water_flow_lpm: None,
            avg_water_level_pct: None,
        };
        assert_eq!(HISTORY_METRICS.len(), 5);
        assert_eq!(
            build_history_series(&[row.clone()], "ph"),
            vec![HistoryPoint {
                timestamp: "2026-11-29 10:00".to_string(),
                value: 6.1
            }]
        );
        assert_eq!(
            build_history_series(&[SensorHistoryRow { avg_ph: None, ..row.clone() }], "ph"),
            Vec::<HistoryPoint>::new()
        );
        assert_eq!(build_history_series(&[row], "unknown"), Vec::<HistoryPoint>::new());
    }
}
