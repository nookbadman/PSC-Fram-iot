use std::cell::RefCell;
use std::rc::Rc;

use psc_farm_shared::models::LogEntry;
use serde::Deserialize;
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::spawn_local;
use web_sys::Element;

use crate::api::api_get;
use crate::app::{ensure_current_user, logout, navigate, AppState, HistoryMode, View};
use crate::dom::{
    clear_children, doc, format_time_th, get_input_value, qs, set_attr, set_button_disabled,
};

const PAGE_SIZE: usize = 15;

#[derive(Deserialize)]
struct LogsResp {
    logs: Option<Vec<LogEntry>>,
}

pub struct LogsState {
    pub all_logs: Vec<LogEntry>,
    pub page_index: usize,
}

impl LogsState {
    pub fn new() -> Self {
        Self {
            all_logs: Vec::new(),
            page_index: 0,
        }
    }

    pub fn reset(&mut self) {
        self.all_logs.clear();
        self.page_index = 0;
    }
}

fn category_label(raw: &str) -> &str {
    match raw.to_ascii_lowercase().as_str() {
        "system" => "ระบบ",
        "auth" => "การเข้าสู่ระบบ",
        "relay" => "ควบคุมปั๊มน้ำ",
        "settings" => "ตั้งค่า",
        "users" => "ผู้ใช้งาน",
        _ => {
            if raw.is_empty() {
                "ระบบ"
            } else {
                raw
            }
        }
    }
}

fn render_log_rows(tbody: &Element, logs: &[&LogEntry], empty_message: &str) {
    clear_children(tbody.as_ref());
    if logs.is_empty() {
        if let (Ok(row), Ok(cell)) = (doc().create_element("tr"), doc().create_element("td")) {
            set_attr(&cell, "colspan", "3");
            cell.set_class_name("empty-state");
            cell.set_text_content(Some(empty_message));
            let _ = row.append_child(cell.as_ref());
            let _ = tbody.append_child(row.as_ref());
        }
        return;
    }

    for log in logs {
        let Ok(row) = doc().create_element("tr") else {
            continue;
        };
        let Ok(cat_td) = doc().create_element("td") else {
            continue;
        };
        set_attr(&cat_td, "data-label", "ประเภท");
        cat_td.set_class_name("event-category");
        cat_td.set_text_content(Some(category_label(&log.category)));

        let Ok(act_td) = doc().create_element("td") else {
            continue;
        };
        set_attr(&act_td, "data-label", "กิจกรรม");
        act_td.set_text_content(Some(if log.action.is_empty() { "-" } else { &log.action }));

        let Ok(time_td) = doc().create_element("td") else {
            continue;
        };
        set_attr(&time_td, "data-label", "เวลา");
        if let Ok(time_el) = doc().create_element("time") {
            set_attr(&time_el, "datetime", &log.timestamp);
            let display_time = if log.time.is_empty() {
                format_time_th(Some(&log.timestamp))
            } else {
                log.time.clone()
            };
            time_el.set_text_content(Some(&display_time));
            let _ = time_td.append_child(time_el.as_ref());
        }

        let _ = row.append_child(cat_td.as_ref());
        let _ = row.append_child(act_td.as_ref());
        let _ = row.append_child(time_td.as_ref());
        let _ = tbody.append_child(row.as_ref());
    }
}

fn render_pager(state: &Rc<RefCell<LogsState>>, total: usize) {
    let Some(pager) = qs("[data-logs-pager]") else {
        return;
    };
    clear_children(pager.as_ref());
    if total == 0 {
        return;
    }

    let page_count = (total + PAGE_SIZE - 1) / PAGE_SIZE;
    let current_page = state.borrow().page_index;

    if let Ok(summary) = doc().create_element("span") {
        summary.set_text_content(Some(&format!(
            "หน้า {} จาก {page_count} · {total} รายการ",
            current_page + 1
        )));
        let _ = pager.append_child(summary.as_ref());
    }

    if let Ok(prev) = doc().create_element("button") {
        set_attr(&prev, "type", "button");
        prev.set_text_content(Some("ก่อนหน้า"));
        set_button_disabled(&prev, current_page == 0);
        let st = state.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            {
                let mut s = st.borrow_mut();
                if s.page_index > 0 {
                    s.page_index -= 1;
                }
            }
            update_logs_view(&st);
        });
        let _ = prev.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
        let _ = pager.append_child(prev.as_ref());
    }

    if let Ok(next) = doc().create_element("button") {
        set_attr(&next, "type", "button");
        next.set_text_content(Some("ถัดไป"));
        set_button_disabled(&next, current_page + 1 >= page_count);
        let st = state.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            {
                let mut s = st.borrow_mut();
                s.page_index += 1;
            }
            update_logs_view(&st);
        });
        let _ = next.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
        let _ = pager.append_child(next.as_ref());
    }
}

fn update_logs_view(state: &Rc<RefCell<LogsState>>) {
    let Some(tbody) = qs("[data-log-rows]") else {
        return;
    };
    let query = qs("[data-log-search]")
        .map(|el| get_input_value(&el).trim().to_lowercase())
        .unwrap_or_default();

    let (page_slice, total) = {
        let mut s = state.borrow_mut();
        let filtered: Vec<LogEntry> = s
            .all_logs
            .iter()
            .filter(|log| {
                if query.is_empty() {
                    return true;
                }
                [
                    log.category.as_str(),
                    log.action.as_str(),
                    log.time.as_str(),
                    log.timestamp.as_str(),
                ]
                .iter()
                .any(|v| v.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();

        let total = filtered.len();
        let max_page = if total == 0 {
            0
        } else {
            (total - 1) / PAGE_SIZE
        };
        if s.page_index > max_page {
            s.page_index = max_page;
        }
        let start = s.page_index * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(total);
        (filtered[start..end].to_vec(), total)
    };
    let refs: Vec<&LogEntry> = page_slice.iter().collect();
    render_log_rows(&tbody, &refs, "ยังไม่มีรายการกิจกรรม");
    render_pager(state, total);
}

pub fn on_enter_logs(app: Rc<RefCell<AppState>>) {
    let (state, already_bound) = {
        let mut st = app.borrow_mut();
        let was_bound = st.logs_bound;
        st.logs_bound = true;
        (st.logs.clone(), was_bound)
    };

    let Some(tbody) = qs("[data-log-rows]") else {
        return;
    };
    if !already_bound {
        if let Some(search) = qs("[data-log-search]") {
            let st = state.clone();
            let cb = Closure::<dyn FnMut()>::new(move || {
                st.borrow_mut().page_index = 0;
                update_logs_view(&st);
            });
            let _ = search.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref());
            cb.forget();
        }
    }

    spawn_local(async move {
        let Some(user) = ensure_current_user(&app).await else {
            return;
        };
        if user.status != "approved" {
            navigate(app, View::Login, HistoryMode::Replace);
            return;
        }
        match api_get::<LogsResp>("/api/logs?limit=200", true, &[], 12_000).await {
            Ok(logs_res) => {
                let logs = logs_res.data.and_then(|d| d.logs).unwrap_or_default();
                state.borrow_mut().all_logs = logs;
                update_logs_view(&state);
            }
            Err(err) => {
                if err.status == 401 {
                    logout(app);
                    return;
                }
                let msg = if err.status == 403 {
                    "ต้องได้รับอนุมัติเพื่อดูประวัติระบบ"
                } else {
                    "โหลดประวัติระบบไม่สำเร็จ"
                };
                render_log_rows(&tbody, &[], msg);
                render_pager(&state, 0);
            }
        }
    });
}
