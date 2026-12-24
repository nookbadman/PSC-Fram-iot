use futures_util::future::join;
use js_sys::Date;
use psc_farm_shared::ai_command::{
    build_stored_plan, describe_pump_plan_th, evaluate_pump_plan, parse_pump_command_json,
    PumpCommand,
};
use psc_farm_shared::insight::{build_state_signature, fallback_insight, sanitize_ai_text};
use psc_farm_shared::models::{FarmSettings, PublicUser, Telemetry};
use psc_farm_shared::pump_safety::{pump_enable_block_reason, ONLINE_WINDOW_MS};
use psc_farm_shared::telemetry::is_timestamp_online_server;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use worker::{Context, Env, Request, Response};

use crate::db::{
    enqueue_audit_log, get_farm_settings, get_latest_telemetry, save_desired_relay, save_pump_plan,
};
use crate::error::{json_response, log_error, HttpError};
use crate::handlers::read_json_object;

const PRIMARY_MODEL: &str = "@cf/google/gemma-3-12b-it";
const FALLBACK_MODEL: &str = "@cf/meta/llama-3.1-8b-instruct-fp8";
const INSIGHT_CACHE_TTL_SECONDS: u64 = 1800;

#[derive(Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Serialize)]
struct WorkersAiInput {
    messages: Vec<ChatMessage>,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Serialize, Deserialize)]
struct CachedInsight {
    summary: String,
    model: String,
}

fn extract_ai_text(val: &Value) -> Option<String> {
    if let Some(s) = val.get("response").and_then(|v| v.as_str()) {
        return sanitize_ai_text(s);
    }
    if let Some(s) = val
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
    {
        return sanitize_ai_text(s);
    }
    if let Some(s) = val.as_str() {
        return sanitize_ai_text(s);
    }
    None
}

const SYSTEM_PROMPT: &str = r#"คุณคือผู้ช่วยแปลสถานะระบบฟาร์มอัจฉริยะ (PSC Farm) และข้อผิดพลาดทางเทคนิค (Error/Log) ทั้งจากหน้าเว็บ เซิร์ฟเวอร์ และบอร์ดควบคุม ให้เกษตรกรหรือผู้ดูแลฟาร์มที่ไม่มีความรู้เรื่องโค้ดเข้าใจได้ทันที

กฎเหล็ก:
1. ตอบเป็น "ประโยคเดียวยาวๆ อันเดียว" เท่านั้น ห้ามแยกหัวข้อ ห้ามขึ้นบรรทัดใหม่ ห้ามใส่ Bullet
2. ความยาวโดยรวมต้อง "ไม่เกิน 38 คำ" เน้นสั้น กระชับ และได้ใจความครบถ้วน
3. ห้ามใช้ศัพท์เทคนิคเด็ดขาด (เช่น ห้ามพูดว่า null, undefined, API, KV, UART, HTTP, Timeout, GPIO, Active-Low, ESP32) ให้แปลเป็นอาการของอุปกรณ์ในฟาร์มและผลกระทบจริง
4. ใน 1 ประโยคนั้นต้องครอบคลุม 3 อย่างให้จบในตัว: [เกิดอะไรขึ้นกับฟาร์ม] + [เพราะสาเหตุอะไร] + [คนดูแลต้องทำยังไงต่อ]

