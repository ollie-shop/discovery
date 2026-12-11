//! Command-line interface definition (clap).

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "discovery",
    version = discovery_core::display_version(),
    about = "Experience discovery harness: segment-first, sized, falsifiable hypotheses from data + browsing",
    long_about = None,
    args_conflicts_with_subcommands = true,
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Shorthand for `discovery run …`.
    #[command(flatten)]
    pub run: RunArgs,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run a discovery on a target.
    Run(Box<RunArgs>),
    /// Replay a finished run in the TUI.
    Replay {
        /// Run directory, run id, or `latest`.
        #[arg(default_value = "latest")]
        run: String,
        /// Playback speed multiplier.
        #[arg(long, default_value_t = 4.0)]
        speed: f32,
        #[arg(long, env = "DISCOVERY_OUT")]
        out: Option<PathBuf>,
    },
    /// Print a run's report.
    Report {
        #[arg(default_value = "latest")]
        run: String,
        #[arg(long, value_enum, default_value_t = ReportFormat::Md)]
        format: ReportFormat,
        #[arg(long, env = "DISCOVERY_OUT")]
        out: Option<PathBuf>,
    },
    /// Record human review marks on hypotheses (would_test / already_known / too_small / wrong).
    Review {
        #[arg(default_value = "latest")]
        run: String,
        /// Hypothesis id (e.g. H-003). Omit to review interactively.
        #[arg(long)]
        id: Option<String>,
        /// would_test | already_known | too_small | wrong
        #[arg(long)]
        mark: Option<String>,
        #[arg(long, default_value = "")]
        note: String,
        #[arg(long, env = "DISCOVERY_OUT")]
        out: Option<PathBuf>,
    },
    /// List recent runs.
    Runs {
        #[arg(long, env = "DISCOVERY_OUT")]
        out: Option<PathBuf>,
    },
    /// Manage profiles.
    Profiles {
        #[command(subcommand)]
        cmd: ProfilesCmd,
    },
    /// Browse knowledge packs.
    Knowledge {
        #[command(subcommand)]
        cmd: KnowledgeCmd,
    },
    /// Data utilities.
    Data {
        #[command(subcommand)]
        cmd: DataCmd,
    },
    /// Print a JSON Schema.
    Schema {
        #[arg(value_enum, default_value_t = SchemaKind::Report)]
        kind: SchemaKind,
    },
    /// Check your setup: LLM, Claude Code CLI, node/npx, browser.
    Doctor {
        #[arg(short, long)]
        profile: Option<String>,
    },
    /// Serve the harness as an MCP server over stdio (Claude Code, Codex, any MCP client).
    Mcp,
}

#[derive(Debug, Clone, Args, Default)]
pub struct RunArgs {
    /// What to analyze: URL, host (www.store.com), an id the profile resolves, or a local app.
    #[arg(short = 't', long)]
    pub target: Option<String>,

    /// Profile name or path (default from config, else `commerce` for hosts/URLs).
    #[arg(short = 'p', long, env = "DISCOVERY_PROFILE")]
    pub profile: Option<String>,

    /// Goal / question to focus the run.
    #[arg(short = 'g', long)]
    pub goal: Option<String>,

    /// Phases to run (comma separated): recon,data,taste,hypothesize,judge,prototype,draft.
    #[arg(long, value_delimiter = ',')]
    pub phases: Vec<String>,

    /// Model as provider/model (anthropic/claude-opus-5-5, openai/gpt-5, claude-code/claude-opus-5-5, mock/demo…).
    #[arg(short = 'm', long, env = "DISCOVERY_MODEL")]
    pub model: Option<String>,

    /// Reasoning effort: low | medium | high | xhigh | max.
    #[arg(long, env = "DISCOVERY_EFFORT")]
    pub effort: Option<String>,

    /// Directory with canonical data files (sessions.csv, events.parquet, …).
    #[arg(long)]
    pub data: Option<PathBuf>,

    /// Data connector to add, with its defaults: posthog, plausible. Repeat or comma-separate.
    /// Credentials come from the environment (POSTHOG_PROJECT_ID, POSTHOG_PERSONAL_API_KEY,
    /// PLAUSIBLE_API_KEY); see docs/profiles.md.
    #[arg(long = "source", value_name = "CONNECTOR", value_delimiter = ',')]
    pub sources: Vec<String>,

