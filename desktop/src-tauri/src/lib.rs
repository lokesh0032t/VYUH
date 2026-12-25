//! VYUH desktop backend (Tauri 2).

#[cfg(feature = "live")]
mod agent_source;
mod commands;
mod dto;
#[cfg(feature = "live")]
pub mod live;
mod sysmon;
#[cfg(feature = "live")]
mod tooling;

use commands::Backend;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Backend::new())
        .invoke_handler(tauri::generate_handler![
            commands::get_cluster_status,
            commands::list_agents,
            commands::get_agent,
            commands::list_tunnels,
            commands::list_routes,
            commands::list_events,
            commands::get_topology,
            commands::get_diagnostics,
            commands::get_system_stats,
            commands::get_monitor_series,
            commands::get_live_status,
            commands::connect_controller,
            commands::disconnect_controller,
            commands::create_tunnel,
            commands::tunnel_action_supported,
            commands::close_tunnel,
            commands::disconnect_agent,
            commands::generate_pki,
            commands::generate_agent_config,
            commands::build_agent_binary,
            commands::find_agent_source,
            commands::start_socks5,
            commands::stop_socks5,
            commands::start_http_proxy,
            commands::stop_http_proxy,
            commands::get_socks5_status,
            commands::get_http_proxy_status,
            commands::export_logs,
            commands::get_connect_defaults,
            commands::create_reverse_listener,
            commands::close_reverse_listener,
            commands::create_agent_chain,
        ])
        .build(tauri::generate_context!())
        .expect("error while building VYUH desktop application");

    app.run(|_app_handle, _event| {
        // On exit, stop any running proxies and the auto-started controller so
        // bound ports are released cleanly.
        #[cfg(feature = "live")]
        if let tauri::RunEvent::Exit = _event {
            use tauri::Manager;
            _app_handle.state::<Backend>().shutdown();
        }
    });
}
