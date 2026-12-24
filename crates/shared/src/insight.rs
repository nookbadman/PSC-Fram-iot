use crate::models::{FarmSettings, Telemetry};

fn band(val: Option<f64>, min: f64, max: f64) -> &'static str {
    match val.filter(|v| v.is_finite()) {
        None => "none",
        Some(v) if v < min => "low",
        Some(v) if v > max => "high",
        Some(_) => "ok",
    }
}

fn round_step(val: Option<f64>, step: f64) -> String {
    match val.filter(|v| v.is_finite()) {
        Some(v) => format!("{:.1}", (v / step).round() * step),
        None => "na".to_string(),
    }
}

/// Builds a compact, stable state key so AI inference only re-runs when
/// the farm situation meaningfully changes (avoiding re-inference on tiny sensor noise).
pub fn build_state_signature(
    telemetry: Option<&Telemetry>,
    settings: &FarmSettings,
    online: bool,
) -> String {
    let t = &settings.targets;
    let Some(tel) = telemetry else {
        return format!("on={}|empty", if online { 1 } else { 0 });
    };

    let ph_band = band(Some(tel.ph), t.ph.min, t.ph.max);
    let tds_band = band(Some(tel.tds), t.tds.min, t.tds.max);
    let wl_band = match tel.water_level_pct.filter(|v| v.is_finite()) {
        None => "none",
        Some(v) if v < t.water_level_min_pct => "low",
        Some(_) => "ok",
    };

    format!(
        "on={}|ph={}:{}|tds={}:{}|wl={}|wt={}|at={}|r1={}|cfg={:.1}-{:.1}:{:.0}-{:.0}:{:.0}",
        if online { 1 } else { 0 },
        ph_band,
        round_step(Some(tel.ph), 0.2),
        tds_band,
        round_step(Some(tel.tds), 25.0),
        wl_band,
        round_step(Some(tel.water_temp), 2.0),
        round_step(Some(tel.temp), 2.0),
        tel.relay1_actual,
        t.ph.min,
        t.ph.max,
        t.tds.min,
        t.tds.max,
        t.water_level_min_pct,
    )
}

/// Deterministic short Thai recommendation used immediately while AI loads
/// or as a safe fallback if Workers AI is unavailable.
pub fn fallback_insight(
    telemetry: Option<&Telemetry>,
    settings: &FarmSettings,
    online: bool,
) -> String {
    let t = &settings.targets;
    if !online {
        if let Some(tel) = telemetry {
            let mut notes = Vec::new();
            if tel.ph.is_finite() && tel.ph > t.ph.max {
                notes.push(format!("ค่าน้ำเป็นด่างสูง ({:.2})", tel.ph));
            } else if tel.ph.is_finite() && tel.ph < t.ph.min {
                notes.push(format!("ค่าน้ำเป็นกรดเกินไป ({:.2})", tel.ph));
            }
            if tel.tds.is_finite() && tel.tds > t.tds.max {
                notes.push(format!("ปุ๋ยเข้มข้นเกินไป ({:.0} ppm)", tel.tds));
            } else if tel.tds.is_finite() && tel.tds < t.tds.min {
                notes.push(format!("ปุ๋ยเจือจางเกินไป ({:.0} ppm)", tel.tds));
            }
            if !notes.is_empty() {
                return format!(
                    "หน้าจอไม่ได้รับค่าวัดล่าสุดเพราะกล่องควบคุมขาดการเชื่อมต่ออินเทอร์เน็ตและค่าก่อนหน้าพบ{} กรุณาเช็กปลั๊กไฟและสัญญาณ WiFi ในฟาร์มแล้วตรวจค่าน้ำอีกครั้ง",
                    notes.join("และ")
                );
            }
        }
        return "หน้าจอไม่ได้รับค่าวัดจากโรงเรือนเพราะกล่องควบคุมขาดการเชื่อมต่ออินเทอร์เน็ตหรือไฟเลี้ยงดับ กรุณาตรวจปลั๊กไฟที่กล่องควบคุมและเร้าเตอร์ WiFi ในฟาร์ม".to_string();
    }

    let Some(tel) = telemetry else {
        return "หน้าจอยังไม่แสดงค่าวัดเพราะกล่องควบคุมเพิ่งเริ่มส่งข้อมูลชุดแรก กรุณารอสักครู่แล้วตรวจสอบหน้าเว็บอีกครั้ง".to_string();
    };

    if let Some(wl) = tel.water_level_pct.filter(|v| v.is_finite()) {
        if wl < t.water_level_min_pct {
            return format!(
                "ระบบล็อกปั๊มน้ำไม่ให้ทำงานเพราะระดับน้ำในถังแห้งต่ำเกินไปเหลือเพียง {wl:.0}% กรุณาเติมน้ำเข้าถังให้เต็มก่อนสั่งเปิดปั๊มใหม่อีกครั้ง"
            );
        }
    }

    let mut issues = Vec::new();
    let mut actions = Vec::new();
    if tel.ph.is_finite() && tel.ph > t.ph.max {
        issues.push(format!("ค่าน้ำเป็นด่างสูงเกินเกณฑ์ ({:.2})", tel.ph));
        actions.push("เติมน้ำยาลดความเป็นด่างทีละน้อย".to_string());
    } else if tel.ph.is_finite() && tel.ph < t.ph.min {
        issues.push(format!("ค่าน้ำเป็นกรดต่ำเกินเกณฑ์ ({:.2})", tel.ph));
        actions.push("เติมน้ำยาปรับเพิ่มค่า pH หรือน้ำสะอาดทีละน้อย".to_string());
    }

    if tel.tds.is_finite() && tel.tds > t.tds.max {
        issues.push(format!("ความเข้มข้นปุ๋ยสูงเกินไป ({:.0} ppm)", tel.tds));
        actions.push("เติมน้ำเปล่าเจือจางในถัง".to_string());
    } else if tel.tds.is_finite() && tel.tds < t.tds.min {
        issues.push(format!("ความเข้มข้นปุ๋ยต่ำกว่าเกณฑ์ ({:.0} ppm)", tel.tds));
        actions.push("เติมปุ๋ยบำรุงพืชเพิ่มทีละน้อย".to_string());
    }

    if !issues.is_empty() {
        return format!(
            "คุณภาพน้ำในโรงเรือนยังไม่เหมาะสมเพราะ{} กรุณา{}แล้วรอดูค่าบนหน้าจออีกครั้ง",
            issues.join("และ"),
            actions.join("และ")
        );
    }

    if tel.water_level_pct.is_none() {
        return "ระบบล็อกการเปิดปั๊มน้ำชั่วคราวเพราะไม่ได้รับสัญญาณจากลูกลอยวัดระดับน้ำในถัง กรุณาเช็กสายลูกลอยที่กล่องควบคุมก่อนสั่งเปิดปั๊ม".to_string();
    }

    "สภาพน้ำและธาตุอาหารในโรงเรือนอยู่ในเกณฑ์เหมาะสมทุกจุดเพราะอุปกรณ์ทำงานได้ตามปกติ สามารถดูแลฟาร์มและใช้งานระบบต่อไปได้ตามปกติ".to_string()
}

