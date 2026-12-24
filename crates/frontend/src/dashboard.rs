use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use futures_util::future::{join3, join4};
use js_sys::{Date, Reflect};
use psc_farm_shared::ai_command::{describe_pump_plan_th, PumpCommand, StoredPumpPlan};
use psc_farm_shared::history::{build_history_series, find_history_metric};
use psc_farm_shared::insight::{build_state_signature, fallback_insight};
use psc_farm_shared::models::{
    FarmSettings, PublicUser, SensorHistoryRow, Telemetry, TelemetryApiResponse,
};
use psc_farm_shared::relative_time::{
    format_relative_time_th, format_utc_iso_from_ms, parse_timestamp_ms,
};
use psc_farm_shared::telemetry::{is_telemetry_online, metric_state, target_range};
use serde::{Deserialize, Serialize};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, HtmlElement};

use crate::api::{api_fetch, api_get, get_token, TELEMETRY_CACHE_KEY};
use crate::app::{ensure_current_user, logout, navigate, AppState, HistoryMode, View};
use crate::dom::{
    clear_children, doc, format_hour_th, format_number_th, format_time_th, get_input_value,
    local_storage, qs, qs_in, qsa, set_attr, set_button_disabled, set_hidden, set_input_value,
    svg_el, win,
};

#[derive(Deserialize)]
struct SettingsResp {
    settings: Option<FarmSettings>,
}

#[derive(Deserialize)]
struct HistoryResp {
    rows: Option<Vec<SensorHistoryRow>>,
}

#[derive(Serialize)]
struct RelayPostBody {
    relay: String,
    state: i32,
}

#[derive(Deserialize)]
struct RelayPostResp {
    state: Option<i32>,
}

#[derive(Deserialize)]
struct AiInsightResp {
    summary: Option<String>,
    signature: Option<String>,
}

#[derive(Serialize)]
struct AiCommandPostBody {
    text: String,
}

#[derive(Deserialize)]
struct AiCommandPostResp {
    command: Option<PumpCommand>,
    plan: Option<StoredPumpPlan>,
    effective_relay1: Option<i32>,
    summary_th: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct CachedTelemetryPayload {
    data: TelemetryApiResponse,
    #[serde(rename = "savedAt")]
    saved_at: f64,
}

pub struct DashboardState {
    pub current_user: Option<PublicUser>,
    pub current_settings: FarmSettings,
    pub latest_response: Option<TelemetryApiResponse>,
    pub telemetry_online: bool,
    pub polling: bool,
    pub last_etag: Option<String>,
    pub server_clock_offset_ms: f64,
    pub history_rows: Vec<SensorHistoryRow>,
    pub selected_history_metric: String,
    pub pending_commands: HashMap<String, f64>,
    pub ai_summary: Option<String>,
    pub ai_signature: Option<String>,
    pub ai_fetching: bool,
}

impl DashboardState {
    pub fn new() -> Self {
        Self {
            current_user: None,
            current_settings: FarmSettings::default(),
            latest_response: None,
            telemetry_online: false,
            polling: false,
            last_etag: None,
            server_clock_offset_ms: 0.0,
            history_rows: Vec::new(),
            selected_history_metric: "ph".to_string(),
            pending_commands: HashMap::new(),
            ai_summary: None,
            ai_signature: None,
            ai_fetching: false,
        }
    }

    pub fn reset_session_data(&mut self) {
        self.current_user = None;
        self.latest_response = None;
        self.telemetry_online = false;
        self.polling = false;
        self.last_etag = None;
        self.history_rows.clear();
        self.pending_commands.clear();
        self.ai_summary = None;
        self.ai_signature = None;
        self.ai_fetching = false;
    }

    fn synced_now(&self) -> f64 {
        Date::now() + self.server_clock_offset_ms
    }

