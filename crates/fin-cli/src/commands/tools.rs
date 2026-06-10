use serde_json::json;

use fin_sdk::SDK_VERSION;

use crate::commands::{CommandFailure, CommandResult};
use crate::envelope::MetaExtras;
use crate::error::{CliError, ErrorCode, ExitCode};
use crate::registry::{global_flags, tool_registry};

pub fn run(name: Option<&str>) -> Result<CommandResult, CommandFailure> {
    let tools = tool_registry();
    if let Some(name) = name {
        let Some(tool) = tools.iter().find(|candidate| candidate.name == name) else {
            return Err(CommandFailure {
                tool: "tools",
                error: CliError::new(
                    ErrorCode::NotFound,
                    format!("Tool \"{name}\" not found"),
                    "Run `fin tools` to list all available tools",
                ),
            });
        };

        return Ok(CommandResult {
            tool: "tools",
            data: json!({ "tool": tool }),
            meta: MetaExtras::default(),
            exit_code: ExitCode::Success,
        });
    }

    let total = tools.len();

    Ok(CommandResult {
        tool: "tools",
        data: json!({
            "version": SDK_VERSION,
            "tools": tools,
            "globalFlags": global_flags(),
            "outputFormats": ["json", "toon"],
            "defaultOutputFormat": "json",
        }),
        meta: MetaExtras {
            count: Some(total),
            total: None,
            has_more: None,
        },
        exit_code: ExitCode::Success,
    })
}
