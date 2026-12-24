use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::join;
use psc_farm_shared::models::{FarmSettings, PartialFarmTargets, PartialRangeTarget};
use serde::{Deserialize, Serialize};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, FormData, HtmlFormElement};

use crate::api::{api_fetch, api_get};
use crate::app::{ensure_current_user, logout, AppState};
use crate::dom::{
    form_report_validity, qs, qs_in, set_attr, set_button_disabled, set_fieldset_disabled,
    set_input_value, set_text_qs,
};

#[derive(Deserialize)]
struct ConfigResp {
    #[serde(rename = "googleClientId")]
    google_client_id: Option<String>,
}

#[derive(Deserialize)]
struct SettingsResp {
    settings: Option<FarmSettings>,
}

#[derive(Serialize)]
struct PatchSettingsBody {
    targets: PatchTargetsPayload,
}

#[derive(Serialize)]
struct PatchTargetsPayload {
    ph: PatchRange,
    tds: PatchRange,
}

#[derive(Serialize)]
struct PatchRange {
    min: f64,
    max: f64,
}

const FORM_SEL: &str = "[data-targets-form]";

fn set_targets(settings: &FarmSettings) {
    let fields = [
        ("ph_min", settings.targets.ph.min),
        ("ph_max", settings.targets.ph.max),
        ("tds_min", settings.targets.tds.min),
        ("tds_max", settings.targets.tds.max),
    ];
    for (name, val) in fields {
        if let Some(input) = qs(&format!("{FORM_SEL} [name=\"{name}\"]")) {
            set_input_value(&input, &val.to_string());
        }
    }
}

fn read_targets() -> PatchTargetsPayload {
    let Some(form_el) = qs(FORM_SEL) else {
        return PatchTargetsPayload {
            ph: PatchRange { min: 5.5, max: 6.5 },
            tds: PatchRange { min: 560.0, max: 840.0 },
        };
    };
    let Ok(form) = form_el.dyn_into::<HtmlFormElement>() else {
        return PatchTargetsPayload {
            ph: PatchRange { min: 5.5, max: 6.5 },
            tds: PatchRange { min: 560.0, max: 840.0 },
        };
    };
    let fd = FormData::new_with_form(&form).ok();
    let num = |key: &str| -> f64 {
        fd.as_ref()
            .and_then(|d| d.get(key).as_string())
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(f64::NAN)
    };
    let _ = PartialFarmTargets {
        ph: Some(PartialRangeTarget {
            min: Some(num("ph_min")),
            max: Some(num("ph_max")),
        }),
        tds: Some(PartialRangeTarget {
            min: Some(num("tds_min")),
            max: Some(num("tds_max")),
        }),
        water_flow_lpm: None,
        light_lux: None,
        water_level_min_pct: None,
    };
    PatchTargetsPayload {
        ph: PatchRange {
            min: num("ph_min"),
            max: num("ph_max"),
        },
        tds: PatchRange {
            min: num("tds_min"),
            max: num("tds_max"),
        },
    }
}

fn show_targets_message(message: &str, kind: &str) {
    if let Some(node) = qs("[data-targets-message]") {
        node.set_text_content(Some(message));
        set_attr(&node, "data-kind", kind);
    }
}

fn sync_form_permissions(is_admin: bool) {
    let Some(form_el) = qs(FORM_SEL) else {
        return;
    };
    if let Some(fieldset) = qs_in(&form_el, "[data-target-fieldset]") {
        set_fieldset_disabled(&fieldset, !is_admin);
    }
    if let Some(save_btn) = qs_in(&form_el, "[data-save-targets]") {
        set_button_disabled(&save_btn, !is_admin);
    }
    if !is_admin {
        show_targets_message("แสดงค่าได้ แต่แก้ไขได้เฉพาะผู้ดูแลระบบ", "info");
    } else {
        show_targets_message("", "info");
    }
}