    fn can_control(&self) -> bool {
        self.current_user
            .as_ref()
            .is_some_and(|u| u.status == "approved" && (u.role == "admin" || u.role == "temp_admin"))
    }
}

fn telemetry_metric_value(telemetry: &Telemetry, key: &str) -> Option<f64> {
    let val = match key {
        "ph" => Some(telemetry.ph),
        "tds" => Some(telemetry.tds),
        "temp" => Some(telemetry.temp),
        "humidity" => Some(telemetry.humidity),
        "water_temp" => Some(telemetry.water_temp),
        "water_level_pct" => telemetry.water_level_pct,
        "water_flow_lpm" => telemetry.water_flow_lpm,
        "light_lux" => telemetry.light_lux,
        "light_adc" => telemetry.light_adc,
        "light" => telemetry.light,
        _ => None,
    };
    val.filter(|v| v.is_finite())
}

fn has_warning_sensor(telemetry: Option<&Telemetry>, settings: &FarmSettings) -> bool {
    let Some(t) = telemetry else {
        return false;
    };
    for key in ["ph", "tds"] {
        if let (Some(v), Some(r)) = (
            telemetry_metric_value(t, key),
            target_range(key, &settings.targets),
        ) {
            if v < r.min || v > r.max {
                return true;
            }
        }
    }
    false
}

fn update_hero(state: &DashboardState, online: bool) {
    let Some(card) = qs(".hero-card") else {
        return;
    };
    let response = state.latest_response.as_ref();
    let telemetry = response.and_then(|r| r.telemetry.as_ref());
    let timestamp = response
        .and_then(|r| r.timestamp.as_deref())
        .or_else(|| telemetry.and_then(|t| t.timestamp.as_deref()));
    let timestamp_ms = timestamp.and_then(parse_timestamp_ms);
    let level = telemetry.and_then(|t| t.water_level_pct).filter(|v| v.is_finite());
    let low_water = level.is_some_and(|v| v < state.current_settings.targets.water_level_min_pct);

    let (hero_state, icon_name, label_text, prefix_text) = if !online {
        (
            "offline",
            "cloud_off",
            "ไม่พบการเชื่อมต่อ",
            "เชื่อมต่อล่าสุด:",
        )
    } else if low_water {
        (
            "critical",
            "error",
            "ต้องปรับปรุง",
            "อัปเดตล่าสุด:",
        )
    } else if level.is_none() || has_warning_sensor(telemetry, &state.current_settings) {
        (
            "warning",
            "warning",
            "ควรปรับปรุง",
            "อัปเดตล่าสุด:",
        )
    } else {
        (
            "normal",
            "check_circle",
            "ปกติ",
            "อัปเดตล่าสุด:",
        )
    };

    let sig = build_state_signature(telemetry, &state.current_settings, online);
    let message_text = if state.ai_signature.as_deref() == Some(sig.as_str()) {
        state
            .ai_summary
            .clone()
            .unwrap_or_else(|| fallback_insight(telemetry, &state.current_settings, online))
    } else {
        fallback_insight(telemetry, &state.current_settings, online)
    };

    set_attr(&card, "data-state", hero_state);
    if let Some(el) = qs_in(&card, "[data-field=\"status-icon\"]") {
        el.set_text_content(Some(icon_name));
    }
    if let Some(el) = qs_in(&card, "[data-field=\"status-text\"]") {
        el.set_text_content(Some(label_text));
    }
    if let Some(el) = qs_in(&card, "[data-field=\"updated-prefix\"]") {
        el.set_text_content(Some(prefix_text));
    }
    if let Some(el) = qs_in(&card, "[data-field=\"updated\"]") {
        if let Some(ms) = timestamp_ms {
            el.set_text_content(Some(&format_relative_time_th(timestamp, state.synced_now())));
            set_attr(&el, "datetime", &format_utc_iso_from_ms(ms));
        } else {
            el.set_text_content(Some("ยังไม่มีข้อมูล"));
            set_attr(&el, "datetime", "");
        }
    }
    if let Some(el) = qs_in(&card, "[data-field=\"updated-absolute\"]") {
        if timestamp_ms.is_some() {
            el.set_text_content(Some(&format!("({})", format_time_th(timestamp))));
            set_hidden(&el, false);
        } else {
            el.set_text_content(Some(""));
            set_hidden(&el, true);
        }
    }
    if let Some(el) = qs_in(&card, "[data-field=\"message\"]") {
        el.set_text_content(Some(&message_text));
    }
}

fn render_sensor_card(host: &Element, telemetry: Option<&Telemetry>, online: bool, settings: &FarmSettings) {
    let key = host.get_attribute("data-sensor-key").unwrap_or_default();
    let Some(card) = qs_in(host, ".sensor-card") else {
        return;
    };
    let Some(value_node) = qs_in(host, ".sensor-value") else {
        return;
    };
    let Some(unit_node) = qs_in(host, ".sensor-unit") else {
        return;
    };
    let Some(status_text_node) = qs_in(host, "[data-field=\"status\"]") else {
        return;
    };

    let value = telemetry.and_then(|t| telemetry_metric_value(t, &key));
    let unit = host.get_attribute("data-unit").unwrap_or_default();
    let mut note = host.get_attribute("data-note").unwrap_or_default();
    let result = metric_state(&key, value, online, &settings.targets);

    if let Some(range) = target_range(&key, &settings.targets) {
        note = format!(
            "เป้าหมาย: {} – {} {unit}",
            format_number_th(range.min, 1),
            format_number_th(range.max, 1)
        );
    }

    if !online || value.is_none() {
        value_node.set_text_content(Some("—"));
        unit_node.set_text_content(Some(""));
        note.clear();
    } else if let Some(v) = value {
        let digits = if key == "ph" { 2 } else { 1 };
        value_node.set_text_content(Some(&format_number_th(v, digits)));
        unit_node.set_text_content(Some(&unit));
    }

    if let Some(note_node) = qs_in(host, ".sensor-note") {
        note_node.set_text_content(Some(&note));
    }
    set_attr(&card, "data-state", result.state);
    status_text_node.set_text_content(Some(if online && value.is_none() {
        "ยังไม่มีค่าจากเซนเซอร์"
    } else {
        result.label
    }));
    if let Some(icon_node) = qs_in(host, "[data-field=\"status-icon\"]") {
        icon_node.set_text_content(Some(result.icon));
    }
}

fn render_relay_controls(state: &mut DashboardState, online: bool) {
    let desired_r1 = state
        .latest_response
        .as_ref()
        .is_some_and(|r| r.desired.relay1 == 1);
    let actual_opt = state.latest_response.as_ref().and_then(|r| r.actual.relay1);
    let level = state
        .latest_response
        .as_ref()
        .and_then(|r| r.telemetry.as_ref())
        .and_then(|t| t.water_level_pct)
        .filter(|v| v.is_finite());
    let low_water = level.is_some_and(|v| v < state.current_settings.targets.water_level_min_pct);
    let can_ctl = state.can_control();

    let relay = "relay1";
    let Some(unit) = qs(&format!("[data-relay-unit=\"{relay}\"]")) else {
        return;
    };

    let actual_known = actual_opt.is_some();
    let actual_on = actual_opt == Some(1);
    let now_ms = Date::now();
    let pending_at = state.pending_commands.get(relay).copied();
    let mut pending = pending_at.is_some() && !(actual_known && desired_r1 == actual_on);
    let timed_out = pending && pending_at.is_some_and(|t| now_ms - t > 20_000.0);
    if timed_out {
        state.pending_commands.remove(relay);
        pending = false;
    }
    if actual_known && desired_r1 == actual_on {
        state.pending_commands.remove(relay);
    }

    let is_on = if pending {
        desired_r1
    } else if actual_known {
        actual_on
    } else {
        desired_r1
    };

    if let Some(state_el) = qs_in(&unit, &format!("[data-relay-state=\"{relay}\"]")) {
        set_hidden(&state_el, !online && !pending && !timed_out);
        let msg = if timed_out {
            "อุปกรณ์ยังไม่ตอบรับคำสั่ง".to_string()
        } else if pending {
            "กำลังรออุปกรณ์ตอบรับ".to_string()
        } else if !online {
            String::new()
        } else if actual_known {
            let suffix = if desired_r1 == actual_on {
                ""
            } else if desired_r1 {
                " · รอคำสั่งเปิด"
            } else {
                " · รอคำสั่งปิด"
            };
            format!(
                "ปั๊ม{}{suffix}",
                if actual_on { "กำลังทำงาน" } else { "ปิดอยู่" }
            )
        } else {
            "ยังไม่ทราบสถานะปั๊ม".to_string()
        };
        state_el.set_text_content(Some(&msg));
    }

    set_attr(&unit, "data-pending", if pending { "true" } else { "false" });

    if let Some(help) = qs_in(&unit, &format!("[data-relay-help=\"{relay}\"]")) {
        let help_msg = if !online {
            ""
        } else if level.is_none() {
            "เซนเซอร์ความปลอดภัยยังไม่พร้อม · ล็อกการเปิดปั๊ม"
        } else if low_water {
            "เงื่อนไขความปลอดภัยไม่ผ่าน · ล็อกการเปิดปั๊ม"
        } else {
            ""
        };
        help.set_text_content(Some(help_msg));
    }

    set_attr(&unit, "data-state", if is_on { "on" } else { "off" });

    if let Some(plan_el) = qs_in(&unit, "[data-relay-plan]") {
        let plan_opt = state
            .latest_response
            .as_ref()
            .and_then(|r| r.pump_plan.as_ref());
        if let Some(plan) = plan_opt {
            let show_badge = plan.command.mode == "auto" || plan.expires_at_ms.is_some();
            if show_badge {
                plan_el.set_text_content(Some(&describe_pump_plan_th(plan, state.synced_now())));
                set_hidden(&plan_el, false);
            } else {
                set_hidden(&plan_el, true);
            }
        } else {
            set_hidden(&plan_el, true);
        }
    }

    let on_blocked = !online || level.is_none() || low_water;
    let off_disabled = !can_ctl || pending;
    let on_disabled = !can_ctl || pending || on_blocked;

    if let Some(off_btn) = qs_in(&unit, "[data-relay-action=\"0\"]") {
        set_button_disabled(&off_btn, off_disabled);
        set_attr(&off_btn, "aria-pressed", if !is_on { "true" } else { "false" });
    }
    if let Some(on_btn) = qs_in(&unit, "[data-relay-action=\"1\"]") {
        set_button_disabled(&on_btn, on_disabled);
        set_attr(&on_btn, "aria-pressed", if is_on { "true" } else { "false" });
        if let Some(lock_el) = qs_in(&on_btn, "[data-toggle-lock]") {
            set_hidden(&lock_el, !on_disabled || pending);
        }
    }
    set_attr(
        &unit,
        "data-locked",
        if on_disabled && !pending { "true" } else { "false" },
    );

    if let Some(ai_btn) = qs("[data-action=\"open-ai-command\"]") {
        set_button_disabled(&ai_btn, !can_ctl);
    }
}

fn render_telemetry(
    state: &mut DashboardState,
    response: Option<TelemetryApiResponse>,
    force_offline: bool,
    worker_error: bool,
) {
    if let Some(resp) = response {
        if let Some(server_ms) = resp.server_time.as_deref().and_then(parse_timestamp_ms) {
            state.server_clock_offset_ms = server_ms - Date::now();
        }
        state.latest_response = Some(resp);
    }

    let online =
        !force_offline && is_telemetry_online(state.latest_response.as_ref(), state.synced_now());
    state.telemetry_online = online;
    update_hero(state, online);

    if let Some(label) = qs("[data-telemetry-label]") {
        if worker_error {
            label.set_text_content(Some("เชื่อมต่อ Worker ไม่สำเร็จ"));
        } else {
            let has_ts = state.latest_response.as_ref().is_some_and(|r| {
                r.timestamp.is_some()
                    || r.telemetry
                        .as_ref()
                        .and_then(|t| t.timestamp.as_ref())
                        .is_some()
            });
            label.set_text_content(Some(if online {
                "รับข้อมูลล่าสุดแล้ว"
            } else if has_ts {
                "ข้อมูลเก่า"
            } else {
                "ยังไม่มีข้อมูล"
            }));
        }
    }
    if let Some(dot) = qs(".update-label .indicator-dot") {
        set_attr(&dot, "data-online", if online { "true" } else { "false" });
    }

    let telemetry_clone = state
        .latest_response
        .as_ref()
        .and_then(|r| r.telemetry.clone());
    let settings_copy = state.current_settings;
    for host in qsa("[data-sensor-host]") {
        render_sensor_card(&host, telemetry_clone.as_ref(), online, &settings_copy);
    }
    render_relay_controls(state, online);
}

fn load_cached_telemetry(state: &mut DashboardState) {
    let Some(store) = local_storage() else {
        return;
    };
    let Ok(Some(raw)) = store.get_item(TELEMETRY_CACHE_KEY) else {
        return;
    };
    match serde_json::from_str::<CachedTelemetryPayload>(&raw) {
        Ok(cached) => render_telemetry(state, Some(cached.data), false, false),
        Err(_) => {
            let _ = store.remove_item(TELEMETRY_CACHE_KEY);
        }
    }
}

fn cache_telemetry(data: &TelemetryApiResponse) {
    let Some(store) = local_storage() else {
        return;
    };
    let payload = CachedTelemetryPayload {
        data: data.clone(),
        saved_at: Date::now(),
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        let _ = store.set_item(TELEMETRY_CACHE_KEY, &json);
    }
}

fn render_history_empty_state(tbody: &Element, message: &str) {
    clear_children(tbody.as_ref());
    if let (Ok(row), Ok(cell)) = (doc().create_element("tr"), doc().create_element("td")) {
        set_attr(&cell, "colspan", "6");
        cell.set_class_name("empty-state");
        cell.set_text_content(Some(message));
        let _ = row.append_child(cell.as_ref());
        let _ = tbody.append_child(row.as_ref());
    }
}

fn render_history_chart(rows: &[SensorHistoryRow], metric_key: &str, empty_message: &str) {
    let Some(svg) = qs("[data-history-chart]") else {
        return;
    };
    let Some(summary) = qs("[data-history-summary]") else {
        return;
    };
    let Some(empty) = qs("[data-history-empty]") else {
        return;
    };
    let Some(metric) = find_history_metric(metric_key) else {
        return;
    };

    let points = build_history_series(rows, metric_key);
    clear_children(svg.as_ref());
    set_attr(
        &svg,
        "aria-label",
        &format!("กราฟแนวโน้ม{}ในช่วง 24 ชั่วโมง", metric.label),
    );

    if points.is_empty() {
        set_hidden(&svg, true);
        set_hidden(&empty, true);
        empty.set_text_content(Some(empty_message));
        summary.set_text_content(Some(metric.label));
        return;
    }

    set_hidden(&svg, false);
    set_hidden(&empty, true);

    let mut raw_min = f64::INFINITY;
    let mut raw_max = f64::NEG_INFINITY;
    for p in &points {
        if p.value < raw_min {
            raw_min = p.value;
        }
        if p.value > raw_max {
            raw_max = p.value;
        }
    }
    let padding = if (raw_min - raw_max).abs() < f64::EPSILON {
        (raw_max.abs() * 0.05).max(1.0)
    } else {
        (raw_max - raw_min) * 0.12
    };
    let min = raw_min - padding;
    let max = raw_max + padding;
    let left = 44.0f64;
    let right = 350.0f64;
    let top = 16.0f64;
    let bottom = 154.0f64;

    let x_pos = |idx: usize| -> f64 {
        if points.len() == 1 {
            (left + right) / 2.0
        } else {
            left + (right - left) * (idx as f64) / ((points.len() - 1) as f64)
        }
    };
    let y_pos = |val: f64| -> f64 { bottom - (val - min) / (max - min) * (bottom - top) };

    let left_s = format!("{left}");
    let right_s = format!("{right}");
    let label_x = format!("{}", left - 6.0);

    for idx in 0..3 {
        let grid_y = top + (bottom - top) * (idx as f64) / 2.0;
        let grid_val = max - (max - min) * (idx as f64) / 2.0;
        let gy_s = format!("{grid_y:.2}");
        let gly_s = format!("{:.2}", grid_y + 4.0);
        if let Some(line) = svg_el(
            "line",
            &[
                ("x1", &left_s),
                ("x2", &right_s),
                ("y1", &gy_s),
                ("y2", &gy_s),
                ("class", "chart-grid"),
            ],
            None,
        ) {
            let _ = svg.append_child(line.as_ref());
        }
        let val_text = format_number_th(grid_val, metric.precision as u8);
        if let Some(txt) = svg_el(
            "text",
            &[
                ("x", &label_x),
                ("y", &gly_s),
                ("text-anchor", "end"),
                ("class", "chart-label"),
            ],
            Some(&val_text),
        ) {
            let _ = svg.append_child(txt.as_ref());
        }
    }

    let mut path_d = String::new();
    for (idx, p) in points.iter().enumerate() {
        let cmd = if idx == 0 { "M" } else { "L" };
        if idx > 0 {
            path_d.push(' ');
        }
        path_d.push_str(&format!("{cmd}{:.2},{:.2}", x_pos(idx), y_pos(p.value)));
    }
    if let Some(path_el) = svg_el("path", &[("d", &path_d), ("class", "chart-line")], None) {
        let _ = svg.append_child(path_el.as_ref());
    }

    let r_s = if points.len() > 16 { "2.5" } else { "4" };
    for (idx, p) in points.iter().enumerate() {
        let cx_s = format!("{:.2}", x_pos(idx));
        let cy_s = format!("{:.2}", y_pos(p.value));
        if let Some(circle) = svg_el(
            "circle",
            &[
                ("cx", &cx_s),
                ("cy", &cy_s),
                ("r", r_s),
                ("class", "chart-point"),
            ],
            None,
        ) {
            let tip = format!(
                "{} · {} {}",
                format_time_th(Some(&p.timestamp)),
                format_number_th(p.value, metric.precision as u8),
                metric.unit
            );
            if let Some(title) = svg_el("title", &[], Some(&tip)) {
                let _ = circle.append_child(title.as_ref());
            }
            let _ = svg.append_child(circle.as_ref());
        }
    }

    let mut label_indexes = BTreeSet::new();
    label_indexes.insert(0);
    label_indexes.insert((points.len() - 1) / 2);
    label_indexes.insert(points.len() - 1);

    for idx in label_indexes {
        let anchor = if idx == 0 {
            "start"
        } else if idx == points.len() - 1 {
            "end"
        } else {
            "middle"
        };
        let lx_s = format!("{:.2}", x_pos(idx));
        let lbl = format_hour_th(&points[idx].timestamp);
        if let Some(txt) = svg_el(
            "text",
            &[
                ("x", &lx_s),
                ("y", "179"),
                ("text-anchor", anchor),
                ("class", "chart-label"),
            ],
            Some(&lbl),
        ) {
            let _ = svg.append_child(txt.as_ref());
        }
    }

    if let Some(latest) = points.last() {
        summary.set_text_content(Some(&format!(
            "ค่าล่าสุด {} {} · {}",
            format_number_th(latest.value, metric.precision as u8),
            metric.unit,
            format_time_th(Some(&latest.timestamp))
        )));
    }
}

fn maybe_refresh_ai_insight(state: Rc<RefCell<DashboardState>>) {
    if get_token().is_none() {
        return;
    }
    let current_sig = {
        let mut s = state.borrow_mut();
        if s.ai_fetching {
            return;
        }
        let telemetry = s.latest_response.as_ref().and_then(|r| r.telemetry.as_ref());
        let sig = build_state_signature(telemetry, &s.current_settings, s.telemetry_online);
        if s.ai_signature.as_deref() == Some(sig.as_str()) {
            return;
        }
        s.ai_fetching = true;
        sig
    };

    spawn_local(async move {
        match api_get::<AiInsightResp>("/api/ai/insight", true, &[], 15_000).await {
            Ok(res) => {
                let mut s = state.borrow_mut();
                if let Some(data) = res.data {
                    if let Some(summary) = data.summary.filter(|t| !t.trim().is_empty()) {
                        s.ai_summary = Some(summary);
                    }
                    s.ai_signature = Some(data.signature.unwrap_or(current_sig));
                } else {
                    s.ai_signature = Some(current_sig);
                }
                s.ai_fetching = false;
                let online = s.telemetry_online;
                update_hero(&s, online);
            }
            Err(_) => {
                let mut s = state.borrow_mut();
                s.ai_signature = Some(current_sig);
                s.ai_fetching = false;
            }
        }
    });
}

async fn load_settings(state: Rc<RefCell<DashboardState>>) {
    if let Ok(res) = api_get::<SettingsResp>("/api/settings", true, &[], 12_000).await {
        if let Some(settings) = res.data.and_then(|d| d.settings) {
            let has_latest = {
                let mut s = state.borrow_mut();
                s.current_settings = settings;
                if s.latest_response.is_some() {
                    render_telemetry(&mut s, None, false, false);
                    true
                } else {
                    false
                }
            };
            if has_latest {
                maybe_refresh_ai_insight(state);
            }
        }
    }
}

async fn load_history(state: Rc<RefCell<DashboardState>>) {
    let Some(tbody) = qs("[data-history-rows]") else {
        return;
    };
    let badge = qs(".layout-history [data-status]");
    match api_get::<HistoryResp>("/api/sensors/history?hours=24", true, &[], 12_000).await {
        Ok(res) => {
            let rows = res.data.and_then(|d| d.rows).unwrap_or_default();
            let metric_key = {
                let mut s = state.borrow_mut();
                s.history_rows = rows.clone();
                s.selected_history_metric.clone()
            };
            clear_children(tbody.as_ref());
            if rows.is_empty() {
                if let Some(b) = badge {
                    b.set_text_content(Some(""));
                    set_attr(&b, "data-status", "pending");
                    set_hidden(&b, true);
                }
                render_history_empty_state(&tbody, "—");
                render_history_chart(&rows, &metric_key, "");
                return;
            }
            if let Some(b) = badge {
                b.set_text_content(Some("อัปเดตแล้ว"));
                set_attr(&b, "data-status", "ready");
                set_hidden(&b, false);
            }
            for item in &rows {
                let Ok(tr) = doc().create_element("tr") else {
                    continue;
                };
                let time_str = format_time_th(Some(&item.hour_bucket));
                let opt_str = |v: Option<f64>| -> String {
                    v.map(|n| n.to_string()).unwrap_or_else(|| "—".to_string())
                };
                let cols = [
                    time_str,
                    opt_str(item.avg_temp),
                    opt_str(item.avg_humidity),
                    opt_str(item.avg_water_temp),
                    opt_str(item.avg_ph),
                    opt_str(item.avg_tds),
                ];
                for val in cols {
                    if let Ok(td) = doc().create_element("td") {
                        td.set_text_content(Some(&val));
                        let _ = tr.append_child(td.as_ref());
                    }
                }
                let _ = tbody.append_child(tr.as_ref());
            }
            render_history_chart(&rows, &metric_key, "");
        }
        Err(_) => {
            let metric_key = {
                let mut s = state.borrow_mut();
                s.history_rows.clear();
                s.selected_history_metric.clone()
            };
            if let Some(b) = badge {
                b.set_text_content(Some("โหลดไม่สำเร็จ"));
                set_attr(&b, "data-status", "error");
                set_hidden(&b, false);
            }
            render_history_empty_state(&tbody, "โหลดข้อมูลย้อนหลังไม่สำเร็จ");
            render_history_chart(&[], &metric_key, "โหลดข้อมูลย้อนหลังไม่สำเร็จ");
        }
    }
}

async fn refresh_telemetry(
    app: Rc<RefCell<AppState>>,
    state: Rc<RefCell<DashboardState>>,
    manual: bool,
) {
    if get_token().is_none() {
        return;
    }
    let etag_opt = {
        let mut s = state.borrow_mut();
        if s.polling {
            return;
        }
        s.polling = true;
        if !manual {
            s.last_etag.clone()
        } else {
            None
        }
    };

    let retry_button = qs("[data-action=\"retry-telemetry\"]");
    let retry_label = retry_button
        .as_ref()
        .and_then(|btn| qs_in(btn, "[data-retry-label]"));
    if manual {
        if let Some(ref btn) = retry_button {
            set_button_disabled(btn, true);
            set_attr(btn, "aria-busy", "true");
        }
        if let Some(ref lbl) = retry_label {
            lbl.set_text_content(Some("กำลังโหลด..."));
        }
    }

    let res = match etag_opt.as_deref() {
        Some(etag) => {
            api_get::<TelemetryApiResponse>(
                "/api/telemetry",
                true,
                &[("If-None-Match", etag)],
                8_000,
            )
            .await
        }
        None => api_get::<TelemetryApiResponse>("/api/telemetry", true, &[], 8_000).await,
    };

    let mut should_refresh_ai = false;
    match res {
        Ok(api_res) => {
            if api_res.not_modified {
                let mut s = state.borrow_mut();
                if s.latest_response.is_some() {
                    render_telemetry(&mut s, None, false, false);
                    should_refresh_ai = true;
                }
            } else if let Some(data) = api_res.data {
                cache_telemetry(&data);
                let mut s = state.borrow_mut();
                if let Some(etag) = api_res.etag {
                    s.last_etag = Some(etag);
                }
                render_telemetry(&mut s, Some(data), false, false);
                should_refresh_ai = true;
            }
        }
        Err(err) => {
            if err.status == 401 {
                state.borrow_mut().polling = false;
                logout(app);
                return;
            }
            let mut s = state.borrow_mut();
            render_telemetry(&mut s, None, true, true);
        }
    }

    state.borrow_mut().polling = false;
    if should_refresh_ai {
        maybe_refresh_ai_insight(state);
    }
    if manual {
        if let Some(ref btn) = retry_button {
            set_button_disabled(btn, false);
            let _ = btn.remove_attribute("aria-busy");
        }
        if let Some(ref lbl) = retry_label {
            lbl.set_text_content(Some("โหลดข้อมูลล่าสุด"));
        }
    }
}

async fn set_relay(
    app: Rc<RefCell<AppState>>,
    state: Rc<RefCell<DashboardState>>,
    relay: String,
    target: i32,
) {
    let prev_desired = {
        let mut s = state.borrow_mut();
        if !s.can_control() {
            return;
        }
        if target == 1 {
            if !s.telemetry_online {
                return;
            }
            let level = s
                .latest_response
                .as_ref()
                .and_then(|r| r.telemetry.as_ref())
                .and_then(|t| t.water_level_pct)
                .filter(|v| v.is_finite());
            if level.is_none_or(|v| v < s.current_settings.targets.water_level_min_pct) {
                return;
            }
        }
        let prev = s
            .latest_response
            .as_ref()
            .map(|r| {
                if relay == "relay1" {
                    r.desired.relay1
                } else {
                    r.desired.relay2
                }
            })
            .unwrap_or(0);
        if let Some(ref mut latest) = s.latest_response {
            if relay == "relay1" {
                latest.desired.relay1 = target;
            } else {
                latest.desired.relay2 = target;
            }
        }
        s.pending_commands.insert(relay.clone(), Date::now());
        let online = s.telemetry_online;
        render_relay_controls(&mut s, online);
        prev
    };

    let body = RelayPostBody {
        relay: relay.clone(),
        state: target,
    };
    match api_fetch::<RelayPostResp, RelayPostBody>(
        "/api/relay",
        "POST",
        Some(&body),
        true,
        &[],
        12_000,
    )
    .await
    {
        Ok(res) => {
            let next_val = res.data.and_then(|d| d.state).unwrap_or(target);
            {
                let mut s = state.borrow_mut();
                if let Some(ref mut latest) = s.latest_response {
                    if relay == "relay1" {
                        latest.desired.relay1 = next_val;
                    } else {
                        latest.desired.relay2 = next_val;
                    }
                    cache_telemetry(latest);
                }
                s.pending_commands.insert(relay.clone(), Date::now());
                let online = s.telemetry_online;
                render_relay_controls(&mut s, online);
            }
            if let Some(help) = qs(&format!("[data-relay-help=\"{relay}\"]")) {
                help.set_text_content(Some(if target == 1 {
                    "ส่งคำสั่งแล้ว · รอ ESP32 ยืนยัน"
                } else {
                    "บันทึกคำสั่งปิดแล้ว · รอ ESP32 ยืนยัน"
                }));
            }
            refresh_telemetry(app, state, false).await;
        }
        Err(err) => {
            if err.status == 401 {
                logout(app);
                return;
            }
            {
                let mut s = state.borrow_mut();
                s.pending_commands.remove(&relay);
                if let Some(ref mut latest) = s.latest_response {
                    if relay == "relay1" {
                        latest.desired.relay1 = prev_desired;
                    } else {
                        latest.desired.relay2 = prev_desired;
                    }
                }
                let online = s.telemetry_online;
                render_relay_controls(&mut s, online);
            }
            if let Some(help) = qs(&format!("[data-relay-help=\"{relay}\"]")) {
                help.set_text_content(Some(&err.message));
            }
        }
    }
}

fn set_ai_modal_status(message: &str, kind: &str) {
    if let Some(el) = qs("[data-ai-command-status]") {
        el.set_text_content(Some(message));
        set_attr(&el, "data-kind", kind);
    }
}

fn open_ai_modal() {
    if let Some(modal) = qs("[data-ai-modal]") {
        set_hidden(&modal, false);
        if let Some(input) = qs("[data-ai-command-input]") {
            if let Ok(html_el) = input.dyn_into::<HtmlElement>() {
                let _ = html_el.focus();
            }
        }
    }
}

fn close_ai_modal() {
    if let Some(modal) = qs("[data-ai-modal]") {
        set_hidden(&modal, true);
    }
}

async fn submit_ai_command(
    app: Rc<RefCell<AppState>>,
    state: Rc<RefCell<DashboardState>>,
    text: String,
) {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        set_ai_modal_status("กรุณาพิมพ์คำสั่งก่อนกดส่ง", "error");
        return;
    }

