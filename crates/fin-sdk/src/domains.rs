use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::burn::OwnershipMode;
use crate::config::FinConfig;
use crate::error::{FinError, Result};
use crate::rules::NameMappingConfig;

pub const UNKNOWN_DOMAIN_ID: &str = "UNKNOWN";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DomainDefinition {
    pub id: String,
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DomainReportRow {
    pub domain: String,
    pub label: String,
    pub transaction_count: i64,
    pub inflow_minor: i64,
    pub outflow_minor: i64,
    pub net_minor: i64,
    pub outflow_share_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DomainMonthlyPoint {
    pub month: String,
    pub domain: String,
    pub inflow_minor: i64,
    pub outflow_minor: i64,
    pub net_minor: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DomainReport {
    pub from_date: String,
    pub to_date: String,
    pub groups: Vec<String>,
    pub ownership_mode: OwnershipMode,
    pub domains: Vec<DomainReportRow>,
    pub monthly_series: Vec<DomainMonthlyPoint>,
}

#[derive(Debug, Clone)]
pub struct DomainReportOptions {
    pub groups: Vec<String>,
    pub ownership_mode: OwnershipMode,
    pub months: usize,
    pub from: Option<String>,
    pub to: Option<String>,
}

impl Default for DomainReportOptions {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            ownership_mode: OwnershipMode::Gross,
            months: 12,
            from: None,
            to: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DomainAuditRow {
    pub domain: String,
    pub label: String,
    pub transaction_count: i64,
    pub total_minor: i64,
    pub latest_posted_date: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DomainAuditOptions {
    pub from: Option<String>,
    pub to: Option<String>,
    pub group: Option<String>,
    pub limit: usize,
    pub min_amount_minor: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SetDomainPreview {
    pub journal_entry_id: String,
    pub previous_domain: String,
    pub domain: String,
    pub dry_run: bool,
}

pub struct DomainAssignment<'a> {
    pub explicit_domain: Option<&'a str>,
    pub is_transfer: bool,
    pub description: &'a str,
    pub asset_account_id: &'a str,
    pub counter_account_ids: &'a [String],
    pub amount_minor: i64,
    pub config: &'a FinConfig,
}

#[derive(Debug, Clone)]
struct MovementRow {
    domain: String,
    journal_entry_id: String,
    posted_date: String,
    month: String,
    account_id: String,
    amount_minor: i64,
}

#[derive(Debug, Default, Clone)]
struct DomainAggregate {
    transaction_ids: BTreeSet<String>,
    inflow_minor: i64,
    outflow_minor: i64,
    net_minor: i64,
    latest_posted_date: Option<String>,
}

#[derive(Debug, Default, Clone)]
struct MonthlyAggregate {
    inflow_minor: i64,
    outflow_minor: i64,
    net_minor: i64,
}

#[must_use]
pub fn default_domain_catalog() -> Vec<DomainDefinition> {
    vec![
        domain(
            "REVENUE",
            "Revenue",
            "Business receipts, client payments, business refunds, and business operating inflows.",
        ),
        domain(
            "INCOME",
            "Income",
            "Personal or household salary, dividends, interest, contributions, refunds, and non-business inflows.",
        ),
        domain(
            "HOUSEHOLD",
            "Household",
            "Groceries, rent, utilities, home goods, recurring home costs, and joint living costs.",
        ),
        domain(
            "OPERATIONS",
            "Operations",
            "Business software, subscriptions, services, contractors, insurance, admin tools, and operating costs.",
        ),
        domain(
            "TAX",
            "Tax",
            "VAT, HMRC, self-assessment, corporation tax, PAYE, tax reserve movement, and compliance payments.",
        ),
        domain(
            "SAVING",
            "Saving",
            "Pots, savings accounts, investments, internal wealth allocation, and asset allocation transfers.",
        ),
        domain(
            "HEALTH",
            "Health",
            "Medical costs, health insurance, supplements, therapy, fitness, and wellbeing costs.",
        ),
        domain(
            "TRAVEL",
            "Travel",
            "Public transport, trains, vehicle costs, flights, hotels, and travel-related movement.",
        ),
        domain(
            "PERSONAL",
            "Personal",
            "Lifestyle, leisure, restaurants, discretionary shopping, entertainment, and miscellaneous personal spend.",
        ),
        unknown_domain_definition(),
    ]
}

#[must_use]
pub fn normalize_domain_id(value: &str) -> String {
    value.trim().to_ascii_uppercase()
}

pub fn resolve_domain_catalog(
    configured: Option<&[DomainDefinition]>,
) -> Result<Vec<DomainDefinition>> {
    let Some(configured) = configured.filter(|domains| !domains.is_empty()) else {
        return Ok(default_domain_catalog());
    };

    let mut seen = BTreeSet::new();
    let mut resolved = Vec::with_capacity(configured.len() + 1);
    for (index, definition) in configured.iter().enumerate() {
        let id = normalize_domain_id(&definition.id);
        validate_domain_id_format(&id).map_err(|message| FinError::InvalidInput {
            code: "CONFIG_INVALID_DOMAIN",
            message: format!("domains[{index}].id {message}"),
        })?;
        if id == UNKNOWN_DOMAIN_ID {
            return Err(FinError::InvalidInput {
                code: "CONFIG_INVALID_DOMAIN",
                message: "configured domains cannot redefine reserved UNKNOWN".to_owned(),
            });
        }
        if !seen.insert(id.clone()) {
            return Err(FinError::InvalidInput {
                code: "CONFIG_DUPLICATE_DOMAIN",
                message: format!("duplicate domain id after normalization: {id}"),
            });
        }
        let label = definition.label.trim();
        if label.is_empty() {
            return Err(FinError::InvalidInput {
                code: "CONFIG_INVALID_DOMAIN",
                message: format!("domains[{index}].label must not be blank"),
            });
        }
        let description = definition.description.trim();
        if description.is_empty() {
            return Err(FinError::InvalidInput {
                code: "CONFIG_INVALID_DOMAIN",
                message: format!("domains[{index}].description must not be blank"),
            });
        }
        resolved.push(DomainDefinition {
            id,
            label: label.to_owned(),
            description: description.to_owned(),
        });
    }
    resolved.push(unknown_domain_definition());
    Ok(resolved)
}

pub fn ensure_domain_exists(value: &str, domains: &[DomainDefinition]) -> Result<String> {
    let id = normalize_domain_id(value);
    validate_domain_id_format(&id).map_err(|message| FinError::InvalidInput {
        code: "INVALID_DOMAIN",
        message: format!("domain {message}"),
    })?;
    if domain_ids(domains).contains(&id) {
        return Ok(id);
    }
    Err(FinError::InvalidInput {
        code: "INVALID_DOMAIN",
        message: format!("unknown domain: {id}"),
    })
}

pub fn validate_rule_domains(
    rules: &NameMappingConfig,
    domains: &[DomainDefinition],
) -> Result<()> {
    let ids = domain_ids(domains);
    for (index, rule) in rules.rules.iter().enumerate() {
        let Some(domain) = rule.domain.as_deref() else {
            continue;
        };
        let id = normalize_domain_id(domain);
        validate_domain_id_format(&id).map_err(|message| FinError::InvalidInput {
            code: "INVALID_RULE_DOMAIN",
            message: format!("rules[{index}].domain {message}"),
        })?;
        if !ids.contains(&id) {
            return Err(FinError::InvalidInput {
                code: "INVALID_RULE_DOMAIN",
                message: format!("rules[{index}].domain references unknown domain: {id}"),
            });
        }
    }
    Ok(())
}

#[must_use]
pub fn assign_domain(assignment: &DomainAssignment<'_>, domains: &[DomainDefinition]) -> String {
    let ids = domain_ids(domains);
    if let Some(explicit) = assignment.explicit_domain {
        let normalized = normalize_domain_id(explicit);
        if ids.contains(&normalized) {
            return normalized;
        }
    }

    let group = group_for_account(assignment.config, assignment.asset_account_id);
    for candidate in description_domain(assignment, group.as_deref())
        .into_iter()
        .chain(structural_domain(assignment, group.as_deref()))
        .chain(category_domain(assignment, group.as_deref()))
    {
        if ids.contains(candidate) {
            return candidate.to_owned();
        }
    }

    UNKNOWN_DOMAIN_ID.to_owned()
}

pub fn set_journal_entry_domain(
    connection: &mut Connection,
    config: &FinConfig,
    journal_entry_id: &str,
    domain: &str,
    dry_run: bool,
) -> Result<SetDomainPreview> {
    let domains = config.resolved_domains()?;
    let domain = ensure_domain_exists(domain, &domains)?;
    let previous_domain = connection
        .query_row(
            "SELECT domain_id FROM journal_entries WHERE id = ?1",
            [journal_entry_id],
            |row| row.get::<usize, String>(0),
        )
        .optional()?
        .ok_or_else(|| FinError::InvalidInput {
            code: "NOT_FOUND",
            message: format!("Journal entry not found: {journal_entry_id}"),
        })?;

    if !dry_run && previous_domain != domain {
        connection.execute(
            "UPDATE journal_entries SET domain_id = ?1 WHERE id = ?2",
            params![domain, journal_entry_id],
        )?;
    }

    Ok(SetDomainPreview {
        journal_entry_id: journal_entry_id.to_owned(),
        previous_domain,
        domain,
        dry_run,
    })
}

pub fn audit_domains(
    connection: &Connection,
    config: &FinConfig,
    options: &DomainAuditOptions,
) -> Result<Vec<DomainAuditRow>> {
    let catalog = config.resolved_domains()?;
    let groups = options
        .group
        .as_ref()
        .map(|group| vec![group.clone()])
        .unwrap_or_else(|| config.group_ids());
    let movements = load_domain_movements(
        connection,
        config,
        &groups,
        options.from.as_deref(),
        options.to.as_deref(),
    )?;
    let mut aggregates = empty_domain_aggregates(&catalog);
    aggregate_movements(
        config,
        OwnershipMode::Gross,
        movements,
        &mut aggregates,
        None,
    );

    let min_amount = options.min_amount_minor.unwrap_or(0).abs();
    let mut rows = catalog
        .into_iter()
        .filter_map(|definition| {
            let aggregate = aggregates.remove(&definition.id).unwrap_or_default();
            if min_amount > 0 && aggregate.net_minor.abs() < min_amount {
                return None;
            }
            Some(DomainAuditRow {
                domain: definition.id,
                label: definition.label,
                transaction_count: aggregate.transaction_ids.len() as i64,
                total_minor: aggregate.net_minor,
                latest_posted_date: aggregate.latest_posted_date,
            })
        })
        .collect::<Vec<_>>();

    rows.sort_by(|left, right| {
        let left_unknown = left.domain == UNKNOWN_DOMAIN_ID;
        let right_unknown = right.domain == UNKNOWN_DOMAIN_ID;
        right_unknown
            .cmp(&left_unknown)
            .then_with(|| right.transaction_count.cmp(&left.transaction_count))
            .then_with(|| left.domain.cmp(&right.domain))
    });
    if options.limit > 0 && rows.len() > options.limit {
        rows.truncate(options.limit);
    }
    Ok(rows)
}

pub fn report_domains(
    connection: &Connection,
    config: &FinConfig,
    options: &DomainReportOptions,
) -> Result<DomainReport> {
    let catalog = config.resolved_domains()?;
    let groups = if options.groups.is_empty() {
        config.group_ids()
    } else {
        options.groups.clone()
    };
    let to_date = options.to.clone().unwrap_or_else(|| {
        latest_posted_date(connection).unwrap_or_else(|| current_date(connection))
    });
    let from_date = options
        .from
        .clone()
        .unwrap_or_else(|| infer_window_start(&to_date, options.months.max(1)));
    if let (Some(from_parts), Some(to_parts)) =
        (parse_iso_date(&from_date), parse_iso_date(&to_date))
        && from_parts > to_parts
    {
        return Err(FinError::InvalidInput {
            code: "INVALID_DATE_RANGE",
            message: format!("from date {from_date} must be on or before to date {to_date}"),
        });
    }
    let movements = load_domain_movements(
        connection,
        config,
        &groups,
        Some(&from_date),
        Some(&to_date),
    )?;

    let mut aggregates = empty_domain_aggregates(&catalog);
    let mut monthly = BTreeMap::<(String, String), MonthlyAggregate>::new();
    aggregate_movements(
        config,
        options.ownership_mode,
        movements,
        &mut aggregates,
        Some(&mut monthly),
    );

    let total_outflows = aggregates
        .values()
        .map(|aggregate| aggregate.outflow_minor)
        .sum::<i64>();
    let domains = catalog
        .iter()
        .map(|definition| {
            let aggregate = aggregates.get(&definition.id).cloned().unwrap_or_default();
            DomainReportRow {
                domain: definition.id.clone(),
                label: definition.label.clone(),
                transaction_count: aggregate.transaction_ids.len() as i64,
                inflow_minor: aggregate.inflow_minor,
                outflow_minor: aggregate.outflow_minor,
                net_minor: aggregate.net_minor,
                outflow_share_pct: if total_outflows > 0 {
                    round_one_decimal(
                        (aggregate.outflow_minor as f64 / total_outflows as f64) * 100.0,
                    )
                } else {
                    0.0
                },
            }
        })
        .collect::<Vec<_>>();

    let months = enumerate_months(&from_date, &to_date);
    let mut monthly_series = Vec::new();
    for month in months {
        for definition in &catalog {
            let aggregate = monthly
                .get(&(month.clone(), definition.id.clone()))
                .cloned()
                .unwrap_or_default();
            monthly_series.push(DomainMonthlyPoint {
                month: month.clone(),
                domain: definition.id.clone(),
                inflow_minor: aggregate.inflow_minor,
                outflow_minor: aggregate.outflow_minor,
                net_minor: aggregate.net_minor,
            });
        }
    }

    Ok(DomainReport {
        from_date,
        to_date,
        groups,
        ownership_mode: options.ownership_mode,
        domains,
        monthly_series,
    })
}

fn domain(id: &str, label: &str, description: &str) -> DomainDefinition {
    DomainDefinition {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
    }
}

fn unknown_domain_definition() -> DomainDefinition {
    domain(
        UNKNOWN_DOMAIN_ID,
        "Unknown",
        "Reserved fallback for rows that cannot yet be classified.",
    )
}

fn validate_domain_id_format(id: &str) -> std::result::Result<(), String> {
    if id.is_empty() {
        return Err("must not be blank".to_owned());
    }
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return Err("must not be blank".to_owned());
    };
    if !first.is_ascii_uppercase() {
        return Err(format!("must start with A-Z: {id}"));
    }
    if !chars.all(|character| {
        character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
    }) {
        return Err(format!("contains invalid characters: {id}"));
    }
    Ok(())
}

fn domain_ids(domains: &[DomainDefinition]) -> BTreeSet<String> {
    domains
        .iter()
        .map(|definition| normalize_domain_id(&definition.id))
        .collect()
}

fn structural_domain<'a>(
    assignment: &'a DomainAssignment<'_>,
    group: Option<&str>,
) -> Option<&'a str> {
    if assignment.is_transfer {
        return Some("SAVING");
    }
    if assignment
        .counter_account_ids
        .iter()
        .any(|account| account.starts_with("Assets:") || is_saving_account(account))
    {
        return Some("SAVING");
    }
    if assignment
        .counter_account_ids
        .iter()
        .any(|account| is_tax_account(account))
    {
        return Some("TAX");
    }
    if assignment
        .counter_account_ids
        .iter()
        .any(|account| account.starts_with("Income:"))
    {
        return if group == Some("business") {
            Some("REVENUE")
        } else {
            Some("INCOME")
        };
    }
    None
}

fn description_domain<'a>(
    assignment: &'a DomainAssignment<'_>,
    _group: Option<&str>,
) -> Option<&'a str> {
    if assignment.is_transfer && is_owner_income_description(assignment.description) {
        return Some("INCOME");
    }
    None
}

