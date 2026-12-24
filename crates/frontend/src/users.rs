use std::cell::RefCell;
use std::rc::Rc;

use psc_farm_shared::models::PublicUser;
use serde::{Deserialize, Serialize};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event};

use crate::api::{api_fetch, api_get};
use crate::app::{ensure_current_user, logout, AppState};
use crate::dom::{
    clear_children, doc, format_time_th, get_input_value, qs, qs_in, set_attr,
    set_button_disabled, set_input_value, set_select_disabled, win,
};

const PAGE_SIZE: usize = 10;
const ROLES: &[&str] = &["user", "temp_admin", "admin"];
const STATUSES: &[&str] = &["pending", "approved", "blocked", "deleted"];

#[derive(Deserialize)]
struct UsersResp {
    users: Option<Vec<PublicUser>>,
}

#[derive(Serialize)]
struct PatchUserBody {
    role: String,
    status: String,
}

#[derive(Deserialize)]
struct PatchUserResp {
    #[allow(dead_code)]
    success: bool,
}

pub struct UsersState {
    pub current_user_id: i64,
    pub all_users: Vec<PublicUser>,
    pub page_index: usize,
}

impl UsersState {
    pub fn new() -> Self {
        Self {
            current_user_id: 0,
            all_users: Vec::new(),
            page_index: 0,
        }
    }

    pub fn reset(&mut self) {
        self.current_user_id = 0;
        self.all_users.clear();
        self.page_index = 0;
    }
}

fn label_for_option(val: &str) -> &str {
    match val {
        "user" => "ผู้ใช้",
        "temp_admin" => "ผู้ดูแลชั่วคราว",
        "admin" => "ผู้ดูแล",
        "pending" => "รออนุมัติ",
        "approved" => "อนุมัติแล้ว",
        "blocked" => "ระงับ",
        "deleted" => "ลบแล้ว",
        _ => val,
    }
}

fn show_table_message(tbody: &Element, message: &str) {
    clear_children(tbody.as_ref());
    if let (Ok(row), Ok(cell)) = (doc().create_element("tr"), doc().create_element("td")) {
        set_attr(&cell, "colspan", "5");
        cell.set_class_name("empty-state");
        cell.set_text_content(Some(message));
        let _ = row.append_child(cell.as_ref());
        let _ = tbody.append_child(row.as_ref());
    }
}

fn set_users_status(message: &str, status: &str) {
    if let Some(badge) = qs("[data-view=\"users\"] .panel-heading .access-badge") {
        badge.set_text_content(Some(message));
        set_attr(&badge, "data-status", status);
    }
}

fn make_select(values: &[&str], selected: &str, label: &str) -> Option<Element> {
    let select = doc().create_element("select").ok()?;
    set_attr(&select, "aria-label", label);
    for val in values {
        if let Ok(opt) = doc().create_element("option") {
            set_attr(&opt, "value", val);
            opt.set_text_content(Some(label_for_option(val)));
            let _ = select.append_child(opt.as_ref());
        }
    }
    set_input_value(&select, selected);
    Some(select)
}

