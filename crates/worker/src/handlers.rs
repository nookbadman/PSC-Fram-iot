use futures_util::future::join;
use js_sys::Date;
use psc_farm_shared::ai_command::{build_stored_plan, PumpCommand};
use psc_farm_shared::models::{
    merge_and_validate_settings, LogEntry, PartialFarmTargets, PublicUser, SensorHistoryRow,
    Telemetry, TelemetryApiResponse,
};
use psc_farm_shared::pump_safety::{pump_enable_block_reason, ONLINE_WINDOW_MS};
use psc_farm_shared::relative_time::format_utc_iso_from_ms;
use psc_farm_shared::telemetry::{is_timestamp_online_server, parse_requested_relay};
use serde_json::{json, Map, Value};
use url::Url;
use worker::{d1::D1Type, Context, Env, Request, Response};

use crate::auth::{require_database_user, secrets_match, verify_google_id_token, UserRow};
use crate::db::{
    enqueue_audit_log, get_farm_settings, get_latest_telemetry, insert_telemetry_row,
    json_finite_or_zero, json_opt_finite, json_opt_relay, json_relay_or_zero,
    resolve_effective_desired_relays, save_desired_relay, save_farm_settings, save_pump_plan,
};
use crate::error::{json_response, log_error, HttpError};

const MAX_JSON_BYTES: usize = 32 * 1024;
const TELEMETRY_TTL_SECONDS: u64 = 24 * 60 * 60;
const USER_ROLES: &[&str] = &["admin", "temp_admin", "user"];
const USER_STATUSES: &[&str] = &["approved", "pending", "blocked", "deleted"];
// shortcut: สลับสัญญาณ relay1 (0 <-> 1) เฉพาะจุดคุยกับ ESP32 ชั่วคราว (covers both manual buttons & AI/timer/auto/safety/logs)
// เปลี่ยนเป็น false แล้ว redeploy เมื่อต่อสาย NO+COM และ RGND/ขั้วรีเลย์ตรงแล้ว
const INVERT_RELAY1_WIRE: bool = true;

fn map_relay1_wire(bit: i32) -> i32 {
    let on = bit == 1;
    if INVERT_RELAY1_WIRE {
        i32::from(!on)
    } else {
        i32::from(on)
    }
}

pub(crate) async fn read_json_object(req: &mut Request) -> Result<Map<String, Value>, HttpError> {
    if let Ok(Some(len_header)) = req.headers().get("content-length") {
        if let Ok(len) = len_header.parse::<usize>() {
            if len > MAX_JSON_BYTES {
                return Err(HttpError::new(
                    413,
                    "PAYLOAD_TOO_LARGE",
                    "Request body is too large",
                ));
            }
        }
    }

    let bytes = req.bytes().await?;
    if bytes.is_empty() {
        return Err(HttpError::new(
            400,
            "EMPTY_BODY",
            "Request body must not be empty",
        ));
    }
    if bytes.len() > MAX_JSON_BYTES {
        return Err(HttpError::new(
            413,
            "PAYLOAD_TOO_LARGE",
            "Request body is too large",
        ));
    }

    let text = std::str::from_utf8(&bytes).map_err(|_| {
        HttpError::new(400, "INVALID_JSON", "Request body must contain valid JSON")
    })?;
    let value: Value = serde_json::from_str(text)?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(HttpError::new(
            400,
            "INVALID_JSON",
            "Request body must be a JSON object",
        )),
    }
}

fn etag_matches(header: Option<&str>, etag: &str) -> bool {
    let Some(raw) = header else {
        return false;
    };
    raw.split(',')
        .map(|v| v.trim())
        .any(|v| v == "*" || v == etag)
}

fn encode_etag_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*'
            | b'\'' | b'(' | b')' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub async fn handle_config(env: &Env) -> Result<Response, HttpError> {
    let client_id = env
        .var("GOOGLE_CLIENT_ID")
        .map(|v| v.to_string())
        .unwrap_or_default();
    Ok(json_response(
        &json!({ "success": true, "googleClientId": client_id }),
        200,
        &[("Cache-Control", "public, max-age=300")],
    )?)
}

