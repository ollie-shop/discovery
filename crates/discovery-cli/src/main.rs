use std::io::IsTerminal;

use clap::Parser;
use discovery_cli::cli::{Cli, Command};
use discovery_cli::config::Config;
use discovery_cli::{commands, run};

fn main() {
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("DISCOVERY_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    let code = rt.block_on(async move {
        match dispatch(cli).await {
            Ok(code) => code,
            Err(e) => {
                eprintln!("error: {e:#}");
                1
            }
        }
    });
    std::process::exit(code);
}

async fn dispatch(cli: Cli) -> anyhow::Result<i32> {
    let cfg = Config::load();
    let Some(command) = cli.command else {
        if cli.run.target.is_none() {
            use clap::CommandFactory;
            Cli::command().print_help()?;
            println!();
            return Ok(0);
        }
        return run::cmd_run(cli.run, cfg).await;
    };
    match command {
        Command::Run(args) => run::cmd_run(*args, cfg).await,
        Command::Replay { run, speed, out } => {
            let dir = discovery_cli::config::resolve_run(&run, &commands::out_dir(out, &cfg))?;
            let events = discovery_core::event::read_jsonl(&dir.join("events.jsonl"))?;
            discovery_tui::run_replay(events, speed).await?;
            Ok(0)
        }
        Command::Report { run, format, out } => {
            commands::cmd_report(&run, format, &commands::out_dir(out, &cfg))?;
            Ok(0)
        }
        Command::Review {
            run,
            id,
            mark,
            note,
            out,
        } => {
            let dir = discovery_cli::config::resolve_run(&run, &commands::out_dir(out, &cfg))?;
            match (id, mark) {
                (Some(id), Some(mark)) => {
                    commands::review::apply_review(
                        &dir,
                        &id,
                        commands::review::parse_mark(&mark)?,
                        &note,
                    )?;
                    println!("✓ {id} marked {mark}");
                }
                (None, None) => commands::review::interactive(&dir)?,
                _ => anyhow::bail!("pass both --id and --mark, or neither for interactive review"),
            }
            Ok(0)
        }
        Command::Runs { out } => {
            commands::cmd_runs(&commands::out_dir(out, &cfg))?;
            Ok(0)
        }
        Command::Profiles { cmd } => {
            commands::cmd_profiles(cmd, &cfg)?;
            Ok(0)
        }
        Command::Knowledge { cmd } => {
            commands::cmd_knowledge(cmd, &cfg)?;
            Ok(0)
        }
        Command::Data { cmd } => {
            commands::data::cmd_data(cmd, &cfg).await?;
            Ok(0)
        }
        Command::Schema { kind } => {
            commands::cmd_schema(kind)?;
            Ok(0)
        }
        Command::Doctor { profile } => {
            commands::doctor::cmd_doctor(profile, &cfg).await?;
            Ok(0)
        }
        Command::Browser { cmd } => {
            match cmd {
                discovery_cli::cli::BrowserCmd::Install { with_deps } => {
                    commands::browser::cmd_install(with_deps).await?
                }
            }
            Ok(0)
        }
        Command::Mcp => {
            discovery_cli::backend::serve(cfg).await?;
            Ok(0)
        }
    }
}
