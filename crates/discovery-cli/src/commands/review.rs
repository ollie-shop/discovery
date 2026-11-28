//! `discovery review` — record human review marks on hypotheses.
//!
//! Marks are written into `report.json` (`hypotheses[].review`) and appended to
//! `reviews.jsonl` in the run directory (labelled data to calibrate the harness).

use std::io::{BufRead, Write};
use std::path::Path;

use chrono::Utc;
use discovery_core::{HumanReview, Report, ReviewMark};

pub fn parse_mark(s: &str) -> anyhow::Result<ReviewMark> {
    Ok(
        match s
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' '], "_")
            .as_str()
        {
            "would_test" | "wouldtest" | "testaria" | "t" | "1" => ReviewMark::WouldTest,
            "already_known" | "known" | "ja_sabiamos" | "k" | "2" => ReviewMark::AlreadyKnown,
            "too_small" | "small" | "pequena" | "s" | "3" => ReviewMark::TooSmall,
            "wrong" | "errada" | "w" | "4" => ReviewMark::Wrong,
            other => anyhow::bail!(
                "unknown mark '{other}' (use would_test, already_known, too_small, wrong)"
            ),
        },
    )
}

fn reviewer() -> String {
    std::env::var("DISCOVERY_REVIEWER")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "reviewer".into())
}

pub fn apply_review(run_dir: &Path, id: &str, mark: ReviewMark, note: &str) -> anyhow::Result<()> {
    let path = run_dir.join("report.json");
    let mut report: Report = serde_json::from_slice(&std::fs::read(&path)?)?;
    let review = HumanReview {
        mark,
        note: note.to_string(),
        reviewer: reviewer(),
        at: Some(Utc::now()),
    };
    let h = report
        .hypotheses
        .iter_mut()
        .find(|h| h.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| anyhow::anyhow!("hypothesis {id} not found in {}", path.display()))?;
    h.review = Some(review.clone());
    std::fs::write(&path, serde_json::to_vec_pretty(&report)?)?;
    let line = serde_json::json!({ "hypothesis": id, "review": review });
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(run_dir.join("reviews.jsonl"))?;
    writeln!(f, "{line}")?;
    Ok(())
}

/// Interactive loop over hypotheses on stdin.
pub fn interactive(run_dir: &Path) -> anyhow::Result<()> {
    let report: Report = serde_json::from_slice(&std::fs::read(run_dir.join("report.json"))?)?;
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    println!(
        "Reviewing {} hypotheses in {}",
        report.hypotheses.len(),
        run_dir.display()
    );
    println!(
        "Marks: [t] would test · [k] already known · [s] too small · [w] wrong · [enter] skip · [q] quit\n"
    );
    for h in &report.hypotheses {
        let size = h
            .sizing
            .as_ref()
            .map(|s| {
                format!(
                    "{:.0}–{:.0}–{:.0} {}/month ({:?})",
                    s.per_month.low, s.per_month.central, s.per_month.high, s.unit, s.label
                )
            })
            .unwrap_or_else(|| "unsized".into());
        println!(
            "{} [{:?}] {}\n  {}\n  If we {} then {} because {}\n  falsifier: {}",
            h.id,
            h.kind,
            h.title,
            size,
            h.statement.if_we,
            h.statement.then,
            h.statement.because,
            h.falsifier
        );
        if let Some(r) = &h.review {
            println!("  current mark: {:?} {}", r.mark, r.note);
        }
        print!("  mark> ");
        out.flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "q" {
            break;
        }
        let (mark_s, note) = line.split_once(' ').unwrap_or((line, ""));
        match parse_mark(mark_s) {
            Ok(mark) => {
                apply_review(run_dir, &h.id, mark, note.trim())?;
                println!("  ✓ saved");
            }
            Err(e) => println!("  ✗ {e}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks() {
        assert_eq!(parse_mark("Would test").unwrap(), ReviewMark::WouldTest);
        assert_eq!(parse_mark("errada").unwrap(), ReviewMark::Wrong);
        assert!(parse_mark("maybe").is_err());
    }
}
