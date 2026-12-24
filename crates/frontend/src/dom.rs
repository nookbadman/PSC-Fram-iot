use js_sys::{Date, Object, Reflect};
use psc_farm_shared::relative_time::parse_timestamp_ms;
use serde::Serialize;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    CustomEvent, CustomEventInit, Document, Element, HtmlButtonElement, HtmlFieldSetElement,
    HtmlFormElement, HtmlInputElement, HtmlSelectElement, Location, Node, Storage, Window,
};

pub fn win() -> Window {
    web_sys::window().expect("global window must exist")
}

pub fn doc() -> Document {
    win().document().expect("document must exist")
}

pub fn location() -> Location {
    win().location()
}

pub fn local_storage() -> Option<Storage> {
    win().local_storage().ok().flatten()
}

pub fn session_storage() -> Option<Storage> {
    win().session_storage().ok().flatten()
}

pub fn qs(selector: &str) -> Option<Element> {
    doc().query_selector(selector).ok().flatten()
}

pub fn qs_in(root: &Element, selector: &str) -> Option<Element> {
    root.query_selector(selector).ok().flatten()
}

pub fn qsa(selector: &str) -> Vec<Element> {
    let Ok(list) = doc().query_selector_all(selector) else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| n.dyn_into::<Element>().ok())
        .collect()
}

pub fn set_text_qs(selector: &str, text: &str) {
    if let Some(el) = qs(selector) {
        el.set_text_content(Some(text));
    }
}

pub fn set_attr(el: &Element, name: &str, val: &str) {
    let _ = el.set_attribute(name, val);
}

pub fn set_hidden(el: &Element, hidden: bool) {
    if hidden {
        let _ = el.set_attribute("hidden", "");
    } else {
        let _ = el.remove_attribute("hidden");
    }
}

pub fn clear_children(el: &Node) {
    while let Some(child) = el.first_child() {
        let _ = el.remove_child(&child);
    }
}

pub fn set_input_value(el: &Element, val: &str) {
    if let Ok(input) = el.clone().dyn_into::<HtmlInputElement>() {
        input.set_value(val);
    } else if let Ok(select) = el.clone().dyn_into::<HtmlSelectElement>() {
        select.set_value(val);
    }
}

pub fn get_input_value(el: &Element) -> String {
    if let Ok(input) = el.clone().dyn_into::<HtmlInputElement>() {
        input.value()
    } else if let Ok(select) = el.clone().dyn_into::<HtmlSelectElement>() {
        select.value()
    } else {
        String::new()
    }
}

pub fn set_button_disabled(el: &Element, disabled: bool) {
    if let Ok(btn) = el.clone().dyn_into::<HtmlButtonElement>() {
        btn.set_disabled(disabled);
    }
}

pub fn set_select_disabled(el: &Element, disabled: bool) {
    if let Ok(sel) = el.clone().dyn_into::<HtmlSelectElement>() {
        sel.set_disabled(disabled);
    }
}

pub fn set_fieldset_disabled(el: &Element, disabled: bool) {
    if let Ok(fs) = el.clone().dyn_into::<HtmlFieldSetElement>() {
        fs.set_disabled(disabled);
    }
}

pub fn form_report_validity(el: &Element) -> bool {
    el.clone()
        .dyn_into::<HtmlFormElement>()
        .map(|f| f.report_validity())
        .unwrap_or(false)
}

pub fn svg_el(tag: &str, attrs: &[(&str, &str)], text: Option<&str>) -> Option<Element> {
    let el = doc()
        .create_element_ns(Some("http://www.w3.org/2000/svg"), tag)
        .ok()?;
    for (k, v) in attrs {
        let _ = el.set_attribute(k, v);
    }
    if let Some(t) = text {
        el.set_text_content(Some(t));
    }
    Some(el)
}

pub fn format_number_th(value: f64, max_fraction_digits: u8) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    let opts = Object::new();
    let _ = Reflect::set(
        &opts,
        &JsValue::from_str("maximumFractionDigits"),
        &JsValue::from_f64(max_fraction_digits as f64),
    );
    let intl = js_sys::Intl::NumberFormat::new(
        &js_sys::Array::of1(&JsValue::from_str("th-TH")),
        &opts,
    );
    let format_fn = Reflect::get(&intl, &JsValue::from_str("format"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Function>().ok());
    if let Some(f) = format_fn {
        if let Ok(res) = f.call1(&intl, &JsValue::from_f64(value)) {
            if let Some(s) = res.as_string() {
                return s;
            }
        }
    }
    format!("{value:.prec$}", prec = max_fraction_digits as usize)
}

pub fn format_time_th(value: Option<&str>) -> String {
    let Some(raw) = value.filter(|s| !s.trim().is_empty()) else {
        return "-".to_string();
    };
    let Some(ms) = parse_timestamp_ms(raw) else {
        return raw.to_string();
    };
    let date = Date::new(&JsValue::from_f64(ms));
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Opts {
        date_style: &'static str,
        time_style: &'static str,
        time_zone: &'static str,
    }
    let opts = serde_wasm_bindgen::to_value(&Opts {
        date_style: "medium",
        time_style: "short",
        time_zone: "Asia/Bangkok",
    })
    .unwrap_or(JsValue::UNDEFINED);
    date.to_locale_string("th-TH", &opts)
        .as_string()
        .unwrap_or_else(|| raw.to_string())
}

pub fn format_hour_th(value: &str) -> String {
    let Some(ms) = parse_timestamp_ms(value) else {
        let len = value.len();
        return value.get(len.saturating_sub(5)..).unwrap_or(value).to_string();
    };
    let date = Date::new(&JsValue::from_f64(ms));
    let opts = Object::new();
    let _ = Reflect::set(&opts, &JsValue::from_str("hour"), &JsValue::from_str("2-digit"));
    let _ = Reflect::set(&opts, &JsValue::from_str("minute"), &JsValue::from_str("2-digit"));
    let _ = Reflect::set(
        &opts,
        &JsValue::from_str("timeZone"),
        &JsValue::from_str("Asia/Bangkok"),
    );
    let dtf = js_sys::Intl::DateTimeFormat::new(
        &js_sys::Array::of1(&JsValue::from_str("th-TH")),
        &opts,
    );
    let format_fn = Reflect::get(&dtf, &JsValue::from_str("format"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Function>().ok());
    if let Some(f) = format_fn {
        if let Ok(res) = f.call1(&dtf, &date) {
            if let Some(s) = res.as_string() {
                return s;
            }
        }
    }
    value.to_string()
}

pub fn dispatch_spa_route(page: &str, is_admin: bool) {
    let detail = Object::new();
    let _ = Reflect::set(&detail, &JsValue::from_str("page"), &JsValue::from_str(page));
    let _ = Reflect::set(
        &detail,
        &JsValue::from_str("isAdmin"),
        &JsValue::from_bool(is_admin),
    );
    let win_val: JsValue = win().into();
    let _ = Reflect::set(&win_val, &JsValue::from_str("__pscSpaRoute"), &detail);

    let init = CustomEventInit::new();
    init.set_detail(&detail);
    if let Ok(evt) = CustomEvent::new_with_event_init_dict("spa:route", &init) {
        let _ = win().dispatch_event(&evt);
    }
}

pub fn update_browser_history(path: &str, replace: bool) {
    let current_path = location().pathname().unwrap_or_default();
    if current_path == path {
        return;
    }
    if let Ok(history) = win().history() {
        if replace {
            let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(path));
        } else {
            let _ = history.push_state_with_url(&JsValue::NULL, "", Some(path));
        }
    }
}
