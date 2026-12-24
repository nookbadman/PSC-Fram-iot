use std::cell::RefCell;
use std::collections::HashMap;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use js_sys::{Date, Reflect, Uint8Array};
use psc_farm_shared::models::PublicUser;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CryptoKey, SubtleCrypto};
use worker::{d1::D1Type, Env, Fetch, Method, Request, RequestInit};

use crate::error::HttpError;

const GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";

#[derive(Debug, Clone)]
pub struct GoogleClaims {
    pub email: String,
    pub name: String,
    pub picture: String,
}

#[derive(Debug, Deserialize)]
struct JwtHeader {
    alg: Option<String>,
    kid: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JwtClaims {
    iss: Option<String>,
    aud: Option<serde_json::Value>,
    azp: Option<String>,
    exp: Option<f64>,
    iat: Option<f64>,
    nbf: Option<f64>,
    email_verified: Option<bool>,
    sub: Option<String>,
    email: Option<String>,
    name: Option<String>,
    picture: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct JwkKey {
    kty: Option<String>,
    #[serde(rename = "use")]
    key_use: Option<String>,
    alg: Option<String>,
    kid: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JwksDocument {
    keys: Vec<JwkKey>,
}

#[derive(Default)]
struct JwksCache {
    expires_at_ms: f64,
    keys: HashMap<String, JwkKey>,
    crypto_keys: HashMap<String, CryptoKey>,
}

thread_local! {
    static JWKS_CACHE: RefCell<JwksCache> = RefCell::new(JwksCache::default());
}

pub fn secrets_match(provided: &str, expected: &str) -> bool {
    let provided_hash = Sha256::digest(provided.as_bytes());
    let expected_hash = Sha256::digest(expected.as_bytes());
    provided_hash.as_slice().ct_eq(expected_hash.as_slice()).into()
}

fn get_subtle_crypto() -> Result<SubtleCrypto, HttpError> {
    let global = js_sys::global();
    let crypto = Reflect::get(&global, &JsValue::from_str("crypto"))
        .map_err(|_| HttpError::new(503, "CRYPTO_UNAVAILABLE", "Web Crypto is unavailable"))?;
    let subtle = Reflect::get(&crypto, &JsValue::from_str("subtle"))
        .map_err(|_| HttpError::new(503, "CRYPTO_UNAVAILABLE", "SubtleCrypto is unavailable"))?;
    subtle
        .dyn_into::<SubtleCrypto>()
        .map_err(|_| HttpError::new(503, "CRYPTO_UNAVAILABLE", "SubtleCrypto cast failed"))
}

async fn fetch_google_jwks() -> Result<(), HttpError> {
    let mut init = RequestInit::new();
    init.with_method(Method::Get);
    let mut req = Request::new_with_init(GOOGLE_JWKS_URL, &init)
        .map_err(|_| HttpError::new(503, "GOOGLE_KEYS_UNAVAILABLE", "Google signing keys are unavailable"))?;
    if let Ok(headers) = req.headers_mut() {
        let _ = headers.set("Accept", "application/json");
    }

    let mut resp = Fetch::Request(req)
        .send()
        .await
        .map_err(|_| HttpError::new(503, "GOOGLE_KEYS_UNAVAILABLE", "Google signing keys are unavailable"))?;

    if !(200..300).contains(&resp.status_code()) {
        return Err(HttpError::new(
            503,
            "GOOGLE_KEYS_UNAVAILABLE",
            "Google signing keys are unavailable",
        ));
    }

    let cache_control = resp
        .headers()
        .get("Cache-Control")
        .ok()
        .flatten()
        .unwrap_or_default();
    let max_age_secs = cache_control
        .split(',')
        .find_map(|part| {
            let trimmed = part.trim().to_ascii_lowercase();
            trimmed.strip_prefix("max-age=")?.parse::<f64>().ok()
        })
        .map(|s| s.min(3600.0).max(60.0))
        .unwrap_or(300.0);

    let doc: JwksDocument = resp
        .json()
        .await
        .map_err(|_| HttpError::new(503, "GOOGLE_KEYS_UNAVAILABLE", "Google signing keys are unavailable"))?;

    let mut map = HashMap::new();
    for key in doc.keys {
        let valid = key.kty.as_deref() == Some("RSA")
            && key.key_use.as_deref() == Some("sig")
            && key.alg.as_deref() == Some("RS256")
            && key.kid.as_deref().is_some_and(|k| !k.is_empty())
            && key.n.is_some()
            && key.e.is_some();
        if valid {
            if let Some(kid) = key.kid.clone() {
                map.insert(kid, key);
            }
        }
    }

    if map.is_empty() {
        return Err(HttpError::new(
            503,
            "GOOGLE_KEYS_UNAVAILABLE",
            "Google signing keys are unavailable",
        ));
    }

    let now_ms = Date::now();
    JWKS_CACHE.with(|cache| {
        let mut c = cache.borrow_mut();
        c.keys = map;
        c.crypto_keys.clear();
        c.expires_at_ms = now_ms + max_age_secs * 1000.0;
    });
    Ok(())
}

async fn get_google_public_key(kid: &str) -> Result<CryptoKey, HttpError> {
    if let Some(cached) = JWKS_CACHE.with(|cache| {
        let c = cache.borrow();
        if Date::now() < c.expires_at_ms {
            c.crypto_keys.get(kid).cloned()
        } else {
            None
        }
    }) {
        return Ok(cached);
    }

    let needs_refresh = JWKS_CACHE.with(|cache| {
        let c = cache.borrow();
        Date::now() >= c.expires_at_ms || !c.keys.contains_key(kid)
    });
    if needs_refresh {
        fetch_google_jwks().await?;
    }

    let jwk = JWKS_CACHE.with(|cache| cache.borrow().keys.get(kid).cloned());
    let jwk = match jwk {
        Some(k) => k,
        None => {
            fetch_google_jwks().await?;
            JWKS_CACHE
                .with(|cache| cache.borrow().keys.get(kid).cloned())
                .ok_or_else(|| {
                    HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google signing key was not found")
                })?
        }
    };

    let subtle = get_subtle_crypto()?;
    let jwk_obj = js_sys::Object::new();
    let _ = Reflect::set(&jwk_obj, &JsValue::from_str("kty"), &JsValue::from_str("RSA"));
    let _ = Reflect::set(&jwk_obj, &JsValue::from_str("alg"), &JsValue::from_str("RS256"));
    let _ = Reflect::set(&jwk_obj, &JsValue::from_str("use"), &JsValue::from_str("sig"));
    let _ = Reflect::set(
        &jwk_obj,
        &JsValue::from_str("n"),
        &JsValue::from_str(jwk.n.as_deref().unwrap_or_default()),
    );
    let _ = Reflect::set(
        &jwk_obj,
        &JsValue::from_str("e"),
        &JsValue::from_str(jwk.e.as_deref().unwrap_or_default()),
    );

    let alg_obj = js_sys::Object::new();
    let _ = Reflect::set(
        &alg_obj,
        &JsValue::from_str("name"),
        &JsValue::from_str("RSASSA-PKCS1-v1_5"),
    );
    let hash_obj = js_sys::Object::new();
    let _ = Reflect::set(&hash_obj, &JsValue::from_str("name"), &JsValue::from_str("SHA-256"));
    let _ = Reflect::set(&alg_obj, &JsValue::from_str("hash"), &hash_obj);

    let usages = js_sys::Array::new();
    usages.push(&JsValue::from_str("verify"));

    let promise = subtle
        .import_key_with_object("jwk", &jwk_obj, &alg_obj, false, &usages)
        .map_err(|_| {
            HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token signature is invalid")
        })?;
    let key_js = JsFuture::from(promise).await.map_err(|_| {
        HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token signature is invalid")
    })?;
    let crypto_key: CryptoKey = key_js.dyn_into().map_err(|_| {
        HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token signature is invalid")
    })?;

    JWKS_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .crypto_keys
            .insert(kid.to_string(), crypto_key.clone());
    });
    Ok(crypto_key)
}

pub async fn verify_google_id_token(token: &str, client_id: &str) -> Result<GoogleClaims, HttpError> {
    let segments: Vec<&str> = token.split('.').collect();
    if segments.len() != 3 || segments.iter().any(|s| s.is_empty()) {
        return Err(HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token is invalid"));
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(segments[0])
        .map_err(|_| HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token is invalid"))?;
    let claims_bytes = URL_SAFE_NO_PAD
        .decode(segments[1])
        .map_err(|_| HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token is invalid"))?;

    let header: JwtHeader = serde_json::from_slice(&header_bytes)
        .map_err(|_| HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token is invalid"))?;
    let claims: JwtClaims = serde_json::from_slice(&claims_bytes)
        .map_err(|_| HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token is invalid"))?;

    let now_secs = (Date::now() / 1000.0).floor();
    let audiences: Vec<&str> = match &claims.aud {
        Some(serde_json::Value::String(s)) => vec![s.as_str()],
        Some(serde_json::Value::Array(arr)) => arr.iter().filter_map(|v| v.as_str()).collect(),
        _ => Vec::new(),
    };
    let valid_audience = audiences.contains(&client_id)
        && (audiences.len() <= 1 || claims.azp.as_deref() == Some(client_id))
        && (claims.azp.is_none() || claims.azp.as_deref() == Some(client_id));

    let valid_iss = matches!(
        claims.iss.as_deref(),
        Some("https://accounts.google.com") | Some("accounts.google.com")
    );
    let valid_exp = claims.exp.is_some_and(|e| e.is_finite() && e > now_secs);
    let valid_iat = claims.iat.is_some_and(|i| i.is_finite() && i <= now_secs + 60.0);
    let valid_nbf = claims.nbf.is_none_or(|n| !n.is_finite() || n <= now_secs + 60.0);
    let email = claims.email.as_deref().unwrap_or("");
    let kid = header.kid.as_deref().unwrap_or("");

    let valid_claims = header.alg.as_deref() == Some("RS256")
        && !kid.is_empty()
        && valid_iss
        && valid_audience
        && valid_exp
        && valid_iat
        && valid_nbf
        && claims.email_verified == Some(true)
        && claims.sub.as_deref().is_some_and(|s| !s.is_empty())
        && email.contains('@');

    if !valid_claims {
        return Err(HttpError::new(
            401,
            "INVALID_GOOGLE_TOKEN",
            "Google ID token is invalid or expired",
        ));
    }

    let public_key = get_google_public_key(kid).await?;
    let mut sig_bytes = URL_SAFE_NO_PAD.decode(segments[2]).map_err(|_| {
        HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token signature is invalid")
    })?;
    let signing_input = format!("{}.{}", segments[0], segments[1]);
    let mut data_bytes = signing_input.into_bytes();

    let subtle = get_subtle_crypto()?;
    let sig_u8 = Uint8Array::from(sig_bytes.as_slice());
    let data_u8 = Uint8Array::from(data_bytes.as_slice());
    let _ = (&mut sig_bytes, &mut data_bytes);

    let promise = subtle
        .verify_with_str_and_buffer_source_and_buffer_source(
            "RSASSA-PKCS1-v1_5",
            &public_key,
            &sig_u8,
            &data_u8,
        )
        .map_err(|_| {
            HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token signature is invalid")
        })?;
    let verified_js = JsFuture::from(promise).await.map_err(|_| {
        HttpError::new(401, "INVALID_GOOGLE_TOKEN", "Google ID token signature is invalid")
    })?;

    if verified_js.as_bool() != Some(true) {
        return Err(HttpError::new(
            401,
            "INVALID_GOOGLE_TOKEN",
            "Google ID token signature is invalid",
        ));
    }

    Ok(GoogleClaims {
        email: email.trim().to_ascii_lowercase(),
        name: claims.name.unwrap_or_default().chars().take(200).collect(),
        picture: claims.picture.unwrap_or_default().chars().take(2048).collect(),
    })
}

#[derive(Debug, Deserialize)]
pub struct UserRow {
    pub id: i64,
    pub email: String,
    pub name: Option<String>,
    pub picture: Option<String>,
    pub role: Option<String>,
    pub status: Option<String>,
    pub created_at: Option<String>,
}

impl UserRow {
    pub fn into_public(self) -> PublicUser {
        PublicUser {
            id: self.id,
            email: self.email,
            name: self.name.unwrap_or_default(),
            picture: self.picture.unwrap_or_default(),
            role: self.role.unwrap_or_else(|| "user".to_string()),
            status: self.status.unwrap_or_else(|| "pending".to_string()),
            created_at: self.created_at,
        }
    }
}

pub async fn require_database_user(req: &Request, env: &Env) -> Result<PublicUser, HttpError> {
    let auth_header = req.headers().get("Authorization")?.unwrap_or_default();
    let token = auth_header
        .split_once(' ')
        .and_then(|(scheme, rest)| {
            if scheme.eq_ignore_ascii_case("Bearer") && !rest.trim().is_empty() && !rest.contains(char::is_whitespace) {
                Some(rest)
            } else {
                None
            }
        })
        .ok_or_else(|| HttpError::new(401, "AUTH_REQUIRED", "A Google ID token is required"))?;

    let client_id = env
        .var("GOOGLE_CLIENT_ID")
        .map(|v| v.to_string())
        .unwrap_or_default();
    if client_id.is_empty() {
        return Err(HttpError::new(
            503,
            "AUTH_NOT_CONFIGURED",
            "Google authentication is not configured",
        ));
    }

    let claims = verify_google_id_token(token, &client_id).await?;
    let db = env.d1("DB")?;
    let stmt = db
        .prepare(
            "SELECT id, email, name, picture, role, status, created_at
             FROM users
             WHERE email = ? COLLATE NOCASE
             LIMIT 1",
        )
        .bind(&[(&D1Type::Text(&claims.email)).into()])?;

    let row: Option<UserRow> = stmt.first(None).await?;
    let row = row.ok_or_else(|| {
        HttpError::new(403, "PROFILE_REQUIRED", "Sign in before accessing this resource")
    })?;
    Ok(row.into_public())
}

pub fn require_approved(user: &PublicUser) -> Result<(), HttpError> {
    if user.status != "approved" {
        return Err(HttpError::new(
            403,
            "ACCOUNT_NOT_APPROVED",
            "This account is not approved",
        ));
    }
    Ok(())
}

pub fn require_admin(user: &PublicUser) -> Result<(), HttpError> {
    require_approved(user)?;
    if user.role != "admin" && user.role != "temp_admin" {
        return Err(HttpError::new(
            403,
            "ADMIN_REQUIRED",
            "Administrator permission is required",
        ));
    }
    Ok(())
}