    let submit_btn = qs("[data-ai-command-submit]");
    if let Some(ref btn) = submit_btn {
        set_button_disabled(btn, true);
    }
    set_ai_modal_status("AI กำลังแปลงคำสั่งภาษาคนเป็นคำสั่งระบบ...", "info");

    let body = AiCommandPostBody { text: trimmed };
    match api_fetch::<AiCommandPostResp, AiCommandPostBody>(
        "/api/ai/command",
        "POST",
        Some(&body),
        true,
        &[],
        20_000,
    )
    .await
    {
        Ok(res) => {
            if let Some(data) = res.data {
                let summary = data
                    .summary_th
                    .unwrap_or_else(|| "ส่งคำสั่งผ่าน AI สำเร็จแล้ว".to_string());
                set_ai_modal_status(&format!("บันทึกคำสั่งแล้ว · {summary}"), "success");

                if let Some(preview) = qs("[data-ai-command-json]") {
                    if let Some(ref cmd) = data.command {
                        if let Ok(pretty) = serde_json::to_string_pretty(cmd) {
                            preview.set_text_content(Some(&pretty));
                            set_hidden(&preview, false);
                        }
                    }
                }

                {
                    let mut s = state.borrow_mut();
                    if let Some(ref mut latest) = s.latest_response {
                        if let Some(eff) = data.effective_relay1 {
                            latest.desired.relay1 = eff;
                        }
                        if let Some(plan) = data.plan {
                            latest.pump_plan = Some(plan);
                        }
                        cache_telemetry(latest);
                    }
                    s.pending_commands.insert("relay1".to_string(), Date::now());
                    let online = s.telemetry_online;
                    render_relay_controls(&mut s, online);
                }
                refresh_telemetry(app, state, false).await;
            }
        }
        Err(err) => {
            if err.status == 401 {
                close_ai_modal();
                logout(app);
                return;
            }
            set_ai_modal_status(&err.message, "error");
        }
    }

