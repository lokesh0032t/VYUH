//! `vyuh tui` — run the controller with the operator TUI attached.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use vyuh_config::ControllerConfig;
use vyuh_controller::Controller;
use vyuh_tui::theme::Theme;

#[derive(Parser)]
pub struct Args {
    /// Path to the controller TOML configuration.
    #[arg(short, long)]
    config: PathBuf,

    /// Use the monochrome theme.
    #[arg(long)]
    monochrome: bool,
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    let config: ControllerConfig =
        vyuh_config::load(&args.config).context("loading controller config")?;
    let controller = Controller::new(config).context("initialising controller")?;

    // Run the accept loop and stale sweep in the background.
    let net = controller.clone();
    tokio::spawn(async move {
        if let Err(e) = net.run().await {
            tracing::error!(error = %e, "controller run loop ended");
        }
    });
    let sweeper = controller.clone();
    tokio::spawn(async move {
        let mut t = tokio::time::interval(Duration::from_secs(10));
        loop {
            t.tick().await;
            sweeper.sweep_stale(Duration::from_secs(45));
        }
    });

    let theme = if args.monochrome {
        Theme::monochrome()
    } else {
        Theme::dark()
    };

    // The TUI is a blocking render loop; run it off the async runtime. Pass a
    // runtime handle so operator actions (opening tunnels) can be spawned.
    let tui_controller = controller.clone();
    let rt = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || vyuh_tui::run(tui_controller, theme, rt))
        .await
        .context("TUI task join")?
        .context("TUI render loop")?;
    Ok(())
}
