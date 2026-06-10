use std::path::PathBuf;

use serde_json::to_value;

use fin_sdk::{HealthCheckOptions, HealthStatus, run_health_checks};

use crate::commands::{CommandFailure, CommandResult, GlobalOptions};
use crate::envelope::MetaExtras;
use crate::error::{CliError, ErrorCode, ExitCode};

pub fn run(options: &GlobalOptions) -> Result<CommandResult, CommandFailure> {
    let report = run_health_checks(HealthCheckOptions {
        db_path: options.db.as_ref().map(PathBuf::from),
        ..HealthCheckOptions::default()
    });

    let data = to_value(&report).map_err(|error| CommandFailure {
        tool: "health",
        error: CliError::new(
            ErrorCode::Runtime,
            format!("failed to serialize health payload: {error}"),
            "report this bug",
        ),
    })?;

    let exit_code = match report.status {
        HealthStatus::Blocked => ExitCode::Blocked,
        _ => ExitCode::Success,
    };

    Ok(CommandResult {
        tool: "health",
        data,
        meta: MetaExtras::default(),
        exit_code,
    })
}
