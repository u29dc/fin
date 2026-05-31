use serde_json::json;

use fin_sdk::{DomainAuditOptions, audit_domains, set_journal_entry_domain};

use crate::commands::{CommandFailure, CommandResult, map_fin_error, open_runtime};
use crate::envelope::MetaExtras;
use crate::error::ExitCode;

pub fn run_set(
    db: Option<&str>,
    journal_entry_id: &str,
    domain: &str,
    dry_run: bool,
) -> Result<CommandResult, CommandFailure> {
    let mut runtime = open_runtime("domains.set", db, dry_run)?;
    let config = runtime.config().clone();
    let result = set_journal_entry_domain(
        runtime.connection_mut(),
        &config,
        journal_entry_id,
        domain,
        dry_run,
    )
    .map_err(|error| map_fin_error("domains.set", error))?;

    Ok(CommandResult {
        tool: "domains.set",
        data: json!({
            "journalEntryId": result.journal_entry_id,
            "previousDomain": result.previous_domain,
            "domain": result.domain,
            "dryRun": result.dry_run,
        }),
        text: format!(
            "{}: {} -> {} | dry-run={}",
            result.journal_entry_id, result.previous_domain, result.domain, result.dry_run
        ),
        meta: MetaExtras::default(),
        exit_code: ExitCode::Success,
    })
}

pub fn run_audit(
    db: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    group: Option<&str>,
    limit: usize,
    min_amount_minor: Option<i64>,
) -> Result<CommandResult, CommandFailure> {
    let runtime = open_runtime("domains.audit", db, true)?;
    let rows = audit_domains(
        runtime.connection(),
        runtime.config(),
        &DomainAuditOptions {
            from: from.map(ToOwned::to_owned),
            to: to.map(ToOwned::to_owned),
            group: group.map(ToOwned::to_owned),
            limit,
            min_amount_minor,
        },
    )
    .map_err(|error| map_fin_error("domains.audit", error))?;
    let unknown = rows
        .iter()
        .find(|row| row.domain == fin_sdk::UNKNOWN_DOMAIN_ID)
        .map(|row| row.transaction_count)
        .unwrap_or(0);

    Ok(CommandResult {
        tool: "domains.audit",
        data: json!({
            "domains": rows,
            "unknownCount": unknown,
        }),
        text: format!("{} domains | unknown={unknown}", rows.len()),
        meta: MetaExtras {
            count: Some(rows.len()),
            total: None,
            has_more: None,
        },
        exit_code: ExitCode::Success,
    })
}
