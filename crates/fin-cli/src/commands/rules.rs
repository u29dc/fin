use std::path::PathBuf;

use serde_json::json;

use fin_sdk::config::load_config;
use fin_sdk::rules::load_rules;

use crate::commands::{CommandFailure, CommandResult, map_fin_error};
use crate::envelope::MetaExtras;
use crate::error::ExitCode;

fn as_opt_path(path: Option<&str>) -> Option<PathBuf> {
    path.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    })
}

pub fn run_show(path: Option<&str>) -> Result<CommandResult, CommandFailure> {
    let explicit_path = as_opt_path(path);
    let loaded_config = load_config(None).ok();
    let loaded = load_rules(explicit_path.as_deref(), loaded_config.as_ref(), None)
        .map_err(|error| map_fin_error("rules.show", error))?;

    let rule_count = loaded.config.rules.len();
    let domain_rule_count = loaded
        .config
        .rules
        .iter()
        .filter(|rule| rule.domain.is_some())
        .count();
    Ok(CommandResult {
        tool: "rules.show",
        data: json!({
            "rulesPath": loaded.resolved_path,
            "externalLoaded": loaded.external_loaded,
            "ruleCount": rule_count,
            "domainRuleCount": domain_rule_count,
            "warnOnUnmapped": loaded.config.warn_on_unmapped,
            "fallbackToRaw": loaded.config.fallback_to_raw,
        }),
        meta: MetaExtras::default(),
        exit_code: ExitCode::Success,
    })
}

pub fn run_validate(path: Option<&str>) -> Result<CommandResult, CommandFailure> {
    let explicit_path = as_opt_path(path);
    let loaded_config = load_config(None).ok();
    let resolved_path =
        fin_sdk::rules::resolve_rules_path(explicit_path.as_deref(), loaded_config.as_ref());

    match load_rules(explicit_path.as_deref(), loaded_config.as_ref(), None) {
        Ok(loaded) => {
            let rule_count = loaded.config.rules.len();
            let domain_rule_count = loaded
                .config
                .rules
                .iter()
                .filter(|rule| rule.domain.is_some())
                .count();
            Ok(CommandResult {
                tool: "rules.validate",
                data: json!({
                    "valid": true,
                    "errors": [],
                    "rulesPath": resolved_path,
                    "externalLoaded": loaded.external_loaded,
                    "ruleCount": rule_count,
                    "domainRuleCount": domain_rule_count,
                }),
                meta: MetaExtras::default(),
                exit_code: ExitCode::Success,
            })
        }
        Err(error) => {
            let message = error.to_string();
            Ok(CommandResult {
                tool: "rules.validate",
                data: json!({
                    "valid": false,
                    "errors": [{ "path": "$", "message": message }],
                    "rulesPath": resolved_path,
                    "externalLoaded": false,
                    "ruleCount": 0,
                }),
                meta: MetaExtras::default(),
                exit_code: ExitCode::Runtime,
            })
        }
    }
}