    if let Some(ref btn) = submit_btn {
        set_button_disabled(btn, false);
    }
}

fn bind_dashboard_events(app: &Rc<RefCell<AppState>>, state: &Rc<RefCell<DashboardState>>) {
    if let Some(relay_card) = qs(".relay-card") {
        let app_c = app.clone();
        let st = state.clone();
        let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            let Some(target_el) = evt.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            if let Ok(Some(open_btn)) = target_el.closest("[data-action=\"open-ai-command\"]") {
                if !open_btn
                    .dyn_ref::<web_sys::HtmlButtonElement>()
                    .is_some_and(|b| b.disabled())
                {
                    open_ai_modal();
                }
                return;
            }
            let Ok(Some(btn)) = target_el.closest("[data-relay-id][data-relay-action]") else {
                return;
            };
            if btn
                .dyn_ref::<web_sys::HtmlButtonElement>()
                .is_some_and(|b| b.disabled())
            {
                return;
            }
            let Some(relay_id) = btn.get_attribute("data-relay-id") else {
                return;
            };
            let next_target = match btn.get_attribute("data-relay-action").as_deref() {
                Some("1") => 1,
                Some("0") => 0,
                _ => return,
            };
            let app2 = app_c.clone();
            let st2 = st.clone();
            spawn_local(async move {
                set_relay(app2, st2, relay_id, next_target).await;
            });
        });
        let _ = relay_card.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    if let Some(modal) = qs("[data-ai-modal]") {
        let modal_click_el = modal.clone();
        let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            let Some(target_el) = evt.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            if target_el.is_same_node(Some(modal_click_el.as_ref()))
                || target_el
                    .closest("[data-action=\"close-ai-command\"]")
                    .ok()
                    .flatten()
                    .is_some()
            {
                close_ai_modal();
                return;
            }
            if let Ok(Some(chip)) = target_el.closest("[data-ai-example]") {
                if let Some(example) = chip.get_attribute("data-ai-example") {
                    if let Some(input) = qs("[data-ai-command-input]") {
                        set_input_value(&input, &example);
                        if let Ok(html_el) = input.dyn_into::<HtmlElement>() {
                            let _ = html_el.focus();
                        }
                    }
                }
            }
        });
        let _ = modal.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();

        let key_cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            let key = Reflect::get(&evt, &JsValue::from_str("key"))
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            if key == "Escape" {
                close_ai_modal();
            }
        });
        let _ = doc().add_event_listener_with_callback("keydown", key_cb.as_ref().unchecked_ref());
        key_cb.forget();
    }

    if let Some(ai_form) = qs("[data-ai-command-form]") {
        let app_c = app.clone();
        let st = state.clone();
        let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            evt.prevent_default();
            let text = qs("[data-ai-command-input]")
                .map(|el| get_input_value(&el))
                .unwrap_or_default();
            let app2 = app_c.clone();
            let st2 = st.clone();
            spawn_local(async move {
                submit_ai_command(app2, st2, text).await;
            });
        });
        let _ = ai_form.add_event_listener_with_callback("submit", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    if let Some(retry_btn) = qs("[data-action=\"retry-telemetry\"]") {
        let app_c = app.clone();
        let st = state.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            let app2 = app_c.clone();
            let st2 = st.clone();
            spawn_local(async move {
                refresh_telemetry(app2, st2, true).await;
            });
        });
        let _ = retry_btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    if let Some(mobile_chips) = qs("[data-history-mobile]") {
        let st = state.clone();
        let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            let Some(target_el) = evt.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            let Ok(Some(chip)) = target_el.closest("[data-history-metric]") else {
                return;
            };
            let Some(metric_key) = chip.get_attribute("data-history-metric") else {
                return;
            };
            if find_history_metric(&metric_key).is_none() {
                return;
            }
            for btn in qsa("[data-history-metric]") {
                let pressed = btn.is_same_node(Some(chip.as_ref()));
                set_attr(&btn, "aria-pressed", if pressed { "true" } else { "false" });
            }
            let rows = {
                let mut s = st.borrow_mut();
                s.selected_history_metric = metric_key.clone();
                s.history_rows.clone()
            };
            render_history_chart(&rows, &metric_key, "");
        });
        let _ =
            mobile_chips.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

