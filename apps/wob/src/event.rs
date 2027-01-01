use serde::Serialize;

use crate::{commands::status::StatusReport, verdict::Report};

/// Everything the program can say. The commands only send events, and each output in `ui` decides
/// how they look. These names are what scripts read with `--json`, so don't rename them lightly.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event<'a> {
    Started {
        task: &'a str,
        log: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        rerun: Option<&'a str>,
    },
    Output {
        task: &'a str,
        log: &'a str,
        line: &'a str,
    },
    Finished {
        task: &'a str,
        ok: bool,
        /// Neither passed nor failed.
        no_result: bool,
        seconds: u64,
        log: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        rerun: Option<&'a str>,
    },
    Check(&'a Check),
    Item {
        kind: &'a str,
        name: &'a str,
        summary: &'a str,
    },
    Group {
        name: &'a str,
        summary: &'a str,
    },
    Skipped {
        task: &'a str,
        reason: &'a str,
    },
    /// What a script in the VM printed.
    Result {
        text: &'a str,
    },
    /// What a test says about a fix, from `wob prove`.
    Verdict(&'a Report),
    /// Read-only lab snapshot, from `wob status`.
    Status(&'a StatusReport),
    Summary {
        ok: bool,
        message: &'a str,
    },
    Hint {
        text: &'a str,
    },
    Error {
        message: String,
    },
}

#[derive(Serialize)]
pub struct Check {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Warning,
    Failed,
}

impl Check {
    pub fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Ok,
            detail: detail.into(),
            fix: None,
        }
    }

    pub fn warning(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Warning,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }

    pub fn failed(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Failed,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
}
