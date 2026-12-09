//! `discovery run` — the interactive (TUI) or headless run driver.

use std::io::IsTerminal;

use discovery_core::{EventEnvelope, RunEvent};
use discovery_tui::{RunState, TuiControl, render_line, summary_text};
use tokio::sync::broadcast;

use crate::app;
use crate::cli::RunArgs;
use crate::config::Config;

pub async fn cmd_run(args: RunArgs, cfg: Config) -> anyhow::Result<i32> {
    let interactive = !(args.non_interactive || args.json)
        && std::io::stdout().is_terminal()
        && std::io::stdin().is_terminal();

    let mut prepared = app::prepare(&args, &cfg).await?;
    // Install the browser runtime now, while the terminal is ours, so downloads show progress.
    if let Some(browser) = prepared.browser.clone()
        && let Err(e) = browser
            .launcher(&crate::commands::browser::StderrProgress::new())
            .await
    {
        prepared.warnings.push(app::browser_disabled(&e));
        prepared.browser = None;
    }
    let run = prepared.run.clone();
    let fail_on = prepared.fail_on;
    if !interactive {
        eprintln!(
            "discovery {} ▸ {} ▸ profile {} ▸ {} ▸ run {}",
            discovery_core::display_version(),
            run.target.display_name,
            run.profile,
            prepared.model_spec,
            run.run_id
        );
        for w in &prepared.warnings {
            eprintln!("warning: {w}");
        }
    }
    let title = format!("{} ▸ {}", run.target.display_name, run.profile);

    let writer = run.events.spawn_jsonl_writer(&run.paths.events());
    let rx = run.events.subscribe();

    let events = run.events.clone();
    let engine = tokio::spawn(async move {
        let r = app::execute(prepared).await;
        if let Err(e) = &r {
            app::emit_failure(&events, e);
        }
        r
    });

    // Ctrl-C → cancel (the TUI handles keys itself in raw mode).
    let cancel = run.cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel.cancel();
        }
    });

    if interactive {
        let ctl = TuiControl {
            cancel: run.cancel.clone(),
            title,
        };
        let _ = discovery_tui::run_live(rx, ctl).await?;
        if !engine.is_finished() {
            // The user left the TUI while the run was going: cancel and wait for a clean stop.
            run.cancel.cancel();
            eprintln!("cancelling run… (waiting for agents to stop)");
        }
    } else {
        let color = std::io::stderr().is_terminal();
        let state = print_headless(rx, color).await;
        eprintln!("\n{}", summary_text(&state));
    }

    let result = engine.await?;
    let _ = writer.await;
    match result {
        Ok(report) => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", app::display_path(&run.paths.report_md()));
            }
            Ok(app::exit_code(&report, fail_on))
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            eprintln!("events: {}", app::display_path(&run.paths.events()));
            Ok(1)
        }
    }
}

/// Print one line per event to stderr until the run finishes; returns the folded state.
pub async fn print_headless(mut rx: broadcast::Receiver<EventEnvelope>, color: bool) -> RunState {
    let mut state = RunState::default();
    // Hypotheses/ruler are re-emitted on every update; print a line only when it changes.
    let mut last: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    loop {
        match rx.recv().await {
            Ok(env) => {
                state.apply(&env);
                if let Some(line) = render_line(&env, color) {
                    let key = match &env.event {
                        RunEvent::ArtifactRecorded { artifact } => Some(artifact.id().to_string()),
                        _ => None,
                    };
                    let body = line
                        .split_once("  ")
                        .map(|(_, b)| b.to_string())
                        .unwrap_or_else(|| line.clone());
                    let repeated = key
                        .as_ref()
                        .map(|k| last.get(k) == Some(&body))
                        .unwrap_or(false);
                    if let Some(k) = key {
                        last.insert(k, body);
                    }
                    if !repeated {
                        eprintln!("{line}");
                    }
                }
                if matches!(env.event, RunEvent::RunFinished { .. }) {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(n)) => eprintln!("… {n} events skipped"),
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    state
}
