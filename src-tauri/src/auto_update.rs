//! Auto-update from apps.gustavolara.pro (endpoint and pubkey in tauri.conf.json, plugins.updater).
//! The window shows the embedded server page (also served to LAN browsers), so the check runs here: on start and every 6 h,
//! a newer signed build is downloaded, installed and the app restarts. Progress goes to the window title.

use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_updater::UpdaterExt;

const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

pub fn start<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || loop {
        if let Err(e) = tauri::async_runtime::block_on(check(&app)) {
            eprintln!("[update] {e}");
            set_title(&app, "Sonam".into());
        }
        std::thread::sleep(EVERY);
    });
}

fn set_title<R: Runtime>(app: &AppHandle<R>, title: String) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_title(&title);
    }
}

async fn check<R: Runtime>(app: &AppHandle<R>) -> tauri_plugin_updater::Result<()> {
    let Some(update) = app.updater()?.check().await? else {
        return Ok(());
    };
    let version = update.version.clone();
    set_title(app, format!("Sonam - Atualizando para v{version}..."));
    let (mut got, mut shown) = (0u64, u64::MAX);
    update
        .download_and_install(
            |chunk, total| {
                got += chunk as u64;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let pct = (got * 100 / total).min(100);
                    if pct != shown {
                        shown = pct;
                        set_title(app, format!("Sonam - Atualizando para v{version}... {pct}%"));
                    }
                }
            },
            || {},
        )
        .await?;
    app.restart();
}
