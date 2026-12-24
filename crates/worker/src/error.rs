use serde_json::json;
use worker::{Headers, Response, Result as WorkerResult};

#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl HttpError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn into_response(self) -> WorkerResult<Response> {
        json_response(
            &json!({
                "success": false,
                "error": self.code,
                "message": self.message
            }),
            self.status,
            &[],
        )
    }
}

impl From<worker::Error> for HttpError {
    fn from(err: worker::Error) -> Self {
        HttpError::new(500, "INTERNAL_ERROR", err.to_string())
    }
}

impl From<worker::KvError> for HttpError {
    fn from(err: worker::KvError) -> Self {
        HttpError::new(500, "INTERNAL_ERROR", err.to_string())
    }
}

impl From<serde_json::Error> for HttpError {
    fn from(_: serde_json::Error) -> Self {
        HttpError::new(400, "INVALID_JSON", "Request body must contain valid JSON")
    }
}

pub fn json_response<T: serde::Serialize>(
    value: &T,
    status: u16,
    extra_headers: &[(&str, &str)],
) -> WorkerResult<Response> {
    let body = serde_json::to_string(value)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;
    let headers = Headers::new();
    headers.set("Content-Type", "application/json; charset=utf-8")?;
    headers.set("Cache-Control", "private, no-store")?;
    for (name, val) in extra_headers {
        headers.set(name, val)?;
    }
    Ok(Response::from_bytes(body.into_bytes())?
        .with_status(status)
        .with_headers(headers))
}

pub fn log_error(event: &str, error: &str, method: &str, path: &str) {
    let line = json!({
        "event": event,
        "error": error,
        "method": method,
        "path": path
    });
    worker::console_error!("{}", line);
}
