use psc_farm_shared::models::PublicUser;
use serde::{de::DeserializeOwned, Serialize};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, Headers, Request, RequestCache, RequestCredentials, RequestInit, RequestMode,
    Response,
};

use crate::dom::{local_storage, location, session_storage, win};

pub const DEFAULT_API_BASE: &str = match option_env!("PSC_API_BASE") {
    Some(url) => url,
    None => "https://psc-farm-iot-api.your-subdomain.workers.dev",
};
pub const LOCAL_API_BASE: &str = "http://127.0.0.1:8787";
pub const TOKEN_KEY: &str = "pscFarmGoogleIdToken";
pub const USER_KEY: &str = "pscFarmUser";
pub const TELEMETRY_CACHE_KEY: &str = "pscFarmTelemetryCache";

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    #[allow(dead_code)]
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
        }
    }
}

pub fn api_base() -> &'static str {
    let host = location().hostname().unwrap_or_default();
    if host == "127.0.0.1" || host == "localhost" {
        LOCAL_API_BASE
    } else {
        DEFAULT_API_BASE
    }
}

pub fn get_token() -> Option<String> {
    session_storage()?.get_item(TOKEN_KEY).ok().flatten().filter(|s| !s.is_empty())
}

pub fn save_session(token: &str, user: &PublicUser) {
    if let Some(store) = session_storage() {
        let _ = store.set_item(TOKEN_KEY, token);
        if let Ok(json) = serde_json::to_string(user) {
            let _ = store.set_item(USER_KEY, &json);
        }
    }
}

pub fn get_cached_user() -> Option<PublicUser> {
    let raw = session_storage()?.get_item(USER_KEY).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

pub fn clear_session() {
    if let Some(store) = session_storage() {
        let _ = store.remove_item(TOKEN_KEY);
        let _ = store.remove_item(USER_KEY);
    }
    if let Some(local) = local_storage() {
        let _ = local.remove_item(TELEMETRY_CACHE_KEY);
    }
}

#[derive(Debug)]
pub struct ApiResult<T> {
    #[allow(dead_code)]
    pub status: u16,
    pub not_modified: bool,
    pub etag: Option<String>,
    pub data: Option<T>,
}

pub async fn api_fetch<T: DeserializeOwned, B: Serialize>(
    path: &str,
    method: &str,
    body: Option<&B>,
    auth: bool,
    extra_headers: &[(&str, &str)],
    timeout_ms: i32,
) -> Result<ApiResult<T>, ApiError> {
    let url = format!("{}{path}", api_base());
    let headers = Headers::new()
        .map_err(|_| ApiError::new(0, "HEADER_ERROR", "ไม่สามารถสร้าง Request headers ได้"))?;

    if auth {
        let Some(token) = get_token() else {
            return Err(ApiError::new(
                401,
                "AUTH_REQUIRED",
                "กรุณาเข้าสู่ระบบด้วย Google ก่อนใช้งาน",
            ));
        };
        let _ = headers.set("Authorization", &format!("Bearer {token}"));
    }

    let mut body_str: Option<String> = None;
    if let Some(b) = body {
        let serialized = serde_json::to_string(b)
            .map_err(|_| ApiError::new(0, "SERIALIZE_ERROR", "ไม่สามารถแปลงข้อมูลคำขอได้"))?;
        let _ = headers.set("Content-Type", "application/json");
        body_str = Some(serialized);
    }

    for (k, v) in extra_headers {
        let _ = headers.set(k, v);
    }

    let controller = AbortController::new()
        .map_err(|_| ApiError::new(0, "ABORT_ERROR", "ไม่สามารถสร้าง AbortController ได้"))?;
    let signal = controller.signal();

    let ctrl_clone = controller.clone();
    let timeout_cb = Closure::<dyn FnMut()>::new(move || {
        ctrl_clone.abort();
    });
    let timeout_id = win()
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            timeout_cb.as_ref().unchecked_ref(),
            timeout_ms,
        )
        .unwrap_or(0);

    let init = RequestInit::new();
    init.set_method(method);
    init.set_headers(&headers);
    init.set_mode(RequestMode::Cors);
    init.set_credentials(RequestCredentials::Omit);
    init.set_cache(RequestCache::NoStore);
    init.set_signal(Some(&signal));
    if let Some(ref s) = body_str {
        init.set_body(&JsValue::from_str(s));
    }

    let req = match Request::new_with_str_and_init(&url, &init) {
        Ok(r) => r,
        Err(_) => {
            win().clear_timeout_with_handle(timeout_id);
            return Err(ApiError::new(
                0,
                "REQUEST_ERROR",
                "ไม่สามารถสร้างคำขอไปยังเซิร์ฟเวอร์ได้",
            ));
        }
    };

    let fetch_res = JsFuture::from(win().fetch_with_request(&req)).await;
    win().clear_timeout_with_handle(timeout_id);
    drop(timeout_cb);

    let resp_val = match fetch_res {
        Ok(v) => v,
        Err(err) => {
            let err_str = js_sys::JSON::stringify(&err)
                .ok()
                .and_then(|s| s.as_string())
                .unwrap_or_default();
            if err_str.contains("AbortError") {
                return Err(ApiError::new(0, "TIMEOUT", "การเชื่อมต่อเซิร์ฟเวอร์หมดเวลา"));
            }
            return Err(ApiError::new(
                0,
                "NETWORK_ERROR",
                "เชื่อมต่อระบบเซิร์ฟเวอร์ไม่สำเร็จ",
            ));
        }
    };

    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| ApiError::new(0, "RESPONSE_ERROR", "รูปแบบคำตอบไม่ถูกต้อง"))?;
    let status = resp.status();
    let etag = resp.headers().get("ETag").ok().flatten();

    if status == 304 {
        return Ok(ApiResult {
            status,
            not_modified: true,
            etag,
            data: None,
        });
    }

    let text_promise = resp
        .text()
        .map_err(|_| ApiError::new(status, "READ_ERROR", "ไม่สามารถอ่านคำตอบจากเซิร์ฟเวอร์"))?;
    let text = JsFuture::from(text_promise)
        .await
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();

    let json_val: Option<serde_json::Value> = if text.trim().is_empty() {
        None
    } else {
        serde_json::from_str(&text).ok()
    };

    if !resp.ok() {
        let code = json_val
            .as_ref()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()))
            .unwrap_or("API_ERROR");
        let fallback_msg = format!("คำขอไม่สำเร็จ (HTTP {status})");
        let message = json_val
            .as_ref()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()))
            .unwrap_or(&fallback_msg);
        return Err(ApiError::new(status, code, message));
    }

    let parsed: T = serde_json::from_str(&text).map_err(|err| {
        ApiError::new(
            status,
            "DECODE_ERROR",
            format!("อ่านข้อมูล JSON จากเซิร์ฟเวอร์ไม่สำเร็จ: {err}"),
        )
    })?;

    Ok(ApiResult {
        status,
        not_modified: false,
        etag,
        data: Some(parsed),
    })
}

pub async fn api_get<T: DeserializeOwned>(
    path: &str,
    auth: bool,
    extra_headers: &[(&str, &str)],
    timeout_ms: i32,
) -> Result<ApiResult<T>, ApiError> {
    api_fetch::<T, ()>(path, "GET", None, auth, extra_headers, timeout_ms).await
}
