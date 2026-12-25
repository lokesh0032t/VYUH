//! VYUH desktop backend (Tauri 2).

mod commands;
mod demo;
mod dto;
#[cfg(feature = "live")]
pub mod live;
mod sysmon;

use commands::Backend;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Backend::new())
        .invoke_handler(tauri::generate_handler![
            commands::get_data_source,
            commands::set_data_source,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running VYUH desktop application");
}
