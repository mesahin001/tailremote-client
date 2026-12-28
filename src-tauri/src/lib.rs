#[cfg(any(target_os = "windows", target_os = "linux"))]
mod certs;
// The Linux viewer uses the browser's own clipboard.
#[cfg(not(target_os = "linux"))]
mod clipboard;
mod discovery;
#[cfg(target_os = "linux")]
mod linux_viewer;
mod models;
mod network;
mod session;
mod storage;
mod updater;

use session::SessionState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default()
        .manage(SessionState::default())
        .on_window_event(session::handle_window_event);

    #[cfg(target_os = "linux")]
    {
        builder = builder.manage(linux_viewer::LinuxViewers::default());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(session::handle_shortcut_event)
                .build(),
        );
    }

    builder
        .invoke_handler(tauri::generate_handler![
            storage::load_hosts,
            storage::save_hosts,
            network::check_host_online,
            network::send_wol,
            discovery::discover_hosts,
            updater::check_for_update,
            updater::install_update,
            session::open_remote_session,
        ])
        .run(tauri::generate_context!())
        .expect("TailRemote Desktop Client çalıştırılırken hata oluştu");
}