/// Cleans LLM output into a single compact line safe for the hero banner.
pub fn sanitize_ai_text(raw: &str) -> Option<String> {
    let mut cleaned = raw.trim().to_string();
    if let (Some(start), Some(end)) = (cleaned.find("<think>"), cleaned.find("</think>")) {
        if end > start {
            cleaned.replace_range(start..end + "</think>".len(), "");
        }
    }
    let single_line: String = cleaned
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");

    let trimmed = single_line
        .trim()
        .trim_start_matches("Output:")
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim_start_matches(['-', '*', '•', ' '])
        .replace("**", "")
        .trim()
        .to_string();

    if trimmed.is_empty() {
        return None;
    }

    let char_count = trimmed.chars().count();
    if char_count > 260 {
        let shortened: String = trimmed.chars().take(257).collect();
        return Some(format!("{}...", shortened.trim_end()));
    }
    Some(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_telemetry() -> Telemetry {
        Telemetry {
            temp: 29.5,
            humidity: 68.0,
            water_temp: 26.2,
            light: Some(1200.0),
            light_adc: Some(1200.0),
            light_lux: Some(15000.0),
            ph: 6.1,
            tds: 700.0,
            relay1_actual: 1,
            relay2_actual: Some(0),
            water_flow_lpm: Some(4.0),
            water_level_pct: Some(75.0),
            timestamp: Some("2026-12-17T07:00:00.000Z".to_string()),
        }
    }

    #[test]
    fn signature_absorbs_tiny_jitter_and_detects_band_changes() {
        let settings = FarmSettings::default();
        let mut t1 = sample_telemetry();
        let mut t2 = sample_telemetry();
        t1.ph = 6.01;
        t2.ph = 6.04;
        assert_eq!(
            build_state_signature(Some(&t1), &settings, true),
            build_state_signature(Some(&t2), &settings, true)
        );

        t2.ph = 7.4;
        assert_ne!(
            build_state_signature(Some(&t1), &settings, true),
            build_state_signature(Some(&t2), &settings, true)
        );
    }

    #[test]
    fn fallback_insight_handles_high_ph_low_water_and_offline() {
        let settings = FarmSettings::default();
        let mut tel = sample_telemetry();
        tel.ph = 7.5;
        let msg = fallback_insight(Some(&tel), &settings, true);
        assert!(msg.contains("เป็นด่างสูงเกินเกณฑ์"));
        assert!(msg.contains("เติมน้ำยาลดความเป็นด่าง"));

        tel.water_level_pct = Some(15.0);
        let low_msg = fallback_insight(Some(&tel), &settings, true);
        assert!(low_msg.contains("ระดับน้ำในถังแห้งต่ำเกินไป"));

        let offline_msg = fallback_insight(Some(&tel), &settings, false);
        assert!(offline_msg.contains("ขาดการเชื่อมต่ออินเทอร์เน็ต"));
        assert!(offline_msg.contains("เป็นด่างสูง"));
    }

    #[test]
    fn sanitize_ai_text_strips_markdown_and_quotes() {
        let raw = "  Output: \"- **ค่าน้ำเป็นด่างสูงเกินเกณฑ์** กรุณาเติมน้ำยาลดความเป็นด่างทีละน้อย\"  \n";
        assert_eq!(
            sanitize_ai_text(raw).as_deref(),
            Some("ค่าน้ำเป็นด่างสูงเกินเกณฑ์ กรุณาเติมน้ำยาลดความเป็นด่างทีละน้อย")
        );
        assert_eq!(sanitize_ai_text("   "), None);
    }
}