pub async fn handle_google_login(req: &mut Request, env: &Env) -> Result<Response, HttpError> {
    let client_id = env
        .var("GOOGLE_CLIENT_ID")
        .map(|v| v.to_string())
        .unwrap_or_default();
    if client_id.is_empty() {
        return Err(HttpError::new(
            503,
            "AUTH_NOT_CONFIGURED",
            "Google authentication is not configured",
        ));
    }

    let body = read_json_object(req).await?;
    let credential = body
        .get("credential")
        .and_then(|v| v.as_str())
        .filter(|s| s.len() <= 16_384)
        .ok_or_else(|| HttpError::new(400, "INVALID_CREDENTIAL", "A Google credential is required"))?;

    let claims = verify_google_id_token(credential, &client_id).await?;
    let db = env.d1("DB")?;
    let row: Option<UserRow> = db
        .prepare(
            "INSERT INTO users (email, name, picture)
             VALUES (?, ?, ?)
             ON CONFLICT(email COLLATE NOCASE) DO UPDATE SET
               name = excluded.name,
               picture = excluded.picture,
               updated_at = CURRENT_TIMESTAMP
             RETURNING id, email, name, picture, role, status, created_at",
        )
        .bind(&[
            (&D1Type::Text(&claims.email)).into(),
            (&D1Type::Text(&claims.name)).into(),
            (&D1Type::Text(&claims.picture)).into(),
        ])?
        .first(None)
        .await?;

    let user = row
        .ok_or_else(|| HttpError::new(500, "PROFILE_SAVE_FAILED", "Could not save the user profile"))?
        .into_public();
    Ok(json_response(&json!({ "success": true, "user": user }), 200, &[])?)
}

pub async fn handle_me(req: &Request, env: &Env) -> Result<Response, HttpError> {
    let user = require_database_user(req, env).await?;
    Ok(json_response(&json!({ "success": true, "user": user }), 200, &[])?)
}

pub async fn handle_get_settings(env: &Env) -> Result<Response, HttpError> {
    let settings = get_farm_settings(env).await?;
    Ok(json_response(&json!({ "success": true, "settings": settings }), 200, &[])?)
}

pub async fn handle_patch_settings(
    req: &mut Request,
    actor: &PublicUser,
    env: &Env,
    ctx: &Context,
) -> Result<Response, HttpError> {
    let body = read_json_object(req).await?;
    let raw_targets = body.get("targets").ok_or_else(|| {
        HttpError::new(400, "INVALID_SETTINGS", "At least one target setting is required")
    })?;
    if !raw_targets.is_object() {
        return Err(HttpError::new(
            400,
            "INVALID_SETTINGS",
            "At least one target setting is required",
        ));
    }
    let patch: PartialFarmTargets = serde_json::from_value(raw_targets.clone()).map_err(|_| {
        HttpError::new(400, "INVALID_SETTINGS", "Target settings contain invalid values")
    })?;
    if patch.is_empty() {
        return Err(HttpError::new(
            400,
            "INVALID_SETTINGS",
            "At least one target setting is required",
        ));
    }

    let current = get_farm_settings(env).await?;
    let settings = merge_and_validate_settings(current, &patch)
        .map_err(|msg| HttpError::new(400, "INVALID_SETTINGS", msg))?;
    save_farm_settings(env, &settings).await?;

    enqueue_audit_log(
        ctx,
        env.clone(),
        "Settings",
        format!("{} updated farm target ranges", actor.email),
    );
    Ok(json_response(&json!({ "success": true, "settings": settings }), 200, &[])?)
}

