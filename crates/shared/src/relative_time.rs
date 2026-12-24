fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SS(.sss)?Z`) or SQLite (`YYYY-MM-DD HH:MM(:SS)?`) timestamps into Unix ms.
pub fn parse_timestamp_ms(input: &str) -> Option<f64> {
    let s = input.trim();
    if s.len() < 16 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let sep = *bytes.get(10)?;
    if sep != b'T' && sep != b't' && sep != b' ' {
        return None;
    }
    if bytes.get(13) != Some(&b':') {
        return None;
    }

    let year: i64 = s[0..4].parse().ok()?;
    let month: i64 = s[5..7].parse().ok()?;
    let day: i64 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let minute: i64 = s[14..16].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }

    let mut second: i64 = 0;
    let mut millis: i64 = 0;
    let mut tz_offset_secs: i64 = 0;

    let mut rest = &s[16..];
    if let Some(after_colon) = rest.strip_prefix(':') {
        if after_colon.len() < 2 {
            return None;
        }
        second = after_colon[0..2].parse().ok()?;
        if second > 60 {
            return None;
        }
        rest = &after_colon[2..];
        if let Some(after_dot) = rest.strip_prefix('.') {
            let digits_end = after_dot
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(after_dot.len());
            if digits_end == 0 {
                return None;
            }
            let frac = &after_dot[..digits_end];
            let ms_str = match frac.len() {
                1 => format!("{frac}00"),
                2 => format!("{frac}0"),
                _ => frac[..3].to_string(),
            };
            millis = ms_str.parse().ok()?;
            rest = &after_dot[digits_end..];
        }
    }

    if !rest.is_empty() && rest != "Z" && rest != "z" {
        let sign = if let Some(r) = rest.strip_prefix('+') {
            rest = r;
            1i64
        } else if let Some(r) = rest.strip_prefix('-') {
            rest = r;
            -1i64
        } else {
            return None;
        };
        let tz_parts: Vec<&str> = rest.split(':').collect();
        if tz_parts.len() != 2 {
            return None;
        }
        let tz_h: i64 = tz_parts[0].parse().ok()?;
        let tz_m: i64 = tz_parts[1].parse().ok()?;
        tz_offset_secs = sign * (tz_h * 3600 + tz_m * 60);
    }

    let days = days_from_civil(year, month, day);
    let total_secs = days * 86_400 + hour * 3600 + minute * 60 + second - tz_offset_secs;
    Some((total_secs * 1000 + millis) as f64)
}

pub fn format_utc_iso_from_ms(now_ms: f64) -> String {
    let total_ms = now_ms.round() as i64;
    let secs = total_ms.div_euclid(1000);
    let ms = total_ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);

    // Civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    let hour = sod / 3600;
    let minute = (sod % 3600) / 60;
    let second = sod % 60;
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

pub fn format_bangkok_hms_from_ms(now_ms: f64) -> String {
    let secs = (now_ms / 1000.0).floor() as i64 + 7 * 3600;
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3600;
    let minute = (sod % 3600) / 60;
    let second = sod % 60;
    format!("{hour:02}:{minute:02}:{second:02}")
}

pub fn format_relative_time_th(timestamp: Option<&str>, now_ms: f64) -> String {
    let Some(raw) = timestamp.filter(|s| !s.trim().is_empty()) else {
        return "ยังไม่มีข้อมูล".to_string();
    };
    let Some(ts_ms) = parse_timestamp_ms(raw) else {
        return "ไม่ทราบเวลา".to_string();
    };
    let diff = ts_ms - now_ms;
    let abs_ms = diff.abs();
    if abs_ms < 10_000.0 {
        return "เมื่อสักครู่".to_string();
    }

    let units: &[(f64, &str)] = &[
        (31_536_000_000.0, "ปี"),
        (2_592_000_000.0, "เดือน"),
        (86_400_000.0, "วัน"),
        (3_600_000.0, "ชั่วโมง"),
        (60_000.0, "นาที"),
        (1_000.0, "วินาที"),
    ];
    let (unit_ms, label) = units
        .iter()
        .copied()
        .find(|(size, _)| abs_ms >= *size)
        .unwrap_or((1_000.0, "วินาที"));

    let count = (abs_ms / unit_ms).round() as i64;
    if diff <= 0.0 {
        format!("{count} {label}ที่ผ่านมา")
    } else {
        format!("อีก {count} {label}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_and_sqlite_timestamps_and_formats_thai_relative() {
        let now = parse_timestamp_ms("2026-11-29T04:00:00.000Z").unwrap();
        assert_eq!(format_utc_iso_from_ms(now), "2026-11-29T04:00:00.000Z");
        assert_eq!(format_bangkok_hms_from_ms(now), "11:00:00");
        assert_eq!(format_relative_time_th(None, now), "ยังไม่มีข้อมูล");
        assert_eq!(format_relative_time_th(Some("invalid"), now), "ไม่ทราบเวลา");
        assert_eq!(
            format_relative_time_th(Some("2026-11-29T03:59:58.000Z"), now),
            "เมื่อสักครู่"
        );
        assert_eq!(
            format_relative_time_th(Some("2026-11-25T04:00:00.000Z"), now),
            "4 วันที่ผ่านมา"
        );
        assert_eq!(
            parse_timestamp_ms("2026-11-29 10:00"),
            parse_timestamp_ms("2026-11-29T10:00:00.000Z")
        );
    }
}
