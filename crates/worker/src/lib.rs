mod ai;
mod auth;
mod db;
mod error;
mod handlers;

use std::collections::HashSet;
use serde_json::json;
use worker::*;

use crate::auth::{require_admin, require_approved, require_database_user};
use crate::error::{json_response, log_error, HttpError};

fn get_allowed_origins(env: &Env) -> HashSet<String> {
    env.var("ALLOWED_ORIGINS")
        .map(|v| v.to_string())
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn add_cors_headers(resp: Response, origin: Option<&str>) -> Result<Response> {
    let headers = resp.headers().clone();
    let current_vary = headers.get("Vary")?.unwrap_or_default();
    let mut vary_parts: Vec<String> = current_vary
        .split(',')
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect();
    if !vary_parts.iter().any(|v| v.eq_ignore_ascii_case("Origin")) {
        vary_parts.push("Origin".to_string());
    }
    headers.set("Vary", &vary_parts.join(", "))?;

    if let Some(orig) = origin {
        headers.set("Access-Control-Allow-Origin", orig)?;
        headers.set("Access-Control-Allow-Methods", "GET, POST, PATCH, OPTIONS")?;
        headers.set(
            "Access-Control-Allow-Headers",
            "Authorization, Content-Type, If-None-Match, X-Device-Token",
        )?;
        headers.set("Access-Control-Expose-Headers", "ETag")?;
        headers.set("Access-Control-Max-Age", "86400")?;
    }

    Ok(resp.with_headers(headers))
}

async fn route_request(mut req: Request, env: Env, ctx: Context) -> std::result::Result<Response, HttpError> {
    let url = req.url()?;
    let raw_path = url.path();
    let path = if raw_path.len() > 1 {
        raw_path.trim_end_matches('/')
    } else {
        raw_path
    };
    let method = req.method();

    if path == "/api/config" && method == Method::Get {
        return handlers::handle_config(&env).await;
    }
    if path == "/api/auth/google" && method == Method::Post {
        return handlers::handle_google_login(&mut req, &env).await;
    }
    if path == "/api/me" && method == Method::Get {
        return handlers::handle_me(&req, &env).await;
    }
    if path == "/api/settings" && method == Method::Get {
        let user = require_database_user(&req, &env).await?;
        require_approved(&user)?;
        return handlers::handle_get_settings(&env).await;
    }
    if path == "/api/settings" && method == Method::Patch {
        let user = require_database_user(&req, &env).await?;
        require_admin(&user)?;
        return handlers::handle_patch_settings(&mut req, &user, &env, &ctx).await;
    }
    if path == "/api/telemetry" && method == Method::Post {
        return handlers::handle_telemetry_ingest(&mut req, &url, &env, &ctx).await;
    }
    if path == "/api/telemetry" && method == Method::Get {
        let user = require_database_user(&req, &env).await?;
        require_approved(&user)?;
        return handlers::handle_get_telemetry(&req, &env).await;
    }
    if path == "/api/ai/insight" && method == Method::Get {
        let user = require_database_user(&req, &env).await?;
        require_approved(&user)?;
        return ai::handle_ai_insight(&env, &ctx).await;
    }
    if path == "/api/ai/command" && method == Method::Post {
        let actor = require_database_user(&req, &env).await?;
        require_admin(&actor)?;
        return ai::handle_ai_command(&mut req, &actor, &env, &ctx).await;
    }
    if path == "/api/sensors/history" && method == Method::Get {
        let user = require_database_user(&req, &env).await?;
        require_approved(&user)?;
        return handlers::handle_sensor_history(&url, &env).await;
    }
    if path == "/api/logs" && method == Method::Get {
        let user = require_database_user(&req, &env).await?;
        require_approved(&user)?;
        return handlers::handle_get_logs(&env).await;
    }
    if path == "/api/users" && method == Method::Get {
        let user = require_database_user(&req, &env).await?;
        require_admin(&user)?;
        return handlers::handle_get_users(&env).await;
    }
    if let Some(id_str) = path.strip_prefix("/api/users/") {
        if method == Method::Patch && !id_str.is_empty() && id_str.bytes().all(|b| b.is_ascii_digit()) {
            let user_id: i32 = id_str.parse().map_err(|_| {
                HttpError::new(400, "INVALID_USER_ID", "User id must be a positive integer")
            })?;
            let actor = require_database_user(&req, &env).await?;
            require_admin(&actor)?;
            return handlers::handle_patch_user(&mut req, user_id, &actor, &env, &ctx).await;
        }
    }
    if path == "/api/relay" && method == Method::Post {
        let actor = require_database_user(&req, &env).await?;
        require_admin(&actor)?;
        return handlers::handle_relay_control(&mut req, &actor, &env, &ctx).await;
    }

    if !path.starts_with("/api/") {
        return Err(HttpError::new(404, "NOT_FOUND", "Not found"));
    }
    Err(HttpError::new(404, "API_NOT_FOUND", "API endpoint not found"))
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, ctx: Context) -> Result<Response> {
    let origin = req.headers().get("Origin")?;
    let allowed = get_allowed_origins(&env);

    if let Some(ref orig) = origin {
        if !allowed.contains(orig) {
            return json_response(
                &json!({
                    "success": false,
                    "error": "ORIGIN_NOT_ALLOWED",
                    "message": "Origin is not allowed"
                }),
                403,
                &[],
            );
        }
    }

    if req.method() == Method::Options {
        return add_cors_headers(Response::empty()?.with_status(204), origin.as_deref());
    }

    let method_str = req.method().to_string();
    let path_str = req.url().map(|u| u.path().to_string()).unwrap_or_default();

    let response = match route_request(req, env, ctx).await {
        Ok(resp) => resp,
        Err(http_err) => {
            if http_err.status >= 500 {
                log_error("request_failed", &http_err.message, &method_str, &path_str);
            }
            http_err.into_response()?
        }
    };

    add_cors_headers(response, origin.as_deref())
}