pub async fn handle_telemetry_ingest(
    req: &mut Request,
    url: &Url,
    env: &Env,
    ctx: &Context,
) -> Result<Response, HttpError> {
    let expected_token = env
        .secret("DEVICE_TOKEN")
        .or_else(|_| env.var("DEVICE_TOKEN"))
        .map(|v| v.to_string())
        .unwrap_or_default();
    if expected_token.is_empty() {
        return Err(HttpError::new(
            503,
            "DEVICE_INGEST_NOT_CONFIGURED",
            "Device ingestion is not configured",
        ));
    }

    let provided_token = req.headers().get("X-Device-Token")?.unwrap_or_default();
    if provided_token.is_empty() || !secrets_match(&provided_token, &expected_token) {
        return Err(HttpError::new(
            401,
            "INVALID_DEVICE_TOKEN",
            "A valid device token is required",
        ));
    }

    let body = read_json_object(req).await?;
    let payload = body
        .get("data")
        .and_then(|v| v.as_object())
        .unwrap_or(&body);

    let query_pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();

    let pick = |aliases: &[&str]| -> Option<Value> {
        for source in [payload, &body] {
            for alias in aliases {
                if let Some(val) = source.get(*alias) {
                    if !val.is_null() {
                        return Some(val.clone());
                    }
                }
            }
        }
        for alias in aliases {
            if let Some((_, val)) = query_pairs.iter().find(|(k, _)| k == alias) {
                return Some(Value::String(val.clone()));
            }
        }
        None
    };

    let now_ms = Date::now();
    let timestamp = format_utc_iso_from_ms(now_ms);
    let light_val = json_opt_finite(pick(&["light_adc", "ldr", "light"]).as_ref());

    let telemetry = Telemetry {
        temp: json_finite_or_zero(pick(&["temp", "temperature", "air_temp", "airTemp"]).as_ref()),
        humidity: json_finite_or_zero(pick(&["hum", "humidity"]).as_ref()),
        water_temp: json_finite_or_zero(
            pick(&["water_temp", "waterTemp", "watertemp", "wtemp"]).as_ref(),
        ),
        light: light_val,
        light_adc: light_val,
        light_lux: json_opt_finite(pick(&["light_lux"]).as_ref()),
        ph: json_finite_or_zero(pick(&["ph"]).as_ref()),
        tds: json_finite_or_zero(pick(&["tds"]).as_ref()),
        relay1_actual: map_relay1_wire(json_relay_or_zero(
            pick(&["relay1_actual", "relay1Actual", "relay_actual", "relay1"]).as_ref(),
        )),
        relay2_actual: json_opt_relay(pick(&["relay2_actual", "relay2Actual", "relay2"]).as_ref()),
        water_flow_lpm: json_opt_finite(pick(&["water_flow_lpm", "water_flow", "flow_lpm"]).as_ref()),
        water_level_pct: json_opt_finite(pick(&["water_level_pct", "water_level"]).as_ref()),
        timestamp: Some(timestamp.clone()),
    };

    let ((desired_res, _), _) = join(
        join(
            resolve_effective_desired_relays(env, Some(&telemetry), None, now_ms),
            insert_telemetry_row(env, &telemetry, &timestamp),
        ),
        async {},
    )
    .await;
    let (desired, _) = desired_res?;

    let env_kv = env.clone();
    let telemetry_json = serde_json::to_string(&telemetry).unwrap_or_default();
    ctx.wait_until(async move {
        if telemetry_json.is_empty() {
            return;
        }
        let Ok(kv) = env_kv.kv("FARM_KV") else {
            return;
        };
        let Ok(put) = kv.put("telemetry:latest", telemetry_json) else {
            return;
        };
        if let Err(err) = put.expiration_ttl(TELEMETRY_TTL_SECONDS).execute().await {
            log_error(
                "telemetry_kv_cache_failed",
                &err.to_string(),
                "POST",
                "/api/telemetry",
            );
        }
    });

    Ok(json_response(
        &json!({
            "s": 1,
            "r": map_relay1_wire(desired.relay1),
            "r2": if desired.relay2 == 1 { 1 } else { 0 },
            "t": Date::now() as i64
        }),
        200,
        &[],
    )?)
}

