use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Function, Object, Reflect};
use psc_farm_shared::models::PublicUser;
use serde::{Deserialize, Serialize};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::Element;

use crate::api::{api_fetch, api_get, clear_session, get_token, save_session, ApiError};
use crate::app::{navigate, AppState, HistoryMode, View};
use crate::dom::{qs, set_attr, win};

#[derive(Deserialize)]
struct ConfigResp {
    #[serde(rename = "googleClientId")]
    google_client_id: Option<String>,
}

#[derive(Deserialize)]
struct UserResp {
    user: Option<PublicUser>,
}

#[derive(Serialize)]
struct AuthGoogleBody {
    credential: String,
}

fn show_message(message: &str, kind: &str) {
    let Some(node) = qs("#login-message") else {
        return;
    };
    node.set_text_content(Some(message));
    set_attr(&node, "data-kind", kind);
    if let Ok(Some(note)) = node.closest(".login-trust-note") {
        set_attr(&note, "data-kind", kind);
    }
}

fn google_accounts_id() -> Option<JsValue> {
    let w: JsValue = win().into();
    let google = Reflect::get(&w, &JsValue::from_str("google")).ok()?;
    if google.is_undefined() || google.is_null() {
        return None;
    }
    let accounts = Reflect::get(&google, &JsValue::from_str("accounts")).ok()?;
    if accounts.is_undefined() || accounts.is_null() {
        return None;
    }
    let id = Reflect::get(&accounts, &JsValue::from_str("id")).ok()?;
    if id.is_undefined() || id.is_null() {
        None
    } else {
        Some(id)
    }
}

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let cb = Closure::once(move || {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        });
        let _ = win().set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            ms,
        );
        cb.forget();
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

async fn wait_for_google_identity() -> Result<JsValue, String> {
    if let Some(id) = google_accounts_id() {
        return Ok(id);
    }
    if qs("script[src=\"https://accounts.google.com/gsi/client\"]").is_none() {
        return Err("ไม่พบ Google Identity Services script".to_string());
    }

    for _ in 0..240 {
        sleep_ms(50).await;
        if let Some(id) = google_accounts_id() {
            return Ok(id);
        }
    }

    Err("Google Identity Services โหลดไม่สำเร็จ".to_string())
}

