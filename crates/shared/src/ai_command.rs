use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PumpCommand {
    pub mode: String,
    pub pump: String,
    pub duration_min: u32,
    pub schedule_on_min: u32,
    pub schedule_off_min: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredPumpPlan {
    pub command: PumpCommand,
    pub raw_text: String,
    pub updated_at_ms: f64,
    pub expires_at_ms: Option<f64>,
}

impl PumpCommand {
    pub fn manual(on: bool, duration_min: u32) -> Self {
        Self {
            mode: "manual".to_string(),
            pump: if on { "ON" } else { "OFF" }.to_string(),
            duration_min: duration_min.min(1440),
            schedule_on_min: 15,
            schedule_off_min: 15,
        }
    }
}

fn extract_json_slice(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(&raw[start..=end])
}

fn parse_u32_field(obj: &serde_json::Map<String, Value>, key: &str, default: u32) -> u32 {
    let Some(val) = obj.get(key) else {
        return default;
    };
    if let Some(u) = val.as_u64() {
        return u.min(1440) as u32;
    }
    if let Some(i) = val.as_i64() {
        return i.clamp(0, 1440) as u32;
    }
    if let Some(f) = val.as_f64().filter(|n| n.is_finite()) {
        return f.round().clamp(0.0, 1440.0) as u32;
    }
    if let Some(s) = val.as_str() {
        if let Ok(f) = s.trim().parse::<f64>() {
            if f.is_finite() {
                return f.round().clamp(0.0, 1440.0) as u32;
            }
        }
    }
    default
}

/// Parses and strictly validates the structured JSON emitted by AI inference.
pub fn parse_pump_command_json(raw: &str) -> Result<PumpCommand, String> {
    let json_str = extract_json_slice(raw)
        .ok_or_else(|| "ไม่พบโครงสร้างคำสั่ง JSON จาก AI".to_string())?;
    let value: Value =
        serde_json::from_str(json_str).map_err(|_| "รูปแบบคำสั่ง JSON จาก AI ไม่ถูกต้อง".to_string())?;
    let obj = value
        .as_object()
        .ok_or_else(|| "คำสั่ง JSON ต้องเป็นอ็อบเจกต์".to_string())?;

    let mode = obj
        .get("mode")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s == "manual" || s == "auto")
        .ok_or_else(|| "ค่า mode ต้องเป็น manual หรือ auto เท่านั้น".to_string())?;

    let pump = obj
        .get("pump")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s == "ON" || s == "OFF")
        .ok_or_else(|| "ค่า pump ต้องเป็น ON หรือ OFF เท่านั้น".to_string())?;

    let duration_min = parse_u32_field(obj, "duration_min", 0).min(1440);
    let schedule_on_min = parse_u32_field(obj, "schedule_on_min", 15).clamp(1, 1440);
    let schedule_off_min = parse_u32_field(obj, "schedule_off_min", 15).clamp(1, 1440);

    Ok(PumpCommand {
        mode,
        pump,
        duration_min,
        schedule_on_min,
        schedule_off_min,
    })
}

pub fn build_stored_plan(command: PumpCommand, raw_text: String, now_ms: f64) -> StoredPumpPlan {
    let expires_at_ms =
        if command.mode == "manual" && command.pump == "ON" && command.duration_min > 0 {
            Some(now_ms + (command.duration_min as f64) * 60_000.0)
        } else {
            None
        };
    StoredPumpPlan {
        command,
        raw_text,
        updated_at_ms: now_ms,
        expires_at_ms,
    }
}

/// Evaluates what relay1 state (0 or 1) should be active right now according to the stored plan.
pub fn evaluate_pump_plan(plan: &StoredPumpPlan, now_ms: f64) -> i32 {
    let cmd = &plan.command;
    if cmd.mode == "auto" {
        let on_ms = (cmd.schedule_on_min.max(1) as f64) * 60_000.0;
        let off_ms = (cmd.schedule_off_min.max(1) as f64) * 60_000.0;
        let cycle = on_ms + off_ms;
        let elapsed = (now_ms - plan.updated_at_ms).max(0.0);
        return if (elapsed % cycle) < on_ms { 1 } else { 0 };
    }

    if cmd.pump != "ON" {
        return 0;
    }
    if let Some(exp) = plan.expires_at_ms {
        if now_ms >= exp {
            return 0;
        }
    }
    1
}

/// Short Thai description of the active plan for dashboard display.
pub fn describe_pump_plan_th(plan: &StoredPumpPlan, now_ms: f64) -> String {
    let cmd = &plan.command;
    if cmd.mode == "auto" {
        let active = evaluate_pump_plan(plan, now_ms) == 1;
        return format!(
            "โหมดออโต้ · เปิด {} นาที / พัก {} นาที ({})",
            cmd.schedule_on_min,
            cmd.schedule_off_min,
            if active { "รอบเปิด" } else { "รอบพัก" }
        );
    }
    if cmd.pump == "ON" {
        if let Some(exp) = plan.expires_at_ms {
            let rem_ms = exp - now_ms;
            if rem_ms <= 0.0 {
                return "ครบเวลาที่ตั้งไว้แล้ว · ปิดอัตโนมัติ".to_string();
            }
            let rem_min = (rem_ms / 60_000.0).ceil() as u32;
            return format!("ตั้งเวลาเปิดปั๊ม · เหลืออีก {rem_min} นาที");
        }
        return "โหมดสั่งเอง · เปิดปั๊มต่อเนื่อง".to_string();
    }
    "โหมดสั่งเอง · ปิดปั๊ม".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_json_and_strips_markdown_fences() {
        let raw = "```json\n{\"mode\":\"manual\",\"pump\":\"ON\",\"duration_min\":10,\"schedule_on_min\":15,\"schedule_off_min\":15}\n```";
        let cmd = parse_pump_command_json(raw).expect("valid command");
        assert_eq!(cmd.mode, "manual");
        assert_eq!(cmd.pump, "ON");
        assert_eq!(cmd.duration_min, 10);
        assert_eq!(cmd.schedule_on_min, 15);
        assert_eq!(cmd.schedule_off_min, 15);
    }

    #[test]
    fn rejects_invalid_mode_or_pump() {
        assert!(parse_pump_command_json("{\"mode\":\"turbo\",\"pump\":\"ON\"}").is_err());
        assert!(parse_pump_command_json("{\"mode\":\"manual\",\"pump\":\"MAYBE\"}").is_err());
    }

    #[test]
    fn evaluates_timed_manual_and_auto_cycles() {
        let t0 = 1_700_000_000_000.0;
        let timed = build_stored_plan(PumpCommand::manual(true, 10), "เปิดน้ำ 10 นาที".into(), t0);
        assert_eq!(evaluate_pump_plan(&timed, t0 + 9.0 * 60_000.0), 1);
        assert_eq!(evaluate_pump_plan(&timed, t0 + 10.0 * 60_000.0), 0);

        let auto_plan = build_stored_plan(
            PumpCommand {
                mode: "auto".into(),
                pump: "OFF".into(),
                duration_min: 0,
                schedule_on_min: 20,
                schedule_off_min: 10,
            },
            "ตั้งออโต้ เปิด 20 พัก 10".into(),
            t0,
        );
        assert_eq!(evaluate_pump_plan(&auto_plan, t0 + 5.0 * 60_000.0), 1);
        assert_eq!(evaluate_pump_plan(&auto_plan, t0 + 25.0 * 60_000.0), 0);
        assert_eq!(evaluate_pump_plan(&auto_plan, t0 + 35.0 * 60_000.0), 1);
    }
}