pub async fn handle_get_telemetry(req: &Request, env: &Env) -> Result<Response, HttpError> {
    let now_ms = Date::now();
    let (telemetry, settings_res) = join(get_latest_telemetry(env), get_farm_settings(env)).await;
    let settings = settings_res.ok();
    let (desired, pump_plan) =
        resolve_effective_desired_relays(env, telemetry.as_ref(), settings.as_ref(), now_ms).await?;
    let ts_opt = telemetry.as_ref().and_then(|t| t.timestamp.as_deref());
    let is_online = is_timestamp_online_server(ts_opt, now_ms);
    let etag_ver = encode_etag_component(ts_opt.unwrap_or("empty"));
    let plan_ver = pump_plan
        .as_ref()
        .map(|p| p.updated_at_ms as i64)
        .unwrap_or(0);
    let etag = format!(
        "W/\"{etag_ver}-{}-{}-{}-{plan_ver}\"",
        desired.relay1,
        desired.relay2,
        if is_online { 1 } else { 0 }
    );

    let if_none_match = req.headers().get("If-None-Match")?;
    if etag_matches(if_none_match.as_deref(), &etag) {
        let headers = worker::Headers::new();
        headers.set("ETag", &etag)?;
        headers.set("Cache-Control", "private, no-store")?;
        return Ok(Response::empty()?.with_status(304).with_headers(headers));
    }

    let payload = TelemetryApiResponse {
        success: true,
        actual: psc_farm_shared::models::ActualRelays {
            relay1: telemetry.as_ref().map(|t| t.relay1_actual),
            relay2: telemetry.as_ref().and_then(|t| t.relay2_actual),
        },
        timestamp: telemetry.as_ref().and_then(|t| t.timestamp.clone()),
        telemetry,
        desired,
        is_online,
        server_time: Some(format_utc_iso_from_ms(now_ms)),
        pump_plan,
    };

    Ok(json_response(
        &payload,
        200,
        &[("ETag", &etag), ("Cache-Control", "private, no-store")],
    )?)
}

pub async fn handle_sensor_history(url: &Url, env: &Env) -> Result<Response, HttpError> {
    let raw_hours = url
        .query_pairs()
        .find(|(k, _)| k == "hours")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| "24".to_string());
    let hours: i64 = raw_hours.parse().map_err(|_| {
        HttpError::new(400, "INVALID_HOURS", "hours must be an integer from 1 to 720")
    })?;
    if !(1..=720).contains(&hours) {
        return Err(HttpError::new(
            400,
            "INVALID_HOURS",
            "hours must be an integer from 1 to 720",
        ));
    }

    let cutoff = format_utc_iso_from_ms(Date::now() - (hours as f64) * 3_600_000.0);
    let db = env.d1("DB")?;
    let rows: Vec<SensorHistoryRow> = db
        .prepare(
            "SELECT
               strftime('%Y-%m-%d %H:00', created_at) AS hour_bucket,
               ROUND(AVG(temp), 1) AS avg_temp,
               ROUND(AVG(humidity), 1) AS avg_humidity,
               ROUND(AVG(water_temp), 1) AS avg_water_temp,
               ROUND(AVG(ph), 2) AS avg_ph,
               ROUND(AVG(tds), 0) AS avg_tds,
               ROUND(AVG(light_adc), 0) AS avg_light_adc,
               ROUND(AVG(light_lux), 0) AS avg_light_lux,
               ROUND(AVG(water_flow_lpm), 2) AS avg_water_flow_lpm,
               ROUND(AVG(water_level_pct), 1) AS avg_water_level_pct
             FROM sensors
             WHERE created_at >= ?
             GROUP BY hour_bucket
             ORDER BY hour_bucket ASC",
        )
        .bind(&[(&D1Type::Text(&cutoff)).into()])?
        .all()
        .await?
        .results()?;

    Ok(json_response(&json!({ "success": true, "rows": rows }), 200, &[])?)
}

pub async fn handle_get_logs(env: &Env) -> Result<Response, HttpError> {
    let db = env.d1("DB")?;
    let logs: Vec<LogEntry> = db
        .prepare(
            "SELECT id, category, action, time, timestamp
             FROM logs
             ORDER BY timestamp DESC, id DESC
             LIMIT 200",
        )
        .all()
        .await?
        .results()?;

    Ok(json_response(&json!({ "success": true, "logs": logs }), 200, &[])?)
}