pub fn start_background_polling(app: Rc<RefCell<AppState>>) {
    let state = app.borrow().dashboard.clone();
    let should_poll = |app_ref: &Rc<RefCell<AppState>>| -> bool {
        app_ref.borrow().active_view == View::Dashboard
            && !doc().hidden()
            && get_token().is_some()
    };

    {
        let app_c = app.clone();
        let st = state.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            if should_poll(&app_c) {
                let app2 = app_c.clone();
                let st2 = st.clone();
                spawn_local(async move {
                    refresh_telemetry(app2, st2, false).await;
                });
            }
        });
        let _ = win().set_interval_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            3_000,
        );
        cb.forget();
    }

    {
        let app_c = app.clone();
        let st = state.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            if should_poll(&app_c) {
                let st2 = st.clone();
                spawn_local(async move {
                    load_history(st2).await;
                });
            }
        });
        let _ = win().set_interval_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            60_000,
        );
        cb.forget();
    }

    {
        let app_c = app.clone();
        let st = state.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            if should_poll(&app_c) {
                let app2 = app_c.clone();
                let st2 = st.clone();
                spawn_local(async move {
                    refresh_telemetry(app2, st2, false).await;
                });
            }
        });
        let _ =
            doc().add_event_listener_with_callback("visibilitychange", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    {
        let app_c = app;
        let st = state;
        let cb = Closure::<dyn FnMut()>::new(move || {
            if should_poll(&app_c) {
                let app2 = app_c.clone();
                let st2 = st.clone();
                spawn_local(async move {
                    refresh_telemetry(app2, st2, true).await;
                });
            }
        });
        let _ = win().add_event_listener_with_callback("online", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

pub fn on_enter_dashboard(app: Rc<RefCell<AppState>>) {
    let (state, already_bound) = {
        let mut st = app.borrow_mut();
        let was_bound = st.dashboard_bound;
        st.dashboard_bound = true;
        (st.dashboard.clone(), was_bound)
    };

    if !already_bound {
        bind_dashboard_events(&app, &state);
    }

    let no_latest = state.borrow().latest_response.is_none();
    if no_latest {
        load_cached_telemetry(&mut state.borrow_mut());
    }

    spawn_local(async move {
        let me_fut = ensure_current_user(&app);
        let settings_fut = load_settings(state.clone());
        let tel_fut = refresh_telemetry(app.clone(), state.clone(), false);

        let no_history = state.borrow().history_rows.is_empty();
        if no_history {
            let (user_opt, _, _, _) =
                join4(me_fut, settings_fut, tel_fut, load_history(state.clone())).await;
            let Some(user) = user_opt else {
                return;
            };
            if user.status != "approved" {
                navigate(app, View::Login, HistoryMode::Replace);
                return;
            }
            let mut s = state.borrow_mut();
            s.current_user = Some(user);
            if s.latest_response.is_some() {
                render_telemetry(&mut s, None, false, false);
            }
        } else {
            let (user_opt, _, _) = join3(me_fut, settings_fut, tel_fut).await;
            let Some(user) = user_opt else {
                return;
            };
            if user.status != "approved" {
                navigate(app, View::Login, HistoryMode::Replace);
                return;
            }
            let mut s = state.borrow_mut();
            s.current_user = Some(user);
            if s.latest_response.is_some() {
                render_telemetry(&mut s, None, false, false);
            }
        }
    });
}
