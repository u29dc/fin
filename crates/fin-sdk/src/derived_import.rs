//! Strict, date-only statement reconstruction. Derived identities never occupy a bank ID field.
use std::collections::HashSet;
use std::path::Path;

use csv::ReaderBuilder;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::categories::map_category_to_account;
use crate::config::FinConfig;
use crate::domains::{DomainAssignment, DomainDefinition, assign_domain, ensure_domain_exists};
use crate::error::{FinError, Result};
use crate::import::CanonicalTransaction;
use crate::rules::NameMappingConfig;
use crate::sanitize::sanitize_description;

const REQUIRED: [&str; 10] = [
    "Derived ID",
    "Date",
    "Date Precision",
    "Amount",
    "Currency",
    "Description",
    "Source File",
    "Source SHA256",
    "Source Page",
    "Source Row",
];
const OPTIONAL: [&str; 8] = [
    "Name",
    "Balance",
    "Counter Account",
    "Category",
    "Domain",
    "Native Transaction ID",
    "Clean Description",
    "Counter Splits",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterSplit {
    pub account_id: String,
    pub amount_minor: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedEvidence {
    pub account_id: String,
    pub derived_id: String,
    pub posted_date: String,
    pub date_precision: String,
    pub amount_minor: i64,
    pub currency: String,
    pub description: String,
    pub name: Option<String>,
    pub balance_minor: Option<i64>,
    pub counter_account: Option<String>,
    pub counter_splits: Option<Vec<CounterSplit>>,
    pub category: Option<String>,
    pub domain: Option<String>,
    pub clean_description: Option<String>,
    pub source_file: String,
    pub source_sha256: String,
    pub source_page: u32,
    pub source_row: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct DerivedRow {
    pub evidence: DerivedEvidence,
    pub native_transaction_id: Option<String>,
    pub import_file: String,
    pub csv_row: u64,
}

#[derive(Debug, Default)]
pub(crate) struct DerivedImportSummary {
    pub created: usize,
    pub skipped: usize,
    pub reconciled: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedProvenance {
    pub evidence: DerivedEvidence,
    pub native_record: Option<serde_json::Value>,
}

fn invalid(message: impl Into<String>) -> FinError {
    FinError::InvalidInput {
        code: "DERIVED_IMPORT_INVALID",
        message: message.into(),
    }
}

fn row_error(row: &DerivedRow, error: impl std::fmt::Display) -> FinError {
    invalid(format!(
        "{} row {} ({}): {error}",
        row.import_file, row.csv_row, row.evidence.derived_id
    ))
}

fn optional(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

/// Exact two-decimal minor-unit parsing. No floating point, exponent or grouping syntax.
fn money(value: &str) -> Result<i64> {
    let (negative, digits) = if let Some(rest) = value.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = value.strip_prefix('+') {
        (false, rest)
    } else {
        (false, value)
    };
    let parts = digits.split('.').collect::<Vec<_>>();
    if parts.is_empty()
        || parts.len() > 2
        || parts[0].is_empty()
        || !parts[0].bytes().all(|b| b.is_ascii_digit())
        || (parts.len() == 2
            && (parts[1].is_empty()
                || parts[1].len() > 2
                || !parts[1].bytes().all(|b| b.is_ascii_digit())))
    {
        return Err(invalid(format!("invalid two-decimal amount: {value}")));
    }
    let whole = parts[0]
        .parse::<i128>()
        .map_err(|_| invalid("amount overflow"))?;
    let fraction = if parts.len() == 2 {
        parts[1]
            .parse::<i128>()
            .map_err(|_| invalid("amount overflow"))?
            * if parts[1].len() == 1 { 10 } else { 1 }
    } else {
        0
    };
    let minor = whole
        .checked_mul(100)
        .and_then(|v| v.checked_add(fraction))
        .ok_or_else(|| invalid("amount overflow"))?;
    i64::try_from(if negative { -minor } else { minor }).map_err(|_| invalid("amount overflow"))
}

fn validate_date(value: &str) -> Result<()> {
    let b = value.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return Err(invalid(format!("Date must be YYYY-MM-DD: {value}")));
    }
    let year: u32 = value[0..4].parse().map_err(|_| invalid("invalid year"))?;
    let month: u32 = value[5..7].parse().map_err(|_| invalid("invalid month"))?;
    let day: u32 = value[8..10].parse().map_err(|_| invalid("invalid day"))?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    if year == 0 || day == 0 || day > days {
        return Err(invalid(format!("invalid calendar date: {value}")));
    }
    Ok(())
}

pub(crate) fn parse_csv(path: &Path, account: &str) -> Result<Vec<DerivedRow>> {
    let mut reader = ReaderBuilder::new()
        .flexible(false)
        .from_path(path)
        .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    let headers = reader
        .headers()
        .map_err(|e| invalid(e.to_string()))?
        .clone();
    let mut seen = HashSet::new();
    for name in &headers {
        if !seen.insert(name) || (!REQUIRED.contains(&name) && !OPTIONAL.contains(&name)) {
            return Err(invalid(format!(
                "{}: unknown or duplicate column {name}",
                path.display()
            )));
        }
    }
    for name in REQUIRED {
        if !seen.contains(name) {
            return Err(invalid(format!(
                "{}: missing column {name}",
                path.display()
            )));
        }
    }
    let mut rows = Vec::new();
    for (index, record) in reader.records().enumerate() {
        let csv_row = index as u64 + 2;
        let parse = || -> Result<DerivedRow> {
            let record = record.map_err(|e| invalid(e.to_string()))?;
            let value = |name: &str| {
                headers
                    .iter()
                    .position(|h| h == name)
                    .and_then(|i| record.get(i))
                    .unwrap_or("")
                    .trim()
            };
            for name in REQUIRED {
                if value(name).is_empty() {
                    return Err(invalid(format!("missing {name}")));
                }
            }
            validate_date(value("Date"))?;
            if value("Date Precision") != "day" {
                return Err(invalid("Date Precision must be day"));
            }
            let id = value("Derived ID");
            if !id.contains(':')
                || id.len() > 256
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b))
            {
                return Err(invalid(
                    "Derived ID must be a namespaced ASCII identity (for example pdf:<stable-id>)",
                ));
            }
            let currency = value("Currency");
            if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(invalid("Currency must be a three-letter uppercase code"));
            }
            let sha = value("Source SHA256");
            if sha.len() != 64
                || !sha
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(invalid(
                    "Source SHA256 must contain 64 lowercase hex digits",
                ));
            }
            let positive = |name: &str| -> Result<u32> {
                let raw = value(name);
                if !raw.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid(format!("{name} must be a positive integer")));
                }
                raw.parse::<u32>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| invalid(format!("{name} must be a positive integer")))
            };
            Ok(DerivedRow {
                evidence: DerivedEvidence {
                    account_id: account.to_owned(),
                    derived_id: id.to_owned(),
                    posted_date: value("Date").to_owned(),
                    date_precision: "day".to_owned(),
                    amount_minor: money(value("Amount"))?,
                    currency: currency.to_owned(),
                    description: value("Description").to_owned(),
                    name: optional(value("Name")),
                    balance_minor: optional(value("Balance")).map(|v| money(&v)).transpose()?,
                    counter_account: optional(value("Counter Account")),
                    counter_splits: optional(value("Counter Splits"))
                        .map(|v| {
                            serde_json::from_str::<Vec<CounterSplit>>(&v)
                                .map_err(|e| invalid(format!("Counter Splits: {e}")))
                        })
                        .transpose()?,
                    category: optional(value("Category")),
                    domain: optional(value("Domain")),
                    clean_description: optional(value("Clean Description")),
                    source_file: value("Source File").to_owned(),
                    source_sha256: sha.to_owned(),
                    source_page: positive("Source Page")?,
                    source_row: positive("Source Row")?,
                },
                native_transaction_id: optional(value("Native Transaction ID")),
                import_file: path.display().to_string(),
                csv_row,
            })
        };
        rows.push(parse().map_err(|e| invalid(format!("{} row {csv_row}: {e}", path.display())))?);
    }
    if rows.is_empty() {
        return Err(invalid(format!(
            "{}: no derived transaction rows",
            path.display()
        )));
    }
    Ok(rows)
}

