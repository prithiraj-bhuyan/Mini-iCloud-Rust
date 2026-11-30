use axum::extract::Path;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

// The checked-in web build is embedded so a node needs no Node.js at runtime.
#[derive(RustEmbed)]
#[folder = "web/"]
struct BrowserAssets;

pub async fn index() -> Response {
    serve("index.html", "text/html; charset=utf-8", false)
}

pub async fn favicon() -> Response {
    serve("favicon.svg", "image/svg+xml", false)
}

pub async fn asset(Path(path): Path<String>) -> Response {
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = if path.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else if path.ends_with(".woff") {
        "font/woff"
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve(&format!("assets/{path}"), mime, true)
}

fn serve(path: &str, mime: &'static str, immutable: bool) -> Response {
    let Some(asset) = BrowserAssets::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' blob: data:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"),
        ],
        asset.data.into_owned(),
    )
        .into_response()
}