    /// Data window, e.g. 30d, 12w, 6m, 1y or 2026-01-01..2026-02-01.
    #[arg(long)]
    pub range: Option<String>,

    /// Number of synthetic shoppers (tasters) to run.
    #[arg(long)]
    pub tasters: Option<usize>,

    /// How many top hypotheses to prototype / draft.
    #[arg(long)]
    pub top_k: Option<usize>,

    /// Max turns per agent.
    #[arg(long)]
    pub max_turns: Option<u32>,

    /// Max agents running at the same time.
    #[arg(long)]
    pub parallel: Option<usize>,

    /// Stop starting new agents after this estimated spend (USD).
    #[arg(long)]
    pub budget_usd: Option<f64>,

    /// Headless: plain progress lines instead of the TUI (auto when stdout is not a TTY).
    #[arg(short = 'n', long)]
    pub non_interactive: bool,

    /// Print the final report JSON to stdout (implies -n).
    #[arg(long)]
    pub json: bool,

    /// Runs directory (default .discovery/runs).
    #[arg(long, env = "DISCOVERY_OUT")]
    pub out: Option<PathBuf>,

    /// Allow the browser to complete transactions (DANGEROUS; off by default).
    #[arg(long)]
    pub allow_transactions: bool,

    /// Show the browser window.
    #[arg(long)]
    pub headed: bool,

    /// Exit with code 2 when at least one accepted hypothesis has central size ≥ this value.
    #[arg(long)]
    pub fail_on: Option<f64>,
}

#[derive(Debug, Subcommand)]
pub enum ProfilesCmd {
    /// List available profiles.
    List,
    /// Show a resolved profile (after `extends`).
    Show { name: String },
    /// Validate a profile, by name (as `--profile` finds it, builtins included) or by path.
    Validate {
        /// Profile name, profile directory or `profile.toml`.
        profile: String,
    },
    /// Load a profile's data without a model: per source the rows per table, the mapped, props
    /// and dropped columns and the time range; then the funnel step counts and segment sizes.
    /// Exits non-zero when a source fails or loads no rows, or a funnel or segment rule fails.
    Test {
        /// Profile name, profile directory or `profile.toml`.
        profile: String,
        /// Target to resolve through the profile, as `discovery run -t` takes it.
        #[arg(short = 't', long)]
        target: String,
        /// Directory with canonical data files (sessions.csv, events.parquet, …).
        #[arg(long)]
        data: Option<PathBuf>,
        /// Data connector to add, with its defaults: posthog, plausible. Repeat or comma-separate.
        #[arg(long = "source", value_name = "CONNECTOR", value_delimiter = ',')]
        sources: Vec<String>,
        /// Data window, e.g. 30d, 12w, 6m, 1y or 2026-01-01..2026-02-01.
        #[arg(long)]
        range: Option<String>,
    },
    /// Scaffold a new profile.
    New {
        name: String,
        #[arg(long, default_value = "commerce")]
        extends: String,
        #[arg(long, default_value = "profiles")]
        dir: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum KnowledgeCmd {
    /// List knowledge packs.
    List {
        #[arg(short, long)]
        profile: Option<String>,
    },
    /// Print a knowledge pack.
    Show {
        id: String,
        #[arg(short, long)]
        profile: Option<String>,
    },
    /// Search knowledge packs.
    Search {
        query: String,
        #[arg(short, long)]
        profile: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DataCmd {
    /// Generate a synthetic commerce dataset with planted issues.
    Synth {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 20000)]
        sessions: usize,
        #[arg(long, default_value_t = 30)]
        days: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Load a directory of canonical files and print coverage.
    Import {
        dir: PathBuf,
        /// DuckDB file to write (default: in-memory).
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Run a read-only SQL query against a run's workspace.
    Query {
        run: String,
        sql: String,
        #[arg(long, env = "DISCOVERY_OUT")]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ReportFormat {
    Md,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum SchemaKind {
    Report,
    Profile,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_flag_prints_the_stability_label() {
        for flag in ["--version", "-V"] {
            let err = Cli::try_parse_from(["discovery", flag]).unwrap_err();
            assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
            assert_eq!(
                err.to_string(),
                format!("discovery {}\n", discovery_core::display_version())
            );
            assert!(err.to_string().ends_with(" (alpha)\n"));
        }
    }
}