ตัวอย่างการแปล (Few-shot Examples):
- Input: "Error: Failed to fetch LIVE_TELEMETRY from Cloudflare Worker (500)"
- Output: หน้าจอไม่สามารถดึงค่าเซนเซอร์ล่าสุดมาโชว์ได้เพราะระบบคลาวด์ขัดข้องชั่วคราว แนะนำให้รอสักครู่แล้วกดรีเฟรชหน้าเว็บใหม่อีกครั้ง
- Input: "Serial1 timeout: No UART data received from ESP32-S3"
- Output: ตัวส่งสัญญาณหลักไม่ได้รับค่าความชื้นและค่าน้ำจากชุดเซนเซอร์เนื่องจากสายสื่อสารอาจหลวมหรือไฟเลี้ยงหลุด กรุณาเช็กปลั๊กไฟและสายไฟที่กล่องควบคุม
- Input: "Pump control ignored: Relay 1 already in requested state (OFF)"
- Output: ระบบไม่สั่งงานซ้ำเพราะปั๊มน้ำถูกปิดสนิทอยู่แล้วตามคำสั่งเดิม จึงไม่จำเป็นต้องกดซ้ำและสามารถใช้งานหน้าเว็บได้ตามปกติ
- Input: "WiFiManager: Timeout! Restarting ESP32-C6..."
- Output: กล่องควบคุมเชื่อมต่ออินเทอร์เน็ตฟาร์มไม่ได้จึงกำลังเปิดเครื่องใหม่เอง กรุณาเช็กเร้าเตอร์ WiFi ในฟาร์มว่าเปิดอยู่และมีสัญญาณปกติหรือไม่
- Input: "Auth error: User status is pending approval in D1"
- Output: คุณยังไม่สามารถเข้าดูแดชบอร์ดได้เพราะบัญชีเพิ่งลงทะเบียนใหม่และยังรอแอดมินกดอนุมัติสิทธิ์ กรุณาติดต่อผู้ดูแลระบบเพื่อเปิดใช้งานบัญชี
- Input: "Warning: Float switch = 0, water_level critical -> Force relay OFF"
- Output: ระบบสั่งตัดไฟปิดปั๊มน้ำฉุกเฉินทันทีเนื่องจากลูกลอยตรวจพบว่าระดับน้ำในถังแห้งเกินไป กรุณาเติมน้ำเข้าถังให้เต็มก่อนสั่งเปิดปั๊มใหม่อีกครั้ง"#;

fn build_prompt(telemetry: Option<&Telemetry>, settings: &FarmSettings, online: bool) -> String {
    let t = &settings.targets;
    let status_text = if online {
        "ONLINE (receiving telemetry)"
    } else {
        "OFFLINE (no telemetry received for >20s)"
    };
    let tel_desc = match telemetry {
        Some(tel) => format!(
            "ph={:.2} (target {:.1}-{:.1}), tds={:.0} ppm (target {:.0}-{:.0}), air_temp={:.1}C, humidity={:.1}%, water_temp={:.1}C, water_level={}, pump_relay={}",
            tel.ph,
            t.ph.min,
            t.ph.max,
            tel.tds,
            t.tds.min,
            t.tds.max,
            tel.temp,
            tel.humidity,
            tel.water_temp,
            tel.water_level_pct
                .filter(|v| v.is_finite())
                .map(|v| format!("{v:.0}% (min {:.0}%)", t.water_level_min_pct))
                .unwrap_or_else(|| "missing".to_string()),
            if tel.relay1_actual == 1 { "ON" } else { "OFF" },
        ),
        None => "no sensor telemetry stored yet".to_string(),
    };

    format!("Input: \"Status: {status_text} | {tel_desc}\"\nOutput:")
}

async fn run_model(env: &Env, model: &str, prompt: &str) -> Result<Option<String>, String> {
    let ai = env.ai("AI").map_err(|e| e.to_string())?;
    let input = WorkersAiInput {
        messages: vec![
            ChatMessage {
                role: "system",
                content: SYSTEM_PROMPT.to_string(),
            },
            ChatMessage {
                role: "user",
                content: prompt.to_string(),
            },
        ],
        max_tokens: 160,
        temperature: 0.2,
    };

    let output: Value = ai
        .run(model, &input)
        .await
        .map_err(|e| e.to_string())?;
    Ok(extract_ai_text(&output))
}