fn validate_account(connection: &Connection, id: &str, currency: &str, asset: bool) -> Result<()> {
    let found: Option<(String, String, i64)> = connection
        .query_row(
            "SELECT account_type, currency, active FROM chart_of_accounts WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    match found {
        Some((kind, code, 1)) if (kind == "asset") == asset && code == currency => Ok(()),
        _ => Err(invalid(format!(
            "account {id} must be an existing active {} account in {currency}",
            if asset { "asset" } else { "non-asset" }
        ))),
    }
}

fn is_transfer_counter(id: &str) -> bool {
    id == "Equity:Transfers"
        || id.starts_with("Equity:Transfers:")
        || id == "Equity:Investments"
        || id.starts_with("Equity:Investments:")
}

fn insert_row(
    connection: &Connection,
    row: &DerivedRow,
    config: &FinConfig,
    rules: &NameMappingConfig,
    domains: &[DomainDefinition],
) -> Result<String> {
    let e = &row.evidence;
    validate_account(connection, &e.account_id, &e.currency, true)?;
    let mut mapped = sanitize_description(&e.description, rules);
    if !mapped.matched
        && let Some(name) = &e.name
    {
        mapped = sanitize_description(name, rules);
    }
    let clean = e.clean_description.clone().unwrap_or_else(|| {
        if mapped.matched {
            mapped.clean_description
        } else {
            e.description.clone()
        }
    });
    let category = e.category.as_deref().or(mapped.category.as_deref());
    let mapped_account =
        map_category_to_account(category, &clean, e.amount_minor > 0, Some(&e.account_id));
    if e.category.is_some()
        && (mapped_account == "Expenses:Uncategorized"
            || (mapped_account == "Income:Other" && category != Some("other")))
    {
        return Err(invalid(
            "explicit Category does not resolve to a supported account; use Counter Account",
        ));
    }
    let opposite = e
        .amount_minor
        .checked_neg()
        .ok_or_else(|| invalid("amount cannot be negated"))?;
    let counters = if let Some(splits) = &e.counter_splits {
        if e.counter_account.is_some() || e.category.is_some() || splits.len() < 2 {
            return Err(invalid(
                "Counter Splits requires at least two entries and cannot be combined with Counter Account or Category",
            ));
        }
        let mut seen = HashSet::new();
        let mut sum = 0i64;
        for split in splits {
            if !seen.insert(&split.account_id)
                || split.amount_minor == 0
                || split.amount_minor.signum() != opposite.signum()
            {
                return Err(invalid(
                    "split accounts must be distinct and amounts nonzero with the counter-posting sign",
                ));
            }
            validate_account(connection, &split.account_id, &e.currency, false)?;
            let kind: String = connection.query_row(
                "SELECT account_type FROM chart_of_accounts WHERE id=?1",
                [&split.account_id],
                |r| r.get(0),
            )?;
            if e.amount_minor >= 0 || (kind != "expense" && !is_transfer_counter(&split.account_id))
            {
                return Err(invalid(
                    "Counter Splits currently supports outgoing expense and internal-transfer portions only",
                ));
            }
            sum = sum
                .checked_add(split.amount_minor)
                .ok_or_else(|| invalid("split amount overflow"))?;
        }
        if sum != opposite {
            return Err(invalid(
                "Counter Splits amounts must exactly equal the negative source amount",
            ));
        }
        splits.clone()
    } else {
        let counter = e.counter_account.clone().unwrap_or(mapped_account);
        validate_account(connection, &counter, &e.currency, false)?;
        vec![CounterSplit {
            account_id: counter,
            amount_minor: opposite,
        }]
    };
    let is_transfer = counters.iter().all(|c| is_transfer_counter(&c.account_id));
    let counter_ids = counters
        .iter()
        .map(|c| c.account_id.clone())
        .collect::<Vec<_>>();
    let explicit_domain = e.domain.as_deref().or(mapped.domain.as_deref());
    if let Some(domain) = explicit_domain {
        ensure_domain_exists(domain, domains)?;
    }
    let domain = assign_domain(
        &DomainAssignment {
            explicit_domain,
            is_transfer,
            description: &clean,
            asset_account_id: &e.account_id,
            counter_account_ids: &counter_ids,
            amount_minor: e.amount_minor,
            config,
        },
        domains,
    );
    let journal = format!("je_{}", Uuid::new_v4().simple());
    let posting = format!("p_{}", Uuid::new_v4().simple());
    connection.execute("INSERT INTO journal_entries (id,posted_at,posted_date,is_transfer,domain_id,description,raw_description,clean_description,counterparty,source_file) VALUES (?1,?2,?2,?3,?4,?5,?6,?5,?7,?8)",
        params![journal, e.posted_date, is_transfer, domain, clean, e.description, e.name, row.import_file])?;
    connection.execute("INSERT INTO postings (id,journal_entry_id,account_id,amount_minor,currency,provider_balance_minor) VALUES (?1,?2,?3,?4,?5,?6)",
        params![posting, journal, e.account_id, e.amount_minor, e.currency, e.balance_minor])?;
    for counter in &counters {
        connection.execute("INSERT INTO postings (id,journal_entry_id,account_id,amount_minor,currency) VALUES (?1,?2,?3,?4,?5)",
            params![format!("p_{}", Uuid::new_v4().simple()), journal, counter.account_id, counter.amount_minor, e.currency])?;
    }
    let json = serde_json::to_string(e).map_err(|error| invalid(error.to_string()))?;
    connection.execute("INSERT INTO derived_sources (account_id,derived_id,posting_id,source_file,source_sha256,source_page,source_row,date_precision,posted_date,evidence_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![e.account_id,e.derived_id,posting,e.source_file,e.source_sha256,e.source_page,e.source_row,e.date_precision,e.posted_date,json])?;
    Ok(posting)
}

fn reconcile_native(
    connection: &Connection,
    row: &DerivedRow,
    posting: &str,
    native: &CanonicalTransaction,
) -> Result<bool> {
    let e = &row.evidence;
    if native.chart_account_id != e.account_id
        || native.posted_at.get(..10) != Some(e.posted_date.as_str())
        || native.amount_minor != e.amount_minor
        || native.currency != e.currency
        || matches!((native.balance_minor, e.balance_minor), (Some(a),Some(b)) if a != b)
    {
        return Err(invalid(
            "native mapping conflicts with derived account/date/amount/currency/balance",
        ));
    }
    let id = native
        .provider_txn_id
        .as_deref()
        .ok_or_else(|| invalid("native row has no bank identity"))?;
    let current: (Option<String>, String, i64, String, Option<i64>) = connection.query_row(
        "SELECT provider_txn_id,journal_entry_id,amount_minor,currency,provider_balance_minor FROM postings WHERE id=?1", [posting],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
    )?;
    if current.2 != e.amount_minor
        || current.3 != e.currency
        || matches!((current.4,native.balance_minor),(Some(a),Some(b)) if a != b)
    {
        return Err(invalid("stored posting conflicts with mapped evidence"));
    }
    if let Some(previous) = &current.0 {
        if previous != id {
            return Err(invalid(
                "derived identity already reconciled to a different native ID",
            ));
        }
        let previous_json: String = connection.query_row(
            "SELECT native_record_json FROM derived_sources WHERE posting_id=?1",
            [posting],
            |r| r.get(0),
        )?;
        let previous: CanonicalTransaction =
            serde_json::from_str(&previous_json).map_err(|error| invalid(error.to_string()))?;
        validate_native_record(&previous, native)?;
        return Ok(false);
    }
    let occupied: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM postings WHERE account_id=?1 AND provider_txn_id=?2 AND id<>?3)", params![e.account_id,id,posting], |r| r.get(0))?;
    if occupied {
        return Err(invalid(
            "native ID already belongs to another posting; explicit merge review required",
        ));
    }
    // Preserve journal ID, raw description, clean/manual names, categories, domain and evidence.
    // Native evidence is retained separately, and only precision/identity/balance are upgraded.
    connection.execute("UPDATE postings SET provider_txn_id=?1,provider_balance_minor=COALESCE(?2,provider_balance_minor) WHERE id=?3", params![id,native.balance_minor,posting])?;
    connection.execute(
        "UPDATE journal_entries SET posted_at=?1,updated_at=datetime('now') WHERE id=?2",
        params![native.posted_at, current.1],
    )?;
    let native_json = serde_json::to_string(native).map_err(|error| invalid(error.to_string()))?;
    connection.execute(
        "UPDATE derived_sources SET native_record_json=?1 WHERE account_id=?2 AND derived_id=?3",
        params![native_json, e.account_id, e.derived_id],
    )?;
    Ok(true)
}