fn category_domain<'a>(
    assignment: &'a DomainAssignment<'_>,
    group: Option<&str>,
) -> Option<&'a str> {
    for account in assignment.counter_account_ids {
        if account.starts_with("Income:") {
            return if group == Some("business") {
                Some("REVENUE")
            } else {
                Some("INCOME")
            };
        }
        if is_household_account(account, group) {
            return Some("HOUSEHOLD");
        }
        if account.starts_with("Expenses:Business:")
            || (group == Some("business") && account.starts_with("Expenses:"))
        {
            return Some("OPERATIONS");
        }
        if is_tax_account(account) {
            return Some("TAX");
        }
        if is_saving_account(account) {
            return Some("SAVING");
        }
        if account.starts_with("Expenses:Health:")
            || account == "Expenses:Food:Supplements"
            || account.starts_with("Expenses:Food:Supplements:")
        {
            return Some("HEALTH");
        }
        if account.starts_with("Expenses:Transport:") {
            return Some("TRAVEL");
        }
        if group != Some("business")
            && (account.starts_with("Expenses:Entertainment:")
                || account == "Expenses:Food:Restaurants"
                || account.starts_with("Expenses:Food:Restaurants:")
                || account == "Expenses:Other"
                || account.starts_with("Expenses:Other:")
                || account == "Expenses:Uncategorized"
                || account.starts_with("Expenses:Uncategorized:")
                || account.starts_with("Expenses:Shopping:"))
        {
            return Some("PERSONAL");
        }
    }
    if group == Some("business") && assignment.amount_minor < 0 {
        return Some("OPERATIONS");
    }
    None
}