pub async fn handle_ai_insight(env: &Env, ctx: &Context) -> Result<Response, HttpError> {
    let (telemetry, settings_res) = join(get_latest_telemetry(env), get_farm_settings(env)).await;
    let settings = settings_res?;
    let now_ms = Date::now();
    let is_online = is_timestamp_online_server(
        telemetry.as_ref().and_then(|t| t.timestamp.as_deref()),
        now_ms,
    );
    let signature = build_state_signature(telemetry.as_ref(), &settings, is_online);
    let cache_key = format!("ai:insight:v2:{signature}");

    if let Ok(kv) = env.kv("FARM_KV") {
        if let Ok(Some(raw)) = kv.get(&cache_key).text().await {
            if let Ok(cached) = serde_json::from_str::<CachedInsight>(&raw) {
                return Ok(json_response(
                    &json!({
                        "success": true,
                        "summary": cached.summary,
                        "signature": signature,
                        "source": "ai-cache",
                        "model": cached.model,
                    }),
                    200,
                    &[],
                )?);
            }
        }
    }

    let prompt = build_prompt(telemetry.as_ref(), &settings, is_online);

    let mut chosen_model: Option<&'static str> = None;
    let mut ai_summary: Option<String> = None;

    for model in [PRIMARY_MODEL, FALLBACK_MODEL] {
        match run_model(env, model, &prompt).await {
            Ok(Some(text)) => {
                chosen_model = Some(model);
                ai_summary = Some(text);
                break;
            }
            Ok(None) => {
                log_error(
                    "ai_insight_empty",
                    model,
                    "GET",
                    "/api/ai/insight",
                );
            }
            Err(err) => {
                log_error(
                    "ai_insight_failed",
                    &format!("{model}: {err}"),
                    "GET",
                    "/api/ai/insight",
                );
            }
        }
    }

    if let (Some(summary), Some(model)) = (ai_summary, chosen_model) {
        let env_kv = env.clone();
        let cache_payload = serde_json::to_string(&CachedInsight {
            summary: summary.clone(),
            model: model.to_string(),
        })
        .unwrap_or_default();
        let key_clone = cache_key.clone();
        ctx.wait_until(async move {
            if cache_payload.is_empty() {
                return;
            }
            let Ok(kv) = env_kv.kv("FARM_KV") else {
                return;
            };
            let Ok(put) = kv.put(&key_clone, cache_payload) else {
                return;
            };
            if let Err(err) = put
                .expiration_ttl(INSIGHT_CACHE_TTL_SECONDS)
                .execute()
                .await
            {
                log_error(
                    "ai_insight_kv_cache_failed",
                    &err.to_string(),
                    "GET",
                    "/api/ai/insight",
                );
            }
        });

        return Ok(json_response(
            &json!({
                "success": true,
                "summary": summary,
                "signature": signature,
                "source": "ai",
                "model": model,
            }),
            200,
            &[],
        )?);
    }

    let fallback = fallback_insight(telemetry.as_ref(), &settings, is_online);
    Ok(json_response(
        &json!({
            "success": true,
            "summary": fallback,
            "signature": signature,
            "source": "fallback",
            "model": null,
        }),
        200,
        &[],
    )?)
}

const COMMAND_SYSTEM_PROMPT: &str = r#"คุณคือตัวแปลงคำสั่งภาษาไทยสำหรับระบบฟาร์มไฮโดรโปนิกส์ (PSC Farm)
หน้าที่ของคุณคือแปลงประโยคของผู้ใช้ให้เป็น JSON เท่านั้น ห้ามใส่ข้อความอื่น ห้ามใส่ markdown

โครงสร้าง JSON ที่อนุญาต:
{
  "mode": "manual" | "auto",
  "pump": "ON" | "OFF",
  "duration_min": ตัวเลขนาที (0 ถ้าไม่ระบุ),
  "schedule_on_min": ตัวเลขนาทีที่เปิดในรอบออโต้ (ค่าเริ่มต้น 15),
  "schedule_off_min": ตัวเลขนาทีที่พักในรอบออโต้ (ค่าเริ่มต้น 15)
}

ตัวอย่าง:
- Input: "เปิดปั๊มเลย" -> {"mode":"manual","pump":"ON","duration_min":0,"schedule_on_min":15,"schedule_off_min":15}
- Input: "เปิดน้ำ 10 นาทีแล้วปิด" -> {"mode":"manual","pump":"ON","duration_min":10,"schedule_on_min":15,"schedule_off_min":15}
- Input: "ตั้งออโต้ เปิด 20 พัก 10" -> {"mode":"auto","pump":"OFF","duration_min":0,"schedule_on_min":20,"schedule_off_min":10}
- Input: "ปิดปั๊มด่วน" -> {"mode":"manual","pump":"OFF","duration_min":0,"schedule_on_min":15,"schedule_off_min":15}
- Input: "ปิดระบบออโต้" -> {"mode":"manual","pump":"OFF","duration_min":0,"schedule_on_min":15,"schedule_off_min":15}"#;