fn render_users(tbody: &Element, users: &[PublicUser], current_user_id: i64) {
    clear_children(tbody.as_ref());
    if users.is_empty() {
        show_table_message(tbody, "ยังไม่มีบัญชีผู้ใช้");
        return;
    }

    for user in users {
        let Ok(row) = doc().create_element("tr") else {
            continue;
        };
        set_attr(&row, "data-user-id", &user.id.to_string());
        let is_self = user.id == current_user_id;

        if let Ok(id_cell) = doc().create_element("td") {
            if let Ok(identity) = doc().create_element("div") {
                identity.set_class_name("user-cell");
                if let Ok(avatar) = doc().create_element("span") {
                    avatar.set_class_name("user-avatar");
                    let src = if user.name.trim().is_empty() {
                        user.email.as_str()
                    } else {
                        user.name.as_str()
                    };
                    let initial = src
                        .trim()
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string();
                    avatar.set_text_content(Some(&initial));
                    let _ = identity.append_child(avatar.as_ref());
                }
                if let Ok(copy) = doc().create_element("span") {
                    copy.set_class_name("user-copy");
                    if let Ok(name_el) = doc().create_element("strong") {
                        name_el.set_text_content(Some(if user.name.is_empty() {
                            "ไม่มีชื่อแสดงผล"
                        } else {
                            &user.name
                        }));
                        let _ = copy.append_child(name_el.as_ref());
                    }
                    if let Ok(email_el) = doc().create_element("small") {
                        email_el.set_text_content(Some(if user.email.is_empty() {
                            "-"
                        } else {
                            &user.email
                        }));
                        let _ = copy.append_child(email_el.as_ref());
                    }
                    let _ = identity.append_child(copy.as_ref());
                }
                let _ = id_cell.append_child(identity.as_ref());
            }
            let _ = row.append_child(id_cell.as_ref());
        }

        if let Ok(role_cell) = doc().create_element("td") {
            set_attr(&role_cell, "data-label", "บทบาท");
            if let Some(sel) = make_select(ROLES, &user.role, &format!("บทบาท {}", user.email)) {
                set_attr(&sel, "data-field", "role");
                set_select_disabled(&sel, is_self);
                let _ = role_cell.append_child(sel.as_ref());
            }
            let _ = row.append_child(role_cell.as_ref());
        }

        if let Ok(status_cell) = doc().create_element("td") {
            set_attr(&status_cell, "data-label", "สถานะ");
            if let Some(sel) =
                make_select(STATUSES, &user.status, &format!("สถานะ {}", user.email))
            {
                set_attr(&sel, "data-field", "status");
                set_select_disabled(&sel, is_self);
                let _ = status_cell.append_child(sel.as_ref());
            }
            let _ = row.append_child(status_cell.as_ref());
        }

        if let Ok(created_cell) = doc().create_element("td") {
            set_attr(&created_cell, "data-label", "สร้างเมื่อ");
            created_cell.set_text_content(Some(&format_time_th(user.created_at.as_deref())));
            let _ = row.append_child(created_cell.as_ref());
        }

        if let Ok(action_cell) = doc().create_element("td") {
            set_attr(&action_cell, "data-label", "การจัดการ");
            if let Ok(save_btn) = doc().create_element("button") {
                save_btn.set_class_name("button-secondary user-save");
                set_attr(&save_btn, "type", "button");
                save_btn.set_text_content(Some(if is_self { "บัญชีปัจจุบัน" } else { "บันทึก" }));
                set_button_disabled(&save_btn, is_self);
                let _ = action_cell.append_child(save_btn.as_ref());
            }
            let _ = row.append_child(action_cell.as_ref());
        }

        let _ = tbody.append_child(row.as_ref());
    }
}

fn render_pager(state: &Rc<RefCell<UsersState>>, total: usize) {
    let Some(pager) = qs("[data-users-pager]") else {
        return;
    };
    clear_children(pager.as_ref());
    if total == 0 {
        return;
    }

    let page_count = (total + PAGE_SIZE - 1) / PAGE_SIZE;
    let current_page = state.borrow().page_index;
    let start = current_page * PAGE_SIZE + 1;
    let end = (start + PAGE_SIZE - 1).min(total);

    if let Ok(summary) = doc().create_element("span") {
        summary.set_text_content(Some(&format!("แสดง {start}–{end} จาก {total} บัญชี")));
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
            update_users_view(&st);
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
            update_users_view(&st);
        });
        let _ = next.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
        let _ = pager.append_child(next.as_ref());
    }
}