pub async fn handle_get_users(env: &Env) -> Result<Response, HttpError> {
    let db = env.d1("DB")?;
    let rows: Vec<UserRow> = db
        .prepare(
            "SELECT id, email, name, picture, role, status, created_at
             FROM users
             ORDER BY created_at DESC, id DESC
             LIMIT 500",
        )
        .all()
        .await?
        .results()?;

    let users: Vec<PublicUser> = rows.into_iter().map(UserRow::into_public).collect();
    Ok(json_response(&json!({ "success": true, "users": users }), 200, &[])?)
}

pub async fn handle_patch_user(
    req: &mut Request,
    user_id: i32,
    actor: &PublicUser,
    env: &Env,
    ctx: &Context,
) -> Result<Response, HttpError> {
    if user_id < 1 {
        return Err(HttpError::new(
            400,
            "INVALID_USER_ID",
            "User id must be a positive integer",
        ));
    }

    let body = read_json_object(req).await?;
    let mut updates: Vec<&str> = Vec::new();
    let mut field_names: Vec<&str> = Vec::new();
    let mut role_val: Option<String> = None;
    let mut status_val: Option<String> = None;

    if let Some(val) = body.get("role") {
        let role = val
            .as_str()
            .filter(|s| USER_ROLES.contains(s))
            .ok_or_else(|| HttpError::new(400, "INVALID_ROLE", "role is not supported"))?;
        updates.push("role = ?");
        field_names.push("role");
        role_val = Some(role.to_string());
    }

    if let Some(val) = body.get("status") {
        let status = val
            .as_str()
            .filter(|s| USER_STATUSES.contains(s))
            .ok_or_else(|| HttpError::new(400, "INVALID_STATUS", "status is not supported"))?;
        updates.push("status = ?");
        field_names.push("status");
        status_val = Some(status.to_string());
    }

    if updates.is_empty() {
        return Err(HttpError::new(
            400,
            "NO_USER_FIELDS",
            "Provide role or status to update",
        ));
    }

    let mut params: Vec<wasm_bindgen::JsValue> = Vec::new();
    if let Some(ref r) = role_val {
        params.push((&D1Type::Text(r)).into());
    }
    if let Some(ref s) = status_val {
        params.push((&D1Type::Text(s)).into());
    }
    params.push((&D1Type::Integer(user_id)).into());

    let sql = format!(
        "UPDATE users
         SET {}, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?
         RETURNING id, email, name, picture, role, status, created_at",
        updates.join(", ")
    );

    let db = env.d1("DB")?;
    let row: Option<UserRow> = db.prepare(&sql).bind(&params)?.first(None).await?;
    let updated_user = row
        .ok_or_else(|| HttpError::new(404, "USER_NOT_FOUND", "User not found"))?
        .into_public();

    enqueue_audit_log(
        ctx,
        env.clone(),
        "Users",
        format!(
            "{} updated account {}: {}",
            actor.email,
            updated_user.email,
            field_names.join(", ")
        ),
    );

    Ok(json_response(
        &json!({ "success": true, "user": updated_user }),
        200,
        &[],
    )?)
}

