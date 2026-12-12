//! `POST /__kaanal/openapi/import`: Studio's "Import `OpenAPI`". Takes the text of an `OpenAPI` 3.0
//! file, saves it in the project folder and answers the starter `kaanal.yaml` for it, the same
//! project `kaanal init` writes. The draft is not touched: the caller puts the returned text in
//! it. A refused import leaves nothing behind (the spec file is removed again).

use std::io::Write as _;
use std::path::Path;

use kaanal_core::Config;

use super::{AppState, Arc, Deserialize, Json, Reject, State, StatusCode, Value, json, reject};
use crate::starter::{Params, Style, render_config};

/// The largest spec text taken. Bigger than a draft (1 MiB) because real specs are, smaller than
/// the 16 MiB the loaders read from disk.
pub const MAX_SPEC_BYTES: usize = 4 * 1024 * 1024;

/// The accepted body of `POST /__kaanal/openapi/import`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportBody {
    /// The `OpenAPI` file, as YAML or JSON text.
    spec: String,
    /// The file's name, e.g. `petstore.yaml`: kept as the name of the saved copy (default
    /// `openapi.yaml`, or `openapi.json` for a JSON text).
    name: Option<String>,
}

/// **Private.** A file name the spec may be saved as: letters, digits, `.`, `_` and `-`, not
/// starting with a dot, ending in `.yaml`, `.yml` or `.json`, and not the config itself.
fn valid_file_name(n: &str) -> Result<(), String> {
    let ok_chars = !n.is_empty()
        && n.len() <= 64
        && !n.starts_with('.')
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    let lower = n.to_ascii_lowercase();
    let ext = [".yaml", ".yml", ".json"]
        .iter()
        .any(|e| lower.ends_with(e));
    if !ok_chars || !ext {
        return Err(format!(
            "'{}' is not a usable file name: use letters, digits, '.', '_' or '-', ending in .yaml, .yml or .json",
            n.escape_debug()
        ));
    }
    if lower.starts_with("kaanal.") {
        return Err("that name is kept for Kaanal's own files; pick another".into());
    }
    Ok(())
}

/// **Private.** The import itself: blocking file work. Returns the starter text, the saved file's
/// name and how many routes the spec has.
fn import(dir: &Path, spec: &str, name: Option<&str>) -> Result<(String, String, usize), Reject> {
    let bad = |m: &str| reject(StatusCode::BAD_REQUEST, m);
    if spec.trim().is_empty() {
        return Err(bad("the OpenAPI file is empty"));
    }
    if spec.len() > MAX_SPEC_BYTES {
        return Err(bad("the OpenAPI file is too large (at most 4 MiB)"));
    }
    let file_name = match name {
        Some(n) => {
            valid_file_name(n).map_err(|m| bad(&m))?;
            n.to_string()
        }
        None if spec.trim_start().starts_with('{') => "openapi.json".to_string(),
        None => "openapi.yaml".to_string(),
    };
    let path = dir.join(&file_name);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                reject(
                    StatusCode::CONFLICT,
                    &format!(
                        "{file_name} already exists in the project folder; rename your file or remove the old one"
                    ),
                )
            } else {
                reject(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("cannot save {file_name}: {e}"),
                )
            }
        })?;
    // from here on the file is ours: any failure removes it again
    let built = (|| {
        f.write_all(spec.as_bytes())
            .and_then(|()| f.sync_all())
            .map_err(|e| {
                reject(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("cannot save {file_name}: {e}"),
                )
            })?;
        build(dir, &file_name)
    })();
    drop(f);
    if built.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    built.map(|(text, n)| (text, file_name, n))
}

/// **Private.** The starter text for the saved spec, read exactly as `kaanal init` reads it: a
/// first render with no `endpoints:` finds the routes, the second has one entry per route. The
/// result is loaded and checked like a config on disk.
fn build(dir: &Path, file_name: &str) -> Result<(String, usize), Reject> {
    let refuse = |m: String| reject(StatusCode::UNPROCESSABLE_ENTITY, &m);
    let p = Params {
        service: "app".into(),
        port: 8080,
        locale: "en-IN".into(),
        spec: file_name.into(),
        style: Style::EventLoop,
    };
    let base = render_config(&p, &[]);
    let cfg = Config::from_yaml(&base).map_err(|e| refuse(e.to_string()))?;
    let (_, routes) = crate::spec_routes(&cfg, dir).map_err(|e| refuse(e.to_string()))?;
    if routes.is_empty() {
        return Err(refuse("the OpenAPI file has no paths to mock".into()));
    }
    let n = routes.len();
    let keys: Vec<String> = routes.into_iter().map(|r| r.key).collect();
    let text = render_config(&p, &keys);
    let cfg = Config::from_yaml(&text).map_err(|e| refuse(e.to_string()))?;
    crate::check(&cfg, dir).map_err(|e| refuse(e.to_string()))?;
    Ok((text, n))
}

/// `POST /__kaanal/openapi/import` with `{ spec, name? }` — `{ text, spec_file, routes }`: the
/// starter project for the spec (a gateway, one service serving it, a database and a cache, an
/// `endpoints:` entry per route and a `peak` traffic profile; every number an estimate), the name
/// the spec was saved under in the project folder, and its route count. Put `text` in the draft
/// (`PUT /draft`).
///
/// # Errors
/// 400 for an empty or oversized spec or an unusable `name`; 409 when that file already exists in
/// the project folder (nothing is overwritten); 422 when the file is not a usable `OpenAPI` 3.0
/// spec or has no paths, with the loader's message; 429 when other heavy work is running.
pub async fn post_import(
    State(st): State<Arc<AppState>>,
    Json(body): Json<ImportBody>,
) -> Result<Json<Value>, Reject> {
    let dir = st.dir.clone();
    let permit = Arc::clone(&st.work).try_acquire_owned().map_err(|_| {
        reject(
            StatusCode::TOO_MANY_REQUESTS,
            "too many samples, skeletons or imports at once; retry",
        )
    })?;
    let (text, spec_file, routes) = tokio::task::spawn_blocking(move || {
        let _held = permit;
        import(&dir, &body.spec, body.name.as_deref())
    })
    .await
    .map_err(|_| reject(StatusCode::INTERNAL_SERVER_ERROR, "the import failed"))??;
    Ok(Json(
        json!({ "text": text, "spec_file": spec_file, "routes": routes }),
    ))
}