fn validate_native_record(
    previous: &CanonicalTransaction,
    native: &CanonicalTransaction,
) -> Result<()> {
    if previous.chart_account_id != native.chart_account_id
        || previous.provider_txn_id != native.provider_txn_id
        || previous.posted_at != native.posted_at
        || previous.amount_minor != native.amount_minor
        || previous.currency != native.currency
        || previous.raw_description != native.raw_description
        || previous.counterparty != native.counterparty
        || previous.balance_minor != native.balance_minor
    {
        return Err(invalid(
            "previously reconciled native ID reused with changed bank metadata",
        ));
    }
    Ok(())
}

/// Validate known derived-backed bank identities before ordinary native deduplication.
pub(crate) fn validate_reconciled_native(
    connection: &Connection,
    native: &[CanonicalTransaction],
) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT d.native_record_json FROM derived_sources d JOIN postings p ON p.id=d.posting_id WHERE p.account_id=?1 AND p.provider_txn_id=?2",
    )?;
    for transaction in native {
        let Some(id) = &transaction.provider_txn_id else {
            continue;
        };
        let stored: Option<String> = statement
            .query_row(params![transaction.chart_account_id, id], |r| r.get(0))
            .optional()?;
        if let Some(json) = stored {
            let previous = serde_json::from_str(&json).map_err(|e| invalid(e.to_string()))?;
            validate_native_record(&previous, transaction)
                .map_err(|e| invalid(format!("{} native ID {id}: {e}", transaction.source_file)))?;
        }
    }
    Ok(())
}