async fn handle_credential(app: Rc<RefCell<AppState>>, response: JsValue) {
    let credential = Reflect::get(&response, &JsValue::from_str("credential"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    if credential.is_empty() {
        show_message("Google ไม่ได้ส่งข้อมูลยืนยันตัวตนกลับมา", "error");
        return;
    }

    show_message("กำลังตรวจสอบบัญชีกับระบบฟาร์ม...", "info");
    let body = AuthGoogleBody {
        credential: credential.clone(),
    };
    match api_fetch::<UserResp, AuthGoogleBody>(
        "/api/auth/google",
        "POST",
        Some(&body),
        false,
        &[],
        12_000,
    )
    .await
    {
        Ok(res) => {
            if let Some(user) = res.data.and_then(|d| d.user) {
                save_session(&credential, &user);
                app.borrow_mut().current_user = Some(user.clone());
                if user.status == "approved" {
                    show_message("เข้าสู่ระบบสำเร็จ กำลังเปิดหน้าภาพรวม", "success");
                    navigate(app, View::Dashboard, HistoryMode::Push);
                    return;
                }
                let email = if user.email.is_empty() {
                    "นี้".to_string()
                } else {
                    user.email
                };
                show_message(&format!("บัญชี {email} อยู่ระหว่างรอผู้ดูแลอนุมัติ"), "error");
            } else {
                show_message("เข้าสู่ระบบไม่สำเร็จ กรุณาลองอีกครั้ง", "error");
            }
        }
        Err(err) => {
            show_message(&err.message, "error");
        }
    }
}

fn render_google_button(
    app: Rc<RefCell<AppState>>,
    gis_id: &JsValue,
    client_id: &str,
    button_node: &Element,
) -> Result<(), String> {
    let callback = Closure::<dyn FnMut(JsValue)>::new(move |resp: JsValue| {
        let app_clone = app.clone();
        spawn_local(async move {
            handle_credential(app_clone, resp).await;
        });
    });

    let init_opts = Object::new();
    let _ = Reflect::set(
        &init_opts,
        &JsValue::from_str("client_id"),
        &JsValue::from_str(client_id),
    );
    let _ = Reflect::set(&init_opts, &JsValue::from_str("callback"), callback.as_ref());
    let _ = Reflect::set(&init_opts, &JsValue::from_str("auto_select"), &JsValue::FALSE);
    let _ = Reflect::set(
        &init_opts,
        &JsValue::from_str("cancel_on_tap_outside"),
        &JsValue::TRUE,
    );
    callback.forget();

    let init_fn = Reflect::get(gis_id, &JsValue::from_str("initialize"))
        .map_err(|_| "GIS initialize missing".to_string())?
        .dyn_into::<Function>()
        .map_err(|_| "GIS initialize invalid".to_string())?;
    init_fn
        .call1(gis_id, &init_opts)
        .map_err(|_| "GIS initialize failed".to_string())?;

    let width = button_node.client_width().clamp(220, 300);
    let btn_opts = Object::new();
    let _ = Reflect::set(&btn_opts, &JsValue::from_str("type"), &JsValue::from_str("standard"));
    let _ = Reflect::set(&btn_opts, &JsValue::from_str("theme"), &JsValue::from_str("outline"));
    let _ = Reflect::set(&btn_opts, &JsValue::from_str("size"), &JsValue::from_str("large"));
    let _ = Reflect::set(&btn_opts, &JsValue::from_str("shape"), &JsValue::from_str("pill"));
    let _ = Reflect::set(
        &btn_opts,
        &JsValue::from_str("text"),
        &JsValue::from_str("signin_with"),
    );
    let _ = Reflect::set(
        &btn_opts,
        &JsValue::from_str("width"),
        &JsValue::from_f64(width as f64),
    );
    let _ = Reflect::set(&btn_opts, &JsValue::from_str("locale"), &JsValue::from_str("th"));

    let render_fn = Reflect::get(gis_id, &JsValue::from_str("renderButton"))
        .map_err(|_| "GIS renderButton missing".to_string())?
        .dyn_into::<Function>()
        .map_err(|_| "GIS renderButton invalid".to_string())?;
    render_fn
        .call2(gis_id, button_node.as_ref(), &btn_opts)
        .map_err(|_| "GIS renderButton failed".to_string())?;
    Ok(())
}

pub fn on_enter_login(app: Rc<RefCell<AppState>>) {
    spawn_local(async move {
        if get_token().is_some() {
            match api_get::<UserResp>("/api/me", true, &[], 12_000).await {
                Ok(res) => {
                    if let Some(user) = res.data.and_then(|d| d.user) {
                        app.borrow_mut().current_user = Some(user.clone());
                        if user.status == "approved" {
                            navigate(app, View::Dashboard, HistoryMode::Replace);
                            return;
                        }
                        let email = if user.email.is_empty() {
                            "นี้".to_string()
                        } else {
                            user.email
                        };
                        show_message(
                            &format!("บัญชี {email} อยู่ระหว่างรอผู้ดูแลอนุมัติ"),
                            "error",
                        );
                    }
                }
                Err(ApiError { status: 401, .. }) => {
                    clear_session();
                    app.borrow_mut().current_user = None;
                }
                Err(_) => {}
            }
        }

        let already_rendered = app.borrow().google_button_rendered;
        if already_rendered {
            show_message("ลงชื่อเข้าใช้ด้วยบัญชี Google ที่ได้รับอนุมัติ", "info");
            return;
        }

        let cached_client_id = app.borrow().config_client_id.clone();
        let client_id = if let Some(cached) = cached_client_id {
            cached
        } else {
            let config_res = match api_get::<ConfigResp>("/api/config", false, &[], 12_000).await {
                Ok(r) => r,
                Err(err) => {
                    show_message(&err.message, "error");
                    return;
                }
            };
            let cid = config_res
                .data
                .and_then(|c| c.google_client_id)
                .unwrap_or_default();
            if !cid.is_empty() {
                app.borrow_mut().config_client_id = Some(cid.clone());
            }
            cid
        };

        if client_id.is_empty() {
            show_message("ยังไม่ได้ตั้งค่า Google Client ID บน Worker", "error");
            return;
        }

        let Some(btn_el) = qs("#google-signin-button") else {
            show_message("ไม่พบพื้นที่แสดงปุ่ม Google Sign-In", "error");
            return;
        };

        let gis_id = match wait_for_google_identity().await {
            Ok(id) => id,
            Err(msg) => {
                show_message(&msg, "error");
                return;
            }
        };

        if let Err(msg) = render_google_button(app.clone(), &gis_id, &client_id, &btn_el) {
            show_message(&msg, "error");
            return;
        }
        app.borrow_mut().google_button_rendered = true;
        show_message("ลงชื่อเข้าใช้ด้วยบัญชี Google ที่ได้รับอนุมัติ", "info");
    });
}
