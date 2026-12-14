#![forbid(unsafe_code)]

pub mod allocation;
pub mod burn;
pub mod categories;
pub mod compat;
pub mod config;
pub mod contracts;
pub mod dashboard;
pub mod db;
pub mod derived_import;
pub mod domains;
pub mod error;
pub mod health;
pub mod import;
pub mod insights;
pub mod mutations;
pub mod projection;
pub mod queries;
pub mod reports;
pub mod rules;
pub mod runtime;
pub mod sanitize;
mod stats;
pub mod testing;
pub mod timeseries;
pub mod transactions;
pub mod units;

pub use allocation::{
    AllocationBucket, AllocationSegment, DashboardAllocationBasis, DashboardAllocationSummary,
    GroupAllocationSnapshot, report_group_allocation, report_group_allocation_for_month,
};
pub use burn::{
    BurnBucketKind, BurnBucketSummary, BurnGroupSummary, BurnItemSummary, BurnMonthlyPoint,
    BurnReport, BurnReportOptions, BurnWindowMode, ExtractionValveSummary, OwnershipMode,
    PeriodicKind, RecurrenceKind, TwoPoolRunwayOptions, TwoPoolRunwayPool, TwoPoolRunwayReport,
    TwoPoolScenarioKind, TwoPoolScenarioSummary, report_burn, report_two_pool_runway,
};
pub use compat::{
    AccountSummary, ConfigShowData, ConfigValidationResult, FinSdkError, GroupMetadata,
    ValidationError, build_config_show, resolve_config_path, run_health, validate_config,
};
pub use config::{
    ExpenseReserveBasis, ReserveConfig, ReserveGroupConfig, ReserveMode, ReserveModeConfig,
    ReserveModesConfig, ResolvedReserveConfig, ResolvedReserveGroupConfig, ResolvedReservePolicy,
};
pub use contracts::{
    Envelope, EnvelopeMeta, ErrorEnvelope, ErrorPayload, GlobalFlag, OutputFieldSchema,
    OutputSchema, ParameterMeta, SuccessEnvelope, ToolMeta, global_flags, tool_registry,
};
pub use dashboard::{CashflowKpis, ShortTermTrend, current_reporting_month, report_cashflow_kpis};
pub use db::schema::{REQUIRED_TABLES, SCHEMA_VERSION};
pub use domains::{
    DomainAuditOptions, DomainAuditRow, DomainDefinition, DomainMonthlyPoint, DomainReport,
    DomainReportOptions, DomainReportRow, SetDomainPreview, UNKNOWN_DOMAIN_ID, audit_domains,
    default_domain_catalog, ensure_domain_exists, normalize_domain_id, report_domains,
    set_journal_entry_domain,
};
pub use error::{FinError, Result};
pub use health::{
    CheckStatus, HealthCheck, HealthCheckOptions, HealthReport, HealthStatus, HealthSummary,
    Severity, run_health_checks,
};
pub use import::{ImportInboxOptions, ImportMode, ImportResult, SkippedFile, import_inbox};
pub use insights::{
    ExpenseHierarchyNode, ExpenseHierarchyNodeKind, FlowEdge, FlowGraph, FlowNode, FlowNodeKind,
    FlowQueryOptions, HierarchyQueryOptions, RollupMode, group_expense_hierarchy, group_flow_graph,
};
pub use mutations::{EditTransactionPreview, VoidPreview, edit_transaction, void_entry};
pub use projection::{
    ProjectionScenarioKind, ProjectionScopeKind, RunwayProjectionAssumptions,
    RunwayProjectionOptions, RunwayProjectionPoint, RunwayProjectionReport,
    RunwayProjectionScenario, RunwayThresholdCrossing, RunwayThresholds,
    project_consolidated_runway, project_group_runway,
};
pub use queries::{
    AccountBalanceRow, AuditPayeePoint, BalanceSheet, CategoryBreakdownPoint, CategoryMedianPoint,
    JournalEntryRow, LedgerQueryOptions, MonthlyCashflowPoint, PostingRow, TransactionQueryOptions,
    TransactionRow, all_group_ids, audit_payees, get_balance_sheet, group_asset_account_ids,
    group_category_breakdown, group_category_monthly_median, group_monthly_cashflow,
    ledger_entry_count, transaction_counts_by_group, view_accounts, view_ledger, view_transactions,
};
pub use reports::{
    CashflowTotals, ConsolidatedSummary, GroupSummary, HealthPoint, ReserveBreakdownPoint,
    RunwayPoint, SummaryReport, TaxReserveBasisKind, report_cashflow, report_health,
    report_health_with_mode, report_reserves, report_reserves_with_mode, report_runway,
    report_summary,
};
pub use runtime::{RuntimeContext, RuntimeContextOptions};
pub use sanitize::{
    DescriptionSummary, MigrationCandidate, MigrationError, MigrationPlan, MigrationResult,
    RecategorizeCandidate, RecategorizePlan, RecategorizeResult, discover_descriptions,
    discover_unmapped_descriptions, execute_migration, execute_recategorize, plan_migration,
    plan_recategorize, sanitize_description,
};
pub use timeseries::{
    BalanceSeriesQueryOptions, ContributionPoint, DailyBalancePoint, account_daily_balance_series,
    all_accounts_daily_balance_series, cumulative_contribution_series,
    group_account_balance_series, group_daily_balance_series, merge_balance_series_by_date,
    merged_accounts_daily_balance_series,
};
pub use transactions::{
    SortDirection, TransactionCounterpartyPosting, TransactionCursor, TransactionCursorValue,
    TransactionDetail, TransactionListRow, TransactionPage, TransactionPageQuery,
    TransactionSortField, load_transaction_detail, query_transactions_page,
};

pub const SDK_NAME: &str = "fin-sdk";
pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn sdk_banner() -> String {
    format!("{SDK_NAME} v{SDK_VERSION}")
}
