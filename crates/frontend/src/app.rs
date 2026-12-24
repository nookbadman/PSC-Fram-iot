use std::cell::RefCell;
use std::rc::Rc;

use psc_farm_shared::models::PublicUser;
use serde::Deserialize;
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::spawn_local;
use web_sys::Event;

use crate::api::{api_get, clear_session, get_cached_user, get_token};
use crate::dashboard::DashboardState;
use crate::dom::{
    dispatch_spa_route, doc, location, qs, qsa, set_hidden, update_browser_history, win,
};
use crate::logs::LogsState;
use crate::users::UsersState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Dashboard,
    Users,
    Logs,
    Settings,
    Login,
}

impl View {
    pub fn from_path(path: &str) -> Self {
        let trimmed = path.trim_end_matches('/');
        let normalized = if trimmed.is_empty() { "/" } else { trimmed };
        match normalized.to_ascii_lowercase().as_str() {
            "/" | "/index.html" => View::Dashboard,
            "/users" | "/users.html" => View::Users,
            "/logs" | "/logs.html" => View::Logs,
            "/settings" | "/settings.html" => View::Settings,
            "/login" | "/login.html" => View::Login,
            _ => View::Dashboard,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "dashboard" => Some(View::Dashboard),
            "users" => Some(View::Users),
            "logs" => Some(View::Logs),
            "settings" => Some(View::Settings),
            "login" => Some(View::Login),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            View::Dashboard => "dashboard",
            View::Users => "users",
            View::Logs => "logs",
            View::Settings => "settings",
            View::Login => "login",
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            View::Dashboard => "/",
            View::Users => "/users",
            View::Logs => "/logs",
            View::Settings => "/settings",
            View::Login => "/login",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            View::Dashboard => "PSC Farm | ภาพรวม",
            View::Users => "PSC Farm | ผู้ใช้งาน",
            View::Logs => "PSC Farm | ประวัติระบบ",
            View::Settings => "PSC Farm | ตั้งค่าระบบ",
            View::Login => "เข้าสู่ระบบ — PSC Farm",
        }
    }
}

#[derive(Deserialize)]
struct MeResp {
    user: Option<PublicUser>,
}

pub struct AppState {
    pub active_view: View,
    pub current_user: Option<PublicUser>,
    pub config_client_id: Option<String>,
    pub google_button_rendered: bool,
    pub dashboard_bound: bool,
    pub users_bound: bool,
    pub logs_bound: bool,
    pub settings_bound: bool,
    pub dashboard: Rc<RefCell<DashboardState>>,
    pub users: Rc<RefCell<UsersState>>,
    pub logs: Rc<RefCell<LogsState>>,
}

impl AppState {
    pub fn new(initial_view: View) -> Self {
        Self {
            active_view: initial_view,
            current_user: get_cached_user(),
            config_client_id: None,
            google_button_rendered: false,
            dashboard_bound: false,
            users_bound: false,
            logs_bound: false,
            settings_bound: false,
            dashboard: Rc::new(RefCell::new(DashboardState::new())),
            users: Rc::new(RefCell::new(UsersState::new())),
            logs: Rc::new(RefCell::new(LogsState::new())),
        }
    }

