//! Diagnostics shared by validation and knowledge loading.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// File (or `file#key`) the diagnostic refers to.
    pub path: Option<String>,
}

impl Diagnostic {
    pub fn error(message: impl Into<String>, path: Option<String>) -> Self {
        Diagnostic {
            severity: Severity::Error,
            message: message.into(),
            path,
        }
    }
    pub fn warning(message: impl Into<String>, path: Option<String>) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            message: message.into(),
            path,
        }
    }
    pub fn info(message: impl Into<String>, path: Option<String>) -> Self {
        Diagnostic {
            severity: Severity::Info,
            message: message.into(),
            path,
        }
    }
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        match &self.path {
            Some(p) => write!(f, "{sev}: {} ({p})", self.message),
            None => write!(f, "{sev}: {}", self.message),
        }
    }
}
