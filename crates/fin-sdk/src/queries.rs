use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::config::FinConfig;
use crate::error::Result;
use crate::stats::{median_i64, round_ratio};
use crate::transactions::{
    SortDirection, TransactionPageQuery, TransactionSortField, transaction_rows,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountBalanceRow {
    pub id: String,
    pub name: String,
    pub account_type: String,
    pub balance_minor: Option<i64>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransactionRow {
    pub id: String,
    #[serde(rename = "domain")]
    pub domain_id: String,
    pub chart_account_id: String,
    pub pair_account_id: String,
    pub posted_at: String,
    pub amount_minor: i64,
    pub currency: String,
    pub raw_description: String,
    pub clean_description: String,
    pub counterparty: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostingRow {
    pub id: String,
    pub journal_entry_id: String,
    pub account_id: String,
    pub amount_minor: i64,
    pub currency: String,
    pub memo: Option<String>,
    pub provider_txn_id: Option<String>,
    pub provider_balance_minor: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived_provenance: Option<crate::derived_import::DerivedProvenance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntryRow {
    pub id: String,
    pub posted_at: String,
    pub posted_date: String,
    pub is_transfer: bool,
    pub description: String,
    pub raw_description: Option<String>,
    pub clean_description: Option<String>,
    pub counterparty: Option<String>,
    pub source_file: Option<String>,
    pub postings: Vec<PostingRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BalanceSheet {
    pub assets: i64,
    pub liabilities: i64,
    pub equity: i64,
    pub income: i64,
    pub expenses: i64,
    pub net_worth: i64,
    pub net_income: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonthlyCashflowPoint {
    pub month: String,
    pub income_minor: i64,
    pub expense_minor: i64,
    pub net_minor: i64,
    pub savings_rate_pct: Option<f64>,
    pub rolling_median_expense_minor: Option<i64>,
    pub expense_deviation_ratio: Option<f64>,
    pub is_anomaly: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryBreakdownPoint {
    pub category: String,
    pub total_minor: i64,
    pub transaction_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryMedianPoint {
    pub category: String,
    pub monthly_median_minor: i64,
    pub month_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditPayeePoint {
    pub description: String,
    pub transaction_count: i64,
    pub total_minor: i64,
    pub latest_posted_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct TransactionQueryOptions {
    pub chart_account_ids: Option<Vec<String>>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub search: Option<String>,
    pub domain_id: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, Default)]
pub struct LedgerQueryOptions {
    pub account_id: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: usize,
}

fn placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(", ")
}

fn apply_relative_window_clause(
    clauses: &mut Vec<String>,
    params: &mut Vec<String>,
    months: usize,
    to: Option<&str>,
) {
    if let Some(to) = to {
        clauses.push("je.posted_date <= ?".to_owned());
        params.push(to.to_owned());
        clauses.push("je.posted_date >= date(?, '-' || ? || ' months')".to_owned());
        params.push(to.to_owned());
        params.push(months.to_string());
    } else {
        clauses.push("je.posted_at >= date('now', '-' || ? || ' months')".to_owned());
        params.push(months.to_string());
    }
}

fn collect_group_account_ids(config: &FinConfig, group_id: &str) -> Vec<String> {
    config
        .accounts
        .iter()
        .filter(|account| account.group == group_id && account.account_type == "asset")
        .map(|account| account.id.clone())
        .collect()
}

fn account_match_clause(alias: &str, account_ids: &[String]) -> (String, Vec<String>) {
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    for account_id in account_ids {
        clauses.push(format!(
            "({alias}.account_id = ? OR {alias}.account_id LIKE ?)"
        ));
        params.push(account_id.clone());
        params.push(format!("{account_id}:%"));
    }
    (format!("({})", clauses.join(" OR ")), params)
}

fn transfer_exclusion_clause(entry_alias: &str) -> String {
    format!(
        "(NOT EXISTS (SELECT 1 FROM postings transfer_posting WHERE transfer_posting.journal_entry_id = {entry_alias}.id AND (transfer_posting.account_id = 'Equity:Transfers' OR transfer_posting.account_id LIKE 'Equity:Transfers:%' OR transfer_posting.account_id = 'Equity:Investments' OR transfer_posting.account_id LIKE 'Equity:Investments:%')) OR (EXISTS (SELECT 1 FROM derived_sources d JOIN postings dp ON dp.id=d.posting_id WHERE dp.journal_entry_id={entry_alias}.id) AND EXISTS (SELECT 1 FROM postings cp JOIN chart_of_accounts cc ON cc.id=cp.account_id WHERE cp.journal_entry_id={entry_alias}.id AND cc.account_type='expense' AND cp.amount_minor>0)))"
    )
}

fn parse_iso_date(value: &str) -> Option<(i32, u32, u32)> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    Some((year, month, day))
}

fn infer_relative_window_start(to_date: &str, months: usize) -> String {
    let Some((year, month, _)) = parse_iso_date(to_date) else {
        return to_date.to_owned();
    };
    let total_months = i64::from(year) * 12 + i64::from(month) - 1;
    let window_offset = i64::try_from(months.saturating_sub(1)).unwrap_or(0);
    let start_month_index = total_months - window_offset;
    let start_year = i32::try_from(start_month_index.div_euclid(12)).unwrap_or(year);
    let start_month = u32::try_from(start_month_index.rem_euclid(12) + 1).unwrap_or(month);
    format!("{start_year:04}-{start_month:02}-01")
}

fn enumerate_months(from_date: &str, to_date: &str) -> Vec<String> {
    let Some((from_year, from_month, _)) = parse_iso_date(from_date) else {
        return Vec::new();
    };
    let Some((to_year, to_month, _)) = parse_iso_date(to_date) else {
        return Vec::new();
    };
    let mut months = Vec::new();
    let mut current_year = from_year;
    let mut current_month = from_month;
    loop {
        months.push(format!("{current_year:04}-{current_month:02}"));
        if current_year == to_year && current_month == to_month {
            break;
        }
        current_month += 1;
        if current_month > 12 {
            current_month = 1;
            current_year += 1;
        }
    }
    months
}

fn resolved_report_end_date(connection: &Connection, to: Option<&str>) -> Result<String> {
    if let Some(to) = to {
        return Ok(to.to_owned());
    }
    connection
        .query_row(
            "SELECT COALESCE(MAX(posted_date), date('now')) FROM journal_entries",
            [],
            |row| row.get(0),
        )
        .map_err(Into::into)
}

pub fn group_asset_account_ids(config: &FinConfig, group_id: &str) -> Vec<String> {
    collect_group_account_ids(config, group_id)
}

pub fn all_group_ids(config: &FinConfig) -> Vec<String> {
    config.group_ids()
}

pub fn view_accounts(
    connection: &Connection,
    config: &FinConfig,
    group_filter: Option<&str>,
) -> Result<Vec<AccountBalanceRow>> {
    let mut asset_accounts = config
        .accounts
        .iter()
        .filter(|account| account.account_type == "asset")
        .cloned()
        .collect::<Vec<_>>();
    if let Some(group_filter) = group_filter {
        asset_accounts.retain(|account| account.group == group_filter);
    }
    if asset_accounts.is_empty() {
        return Ok(Vec::new());
    }

    let account_ids = asset_accounts
        .iter()
        .map(|account| account.id.clone())
        .collect::<Vec<_>>();
    let mut account_match_clauses = Vec::new();
    let mut params = Vec::new();
    for account_id in &account_ids {
        account_match_clauses.push("(p.account_id = ? OR p.account_id LIKE ?)".to_owned());
        params.push(account_id.clone());
        params.push(format!("{account_id}:%"));
    }
    let sql = format!(
        "SELECT p.account_id,\n                COALESCE(SUM(p.amount_minor), 0) AS balance_minor,\n                MAX(je.posted_at) AS updated_at\n         FROM postings p\n         JOIN journal_entries je ON p.journal_entry_id = je.id\n         JOIN chart_of_accounts coa ON p.account_id = coa.id\n         WHERE coa.account_type = 'asset'\n           AND ({})\n         GROUP BY p.account_id",
        account_match_clauses.join(" OR ")
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
    let mut aggregates = BTreeMap::<String, (i64, Option<String>)>::new();
    while let Some(row) = rows.next()? {
        let account_id: String = row.get(0)?;
        let balance_minor: i64 = row.get(1)?;
        let updated_at: Option<String> = row.get(2)?;
        aggregates.insert(account_id, (balance_minor, updated_at));
    }

    let mut rows = Vec::new();
    for account in asset_accounts {
        let mut scoped_balance_minor = 0_i64;
        let mut scoped_updated_at = None::<String>;
        let mut found = false;
        let descendant_prefix = format!("{}:", account.id);
        for (account_id, (balance_minor, updated_at)) in &aggregates {
            if account_id != &account.id && !account_id.starts_with(&descendant_prefix) {
                continue;
            }
            scoped_balance_minor += balance_minor;
            if updated_at.as_deref() > scoped_updated_at.as_deref() {
                scoped_updated_at = updated_at.clone();
            }
            found = true;
        }

        rows.push(AccountBalanceRow {
            id: account.id,
            name: account.label.unwrap_or_else(|| "Account".to_owned()),
            account_type: account.account_type,
            balance_minor: found.then_some(scoped_balance_minor),
            updated_at: if found { scoped_updated_at } else { None },
        });
    }
    Ok(rows)
}

pub fn view_transactions(
    connection: &Connection,
    options: &TransactionQueryOptions,
) -> Result<Vec<TransactionRow>> {
    let rows = transaction_rows(
        connection,
        &TransactionPageQuery {
            chart_account_ids: options.chart_account_ids.clone(),
            from: options.from.clone(),
            to: options.to.clone(),
            search: options.search.clone(),
            domain_id: options.domain_id.clone(),
            limit: options.limit,
            sort_field: TransactionSortField::PostedAt,
            sort_direction: SortDirection::Desc,
            after: None,
            ..TransactionPageQuery::default()
        },
    )?;

    Ok(rows
        .into_iter()
        .map(|row| TransactionRow {
            id: row.journal_entry_id,
            domain_id: row.domain_id,
            chart_account_id: row.chart_account_id,
            pair_account_id: row.pair_account_ids.join(","),
            posted_at: row.posted_at,
            amount_minor: row.amount_minor,
            currency: row.currency,
            raw_description: row.raw_description,
            clean_description: row.clean_description,
            counterparty: row.counterparty,
        })
        .collect())
}

pub fn view_ledger(
    connection: &Connection,
    options: &LedgerQueryOptions,
) -> Result<Vec<JournalEntryRow>> {
    let mut clauses = Vec::new();
    let mut params: Vec<String> = Vec::new();
    if let Some(account_id) = &options.account_id {
        clauses
            .push("id IN (SELECT journal_entry_id FROM postings WHERE account_id = ?)".to_owned());
        params.push(account_id.clone());
    }
    if let Some(from) = &options.from {
        clauses.push("posted_at >= ?".to_owned());
        params.push(from.to_owned());
    }
    if let Some(to) = &options.to {
        clauses.push("posted_at <= ?".to_owned());
        params.push(format!("{to}T23:59:59.999"));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let limit = if options.limit == 0 {
        50
    } else {
        options.limit
    };
    params.push(limit.to_string());
    let sql = format!(
        "SELECT id,\n                posted_at,\n                posted_date,\n                is_transfer,\n                description,\n                raw_description,\n                clean_description,\n                counterparty,\n                source_file\n         FROM journal_entries\n         {where_sql}\n         ORDER BY posted_at DESC\n         LIMIT ?"
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
    let mut entry_rows = Vec::new();
    let mut journal_ids = Vec::new();
    while let Some(row) = rows.next()? {
        let journal_id: String = row.get(0)?;
        journal_ids.push(journal_id.clone());
        entry_rows.push(JournalEntryRow {
            id: journal_id,
            posted_at: row.get(1)?,
            posted_date: row.get(2)?,
            is_transfer: row.get::<usize, i64>(3)? == 1,
            description: row.get(4)?,
            raw_description: row.get(5)?,
            clean_description: row.get(6)?,
            counterparty: row.get(7)?,
            source_file: row.get(8)?,
            postings: Vec::new(),
        });
    }
    let mut postings_by_journal = load_postings_batch(connection, &journal_ids)?;
    for entry in &mut entry_rows {
        entry.postings = postings_by_journal.remove(&entry.id).unwrap_or_default();
    }
    let entries = entry_rows;
    Ok(entries)
}

fn load_postings_batch(
    connection: &Connection,
    journal_ids: &[String],
) -> Result<BTreeMap<String, Vec<PostingRow>>> {
    if journal_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    let sql = format!(
        "SELECT p.id, p.journal_entry_id, p.account_id, p.amount_minor, p.currency, p.memo, p.provider_txn_id, p.provider_balance_minor, d.evidence_json, d.native_record_json FROM postings p LEFT JOIN derived_sources d ON d.posting_id=p.id WHERE p.journal_entry_id IN ({}) ORDER BY p.journal_entry_id ASC,p.id ASC",
        placeholders(journal_ids.len())
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(journal_ids.iter()))?;
    let mut postings_by_journal = BTreeMap::<String, Vec<PostingRow>>::new();
    while let Some(row) = rows.next()? {
        let posting = PostingRow {
            id: row.get(0)?,
            journal_entry_id: row.get(1)?,
            account_id: row.get(2)?,
            amount_minor: row.get(3)?,
            currency: row.get(4)?,
            memo: row.get(5)?,
            provider_txn_id: row.get(6)?,
            provider_balance_minor: row.get(7)?,
            derived_provenance: crate::derived_import::provenance_from_json(
                row.get(8)?,
                row.get(9)?,
            )?,
        };
        postings_by_journal
            .entry(posting.journal_entry_id.clone())
            .or_default()
            .push(posting);
    }
    Ok(postings_by_journal)
}

pub fn ledger_entry_count(connection: &Connection, account_id: Option<&str>) -> Result<i64> {
    if let Some(account_id) = account_id {
        let count = connection.query_row(
            "SELECT COUNT(*)\n             FROM journal_entries\n             WHERE id IN (SELECT journal_entry_id FROM postings WHERE account_id = ?1)",
            [account_id],
            |row| row.get::<usize, i64>(0),
        )?;
        return Ok(count);
    }
    let count = connection.query_row("SELECT COUNT(*) FROM journal_entries", [], |row| {
        row.get::<usize, i64>(0)
    })?;
    Ok(count)
}

pub fn get_balance_sheet(connection: &Connection, as_of: Option<&str>) -> Result<BalanceSheet> {
    let mut clauses = vec!["1=1".to_owned()];
    let mut params = Vec::new();
    if let Some(as_of) = as_of {
        clauses.push("je.posted_at <= ?".to_owned());
        params.push(format!("{as_of}T23:59:59.999"));
    }
    let sql = format!(
        "SELECT coa.account_type, COALESCE(SUM(p.amount_minor), 0)\n         FROM postings p\n         JOIN journal_entries je ON p.journal_entry_id = je.id\n         JOIN chart_of_accounts coa ON p.account_id = coa.id\n         WHERE {}\n         GROUP BY coa.account_type",
        clauses.join(" AND ")
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
    let mut sheet = BalanceSheet::default();
    while let Some(row) = rows.next()? {
        let account_type: String = row.get(0)?;
        let total: i64 = row.get(1)?;
        match account_type.as_str() {
            "asset" => sheet.assets += total,
            "liability" => sheet.liabilities += total,
            "equity" => sheet.equity += total,
            "income" => sheet.income += -total,
            "expense" => sheet.expenses += total,
            _ => {}
        }
    }
    sheet.net_worth = sheet.assets - sheet.liabilities;
    sheet.net_income = sheet.income - sheet.expenses;
    Ok(sheet)
}

pub fn group_monthly_cashflow(
    connection: &Connection,
    config: &FinConfig,
    group_id: &str,
    from: Option<&str>,
    to: Option<&str>,
    limit: usize,
) -> Result<Vec<MonthlyCashflowPoint>> {
    let account_ids = collect_group_account_ids(config, group_id);
    if account_ids.is_empty() {
        return Ok(vec![]);
    }
    let (asset_clause, mut params) = account_match_clause("asset", &account_ids);
    let mut extra_conditions = Vec::new();
    if let Some(from) = from {
        extra_conditions.push("je.posted_at >= ?".to_owned());
        params.push(from.to_owned());
    }
    if let Some(to) = to {
        extra_conditions.push("je.posted_at <= ?".to_owned());
        params.push(format!("{to}T23:59:59.999"));
    }
    let extra_sql = if extra_conditions.is_empty() {
        String::new()
    } else {
        format!(" AND {}", extra_conditions.join(" AND "))
    };
    let sql = format!(
        "SELECT month,\n                income_minor,\n                expense_minor\n         FROM (\n             SELECT strftime('%Y-%m', je.posted_at) AS month,\n                    SUM(CASE WHEN coa.account_type = 'income' THEN -p.amount_minor ELSE 0 END) AS income_minor,\n                    SUM(CASE WHEN coa.account_type = 'expense' THEN p.amount_minor ELSE 0 END) AS expense_minor\n             FROM journal_entries je\n             JOIN postings p ON p.journal_entry_id = je.id\n             JOIN chart_of_accounts coa ON coa.id = p.account_id\n             WHERE coa.account_type IN ('income', 'expense')\n               AND je.is_transfer = 0\n               AND {transfer_clause}\n               AND EXISTS (\n                 SELECT 1\n                 FROM postings asset\n                 WHERE asset.journal_entry_id = je.id\n                   AND {asset_clause}\n               )\n               {extra_sql}\n             GROUP BY month\n             ORDER BY month DESC\n             LIMIT ?\n         ) recent\n         ORDER BY month ASC",
        transfer_clause = transfer_exclusion_clause("je")
    );

    let limit_value = if limit == 0 { 120 } else { limit };
    params.push(limit_value.to_string());
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
    let mut points = Vec::new();
    while let Some(row) = rows.next()? {
        let income_minor: i64 = row.get(1)?;
        let expense_minor: i64 = row.get(2)?;
        let net_minor = income_minor - expense_minor;
        let savings_rate_pct = if income_minor > 0 {
            Some((((net_minor as f64) / (income_minor as f64)) * 1000.0).round() / 10.0)
        } else {
            None
        };
        points.push(MonthlyCashflowPoint {
            month: row.get(0)?,
            income_minor,
            expense_minor,
            net_minor,
            savings_rate_pct,
            rolling_median_expense_minor: None,
            expense_deviation_ratio: None,
            is_anomaly: false,
        });
    }
    Ok(annotate_cashflow_rolling_stats(points))
}

fn annotate_cashflow_rolling_stats(
    mut points: Vec<MonthlyCashflowPoint>,
) -> Vec<MonthlyCashflowPoint> {
    const ROLLING_WINDOW_MONTHS: usize = 6;
    const MIN_HISTORY_MONTHS: usize = 3;
    const HIGH_ANOMALY_RATIO: f64 = 1.2;
    const LOW_ANOMALY_RATIO: f64 = 0.8;

    for index in 0..points.len() {
        let start = index.saturating_sub(ROLLING_WINDOW_MONTHS);
        let prev_expenses = points[start..index]
            .iter()
            .map(|point| point.expense_minor)
            .collect::<Vec<_>>();
        if prev_expenses.len() < MIN_HISTORY_MONTHS {
            continue;
        }
        let Some(rolling_median_expense_minor) = median_i64(&prev_expenses) else {
            continue;
        };
        if rolling_median_expense_minor <= 0 {
            continue;
        }

        let expense_deviation_ratio = round_ratio(
            (points[index].expense_minor as f64) / (rolling_median_expense_minor as f64),
        );
        points[index].rolling_median_expense_minor = Some(rolling_median_expense_minor);
        points[index].expense_deviation_ratio = Some(expense_deviation_ratio);
        points[index].is_anomaly =
            !(LOW_ANOMALY_RATIO..=HIGH_ANOMALY_RATIO).contains(&expense_deviation_ratio);
    }
    points
}

pub fn group_category_breakdown(
    connection: &Connection,
    config: &FinConfig,
    group_id: &str,
    months: usize,
    limit: usize,
    to: Option<&str>,
) -> Result<Vec<CategoryBreakdownPoint>> {
    let account_ids = collect_group_account_ids(config, group_id);
    if account_ids.is_empty() {
        return Ok(vec![]);
    }
    let months = if months == 0 { 3 } else { months };
    let (asset_clause, asset_params) = account_match_clause("asset", &account_ids);
    let mut clauses = vec!["coa.account_type = 'expense'".to_owned()];
    let mut params = Vec::new();
    apply_relative_window_clause(&mut clauses, &mut params, months, to);
    let sql = format!(
        "SELECT coa.name,\n                COALESCE(SUM(p.amount_minor), 0) AS total_minor,\n                COUNT(*) AS transaction_count\n         FROM postings p\n         JOIN journal_entries je ON p.journal_entry_id = je.id\n         JOIN chart_of_accounts coa ON coa.id = p.account_id\n         WHERE {}\n           AND je.is_transfer = 0\n           AND {}\n           AND EXISTS (\n             SELECT 1\n             FROM postings asset\n             WHERE asset.journal_entry_id = p.journal_entry_id\n               AND {asset_clause}\n           )\n         GROUP BY coa.id, coa.name\n         ORDER BY total_minor DESC\n         LIMIT ?",
        clauses.join(" AND "),
        transfer_exclusion_clause("je")
    );
    params.extend(asset_params);
    params.push(if limit == 0 { 100 } else { limit }.to_string());
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(params.iter()))?;
    let mut points = Vec::new();
    while let Some(row) = rows.next()? {
        points.push(CategoryBreakdownPoint {
            category: row.get(0)?,
            total_minor: row.get(1)?,
            transaction_count: row.get(2)?,
        });
    }
    Ok(points)
}

pub fn group_category_monthly_median(
    connection: &Connection,
    config: &FinConfig,
    group_id: &str,
    months: usize,
    limit: usize,
    to: Option<&str>,
) -> Result<Vec<CategoryMedianPoint>> {
    let account_ids = collect_group_account_ids(config, group_id);
    if account_ids.is_empty() {
        return Ok(vec![]);
    }
    let months = if months == 0 { 6 } else { months };
    let (asset_clause, asset_params) = account_match_clause("asset", &account_ids);
    let mut clauses = vec!["coa.account_type = 'expense'".to_owned()];
    let mut params = Vec::new();
    apply_relative_window_clause(&mut clauses, &mut params, months, to);
    let sql = format!(
        "SELECT p.account_id,\n                coa.name,\n                strftime('%Y-%m', je.posted_at) AS month,\n                COALESCE(SUM(p.amount_minor), 0) AS month_total\n         FROM postings p\n         JOIN journal_entries je ON p.journal_entry_id = je.id\n         JOIN chart_of_accounts coa ON p.account_id = coa.id\n         WHERE {}\n           AND je.is_transfer = 0\n           AND {}\n           AND EXISTS (\n             SELECT 1\n             FROM postings asset\n             WHERE asset.journal_entry_id = p.journal_entry_id\n               AND {asset_clause}\n           )\n         GROUP BY p.account_id, coa.name, month\n         ORDER BY p.account_id, month",
        clauses.join(" AND "),
        transfer_exclusion_clause("je")
    );
    params.extend(asset_params);

    let end_date = resolved_report_end_date(connection, to)?;
    let window_months =
        enumerate_months(&infer_relative_window_start(&end_date, months), &end_date);
    let mut by_account = HashMap::<String, (String, Vec<i64>)>::new();
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(params.iter()))?;
    while let Some(row) = rows.next()? {
        let account_id: String = row.get(0)?;
        let category_name: String = row.get(1)?;
        let month_key: String = row.get(2)?;
        let month_total: i64 = row.get(3)?;
        let entry = by_account
            .entry(account_id)
            .or_insert_with(|| (category_name, vec![0; window_months.len()]));
        if let Some(index) = window_months.iter().position(|month| month == &month_key) {
            entry.1[index] = month_total;
        }
    }

    let mut medians = by_account
        .into_values()
        .map(|(category, mut values)| {
            values.sort_unstable();
            let month_count = values.len();
            let median = if month_count == 0 {
                0
            } else if month_count % 2 == 1 {
                values[month_count / 2]
            } else {
                let left = values[(month_count / 2) - 1];
                let right = values[month_count / 2];
                (left + right) / 2
            };
            CategoryMedianPoint {
                category,
                monthly_median_minor: median,
                month_count,
            }
        })
        .collect::<Vec<_>>();
    medians.sort_by(|left, right| {
        right
            .monthly_median_minor
            .cmp(&left.monthly_median_minor)
            .then(left.category.cmp(&right.category))
    });
    if limit > 0 && medians.len() > limit {
        medians.truncate(limit);
    }
    Ok(medians)
}

pub fn audit_payees(
    connection: &Connection,
    account_id: &str,
    months: usize,
    limit: usize,
    to: Option<&str>,
) -> Result<Vec<AuditPayeePoint>> {
    let months = if months == 0 { 6 } else { months };
    let cap = if limit == 0 { 50 } else { limit };
    let mut clauses = vec!["p.account_id = ?".to_owned()];
    let mut params = vec![account_id.to_owned()];
    apply_relative_window_clause(&mut clauses, &mut params, months, to);
    params.push(cap.to_string());
    let sql = format!(
        "SELECT grouped.description,\n                COUNT(*) AS transaction_count,\n                COALESCE(SUM(grouped.amount_minor), 0) AS total_minor,\n                MAX(grouped.posted_at) AS latest_posted_at\n         FROM (\n             SELECT CASE\n                        WHEN COALESCE(TRIM(je.counterparty), '') != '' THEN je.counterparty\n                        WHEN COALESCE(TRIM(je.raw_description), '') != '' THEN je.raw_description\n                        ELSE COALESCE(je.clean_description, je.description)\n                    END AS description,\n                    p.amount_minor,\n                    je.posted_at\n             FROM postings p\n             JOIN journal_entries je ON je.id = p.journal_entry_id\n             WHERE {}\n         ) grouped\n         GROUP BY grouped.description\n         ORDER BY ABS(total_minor) DESC\n         LIMIT ?",
        clauses.join(" AND ")
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(params.iter()))?;
    let mut points = Vec::new();
    while let Some(row) = rows.next()? {
        points.push(AuditPayeePoint {
            description: row.get(0)?,
            transaction_count: row.get(1)?,
            total_minor: row.get(2)?,
            latest_posted_at: row.get(3)?,
        });
    }
    Ok(points)
}

pub fn consolidated_net_worth_by_group(
    connection: &Connection,
    config: &FinConfig,
) -> Result<BTreeMap<String, i64>> {
    let mut by_group = BTreeMap::new();
    for group in all_group_ids(config) {
        let account_ids = collect_group_account_ids(config, &group);
        let value = if account_ids.is_empty() {
            0
        } else {
            let sql = format!(
                "SELECT COALESCE(SUM(p.amount_minor), 0)\n                 FROM postings p\n                 WHERE p.account_id IN ({})",
                placeholders(account_ids.len())
            );
            connection.query_row(
                &sql,
                rusqlite::params_from_iter(account_ids.iter()),
                |row| row.get::<usize, i64>(0),
            )?
        };
        by_group.insert(group, value);
    }
    Ok(by_group)
}

pub fn transaction_counts_by_group(
    connection: &Connection,
    config: &FinConfig,
) -> Result<BTreeMap<String, i64>> {
    let mut map = BTreeMap::new();
    for group in all_group_ids(config) {
        let account_ids = collect_group_account_ids(config, &group);
        if account_ids.is_empty() {
            map.insert(group, 0);
            continue;
        }
        let sql = format!(
            "SELECT COUNT(*)\n             FROM postings p\n             WHERE p.account_id IN ({})",
            placeholders(account_ids.len())
        );
        let count = connection.query_row(
            &sql,
            rusqlite::params_from_iter(account_ids.iter()),
            |row| row.get::<usize, i64>(0),
        )?;
        map.insert(group, count);
    }
    Ok(map)
}

pub fn unique_months_from_cashflow(points: &[MonthlyCashflowPoint]) -> Vec<String> {
    let mut months = BTreeSet::new();
    for point in points {
        months.insert(point.month.clone());
    }
    months.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;
    use tempfile::tempdir;

    use super::{
        LedgerQueryOptions, audit_payees, group_category_monthly_median, group_monthly_cashflow,
        view_accounts, view_ledger,
    };
    use crate::config::parse_fin_config;
    use crate::db::migrate::migrate_to_latest;
    use crate::runtime::{RuntimeContext, RuntimeContextOptions};
    use crate::testing::fixture::{FixtureBuildOptions, materialize_fixture_home};

    fn open_fixture_runtime() -> RuntimeContext {
        let temp = tempdir().expect("tempdir");
        let fixture = materialize_fixture_home(temp.path(), &FixtureBuildOptions::default())
            .expect("materialize fixture");
        RuntimeContext::open(RuntimeContextOptions {
            config_path: Some(fixture.paths.config_path),
            db_path: Some(fixture.paths.db_path),
            create: false,
            ..RuntimeContextOptions::read_only()
        })
        .expect("open runtime")
    }

    #[test]
    fn view_accounts_preserves_config_order_with_batched_aggregates() {
        let runtime = open_fixture_runtime();
        let expected_ids = runtime
            .config()
            .accounts
            .iter()
            .filter(|account| account.group == "personal" && account.account_type == "asset")
            .map(|account| account.id.clone())
            .collect::<Vec<_>>();

        let rows = view_accounts(runtime.connection(), runtime.config(), Some("personal"))
            .expect("view accounts");

        assert_eq!(
            rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
            expected_ids
        );
        assert!(rows.iter().all(|row| row.balance_minor.is_some()));
        assert!(rows.iter().all(|row| row.updated_at.is_some()));
    }

    #[test]
    fn view_accounts_aggregates_descendant_balances_for_configured_parent_accounts() {
        let mut connection = Connection::open_in_memory().expect("open sqlite");
        migrate_to_latest(&mut connection).expect("migrate schema");
        let config = parse_fin_config(
            r#"
[financial]

[[accounts]]
id = "Assets:Personal:Investments"
group = "personal"
type = "asset"
provider = "vanguard"
label = "Investments"

[[banks]]
name = "vanguard"
[banks.columns]
date = "Date"
description = "Description"
amount = "Amount"
"#,
        )
        .expect("config parses");

        connection
            .execute_batch(
                r#"
INSERT INTO chart_of_accounts (id, name, account_type, parent_id) VALUES
    ('Assets', 'Assets', 'asset', NULL),
    ('Assets:Personal:Investments', 'Investments', 'asset', 'Assets'),
    ('Assets:Personal:Investments:Vanguard', 'Vanguard', 'asset', 'Assets:Personal:Investments'),
    ('Equity', 'Equity', 'equity', NULL),
    ('Equity:OpeningBalances', 'Opening Balances', 'equity', 'Equity');

INSERT INTO journal_entries (id, posted_at, posted_date, description, counterparty, source_file) VALUES
    ('je-1', '2026-03-01T09:00:00Z', '2026-03-01', 'Investment top-up', 'Vanguard', 'fixture.csv'),
    ('je-2', '2026-03-02T09:00:00Z', '2026-03-02', 'Investment growth', 'Vanguard', 'fixture.csv');

INSERT INTO postings (id, journal_entry_id, account_id, amount_minor, currency, memo) VALUES
    ('po-1', 'je-1', 'Assets:Personal:Investments:Vanguard', 125000, 'GBP', NULL),
    ('po-2', 'je-1', 'Equity:OpeningBalances', -125000, 'GBP', NULL),
    ('po-3', 'je-2', 'Assets:Personal:Investments:Vanguard', 25000, 'GBP', NULL),
    ('po-4', 'je-2', 'Equity:OpeningBalances', -25000, 'GBP', NULL);
"#,
            )
            .expect("seed account hierarchy");

        let rows = view_accounts(&connection, &config, Some("personal")).expect("view accounts");

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "Assets:Personal:Investments");
        assert_eq!(rows[0].balance_minor, Some(150_000));
        assert_eq!(rows[0].updated_at.as_deref(), Some("2026-03-02T09:00:00Z"));
    }

    #[test]
    fn view_ledger_keeps_entry_and_posting_order_when_batched() {
        let runtime = open_fixture_runtime();
        let entries = view_ledger(
            runtime.connection(),
            &LedgerQueryOptions {
                limit: 12,
                ..LedgerQueryOptions::default()
            },
        )
        .expect("view ledger");

        assert_eq!(entries.len(), 12);
        assert!(
            entries
                .windows(2)
                .all(|window| window[0].posted_at >= window[1].posted_at)
        );
        assert!(entries.iter().all(|entry| !entry.postings.is_empty()));
        assert!(entries.iter().all(|entry| {
            entry
                .postings
                .windows(2)
                .all(|window| window[0].id <= window[1].id)
        }));
    }

    #[test]
    fn view_ledger_account_filter_only_returns_matching_entries() {
        let runtime = open_fixture_runtime();
        let account_id = runtime
            .config()
            .accounts
            .iter()
            .find(|account| account.group == "business" && account.account_type == "asset")
            .map(|account| account.id.clone())
            .expect("business asset account");

        let entries = view_ledger(
            runtime.connection(),
            &LedgerQueryOptions {
                account_id: Some(account_id.clone()),
                limit: 20,
                ..LedgerQueryOptions::default()
            },
        )
        .expect("filtered ledger");

        assert!(!entries.is_empty());
        assert!(entries.iter().all(|entry| {
            entry
                .postings
                .iter()
                .any(|posting| posting.account_id == account_id)
        }));
    }

    #[test]
    fn group_monthly_cashflow_excludes_equity_transfer_entries() {
        let mut connection = Connection::open_in_memory().expect("open sqlite");
        migrate_to_latest(&mut connection).expect("migrate schema");
        let config = parse_fin_config(
            r#"
[financial]

[[groups]]
id = "personal"
label = "Personal"
tax_type = "income"

[[accounts]]
id = "Assets:Personal:Checking"
group = "personal"
type = "asset"
provider = "monzo"

[[banks]]
name = "monzo"
[banks.columns]
date = "Date"
description = "Description"
amount = "Amount"
"#,
        )
        .expect("config parses");

        connection
            .execute_batch(
                r#"
INSERT INTO chart_of_accounts (id, name, account_type, parent_id) VALUES
    ('Assets', 'Assets', 'asset', NULL),
    ('Assets:Personal:Checking', 'Checking', 'asset', 'Assets'),
    ('Expenses', 'Expenses', 'expense', NULL),
    ('Expenses:Food', 'Food', 'expense', 'Expenses'),
    ('Equity', 'Equity', 'equity', NULL),
    ('Equity:OpeningBalances', 'Opening Balances', 'equity', 'Equity'),
    ('Equity:Transfers', 'Transfers', 'equity', 'Equity');

INSERT INTO journal_entries (id, posted_at, posted_date, is_transfer, description, raw_description, clean_description, counterparty, source_file) VALUES
    ('je-open', '2026-03-01T09:00:00Z', '2026-03-01', 0, 'Opening', 'Opening', 'Opening', 'Fixture', 'fixture.csv'),
    ('je-expense', '2026-03-05T09:00:00Z', '2026-03-05', 0, 'Groceries', 'Groceries', 'Groceries', 'Asda', 'fixture.csv'),
    ('je-transfer-like', '2026-03-06T09:00:00Z', '2026-03-06', 0, 'Pot Transfer', 'Pot Transfer', 'Pot Transfer', 'Savings Pot', 'fixture.csv');

INSERT INTO postings (id, journal_entry_id, account_id, amount_minor, currency, memo) VALUES
    ('po-open-asset', 'je-open', 'Assets:Personal:Checking', 100000, 'GBP', NULL),
    ('po-open-equity', 'je-open', 'Equity:OpeningBalances', -100000, 'GBP', NULL),
    ('po-expense-asset', 'je-expense', 'Assets:Personal:Checking', -2000, 'GBP', NULL),
    ('po-expense-expense', 'je-expense', 'Expenses:Food', 2000, 'GBP', NULL),
    ('po-transfer-asset', 'je-transfer-like', 'Assets:Personal:Checking', -5000, 'GBP', NULL),
    ('po-transfer-equity', 'je-transfer-like', 'Equity:Transfers', 5000, 'GBP', NULL);
"#,
            )
            .expect("seed ledger");

        let series = group_monthly_cashflow(
            &connection,
            &config,
            "personal",
            Some("2026-03-01"),
            Some("2026-03-31"),
            12,
        )
        .expect("cashflow");

        assert_eq!(series.len(), 1);
        assert_eq!(series[0].month, "2026-03");
        assert_eq!(series[0].expense_minor, 2_000);
        assert_eq!(series[0].income_minor, 0);
    }

    #[test]
    fn group_category_monthly_median_zero_fills_missing_months() {
        let mut connection = Connection::open_in_memory().expect("open sqlite");
        migrate_to_latest(&mut connection).expect("migrate schema");
        let config = parse_fin_config(
            r#"
[financial]

[[groups]]
id = "personal"
label = "Personal"
tax_type = "income"

[[accounts]]
id = "Assets:Personal:Checking"
group = "personal"
type = "asset"
provider = "monzo"

[[banks]]
name = "monzo"
[banks.columns]
date = "Date"
description = "Description"
amount = "Amount"
"#,
        )
        .expect("config parses");

        connection
            .execute_batch(
                r#"
INSERT INTO chart_of_accounts (id, name, account_type, parent_id) VALUES
    ('Assets', 'Assets', 'asset', NULL),
    ('Assets:Personal:Checking', 'Checking', 'asset', 'Assets'),
    ('Expenses', 'Expenses', 'expense', NULL),
    ('Expenses:Food', 'Food', 'expense', 'Expenses'),
    ('Equity', 'Equity', 'equity', NULL),
    ('Equity:OpeningBalances', 'Opening Balances', 'equity', 'Equity');

INSERT INTO journal_entries (id, posted_at, posted_date, is_transfer, description, raw_description, clean_description, counterparty, source_file) VALUES
    ('je-open', '2026-01-01T09:00:00Z', '2026-01-01', 0, 'Opening', 'Opening', 'Opening', 'Fixture', 'fixture.csv'),
    ('je-jan', '2026-01-10T09:00:00Z', '2026-01-10', 0, 'Groceries', 'Groceries', 'Groceries', 'Asda', 'fixture.csv'),
    ('je-mar', '2026-03-10T09:00:00Z', '2026-03-10', 0, 'Groceries', 'Groceries', 'Groceries', 'Tesco', 'fixture.csv');

INSERT INTO postings (id, journal_entry_id, account_id, amount_minor, currency, memo) VALUES
    ('po-open-asset', 'je-open', 'Assets:Personal:Checking', 100000, 'GBP', NULL),
    ('po-open-equity', 'je-open', 'Equity:OpeningBalances', -100000, 'GBP', NULL),
    ('po-jan-asset', 'je-jan', 'Assets:Personal:Checking', -600, 'GBP', NULL),
    ('po-jan-expense', 'je-jan', 'Expenses:Food', 600, 'GBP', NULL),
    ('po-mar-asset', 'je-mar', 'Assets:Personal:Checking', -300, 'GBP', NULL),
    ('po-mar-expense', 'je-mar', 'Expenses:Food', 300, 'GBP', NULL);
"#,
            )
            .expect("seed ledger");

        let medians = group_category_monthly_median(
            &connection,
            &config,
            "personal",
            3,
            10,
            Some("2026-03-31"),
        )
        .expect("category medians");

        assert_eq!(medians.len(), 1);
        assert_eq!(medians[0].category, "Food");
        assert_eq!(medians[0].month_count, 3);
        assert_eq!(medians[0].monthly_median_minor, 300);
    }

    #[test]
    fn audit_payees_prefers_counterparty_then_raw_description() {
        let mut connection = Connection::open_in_memory().expect("open sqlite");
        migrate_to_latest(&mut connection).expect("migrate schema");

        connection
            .execute_batch(
                r#"
INSERT INTO chart_of_accounts (id, name, account_type, parent_id) VALUES
    ('Expenses', 'Expenses', 'expense', NULL),
    ('Expenses:Other', 'Other', 'expense', 'Expenses');

INSERT INTO journal_entries (id, posted_at, posted_date, is_transfer, description, raw_description, clean_description, counterparty, source_file) VALUES
    ('je-counterparty', '2026-03-01T09:00:00Z', '2026-03-01', 0, 'Expense Other', 'HMRC Cumbernauld payment', 'Expense Other', 'HMRC Cumbernauld', 'fixture.csv'),
    ('je-raw', '2026-03-02T09:00:00Z', '2026-03-02', 0, 'Expense Other', 'Raw Supplier Description', 'Expense Other', '', 'fixture.csv');

INSERT INTO postings (id, journal_entry_id, account_id, amount_minor, currency, memo) VALUES
    ('po-counterparty', 'je-counterparty', 'Expenses:Other', 1500, 'GBP', NULL),
    ('po-raw', 'je-raw', 'Expenses:Other', 700, 'GBP', NULL);
"#,
            )
            .expect("seed audit ledger");

        let payees = audit_payees(&connection, "Expenses:Other", 3, 10, Some("2026-03-31"))
            .expect("audit payees");

        let labels = payees
            .iter()
            .map(|point| point.description.as_str())
            .collect::<Vec<_>>();
        assert!(labels.contains(&"HMRC Cumbernauld"));
        assert!(labels.contains(&"Raw Supplier Description"));
        assert!(!labels.contains(&"Expense Other"));
    }
}