    pub fn is_admin(&self) -> bool {
        self.current_user
            .as_ref()
            .is_some_and(|u| u.role == "admin" || u.role == "temp_admin")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryMode {
    Push,
    Replace,
    None,
}

fn sync_shell_dom(view: View, is_admin: bool) {
    let page = view.name();
    doc().set_title(view.title());

    if let Some(body) = doc().body() {
        let class_name = match view {
            View::Dashboard => "dashboard-page",
            View::Login => "login-page",
            _ => "",
        };
        body.set_class_name(class_name);
    }

    if let Some(header) = qs("[data-shell-header]") {
        set_hidden(&header, view == View::Login);
    }
    if let Some(footer) = qs("[data-shell-footer]") {
        set_hidden(&footer, view != View::Settings);
    }
    if let Some(admin_link) = qs("[data-admin-link]") {
        set_hidden(&admin_link, !is_admin);
    }

    for view_el in qsa("[data-view]") {
        let is_target = view_el.get_attribute("data-view").as_deref() == Some(page);
        set_hidden(&view_el, !is_target);
    }

    for link in qsa(".primary-nav a[data-nav]") {
        if link.get_attribute("data-nav").as_deref() == Some(page) {
            let _ = link.set_attribute("aria-current", "page");
        } else {
            let _ = link.remove_attribute("aria-current");
        }
    }

    dispatch_spa_route(page, is_admin);
}

pub fn navigate(app: Rc<RefCell<AppState>>, requested: View, history_mode: HistoryMode) {
    let has_token = get_token().is_some();
    let target = if requested != View::Login && !has_token {
        View::Login
    } else {
        requested
    };

    let (is_admin, auth_redirected) = {
        let mut st = app.borrow_mut();
        st.active_view = target;
        (st.is_admin(), target != requested)
    };

    match history_mode {
        HistoryMode::Push => update_browser_history(target.path(), auth_redirected),
        HistoryMode::Replace => update_browser_history(target.path(), true),
        HistoryMode::None => {
            if auth_redirected {
                update_browser_history(target.path(), true);
            }
        }
    }

    sync_shell_dom(target, is_admin);

    match target {
        View::Login => crate::auth::on_enter_login(app),
        View::Dashboard => crate::dashboard::on_enter_dashboard(app),
        View::Users => crate::users::on_enter_users(app),
        View::Logs => crate::logs::on_enter_logs(app),
        View::Settings => crate::settings::on_enter_settings(app),
    }
}

pub fn logout(app: Rc<RefCell<AppState>>) {
    clear_session();
    {
        let mut st = app.borrow_mut();
        st.current_user = None;
        st.dashboard.borrow_mut().reset_session_data();
        st.users.borrow_mut().reset();
        st.logs.borrow_mut().reset();
    }
    navigate(app, View::Login, HistoryMode::Push);
}

pub async fn ensure_current_user(app: &Rc<RefCell<AppState>>) -> Option<PublicUser> {
    let existing = app.borrow().current_user.clone();
    if let Some(existing) = existing {
        return Some(existing);
    }
    match api_get::<MeResp>("/api/me", true, &[], 12_000).await {
        Ok(res) => {
            let user = res.data.and_then(|d| d.user);
            if let Some(ref u) = user {
                let mut st = app.borrow_mut();
                st.current_user = Some(u.clone());
                let active_name = st.active_view.name();
                let is_admin = st.is_admin();
                drop(st);
                if let Some(admin_link) = qs("[data-admin-link]") {
                    set_hidden(&admin_link, !is_admin);
                }
                dispatch_spa_route(active_name, is_admin);
            }
            user
        }
        Err(err) => {
            if err.status == 401 {
                logout(app.clone());
            }
            None
        }
    }
}

fn bind_global_navigation(app: &Rc<RefCell<AppState>>) {
    for link in qsa("[data-nav]") {
        let app_clone = app.clone();
        let link_el = link.clone();
        let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
            evt.prevent_default();
            if let Some(name) = link_el.get_attribute("data-nav") {
                if let Some(view) = View::from_name(&name) {
                    navigate(app_clone.clone(), view, HistoryMode::Push);
                }
            }
        });
        let _ = link.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    for button in qsa("[data-action=\"logout\"]") {
        let app_clone = app.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            logout(app_clone.clone());
        });
        let _ = button.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    {
        let app_clone = app.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            let path = location().pathname().unwrap_or_else(|_| "/".to_string());
            let view = View::from_path(&path);
            navigate(app_clone.clone(), view, HistoryMode::None);
        });
        let _ = win().add_event_listener_with_callback("popstate", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

pub fn boot_app() {
    let initial_path = location().pathname().unwrap_or_else(|_| "/".to_string());
    let initial_view = if get_token().is_some() {
        View::from_path(&initial_path)
    } else {
        View::Login
    };

    let app = Rc::new(RefCell::new(AppState::new(initial_view)));
    bind_global_navigation(&app);
    crate::dashboard::start_background_polling(app.clone());

    let replace_url = View::from_path(&initial_path) != initial_view
        || initial_path.ends_with(".html");
    navigate(
        app.clone(),
        initial_view,
        if replace_url {
            HistoryMode::Replace
        } else {
            HistoryMode::None
        },
    );

    if get_token().is_some() {
        let app_clone = app.clone();
        spawn_local(async move {
            let _ = ensure_current_user(&app_clone).await;
        });
    }
}