async fn run_command_model(env: &Env, model: &str, text: &str) -> Result<PumpCommand, String> {
    let ai = env.ai("AI").map_err(|e| e.to_string())?;
    let input = json!({
        "messages": [
            { "role": "system", "content": COMMAND_SYSTEM_PROMPT },
            { "role": "user", "content": format!("Input: \"{text}\"") }
        ],
        "max_tokens": 128,
        "temperature": 0.0,
        "response_format": {
            "type": "json_schema",
            "json_schema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["manual", "auto"] },
                    "pump": { "type": "string", "enum": ["ON", "OFF"] },
                    "duration_min": { "type": "integer", "minimum": 0, "maximum": 1440 },
                    "schedule_on_min": { "type": "integer", "minimum": 1, "maximum": 1440 },
                    "schedule_off_min": { "type": "integer", "minimum": 1, "maximum": 1440 }
                },
                "required": ["mode", "pump", "duration_min", "schedule_on_min", "schedule_off_min"],
                "additionalProperties": false
            }
        }
    });

    let output: Value = ai.run(model, &input).await.map_err(|e| e.to_string())?;
    let raw_str = if let Some(resp) = output.get("response") {
        if let Some(s) = resp.as_str() {
            s.to_string()
        } else if resp.is_object() {
            resp.to_string()
        } else {
            return Err("Workers AI response format unexpected".to_string());
        }
    } else if let Some(content) = output
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
    {
        content.to_string()
    } else if output.is_object() && output.get("mode").is_some() {
        output.to_string()
    } else {
        return Err("Workers AI returned empty command".to_string());
    };

    parse_pump_command_json(&raw_str)
}

pub async fn handle_ai_command(
    req: &mut Request,
    actor: &PublicUser,
    env: &Env,
    ctx: &Context,
) -> Result<Response, HttpError> {
    let body = read_json_object(req).await?;
    let raw_text = body
        .get("text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if raw_text.is_empty() || raw_text.chars().count() > 300 {
        return Err(HttpError::new(
            400,
            "INVALID_COMMAND_TEXT",
            "กรุณาพิมพ์คำสั่งภาษาไทยหรืออังกฤษ (ไม่เกิน 300 ตัวอักษร)",
        ));
    }

    let mut parsed_cmd: Option<PumpCommand> = None;
    let mut used_model: &'static str = FALLBACK_MODEL;
    for model in [FALLBACK_MODEL, PRIMARY_MODEL] {
        match run_command_model(env, model, raw_text).await {
            Ok(cmd) => {
                parsed_cmd = Some(cmd);
                used_model = model;
                break;
            }
            Err(err) => {
                log_error(
                    "ai_command_parse_failed",
                    &format!("{model}: {err}"),
                    "POST",
                    "/api/ai/command",
                );
            }
        }
    }

    let command = parsed_cmd.ok_or_else(|| {
        HttpError::new(
            502,
            "AI_COMMAND_UNAVAILABLE",
            "AI ไม่สามารถแปลงคำสั่งนี้ได้ กรุณาลองพิมพ์คำสั่งให้ชัดเจนขึ้น",
        )
    })?;

    let now_ms = Date::now();
    let plan = build_stored_plan(command.clone(), raw_text.to_string(), now_ms);
    let effective_relay1 = evaluate_pump_plan(&plan, now_ms);

    if effective_relay1 == 1 {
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
                    "สั่งเปิดปั๊มไม่ได้ เพราะอุปกรณ์ออฟไลน์",
                ))
            }
            Some("WATER_LEVEL_UNAVAILABLE") => {
                return Err(HttpError::new(
                    409,
                    "WATER_LEVEL_UNAVAILABLE",
                    "สั่งเปิดปั๊มไม่ได้ เพราะยังไม่มีข้อมูลระดับน้ำ",
                ))
            }
            Some("WATER_LEVEL_LOW") => {
                return Err(HttpError::new(
                    409,
                    "WATER_LEVEL_LOW",
                    "ระดับน้ำต่ำกว่าค่าขั้นต่ำ จึงสั่งเปิดปั๊มไม่ได้",
                ))
            }
            _ => {}
        }
    }

    let (plan_res, relay_res) = join(
        save_pump_plan(env, &plan),
        save_desired_relay(env, "relay1", effective_relay1),
    )
    .await;
    plan_res?;
    relay_res?;

    let summary_th = describe_pump_plan_th(&plan, now_ms);
    enqueue_audit_log(
        ctx,
        env.clone(),
        "AI Command",
        format!(
            "{} -> \"{}\" => mode={} pump={} dur={}m on={}m off={}m",
            actor.email,
            raw_text,
            command.mode,
            command.pump,
            command.duration_min,
            command.schedule_on_min,
            command.schedule_off_min
        ),
    );

    Ok(json_response(
        &json!({
            "success": true,
            "command": command,
            "plan": plan,
            "effective_relay1": effective_relay1,
            "summary_th": summary_th,
            "model": used_model,
            "message": "แปลงคำสั่งด้วย AI และบันทึกลงระบบเรียบร้อยแล้ว"
        }),
        200,
        &[],
    )?)
}
