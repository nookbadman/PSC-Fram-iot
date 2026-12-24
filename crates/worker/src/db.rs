use futures_util::future::join;
use js_sys::Date;
use psc_farm_shared::ai_command::{evaluate_pump_plan, StoredPumpPlan};
use psc_farm_shared::models::{
    validate_farm_settings, DesiredRelays, FarmSettings, Telemetry,
};
use psc_farm_shared::relative_time::{
    format_bangkok_hms_from_ms, format_utc_iso_from_ms, parse_timestamp_ms,
};
use psc_farm_shared::telemetry::relay_value_from_json;
use serde::Deserialize;
use serde_json::Value;
use worker::{d1::D1Type, Context, Env};

use crate::error::{log_error, HttpError};

#[derive(Debug, Deserialize)]
struct SensorDbRow {
    temp: Option<f64>,
    humidity: Option<f64>,
    water_temp: Option<f64>,
    light: Option<f64>,
    light_adc: Option<f64>,
    light_lux: Option<f64>,
    ph: Option<f64>,
    tds: Option<f64>,
    water_flow_lpm: Option<f64>,
    water_level_pct: Option<f64>,
    relay1_actual: Option<i32>,
    relay2_actual: Option<i32>,
    created_at: Option<String>,
    timestamp: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeviceStateRow {
    relay1_desired: Option<i32>,
    relay2_desired: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct SettingsRow {
    settings_json: Option<String>,
}

fn opt_real<'a>(v: Option<f64>) -> D1Type<'a> {
    match v {
        Some(n) if n.is_finite() => D1Type::Real(n),
        _ => D1Type::Null,
    }
}

fn opt_int<'a>(v: Option<i32>) -> D1Type<'a> {
    match v {
        Some(n) => D1Type::Integer(n),
        None => D1Type::Null,
    }
}

pub fn json_finite_or_zero(v: Option<&Value>) -> f64 {
    json_opt_finite(v).unwrap_or(0.0)
}

pub fn json_opt_finite(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    if val.is_null() {
        return None;
    }
    if let Some(n) = val.as_f64() {
        return if n.is_finite() { Some(n) } else { None };
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(n) = trimmed.parse::<f64>() {
            return if n.is_finite() { Some(n) } else { None };
        }
    }
    None
}

pub fn json_relay_or_zero(v: Option<&Value>) -> i32 {
    v.map(relay_value_from_json).unwrap_or(0)
}

pub fn json_opt_relay(v: Option<&Value>) -> Option<i32> {
    let val = v?;
    if val.is_null() {
        return None;
    }
    if val.as_str().is_some_and(|s| s.is_empty()) {
        return None;
    }
    Some(relay_value_from_json(val))
}

fn str_relay(raw: Option<String>) -> i32 {
    match raw {
        Some(s) => {
            let lower = s.trim().to_ascii_lowercase();
            if matches!(lower.as_str(), "1" | "on" | "true") {
                1
            } else {
                0
            }
        }
        None => 0,
    }
}

fn pick_valid_timestamp(primary: Option<&str>, fallback: Option<&str>) -> Option<String> {
    for candidate in [primary, fallback].into_iter().flatten() {
        if !candidate.trim().is_empty() && parse_timestamp_ms(candidate).is_some() {
            return Some(candidate.to_string());
        }
    }
    None
}

fn sensor_row_to_telemetry(row: SensorDbRow) -> Telemetry {
    let light_adc = row.light_adc.or(row.light);
    Telemetry {
        temp: row.temp.unwrap_or(0.0),
        humidity: row.humidity.unwrap_or(0.0),
        water_temp: row.water_temp.unwrap_or(0.0),
        light: light_adc,
        light_adc,
        light_lux: row.light_lux,
        ph: row.ph.unwrap_or(0.0),
        tds: row.tds.unwrap_or(0.0),
        relay1_actual: if row.relay1_actual.unwrap_or(0) == 1 { 1 } else { 0 },
        relay2_actual: row.relay2_actual.map(|v| if v == 1 { 1 } else { 0 }),
        water_flow_lpm: row.water_flow_lpm,
        water_level_pct: row.water_level_pct,
        timestamp: pick_valid_timestamp(row.timestamp.as_deref(), row.created_at.as_deref()),
    }
}

fn normalize_kv_telemetry(raw: &str) -> Option<Telemetry> {
    let value: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(err) => {
            log_error("invalid_cached_telemetry", &err.to_string(), "KV", "telemetry:latest");
            return None;
        }
    };
    let obj = value.as_object()?;
    let get = |aliases: &[&str]| -> Option<&Value> {
        aliases
            .iter()
            .find_map(|k| obj.get(*k).filter(|v| !v.is_null()))
    };
    let ts_primary = obj.get("timestamp").and_then(|v| v.as_str());
    let ts_fallback = obj.get("created_at").and_then(|v| v.as_str());
    let light_val = json_opt_finite(get(&["light_adc", "ldr", "light"]));

    Some(Telemetry {
        temp: json_finite_or_zero(get(&["temp", "temperature", "air_temp", "airTemp"])),
        humidity: json_finite_or_zero(get(&["hum", "humidity"])),
        water_temp: json_finite_or_zero(get(&["water_temp", "waterTemp", "watertemp", "wtemp"])),
        light: light_val,
        light_adc: light_val,
        light_lux: json_opt_finite(get(&["light_lux"])),
        ph: json_finite_or_zero(get(&["ph"])),
        tds: json_finite_or_zero(get(&["tds"])),
        relay1_actual: json_relay_or_zero(get(&["relay1_actual", "relay1Actual", "relay_actual", "relay1"])),
        relay2_actual: json_opt_relay(get(&["relay2_actual", "relay2Actual", "relay2"])),
        water_flow_lpm: json_opt_finite(get(&["water_flow_lpm", "water_flow", "flow_lpm"])),
        water_level_pct: json_opt_finite(get(&["water_level_pct", "water_level"])),
        timestamp: pick_valid_timestamp(ts_primary, ts_fallback),
    })
}

pub async fn insert_telemetry_row(env: &Env, telemetry: &Telemetry, timestamp: &str) {
    let Ok(db) = env.d1("DB") else {
        log_error("telemetry_persist_failed", "D1 binding unavailable", "POST", "/api/telemetry");
        return;
    };
    let light_fallback = telemetry.light.unwrap_or(0.0);
    let stmt = match db
        .prepare(
            "INSERT INTO sensors
               (temp, humidity, water_temp, light, light_adc, light_lux, ph, tds,
                water_flow_lpm, water_level_pct, relay1_actual, relay2_actual, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&[
            (&D1Type::Real(telemetry.temp)).into(),
            (&D1Type::Real(telemetry.humidity)).into(),
            (&D1Type::Real(telemetry.water_temp)).into(),
            (&D1Type::Real(light_fallback)).into(),
            (&opt_real(telemetry.light_adc)).into(),
            (&opt_real(telemetry.light_lux)).into(),
            (&D1Type::Real(telemetry.ph)).into(),
            (&D1Type::Real(telemetry.tds)).into(),
            (&opt_real(telemetry.water_flow_lpm)).into(),
            (&opt_real(telemetry.water_level_pct)).into(),
            (&D1Type::Integer(telemetry.relay1_actual)).into(),
            (&opt_int(telemetry.relay2_actual)).into(),
            (&D1Type::Text(timestamp)).into(),
        ]) {
        Ok(s) => s,
        Err(err) => {
            log_error("telemetry_persist_failed", &err.to_string(), "POST", "/api/telemetry");
            return;
        }
    };
    if let Err(err) = stmt.run().await {
        log_error("telemetry_persist_failed", &err.to_string(), "POST", "/api/telemetry");
    }
}

pub async fn get_latest_telemetry(env: &Env) -> Option<Telemetry> {
    let d1_fut = async {
        let db = match env.d1("DB") {
            Ok(d) => d,
            Err(err) => {
                log_error("d1_latest_telemetry_read_failed", &err.to_string(), "GET", "/api/telemetry");
                return None;
            }
        };
        let row: Option<SensorDbRow> = match db
            .prepare(
                "SELECT temp, humidity, water_temp, light, light_adc, light_lux, ph, tds,
                        water_flow_lpm, water_level_pct, relay1_actual, relay2_actual, created_at
                 FROM sensors
                 ORDER BY id DESC
                 LIMIT 1",
            )
            .first(None)
            .await
        {
            Ok(r) => r,
            Err(err) => {
                log_error("d1_latest_telemetry_read_failed", &err.to_string(), "GET", "/api/telemetry");
                None
            }
        };
        row.map(sensor_row_to_telemetry)
    };

    let kv_fut = async {
        let kv = env.kv("FARM_KV").ok()?;
        let raw = kv.get("telemetry:latest").text().await.ok()??;
        normalize_kv_telemetry(&raw)
    };

    let (from_d1, from_kv) = join(d1_fut, kv_fut).await;
    match (from_d1, from_kv) {
        (Some(d1), Some(kv)) => {
            let d1_ms = d1.timestamp.as_deref().and_then(parse_timestamp_ms);
            let kv_ms = kv.timestamp.as_deref().and_then(parse_timestamp_ms);
            match (d1_ms, kv_ms) {
                (Some(d_ms), Some(k_ms)) if k_ms > d_ms => Some(kv),
                (None, Some(_)) => Some(kv),
                _ => Some(d1),
            }
        }
        (Some(d1), None) => Some(d1),
        (None, Some(kv)) => Some(kv),
        (None, None) => None,
    }
}

pub async fn get_desired_relays(env: &Env) -> Result<DesiredRelays, HttpError> {
    if let Ok(db) = env.d1("DB") {
        match db
            .prepare("SELECT relay1_desired, relay2_desired FROM device_state WHERE id = 1")
            .first::<DeviceStateRow>(None)
            .await
        {
            Ok(Some(row)) if row.relay1_desired.is_some() || row.relay2_desired.is_some() => {
                return Ok(DesiredRelays {
                    relay1: if row.relay1_desired == Some(1) { 1 } else { 0 },
                    relay2: if row.relay2_desired == Some(1) { 1 } else { 0 },
                });
            }
            Ok(_) => {}
            Err(err) => {
                log_error("d1_device_state_read_failed", &err.to_string(), "DB", "device_state");
            }
        }
    }

    let kv = env.kv("FARM_KV")?;
    let (raw1, raw2) = join(
        kv.get("relay1:desired").text(),
        kv.get("relay2:desired").text(),
    )
    .await;
    Ok(DesiredRelays {
        relay1: str_relay(raw1.ok().flatten()),
        relay2: str_relay(raw2.ok().flatten()),
    })
}

pub async fn save_desired_relay(env: &Env, relay: &str, target: i32) -> Result<(), HttpError> {
    let current = get_desired_relays(env).await?;
    let next_r1 = if relay == "relay1" { target } else { current.relay1 };
    let next_r2 = if relay == "relay2" { target } else { current.relay2 };

    let d1_fut = async {
        let Ok(db) = env.d1("DB") else {
            log_error("d1_device_state_write_failed", "D1 binding unavailable", "POST", "/api/relay");
            return;
        };
        let stmt = match db
            .prepare(
                "INSERT INTO device_state (id, relay1_desired, relay2_desired, updated_at)
                 VALUES (1, ?, ?, CURRENT_TIMESTAMP)
                 ON CONFLICT(id) DO UPDATE SET
                   relay1_desired = excluded.relay1_desired,
                   relay2_desired = excluded.relay2_desired,
                   updated_at = CURRENT_TIMESTAMP",
            )
            .bind(&[
                (&D1Type::Integer(next_r1)).into(),
                (&D1Type::Integer(next_r2)).into(),
            ]) {
            Ok(s) => s,
            Err(err) => {
                log_error("d1_device_state_write_failed", &err.to_string(), "POST", "/api/relay");
                return;
            }
        };
        if let Err(err) = stmt.run().await {
            log_error("d1_device_state_write_failed", &err.to_string(), "POST", "/api/relay");
        }
    };

    let kv = env.kv("FARM_KV")?;
    let key = format!("{relay}:desired");
    let val = target.to_string();
    let kv_fut = async {
        let put = kv.put(&key, val)?;
        put.execute().await
    };

    let (_, kv_res) = join(d1_fut, kv_fut).await;
    kv_res?;
    Ok(())
}

pub async fn get_pump_plan(env: &Env) -> Option<StoredPumpPlan> {
    let kv = env.kv("FARM_KV").ok()?;
    let raw = kv.get("pump:command").text().await.ok()??;
    serde_json::from_str::<StoredPumpPlan>(&raw).ok()
}

pub async fn save_pump_plan(env: &Env, plan: &StoredPumpPlan) -> Result<(), HttpError> {
    let kv = env.kv("FARM_KV")?;
    let serialized = serde_json::to_string(plan)?;
    kv.put("pump:command", serialized)?.execute().await?;
    Ok(())
}

pub async fn resolve_effective_desired_relays(
    env: &Env,
    telemetry: Option<&Telemetry>,
    settings: Option<&FarmSettings>,
    now_ms: f64,
) -> Result<(DesiredRelays, Option<StoredPumpPlan>), HttpError> {
    let (desired_res, plan_opt) = join(get_desired_relays(env), get_pump_plan(env)).await;
    let mut desired = desired_res?;

    if let Some(ref plan) = plan_opt {
        if plan.command.mode == "auto" || plan.expires_at_ms.is_some() {
            desired.relay1 = evaluate_pump_plan(plan, now_ms);
        }
    }

    if desired.relay1 == 1 {
        if let Some(tel) = telemetry {
            let min_wl = settings.map(|s| s.targets.water_level_min_pct).unwrap_or(30.0);
            if let Some(wl) = tel.water_level_pct.filter(|v| v.is_finite()) {
                if wl < min_wl {
                    desired.relay1 = 0;
                }
            }
        }
    }

    Ok((desired, plan_opt))
}

pub async fn get_farm_settings(env: &Env) -> Result<FarmSettings, HttpError> {
    let db = env.d1("DB")?;
    let row: Option<SettingsRow> = db
        .prepare("SELECT settings_json FROM farm_settings WHERE id = 1")
        .first(None)
        .await?;
    let Some(raw) = row.and_then(|r| r.settings_json) else {
        return Ok(FarmSettings::default());
    };
    match serde_json::from_str::<FarmSettings>(&raw).and_then(|s| {
        validate_farm_settings(s).map_err(|msg| serde::de::Error::custom(msg))
    }) {
        Ok(valid) => Ok(valid),
        Err(err) => {
            log_error("invalid_farm_settings", &err.to_string(), "DB", "farm_settings");
            Ok(FarmSettings::default())
        }
    }
}

pub async fn save_farm_settings(env: &Env, settings: &FarmSettings) -> Result<(), HttpError> {
    let db = env.d1("DB")?;
    let serialized = serde_json::to_string(settings)?;
    db.prepare(
        "INSERT INTO farm_settings (id, settings_json, updated_at)
         VALUES (1, ?, CURRENT_TIMESTAMP)
         ON CONFLICT(id) DO UPDATE SET
           settings_json = excluded.settings_json,
           updated_at = CURRENT_TIMESTAMP",
    )
    .bind(&[(&D1Type::Text(&serialized)).into()])?
    .run()
    .await?;
    Ok(())
}

pub fn enqueue_audit_log(ctx: &Context, env: Env, category: &'static str, action: String) {
    ctx.wait_until(async move {
        let now_ms = Date::now();
        let time = format_bangkok_hms_from_ms(now_ms);
        let timestamp = format_utc_iso_from_ms(now_ms);
        let Ok(db) = env.d1("DB") else {
            log_error("audit_log_write_failed", "D1 binding unavailable", "LOG", category);
            return;
        };
        let Ok(stmt) = db
            .prepare("INSERT INTO logs (category, action, time, timestamp) VALUES (?, ?, ?, ?)")
            .bind(&[
                (&D1Type::Text(category)).into(),
                (&D1Type::Text(&action)).into(),
                (&D1Type::Text(&time)).into(),
                (&D1Type::Text(&timestamp)).into(),
            ])
        else {
            log_error("audit_log_write_failed", "bind failed", "LOG", category);
            return;
        };
        if let Err(err) = stmt.run().await {
            log_error("audit_log_write_failed", &err.to_string(), "LOG", category);
        }
    });
}