fn is_household_account(account: &str, group: Option<&str>) -> bool {
    account == "Expenses:Food:Groceries"
        || account.starts_with("Expenses:Food:Groceries:")
        || account.starts_with("Expenses:Housing:")
        || (group != Some("business") && account.starts_with("Expenses:Bills:"))
        || (group != Some("business")
            && (account == "Expenses:Shopping:Home"
                || account.starts_with("Expenses:Shopping:Home:")))
}

fn is_tax_account(account: &str) -> bool {
    account.starts_with("Expenses:Taxes:")
        || account == "Expenses:Taxes"
        || account.contains("HMRC")
        || account.contains("VAT")
        || account.contains("SelfAssessment")
        || account.contains("CorporationTax")
        || account.contains("PAYE")
}

fn is_saving_account(account: &str) -> bool {
    account == "Equity:Transfers"
        || account.starts_with("Equity:Transfers:")
        || account == "Equity:Investments"
        || account.starts_with("Equity:Investments:")
}

fn is_owner_income_description(description: &str) -> bool {
    let normalized = description.trim().to_ascii_lowercase();
    matches!(normalized.as_str(), "salary" | "dividends" | "dividend")
}

fn group_for_account(config: &FinConfig, account_id: &str) -> Option<String> {
    config
        .accounts
        .iter()
        .filter(|account| account.account_type == "asset")
        .filter(|account| {
            account.id == account_id || account_id.starts_with(&format!("{}:", account.id))
        })
        .max_by_key(|account| account.id.len())
        .map(|account| account.group.clone())
}