/// Caller owns the transaction. Any failure must roll back the whole batch.
pub(crate) fn apply_rows(
    connection: &Connection,
    config: &FinConfig,
    rules: &NameMappingConfig,
    domains: &[DomainDefinition],
    rows: &[DerivedRow],
    native: &mut Vec<CanonicalTransaction>,
) -> Result<DerivedImportSummary> {
    let mut summary = DerivedImportSummary::default();
    let mut consumed = HashSet::new();
    for row in rows {
        let apply = || -> Result<(bool, bool)> {
            let e = &row.evidence;
            let existing: Option<(String,String)> = connection.query_row("SELECT posting_id,evidence_json FROM derived_sources WHERE account_id=?1 AND derived_id=?2", params![e.account_id,e.derived_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            let created = existing.is_none();
            let posting = if let Some((posting, json)) = existing {
                let previous: DerivedEvidence =
                    serde_json::from_str(&json).map_err(|error| invalid(error.to_string()))?;
                if previous != *e {
                    return Err(invalid(
                        "stable derived ID reused with different evidence/metadata",
                    ));
                }
                posting
            } else {
                insert_row(connection, row, config, rules, domains)?
            };
            let mut upgraded = false;
            if let Some(id) = &row.native_transaction_id {
                let candidates = native
                    .iter()
                    .filter(|n| {
                        n.chart_account_id == e.account_id && n.provider_txn_id.as_ref() == Some(id)
                    })
                    .collect::<Vec<_>>();
                if candidates.len() != 1 {
                    return Err(invalid(
                        "Native Transaction ID must identify exactly one native CSV row in this batch",
                    ));
                }
                upgraded = reconcile_native(connection, row, &posting, candidates[0])?;
            }
            Ok((created, upgraded))
        };
        let (created, upgraded) = apply().map_err(|e| row_error(row, e))?;
        if let Some(id) = &row.native_transaction_id {
            consumed.insert((row.evidence.account_id.clone(), id.clone()));
        }
        if created {
            summary.created += 1;
        } else if !upgraded {
            summary.skipped += 1;
        }
        if upgraded {
            summary.reconciled += 1;
        }
    }
    native.retain(|n| {
        !n.provider_txn_id
            .as_ref()
            .is_some_and(|id| consumed.contains(&(n.chart_account_id.clone(), id.clone())))
    });
    Ok(summary)
}

/// Fail closed on overlapping native history. Date/amount is never used as identity.
pub(crate) fn validate_native_coverage(
    connection: &Connection,
    native: &[CanonicalTransaction],
) -> Result<()> {
    for n in native {
        let coverage: (Option<String>, Option<String>) = connection.query_row(
            "SELECT MIN(posted_date),MAX(posted_date) FROM derived_sources WHERE account_id=?1",
            [&n.chart_account_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if let (Some(first), Some(last), Some(date)) =
            (coverage.0, coverage.1, n.posted_at.get(..10))
            && date >= first.as_str()
            && date <= last.as_str()
        {
            return Err(FinError::InvalidInput {
                code: "DERIVED_NATIVE_OVERLAP",
                message: format!(
                    "{}: new native row on {date} overlaps derived coverage {first} to {last}; supply explicit same-batch Derived ID / Native Transaction ID mappings",
                    n.chart_account_id
                ),
            });
        }
    }
    Ok(())
}

pub fn provenance_for_posting(
    connection: &Connection,
    posting: &str,
) -> Result<Option<DerivedProvenance>> {
    let stored: Option<(String, Option<String>)> = connection
        .query_row(
            "SELECT evidence_json,native_record_json FROM derived_sources WHERE posting_id=?1",
            [posting],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match stored {
        Some((evidence, native)) => provenance_from_json(Some(evidence), native),
        None => Ok(None),
    }
}

pub(crate) fn provenance_from_json(
    evidence: Option<String>,
    native: Option<String>,
) -> Result<Option<DerivedProvenance>> {
    evidence
        .map(|evidence| {
            Ok(DerivedProvenance {
                evidence: serde_json::from_str(&evidence).map_err(|e| invalid(e.to_string()))?,
                native_record: native
                    .map(|s| serde_json::from_str(&s))
                    .transpose()
                    .map_err(|e| invalid(e.to_string()))?,
            })
        })
        .transpose()
}
