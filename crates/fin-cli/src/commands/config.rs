use std::fs;

use serde::Serialize;
use serde_json::json;

use fin_sdk::config::{parse_fin_config, resolve_config_path};
use fin_sdk::error::FinError;
use fin_sdk::{FinSdkError, build_config_show};

use crate::commands::{CommandFailure, CommandResult};
use crate::envelope::MetaExtras;
use crate::error::{CliError, ErrorCode, ExitCode};

#[derive(Debug, Clone, Serialize)]
struct ValidationError {
    path: String,
    message: String,
}

fn map_fin_error(error: FinError) -> CliError {
    match error {
        FinError::ConfigNotFound { path } => CliError::new(
            ErrorCode::NoConfig,
            format!("Config file not found: {}", path.display()),
            "Copy fin.config.template.toml to data/fin.config.toml (or set FIN_CONFIG_PATH)",
        ),
        FinError::ConfigInvalid { path, message } => CliError::new(
            ErrorCode::InvalidConfig,
            format!("Invalid config at {}: {message}", path.display()),
            "Run `fin config validate` for structured diagnostics",
        ),
        other => CliError::new(
            ErrorCode::Runtime,
            format!("Failed to read config: {other}"),
            "Verify config path and file permissions, then retry",
        ),
    }
}

fn map_sdk_error(error: FinSdkError) -> CliError {
    match error {
        FinSdkError::ConfigNotFound { path } => CliError::new(
            ErrorCode::NoConfig,
            format!("Config file not found: {path}"),
            "Copy fin.config.template.toml to data/fin.config.toml (or set FIN_CONFIG_PATH)",
        ),
        FinSdkError::ConfigRead { path, message } | FinSdkError::ConfigParse { path, message } => {
            CliError::new(
                ErrorCode::InvalidConfig,
                format!("Invalid config at {path}: {message}"),
                "Run `fin config validate` for structured diagnostics",
            )
        }
        other => CliError::new(
            ErrorCode::Runtime,
            format!("Failed to read config: {other}"),
            "Verify config path and file permissions, then retry",
        ),
    }
}

pub fn run_show() -> Result<CommandResult, CommandFailure> {
    let data = build_config_show(None).map_err(|error| CommandFailure {
        tool: "config.show",
        error: map_sdk_error(error),
    })?;

    Ok(CommandResult {
        tool: "config.show",
        data: json!(data),
        meta: MetaExtras::default(),
        exit_code: ExitCode::Success,
    })
}

pub fn run_validate() -> Result<CommandResult, CommandFailure> {
    let config_path = resolve_config_path(None);
    if !config_path.exists() {
        return Err(CommandFailure {
            tool: "config.validate",
            error: CliError::new(
                ErrorCode::NoConfig,
                format!("Config file not found: {}", config_path.display()),
                "Copy fin.config.template.toml to data/fin.config.toml (or set FIN_CONFIG_PATH)",
            ),
        });
    }

    let raw = fs::read_to_string(&config_path).map_err(|error| CommandFailure {
        tool: "config.validate",
        error: CliError::new(
            ErrorCode::InvalidConfig,
            format!("Failed to read {}: {error}", config_path.display()),
            "Verify file permissions and TOML file encoding",
        ),
    })?;

    let config_path_str = config_path.display().to_string();
    let parse_result = parse_fin_config(&raw);

    let (valid, errors, exit_code) = match parse_result {
        Ok(_) => (true, Vec::<ValidationError>::new(), ExitCode::Success),
        Err(FinError::InvalidInput { code, message }) => {
            let path = match code {
                "CONFIG_EMPTY_ACCOUNTS" => "accounts",
                "CONFIG_EMPTY_BANKS" => "banks",
                _ => "$",
            };
            (
                false,
                vec![ValidationError {
                    path: path.to_string(),
                    message,
                }],
                ExitCode::Runtime,
            )
        }
        Err(other) => {
            return Err(CommandFailure {
                tool: "config.validate",
                error: map_fin_error(FinError::ConfigInvalid {
                    path: config_path,
                    message: other.to_string(),
                }),
            });
        }
    };

    Ok(CommandResult {
        tool: "config.validate",
        data: json!({
            "valid": valid,
            "errors": errors,
            "configPath": config_path_str,
        }),
        meta: MetaExtras::default(),
        exit_code,
    })
}
