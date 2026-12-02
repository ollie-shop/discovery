//! Live TUI demo over a synthetic, timed event stream (no LLM, no network).
//!
//! ```text
//! cargo run -p discovery-ai-tui --example tui_demo               # live run, 10x speed
//! cargo run -p discovery-ai-tui --example tui_demo -- --speed 4  # slower
//! cargo run -p discovery-ai-tui --example tui_demo -- --replay   # replay mode (space pauses, → steps)
//! ```
//!
//! The script is `discovery_tui::fixtures::sample_script()`: about four simulated minutes
//! of recon → data → three parallel tasters → hypothesize → judge → prototype → report.
//! Press `esc` to cancel (the demo then ends the run as cancelled), `?` for help.

use std::io::IsTerminal;
use std::time::Duration;

use discovery_core::event::{EventBus, RunEvent};
use discovery_core::{RunStatus, Usage};
use discovery_tui::{TuiControl, fixtures, run_live, run_replay};
use tokio_util::sync::CancellationToken;

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let speed: f32 = arg_value(&args, "--speed")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10.0_f32)
        .max(0.1);
    if !std::io::stdout().is_terminal() {
        eprintln!(
            "tui_demo needs a terminal; try `cargo run -p discovery-ai-tui --example tui_demo` in one."
        );
        return Ok(());
    }

    if args.iter().any(|a| a == "--replay") {
        run_replay(fixtures::sample_events(), speed).await?;
        return Ok(());
    }

    let bus = EventBus::default();
    let rx = bus.subscribe();
    let cancel = CancellationToken::new();

    let producer = {
        let bus = bus.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            for (delay_ms, event) in fixtures::sample_script() {
                let wait = Duration::from_secs_f64(delay_ms as f64 / 1000.0 / speed as f64);
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = cancel.cancelled() => {
                        bus.emit(RunEvent::Log {
                            level: discovery_core::event::LogLevel::Warn,
                            message: "run cancelled by the user".into(),
                        });
                        bus.emit(RunEvent::RunFinished {
                            status: RunStatus::Cancelled,
                            report_path: None,
                            usage: Usage::default(),
                        });
                        return;
                    }
                }
                bus.emit(event);
            }
        })
    };

    let exit = run_live(
        rx,
        TuiControl {
            cancel: cancel.clone(),
            title: "www.store.com (demo)".into(),
        },
    )
    .await?;
    cancel.cancel();
    let _ = producer.await;
    println!("tui exited: {exit:?}");
    Ok(())
}