fn selected_groups(config: &FinConfig, groups: &[String]) -> Vec<String> {
    if groups.is_empty() {
        return config.group_ids();
    }
    groups.to_vec()
}

fn selected_asset_prefixes(config: &FinConfig, groups: &[String]) -> Vec<String> {
    let groups = selected_groups(config, groups)
        .into_iter()
        .collect::<BTreeSet<_>>();
    config
        .accounts
        .iter()
        .filter(|account| account.account_type == "asset" && groups.contains(&account.group))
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

fn load_domain_movements(
    connection: &Connection,
    config: &FinConfig,
    groups: &[String],
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Vec<MovementRow>> {
    let account_ids = selected_asset_prefixes(config, groups);
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    let (account_clause, mut params) = account_match_clause("p", &account_ids);
    let mut clauses = vec!["coa.account_type = 'asset'".to_owned(), account_clause];
    if let Some(from) = from {
        clauses.push("je.posted_date >= ?".to_owned());
        params.push(from.to_owned());
    }
    if let Some(to) = to {
        clauses.push("je.posted_date <= ?".to_owned());
        params.push(to.to_owned());
    }
    let sql = format!(
        "SELECT je.domain_id,\n                je.id,\n                je.posted_date,\n                strftime('%Y-%m', je.posted_date),\n                p.account_id,\n                p.amount_minor\n         FROM postings p\n         JOIN journal_entries je ON p.journal_entry_id = je.id\n         JOIN chart_of_accounts coa ON coa.id = p.account_id\n         WHERE {}\n         ORDER BY je.posted_date ASC, je.id ASC, p.id ASC",
        clauses.join(" AND ")
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.iter()), |row| {
        Ok(MovementRow {
            domain: row.get(0)?,
            journal_entry_id: row.get(1)?,
            posted_date: row.get(2)?,
            month: row.get(3)?,
            account_id: row.get(4)?,
            amount_minor: row.get(5)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

fn empty_domain_aggregates(catalog: &[DomainDefinition]) -> BTreeMap<String, DomainAggregate> {
    catalog
        .iter()
        .map(|definition| (definition.id.clone(), DomainAggregate::default()))
        .collect()
}

fn aggregate_movements(
    config: &FinConfig,
    ownership_mode: OwnershipMode,
    movements: Vec<MovementRow>,
    aggregates: &mut BTreeMap<String, DomainAggregate>,
    mut monthly: Option<&mut BTreeMap<(String, String), MonthlyAggregate>>,
) {
    for movement in movements {
        let amount_minor = effective_amount(
            config,
            ownership_mode,
            &movement.account_id,
            movement.amount_minor,
        );
        let aggregate = aggregates.entry(movement.domain.clone()).or_default();
        aggregate.transaction_ids.insert(movement.journal_entry_id);
        aggregate.net_minor += amount_minor;
        if amount_minor >= 0 {
            aggregate.inflow_minor += amount_minor;
        } else {
            aggregate.outflow_minor += -amount_minor;
        }
        if movement.posted_date.as_str() > aggregate.latest_posted_date.as_deref().unwrap_or("") {
            aggregate.latest_posted_date = Some(movement.posted_date.clone());
        }
        if let Some(monthly) = monthly.as_deref_mut() {
            let monthly_aggregate = monthly
                .entry((movement.month, movement.domain))
                .or_default();
            monthly_aggregate.net_minor += amount_minor;
            if amount_minor >= 0 {
                monthly_aggregate.inflow_minor += amount_minor;
            } else {
                monthly_aggregate.outflow_minor += -amount_minor;
            }
        }
    }
}

fn effective_amount(
    config: &FinConfig,
    ownership_mode: OwnershipMode,
    account_id: &str,
    amount_minor: i64,
) -> i64 {
    if ownership_mode == OwnershipMode::UserShare
        && group_for_account(config, account_id).as_deref() == Some("joint")
    {
        return ((amount_minor as f64) * config.joint_share_you()).round() as i64;
    }
    amount_minor
}

fn latest_posted_date(connection: &Connection) -> Option<String> {
    connection
        .query_row("SELECT MAX(posted_date) FROM journal_entries", [], |row| {
            row.get::<usize, Option<String>>(0)
        })
        .ok()
        .flatten()
}

fn current_date(connection: &Connection) -> String {
    connection
        .query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))
        .unwrap_or_else(|_| "1970-01-01".to_owned())
}

fn parse_iso_date(value: &str) -> Option<(i32, u32, u32)> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    Some((year, month, day))
}

fn infer_window_start(to_date: &str, months: usize) -> String {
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
    if (from_year, from_month) > (to_year, to_month) {
        return Vec::new();
    }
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

fn round_one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, params};

    use super::{
        DomainAssignment, DomainAuditOptions, DomainReportOptions, UNKNOWN_DOMAIN_ID,
        assign_domain, audit_domains, default_domain_catalog, report_domains,
        resolve_domain_catalog, set_journal_entry_domain,
    };
    use crate::config::parse_fin_config;
    use crate::db::schema::SCHEMA_SQL;
    use crate::domains::DomainDefinition;

    fn config() -> crate::config::FinConfig {
        parse_fin_config(
            r#"
[financial]

[[accounts]]
id = "Assets:Business:Wise"
group = "business"
type = "asset"
provider = "wise"

[[accounts]]
id = "Assets:Personal:Monzo"
group = "personal"
type = "asset"
provider = "monzo"

[[banks]]
name = "wise"
[banks.columns]
date = "Date"
description = "Description"
amount = "Amount"

[[banks]]
name = "monzo"
[banks.columns]
date = "Date"
description = "Description"
amount = "Amount"
"#,
        )
        .expect("config")
    }

    fn domain_connection() -> Connection {
        let connection = Connection::open_in_memory().expect("connection");
        connection
            .execute_batch("PRAGMA foreign_keys = ON;")
            .expect("foreign keys");
        connection.execute_batch(SCHEMA_SQL).expect("schema");
        for (id, account_type) in [
            ("Assets:Business:Wise", "asset"),
            ("Assets:Personal:Monzo", "asset"),
            ("Income:Other", "income"),
            ("Expenses:Business:Software", "expense"),
            ("Expenses:Food:Groceries", "expense"),
        ] {
            connection
                .execute(
                    "INSERT INTO chart_of_accounts (id, name, account_type)
                     VALUES (?1, ?1, ?2)",
                    params![id, account_type],
                )
                .expect("insert account");
        }
        for (id, domain, date, description, asset, counter, amount_minor) in [
            (
                "je-household",
                "HOUSEHOLD",
                "2026-03-10",
                "Groceries",
                "Assets:Personal:Monzo",
                "Expenses:Food:Groceries",
                -2_500,
            ),
            (
                "je-revenue",
                "REVENUE",
                "2026-03-12",
                "Client Revenue",
                "Assets:Business:Wise",
                "Income:Other",
                12_000,
            ),
            (
                "je-unknown",
                "UNKNOWN",
                "2026-03-14",
                "Ambiguous",
                "Assets:Business:Wise",
                "Expenses:Business:Software",
                -1_000,
            ),
        ] {
            connection
                .execute(
                    "INSERT INTO journal_entries
                     (id, posted_at, posted_date, is_transfer, domain_id, description)
                     VALUES (?1, ?2 || 'T00:00:00', ?2, 0, ?3, ?4)",
                    params![id, date, domain, description],
                )
                .expect("insert journal entry");
            connection
                .execute(
                    "INSERT INTO postings (id, journal_entry_id, account_id, amount_minor)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![format!("p-{id}-asset"), id, asset, amount_minor],
                )
                .expect("insert asset posting");
            connection
                .execute(
                    "INSERT INTO postings (id, journal_entry_id, account_id, amount_minor)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![format!("p-{id}-counter"), id, counter, -amount_minor],
                )
                .expect("insert counter posting");
        }
        connection
    }

    #[test]
    fn default_domains_are_uppercase_and_include_unknown() {
        let domains = default_domain_catalog();
        assert!(domains.iter().any(|domain| domain.id == "HOUSEHOLD"));
        assert_eq!(
            domains.last().map(|domain| domain.id.as_str()),
            Some(UNKNOWN_DOMAIN_ID)
        );
        assert!(
            domains
                .iter()
                .all(|domain| domain.id == domain.id.to_ascii_uppercase())
        );
    }

    #[test]
    fn configured_domains_normalize_and_append_unknown() {
        let domains = resolve_domain_catalog(Some(&[DomainDefinition {
            id: "ops".to_owned(),
            label: "Ops".to_owned(),
            description: "Operating costs".to_owned(),
        }]))
        .expect("resolve domains");

        assert_eq!(domains[0].id, "OPS");
        assert_eq!(domains[1].id, "UNKNOWN");
    }

    #[test]
    fn assignment_prefers_explicit_rule_domain() {
        let config = config();
        let counter = vec!["Expenses:Business:Software".to_owned()];
        let domain = assign_domain(
            &DomainAssignment {
                explicit_domain: Some("tax"),
                is_transfer: false,
                description: "HMRC VAT",
                asset_account_id: "Assets:Business:Wise",
                counter_account_ids: &counter,
                amount_minor: -1000,
                config: &config,
            },
            &default_domain_catalog(),
        );

        assert_eq!(domain, "TAX");
    }

    #[test]
    fn assignment_maps_business_income_to_revenue() {
        let config = config();
        let counter = vec!["Income:Other".to_owned()];
        let domain = assign_domain(
            &DomainAssignment {
                explicit_domain: None,
                is_transfer: false,
                description: "Client payment",
                asset_account_id: "Assets:Business:Wise",
                counter_account_ids: &counter,
                amount_minor: 5000,
                config: &config,
            },
            &default_domain_catalog(),
        );

        assert_eq!(domain, "REVENUE");
    }

    #[test]
    fn assignment_maps_owner_income_transfers_to_income() {
        let config = config();
        let counter = vec!["Assets:Personal:Monzo".to_owned()];
        let domain = assign_domain(
            &DomainAssignment {
                explicit_domain: None,
                is_transfer: true,
                description: "Dividends",
                asset_account_id: "Assets:Business:Wise",
                counter_account_ids: &counter,
                amount_minor: -200_000,
                config: &config,
            },
            &default_domain_catalog(),
        );

        assert_eq!(domain, "INCOME");
    }

    #[test]
    fn assignment_maps_business_direct_debits_to_operations() {
        let config = config();
        let counter = vec!["Expenses:Bills:DirectDebits".to_owned()];
        let domain = assign_domain(
            &DomainAssignment {
                explicit_domain: None,
                is_transfer: false,
                description: "Business direct debit",
                asset_account_id: "Assets:Business:Wise",
                counter_account_ids: &counter,
                amount_minor: -1_200,
                config: &config,
            },
            &default_domain_catalog(),
        );

        assert_eq!(domain, "OPERATIONS");
    }

    #[test]
    fn assignment_maps_unavailable_custom_domains_to_unknown() {
        let config = config();
        let custom = resolve_domain_catalog(Some(&[DomainDefinition {
            id: "OPS".to_owned(),
            label: "Ops".to_owned(),
            description: "Operating costs".to_owned(),
        }]))
        .expect("custom domains");
        let counter = vec!["Expenses:Taxes:HMRC".to_owned()];
        let domain = assign_domain(
            &DomainAssignment {
                explicit_domain: None,
                is_transfer: false,
                description: "HMRC",
                asset_account_id: "Assets:Business:Wise",
                counter_account_ids: &counter,
                amount_minor: -5000,
                config: &config,
            },
            &custom,
        );

        assert_eq!(domain, "UNKNOWN");
    }

    #[test]
    fn set_domain_supports_dry_run_and_apply() {
        let mut connection = domain_connection();
        let config = config();

        let preview =
            set_journal_entry_domain(&mut connection, &config, "je-household", "health", true)
                .expect("dry run");
        assert_eq!(preview.previous_domain, "HOUSEHOLD");
        assert_eq!(preview.domain, "HEALTH");
        assert!(preview.dry_run);
        let unchanged = connection
            .query_row(
                "SELECT domain_id FROM journal_entries WHERE id = 'je-household'",
                [],
                |row| row.get::<_, String>(0),
            )
            .expect("domain");
        assert_eq!(unchanged, "HOUSEHOLD");

        let applied =
            set_journal_entry_domain(&mut connection, &config, "je-household", "health", false)
                .expect("apply");
        assert_eq!(applied.previous_domain, "HOUSEHOLD");
        assert_eq!(applied.domain, "HEALTH");
        assert!(!applied.dry_run);
        let changed = connection
            .query_row(
                "SELECT domain_id FROM journal_entries WHERE id = 'je-household'",
                [],
                |row| row.get::<_, String>(0),
            )
            .expect("domain");
        assert_eq!(changed, "HEALTH");
    }

    #[test]
    fn audit_domains_surfaces_unknown_first() {
        let connection = domain_connection();
        let rows = audit_domains(
            &connection,
            &config(),
            &DomainAuditOptions {
                limit: 10,
                ..DomainAuditOptions::default()
            },
        )
        .expect("audit");

        assert_eq!(rows.first().map(|row| row.domain.as_str()), Some("UNKNOWN"));
        assert!(rows.iter().any(|row| row.domain == "HOUSEHOLD"));
    }

    #[test]
    fn report_domains_includes_default_catalog_and_monthly_series() {
        let connection = domain_connection();
        let report = report_domains(
            &connection,
            &config(),
            &DomainReportOptions {
                from: Some("2026-03-01".to_owned()),
                to: Some("2026-03-31".to_owned()),
                ..DomainReportOptions::default()
            },
        )
        .expect("report");

        assert_eq!(report.from_date, "2026-03-01");
        assert_eq!(report.to_date, "2026-03-31");
        assert!(report.domains.iter().any(|row| {
            row.domain == "HOUSEHOLD" && row.transaction_count == 1 && row.outflow_minor == 2_500
        }));
        assert!(report.domains.iter().any(|row| {
            row.domain == "REVENUE" && row.transaction_count == 1 && row.inflow_minor == 12_000
        }));
        assert!(
            report
                .monthly_series
                .iter()
                .any(|point| point.month == "2026-03" && point.domain == "UNKNOWN")
        );
    }

    #[test]
    fn report_domains_rejects_reversed_date_window() {
        let connection = domain_connection();
        let error = report_domains(
            &connection,
            &config(),
            &DomainReportOptions {
                from: Some("2026-04-01".to_owned()),
                to: Some("2026-03-31".to_owned()),
                ..DomainReportOptions::default()
            },
        )
        .expect_err("reversed date range should fail");

        assert!(error.to_string().contains("from date 2026-04-01"));
    }
}