pub async fn handle_relay_control(
    req: &mut Request,
    actor: &PublicUser,
    env: &Env,
    ctx: &Context,
) -> Result<Response, HttpError> {
    let body = read_json_object(req).await?;
    let relay = body
        .get("relay")
        .and_then(|v| v.as_str())
        .unwrap_or("relay1")
        .to_string();
    if relay != "relay1" && relay != "relay2" {
        return Err(HttpError::new(
            400,
            "INVALID_RELAY",
            "relay must be relay1 or relay2",
        ));
    }

    let raw_state = body
        .get("state")
        .or_else(|| body.get(&relay))
        .ok_or_else(|| {
            HttpError::new(400, "INVALID_RELAY_STATE", "state must be ON/OFF or 1/0")
        })?;
    let target = parse_requested_relay(raw_state).ok_or_else(|| {
        HttpError::new(400, "INVALID_RELAY_STATE", "state must be ON/OFF or 1/0")
    })?;

    if target == 1 {
        let now_ms = Date::now();
        if relay == "relay1" {
            let (telemetry, settings_res) =
                join(get_latest_telemetry(env), get_farm_settings(env)).await;
            let settings = settings_res?;
            let reason = pump_enable_block_reason(
                telemetry.as_ref().and_then(|t| t.timestamp.as_deref()),
                telemetry.as_ref().and_then(|t| t.water_level_pct),
                settings.targets.water_level_min_pct,
                now_ms,
                ONLINE_WINDOW_MS,
            );
            match reason {
                Some("DEVICE_OFFLINE") => {
                    return Err(HttpError::new(
                        409,
                        "DEVICE_OFFLINE",
                        "เปิดปั๊มไม่ได้ เพราะอุปกรณ์ออฟไลน์",
                    ))
                }
                Some("WATER_LEVEL_UNAVAILABLE") => {
                    return Err(HttpError::new(
                        409,
                        "WATER_LEVEL_UNAVAILABLE",
                        "เปิดปั๊มไม่ได้ เพราะยังไม่มีข้อมูลระดับน้ำ",
                    ))
                }
                Some("WATER_LEVEL_LOW") => {
                    return Err(HttpError::new(
                        409,
                        "WATER_LEVEL_LOW",
                        "ระดับน้ำต่ำกว่าค่าขั้นต่ำ จึงเปิดปั๊มไม่ได้",
                    ))
                }
                _ => {}
            }
        } else {
            let telemetry = get_latest_telemetry(env).await;
            if !is_timestamp_online_server(
                telemetry.as_ref().and_then(|t| t.timestamp.as_deref()),
                now_ms,
            ) {
                return Err(HttpError::new(
                    409,
                    "DEVICE_OFFLINE",
                    "เปิดอุปกรณ์ไม่ได้ เพราะอุปกรณ์ออฟไลน์",
                ));
            }
            if telemetry.as_ref().and_then(|t| t.relay2_actual).is_none() {
                return Err(HttpError::new(
                    409,
                    "RELAY_UNAVAILABLE",
                    "เปิดไฟไม่ได้ เพราะ ESP32 ยังไม่รายงานสถานะ Relay 2",
                ));
            }
        }
    }

    save_desired_relay(env, &relay, target).await?;
    if relay == "relay1" {
        let manual_plan = build_stored_plan(
            PumpCommand::manual(target == 1, 0),
            if target == 1 {
                "เปิดปั๊ม (สั่งเอง)".to_string()
            } else {
                "ปิดปั๊ม (สั่งเอง)".to_string()
            },
            Date::now(),
        );
        let _ = save_pump_plan(env, &manual_plan).await;
    }
    let label = if relay == "relay1" {
        "Pump (Relay 1)"
    } else {
        "Grow light (Relay 2)"
    };
    enqueue_audit_log(
        ctx,
        env.clone(),
        "Relay Control",
        format!(
            "{} set {} to {}",
            actor.email,
            label,
            if target == 1 { "ON" } else { "OFF" }
        ),
    );

    let mut payload = serde_json::Map::new();
    payload.insert("success".to_string(), json!(true));
    payload.insert("relay".to_string(), json!(relay));
    payload.insert("state".to_string(), json!(target));
    if relay == "relay1" {
        payload.insert("relay1".to_string(), json!(target));
        payload.insert(
            "relay1_state".to_string(),
            json!(if target == 1 { "ON" } else { "OFF" }),
        );
    } else {
        payload.insert("relay2".to_string(), json!(target));
    }
    payload.insert(
        "message".to_string(),
        json!("บันทึกคำสั่งรีเลย์เรียบร้อยแล้ว"),
    );

    Ok(json_response(&Value::Object(payload), 200, &[])?)
}
