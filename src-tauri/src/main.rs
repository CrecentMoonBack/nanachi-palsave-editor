// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nanachi::{app::App, icons};
use serde_json::Value;
use std::sync::Mutex;
use tauri::http::{header, Response, StatusCode};
use tauri_plugin_dialog::DialogExt;

/// Every frontend call goes through here; see nanachi::app for the methods.
/// Async so the blocking file dialog and a 46 MB decode stay off the UI thread.
#[tauri::command]
async fn call(
    app: tauri::AppHandle,
    state: tauri::State<'_, Mutex<App>>,
    method: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    if method == "PickSaveFile" {
        let f = app
            .dialog()
            .file()
            .set_title("Level.sav 선택")
            .add_filter("팰월드 세이브", &["sav"])
            .blocking_pick_file();
        let path = f
            .and_then(|f| f.into_path().ok())
            .map(|p| p.display().to_string());
        return Ok(Value::String(path.unwrap_or_default()));
    }
    if method == "PickFolder" {
        let f = app
            .dialog()
            .file()
            .set_title("팰월드 설치 폴더 선택")
            .blocking_pick_folder();
        let path = f
            .and_then(|f| f.into_path().ok())
            .map(|p| p.display().to_string());
        return Ok(Value::String(path.unwrap_or_default()));
    }
    let mut app = state.lock().unwrap_or_else(|e| e.into_inner());
    app.call(&method, &args).map_err(|e| format!("{e:#}"))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Mutex::new(App::default()))
        .invoke_handler(tauri::generate_handler![call])
        // Artwork from the user's local icon folder, never embedded; absent
        // folder means 404s and the UI falls back to text names.
        .register_uri_scheme_protocol("icons", |_ctx, req| {
            let name = req.uri().path().trim_start_matches('/');
            match icons::resolve(name).and_then(|p| Some((std::fs::read(&p).ok()?, p))) {
                Some((body, p)) => Response::builder()
                    .header(header::CONTENT_TYPE, icons::content_type(&p))
                    .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
                    .body(body),
                None => Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .body(vec![]),
            }
            .expect("static response parts are valid")
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