fn update_users_view(state: &Rc<RefCell<UsersState>>) {
    let Some(tbody) = qs("[data-user-rows]") else {
        return;
    };
    let query = qs("[data-user-search]")
        .map(|el| get_input_value(&el).trim().to_lowercase())
        .unwrap_or_default();

    let (slice, filtered_len, total_len, self_id) = {
        let mut s = state.borrow_mut();
        let filtered: Vec<PublicUser> = s
            .all_users
            .iter()
            .filter(|u| {
                if query.is_empty() {
                    return true;
                }
                [u.name.as_str(), u.email.as_str(), u.role.as_str(), u.status.as_str()]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        let filtered_len = filtered.len();
        let max_page = if filtered_len == 0 {
            0
        } else {
            (filtered_len - 1) / PAGE_SIZE
        };
        if s.page_index > max_page {
            s.page_index = max_page;
        }
        let start = s.page_index * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(filtered_len);
        (
            filtered[start..end].to_vec(),
            filtered_len,
            s.all_users.len(),
            s.current_user_id,
        )
    };

    render_users(&tbody, &slice, self_id);
    render_pager(state, filtered_len);
    let badge_text = if query.is_empty() {
        format!("{total_len} บัญชี")
    } else {
        format!("{filtered_len} จาก {total_len} บัญชี")
    };
    set_users_status(
        &badge_text,
        if filtered_len > 0 { "ready" } else { "pending" },
    );
}

async fn load_users(app: Rc<RefCell<AppState>>, state: Rc<RefCell<UsersState>>) {
    let Some(tbody) = qs("[data-user-rows]") else {
        return;
    };
    match api_get::<UsersResp>("/api/users", true, &[], 12_000).await {
        Ok(res) => {
            let users = res.data.and_then(|d| d.users).unwrap_or_default();
            {
                let mut s = state.borrow_mut();
                s.all_users = users;
                s.page_index = 0;
            }
            update_users_view(&state);
        }
        Err(err) => {
            if err.status == 401 {
                logout(app);
                return;
            }
            let forbidden = err.status == 403;
            set_users_status(
                if forbidden { "จำกัดสิทธิ์" } else { "โหลดไม่สำเร็จ" },
                if forbidden { "blocked" } else { "error" },
            );
            show_table_message(
                &tbody,
                if forbidden {
                    "หน้านี้สำหรับผู้ดูแลระบบที่ได้รับอนุมัติเท่านั้น"
                } else {
                    &err.message
                },
            );
        }
    }
}

fn bind_users_handlers(app: Rc<RefCell<AppState>>, tbody: &Element, state: Rc<RefCell<UsersState>>) {
    {
        let st = state.clone();
        let app_clone = app.clone();
        let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            let Some(target_el) = evt.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            let Ok(Some(button)) = target_el.closest(".user-save") else {
                return;
            };
            let Ok(Some(row)) = button.closest("tr[data-user-id]") else {
                return;
            };
            let Some(user_id) = row.get_attribute("data-user-id") else {
                return;
            };
            let role = qs_in(&row, "[data-field=\"role\"]")
                .map(|el| get_input_value(&el))
                .unwrap_or_default();
            let status = qs_in(&row, "[data-field=\"status\"]")
                .map(|el| get_input_value(&el))
                .unwrap_or_default();

            set_button_disabled(&button, true);
            button.set_text_content(Some("กำลังบันทึก..."));
            let st2 = st.clone();
            let app2 = app_clone.clone();
            spawn_local(async move {
                let path = format!("/api/users/{user_id}");
                let body = PatchUserBody { role, status };
                match api_fetch::<PatchUserResp, PatchUserBody>(
                    &path,
                    "PATCH",
                    Some(&body),
                    true,
                    &[],
                    12_000,
                )
                .await
                {
                    Ok(_) => load_users(app2, st2).await,
                    Err(err) => {
                        set_button_disabled(&button, false);
                        button.set_text_content(Some("ลองอีกครั้ง"));
                        let _ = win().alert_with_message(&err.message);
                    }
                }
            });
        });
        let _ = tbody.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    if let Some(search) = qs("[data-user-search]") {
        let st = state;
        let cb = Closure::<dyn FnMut()>::new(move || {
            st.borrow_mut().page_index = 0;
            update_users_view(&st);
        });
        let _ = search.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

pub fn on_enter_users(app: Rc<RefCell<AppState>>) {
    let (state, already_bound) = {
        let mut st = app.borrow_mut();
        let was_bound = st.users_bound;
        st.users_bound = true;
        (st.users.clone(), was_bound)
    };

    let Some(tbody) = qs("[data-user-rows]") else {
        return;
    };
    if !already_bound {
        bind_users_handlers(app.clone(), &tbody, state.clone());
    }

    spawn_local(async move {
        let Some(user) = ensure_current_user(&app).await else {
            return;
        };
        if user.status != "approved" || (user.role != "admin" && user.role != "temp_admin") {
            set_users_status("จำกัดสิทธิ์", "blocked");
            show_table_message(&tbody, "หน้านี้สำหรับผู้ดูแลระบบที่ได้รับอนุมัติเท่านั้น");
            return;
        }
        state.borrow_mut().current_user_id = user.id;
        load_users(app, state).await;
    });
}