fn bind_targets_form(app: Rc<RefCell<AppState>>) {
    let Some(form_el) = qs(FORM_SEL) else {
        return;
    };
    let Some(save_btn) = qs_in(&form_el, "[data-save-targets]") else {
        return;
    };

    let form_clone = form_el.clone();
    let cb = Closure::<dyn FnMut(Event)>::new(move |evt: Event| {
        evt.prevent_default();
        let is_admin = app.borrow().current_user.as_ref().is_some_and(|u| {
            u.status == "approved" && (u.role == "admin" || u.role == "temp_admin")
        });
        if !is_admin || !form_report_validity(&form_clone) {
            return;
        }
        let btn = save_btn.clone();
        let app_clone = app.clone();
        spawn_local(async move {
            set_button_disabled(&btn, true);
            btn.set_text_content(Some("กำลังบันทึก..."));
            show_targets_message("กำลังบันทึกช่วงเป้าหมาย...", "info");

            let payload = PatchSettingsBody {
                targets: read_targets(),
            };
            match api_fetch::<SettingsResp, PatchSettingsBody>(
                "/api/settings",
                "PATCH",
                Some(&payload),
                true,
                &[],
                12_000,
            )
            .await
            {
                Ok(res) => {
                    if let Some(settings) = res.data.and_then(|d| d.settings) {
                        set_targets(&settings);
                        app_clone
                            .borrow()
                            .dashboard
                            .borrow_mut()
                            .current_settings = settings;
                    }
                    show_targets_message("บันทึกช่วงเป้าหมายแล้ว", "success");
                }
                Err(err) => {
                    if err.status == 401 {
                        logout(app_clone);
                        return;
                    }
                    show_targets_message(&err.message, "error");
                }
            }
            set_button_disabled(&btn, false);
            btn.set_text_content(Some("บันทึกช่วงเป้าหมาย"));
        });
    });

    let _ = form_el.add_event_listener_with_callback("submit", cb.as_ref().unchecked_ref());
    cb.forget();
}

pub fn on_enter_settings(app: Rc<RefCell<AppState>>) {
    let already_bound = {
        let mut st = app.borrow_mut();
        let was_bound = st.settings_bound;
        st.settings_bound = true;
        was_bound
    };
    if !already_bound {
        bind_targets_form(app.clone());
    }

    spawn_local(async move {
        let Some(user) = ensure_current_user(&app).await else {
            return;
        };
        set_text_qs(
            "[data-user-email]",
            if user.email.is_empty() { "-" } else { &user.email },
        );
        set_text_qs(
            "[data-user-role]",
            if user.role.is_empty() { "-" } else { &user.role },
        );
        set_text_qs(
            "[data-user-status]",
            if user.status.is_empty() { "-" } else { &user.status },
        );

        let (cfg_res, settings_res) = join(
            api_get::<ConfigResp>("/api/config", false, &[], 12_000),
            api_get::<SettingsResp>("/api/settings", true, &[], 12_000),
        )
        .await;

        let defaults = FarmSettings::default();
        match (cfg_res, settings_res) {
            (Ok(cfg), Ok(st)) => {
                let has_client = cfg
                    .data
                    .and_then(|c| c.google_client_id)
                    .is_some_and(|s| !s.is_empty());
                set_text_qs(
                    "[data-connection-state]",
                    if has_client { "เชื่อมต่อแล้ว" } else { "ยังไม่ได้ตั้งค่า" },
                );
                let settings = st.data.and_then(|s| s.settings).unwrap_or(defaults);
                set_targets(&settings);
                let is_admin =
                    user.status == "approved" && (user.role == "admin" || user.role == "temp_admin");
                sync_form_permissions(is_admin);
            }
            (Err(err), _) | (_, Err(err)) => {
                if err.status == 401 {
                    logout(app);
                    return;
                }
                set_text_qs("[data-connection-state]", "เชื่อมต่อไม่สำเร็จ");
                set_targets(&defaults);
                sync_form_permissions(false);
                show_targets_message(&err.message, "error");
            }
        }
    });
}
