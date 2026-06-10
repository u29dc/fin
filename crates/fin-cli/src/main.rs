#![forbid(unsafe_code)]

mod commands;
mod envelope;
mod error;
mod registry;

use std::time::Instant;

use clap::{Args, CommandFactory, Parser, Subcommand};
use fin_sdk::SDK_VERSION;

use crate::commands::{CommandFailure, CommandResult, GlobalOptions};
use crate::envelope::{OutputFormat, emit_error, emit_success};

#[derive(Parser, Debug)]
#[command(name = "fin", version = SDK_VERSION, about = "fin rust cli")]
struct Cli {
    #[arg(
        long,
        global = true,
        help = "Emit Toon instead of the default JSON envelope"
    )]
    toon: bool,
    #[arg(long, global = true, help = "Override database path")]
    db: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Launch the terminal UI
    Start,
    /// Print version and sdk information
    Version,
    /// Capability discovery from the tool registry
    Tools(ToolsArgs),
    /// Check prerequisites and system health
    Health,
    /// Configuration commands
    Config(ConfigArgs),
    /// Rules file management commands
    Rules(RulesArgs),
    /// Import inbox statements and create journal entries
    Import(ImportArgs),
    /// Sanitization commands
    Sanitize(SanitizeArgs),
    /// View accounts, transactions, ledger, and balance
    View(ViewArgs),
    /// Edit commands
    Edit(EditArgs),
    /// Semantic domain commands
    Domains(DomainsArgs),
    /// Financial reports
    Report(ReportArgs),
}

#[derive(Args, Debug)]
struct ToolsArgs {
    /// Tool name to show detail for (e.g. config.show)
    name: Option<String>,
}

#[derive(Args, Debug)]
struct ImportArgs {
    /// Override inbox directory
    #[arg(long)]
    inbox: Option<String>,
    /// Treat processed files as full account exports and replace provider-backed rows for touched accounts
    #[arg(long)]
    full_export: bool,
}

#[derive(Args, Debug)]
struct ConfigArgs {
    #[command(subcommand)]
    command: Option<ConfigCommand>,
}

#[derive(Subcommand, Debug)]
enum ConfigCommand {
    /// Show parsed configuration
    Show,
    /// Validate config file
    Validate,
}

#[derive(Args, Debug)]
struct RulesArgs {
    #[command(subcommand)]
    command: Option<RulesCommand>,
}

#[derive(Subcommand, Debug)]
enum RulesCommand {
    /// Show merged rules metadata
    Show(RulesPathArgs),
    /// Validate JSON rules file
    Validate(RulesPathArgs),
}

#[derive(Args, Debug)]
struct RulesPathArgs {
    /// Override rules file path
    #[arg(long)]
    path: Option<String>,
}

#[derive(Args, Debug)]
struct SanitizeArgs {
    #[command(subcommand)]
    command: Option<SanitizeCommand>,
}

#[derive(Subcommand, Debug)]
enum SanitizeCommand {
    /// Find description patterns in journal entries
    Discover(SanitizeDiscoverArgs),
    /// Apply description sanitization rules
    Migrate(SanitizeApplyArgs),
    /// Reclassify uncategorized postings using rules
    Recategorize(SanitizeApplyArgs),
}

#[derive(Args, Debug)]
struct SanitizeDiscoverArgs {
    #[arg(long, default_value_t = false)]
    unmapped: bool,
    #[arg(long, default_value_t = 2)]
    min: usize,
    #[arg(long)]
    account: Option<String>,
}

#[derive(Args, Debug)]
struct SanitizeApplyArgs {
    #[arg(long = "dry-run", default_value_t = false)]
    dry_run: bool,
}

#[derive(Args, Debug)]
struct ViewArgs {
    #[command(subcommand)]
    command: Option<ViewCommand>,
}

#[derive(Subcommand, Debug)]
enum ViewCommand {
    /// List accounts with balances
    Accounts(ViewAccountsArgs),
    /// List transactions
    Transactions(ViewTransactionsArgs),
    /// List ledger entries with postings
    Ledger(ViewLedgerArgs),
    /// Show balance sheet
    Balance(ViewBalanceArgs),
    /// Create reversing journal entry for an entry id
    Void(ViewVoidArgs),
}

#[derive(Args, Debug)]
struct ViewAccountsArgs {
    #[arg(long)]
    group: Option<String>,
}

#[derive(Args, Debug)]
struct ViewTransactionsArgs {
    #[arg(long)]
    account: Option<String>,
    #[arg(long)]
    group: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long)]
    search: Option<String>,
    #[arg(long)]
    domain: Option<String>,
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

#[derive(Args, Debug)]
struct ViewLedgerArgs {
    #[arg(long)]
    account: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

#[derive(Args, Debug)]
struct ViewBalanceArgs {
    #[arg(long = "as-of")]
    as_of: Option<String>,
}

#[derive(Args, Debug)]
struct ViewVoidArgs {
    id: String,
    #[arg(long = "dry-run", default_value_t = false)]
    dry_run: bool,
}

#[derive(Args, Debug)]
struct EditArgs {
    #[command(subcommand)]
    command: Option<EditCommand>,
}

#[derive(Subcommand, Debug)]
enum EditCommand {
    /// Edit a journal entry description and/or expense account
    Transaction(EditTransactionArgs),
}

#[derive(Args, Debug)]
struct EditTransactionArgs {
    id: String,
    #[arg(long)]
    description: Option<String>,
    #[arg(long)]
    account: Option<String>,
    #[arg(long = "dry-run", default_value_t = false)]
    dry_run: bool,
}

#[derive(Args, Debug)]
struct DomainsArgs {
    #[command(subcommand)]
    command: Option<DomainsCommand>,
}

#[derive(Subcommand, Debug)]
enum DomainsCommand {
    /// Set a journal entry domain
    Set(DomainsSetArgs),
    /// Summarize transaction coverage by domain
    Audit(DomainsAuditArgs),
}

#[derive(Args, Debug)]
struct DomainsSetArgs {
    id: String,
    #[arg(long)]
    domain: String,
    #[arg(long = "dry-run", default_value_t = false)]
    dry_run: bool,
}

#[derive(Args, Debug)]
struct DomainsAuditArgs {
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long)]
    group: Option<String>,
    #[arg(long, default_value_t = 50)]
    limit: usize,
    #[arg(long = "min-amount")]
    min_amount: Option<i64>,
}

#[derive(Args, Debug)]
struct ReportArgs {
    #[command(subcommand)]
    command: Option<ReportCommand>,
}

#[derive(Subcommand, Debug)]
enum ReportCommand {
    Burn(ReportBurnArgs),
    Cashflow(ReportCashflowArgs),
    Health(ReportHealthArgs),
    Runway(ReportRunwayArgs),
    Reserves(ReportReservesArgs),
    Domains(ReportDomainsArgs),
    Categories(ReportCategoriesArgs),
    Audit(ReportAuditArgs),
    Summary(ReportSummaryArgs),
}

#[derive(Args, Debug)]
struct ReportBurnArgs {
    #[arg(long)]
    include: Option<String>,
    #[arg(long, default_value_t = 12)]
    months: usize,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long, default_value_t = false)]
    include_partial_month: bool,
    #[arg(long, default_value = "gross")]
    ownership_mode: String,
}

#[derive(Args, Debug)]
struct ReportCashflowArgs {
    #[arg(long)]
    group: String,
    #[arg(long, default_value_t = 12)]
    months: usize,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
}

#[derive(Args, Debug)]
struct ReportHealthArgs {
    #[arg(long)]
    group: String,
    #[arg(long)]
    reserve_mode: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
}

#[derive(Args, Debug)]
struct ReportRunwayArgs {
    #[arg(long)]
    group: Option<String>,
    #[arg(long, default_value_t = false)]
    consolidated: bool,
    #[arg(long)]
    include: Option<String>,
    #[arg(long, default_value_t = 12)]
    months: usize,
    #[arg(long, default_value = "historical")]
    mode: String,
    #[arg(long, default_value = "tax-efficient")]
    scenario: String,
    #[arg(long, default_value = "gross")]
    ownership_mode: String,
    #[arg(long)]
    reserve_mode: Option<String>,
    #[arg(long)]
    salary_monthly_minor: Option<i64>,
    #[arg(long)]
    dividends_monthly_minor: Option<i64>,
    #[arg(long)]
    include_joint_expenses: Option<bool>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
}

#[derive(Args, Debug)]
struct ReportReservesArgs {
    #[arg(long)]
    group: String,
    #[arg(long)]
    reserve_mode: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
}

#[derive(Args, Debug)]
struct ReportDomainsArgs {
    #[arg(long)]
    include: Option<String>,
    #[arg(long, default_value_t = 12)]
    months: usize,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long, default_value = "gross")]
    ownership_mode: String,
}

#[derive(Args, Debug)]
struct ReportCategoriesArgs {
    #[arg(long)]
    group: String,
    #[arg(long, default_value = "breakdown")]
    mode: String,
    #[arg(long, default_value_t = 3)]
    months: usize,
    #[arg(long, default_value_t = 10)]
    limit: usize,
    #[arg(long)]
    to: Option<String>,
}

#[derive(Args, Debug)]
struct ReportAuditArgs {
    #[arg(long)]
    account: String,
    #[arg(long, default_value_t = 6)]
    months: usize,
    #[arg(long, default_value_t = 50)]
    limit: usize,
    #[arg(long)]
    to: Option<String>,
}

#[derive(Args, Debug)]
struct ReportSummaryArgs {
    #[arg(long, default_value_t = 12)]
    months: usize,
    #[arg(long)]
    to: Option<String>,
}

fn execute(
    command: Option<Command>,
    options: &GlobalOptions,
) -> Result<CommandResult, CommandFailure> {
    match command {
        Some(Command::Version) => Ok(commands::version::run()),
        Some(Command::Start) => commands::start::run(),
        Some(Command::Tools(args)) => commands::tools::run(args.name.as_deref()),
        Some(Command::Health) => commands::health::run(options),
        Some(Command::Config(config)) => match config.command {
            Some(ConfigCommand::Show) => commands::config::run_show(),
            Some(ConfigCommand::Validate) => commands::config::run_validate(),
            None => unreachable!("config help path should return before dispatch"),
        },
        Some(Command::Rules(rules)) => match rules.command {
            Some(RulesCommand::Show(args)) => commands::rules::run_show(args.path.as_deref()),
            Some(RulesCommand::Validate(args)) => {
                commands::rules::run_validate(args.path.as_deref())
            }
            None => unreachable!("rules help path should return before dispatch"),
        },
        Some(Command::Import(args)) => commands::import::run(
            args.inbox.as_deref(),
            options.db.as_deref(),
            args.full_export,
        ),
        Some(Command::Sanitize(sanitize)) => match sanitize.command {
            Some(SanitizeCommand::Discover(args)) => commands::sanitize::run_discover(
                options.db.as_deref(),
                args.unmapped,
                args.min,
                args.account.as_deref(),
            ),
            Some(SanitizeCommand::Migrate(args)) => {
                commands::sanitize::run_migrate(options.db.as_deref(), args.dry_run)
            }
            Some(SanitizeCommand::Recategorize(args)) => {
                commands::sanitize::run_recategorize(options.db.as_deref(), args.dry_run)
            }
            None => unreachable!("sanitize help path should return before dispatch"),
        },
        Some(Command::View(view)) => match view.command {
            Some(ViewCommand::Accounts(args)) => {
                commands::view::run_accounts(options.db.as_deref(), args.group.as_deref())
            }
            Some(ViewCommand::Transactions(args)) => commands::view::run_transactions(
                options,
                commands::view::TransactionViewRequest {
                    account: args.account.as_deref(),
                    group: args.group.as_deref(),
                    from: args.from.as_deref(),
                    to: args.to.as_deref(),
                    search: args.search.as_deref(),
                    domain: args.domain.as_deref(),
                    limit: args.limit,
                },
            ),
            Some(ViewCommand::Ledger(args)) => commands::view::run_ledger(
                options.db.as_deref(),
                args.account.as_deref(),
                args.from.as_deref(),
                args.to.as_deref(),
                args.limit,
            ),
            Some(ViewCommand::Balance(args)) => {
                commands::view::run_balance(options.db.as_deref(), args.as_of.as_deref())
            }
            Some(ViewCommand::Void(args)) => {
                commands::view::run_void(options.db.as_deref(), &args.id, args.dry_run)
            }
            None => unreachable!("view help path should return before dispatch"),
        },
        Some(Command::Edit(edit)) => match edit.command {
            Some(EditCommand::Transaction(args)) => commands::edit::run_transaction(
                options.db.as_deref(),
                &args.id,
                args.description.as_deref(),
                args.account.as_deref(),
                args.dry_run,
            ),
            None => unreachable!("edit help path should return before dispatch"),
        },
        Some(Command::Domains(domains)) => match domains.command {
            Some(DomainsCommand::Set(args)) => commands::domains::run_set(
                options.db.as_deref(),
                &args.id,
                &args.domain,
                args.dry_run,
            ),
            Some(DomainsCommand::Audit(args)) => commands::domains::run_audit(
                options.db.as_deref(),
                args.from.as_deref(),
                args.to.as_deref(),
                args.group.as_deref(),
                args.limit,
                args.min_amount,
            ),
            None => unreachable!("domains help path should return before dispatch"),
        },
        Some(Command::Report(report)) => match report.command {
            Some(ReportCommand::Burn(args)) => commands::report::run_burn(
                options.db.as_deref(),
                args.include.as_deref(),
                args.months,
                args.from.as_deref(),
                args.to.as_deref(),
                args.include_partial_month,
                &args.ownership_mode,
            ),
            Some(ReportCommand::Cashflow(args)) => commands::report::run_cashflow(
                options.db.as_deref(),
                &args.group,
                args.months,
                args.from.as_deref(),
                args.to.as_deref(),
            ),
            Some(ReportCommand::Health(args)) => commands::report::run_health(
                options.db.as_deref(),
                &args.group,
                args.reserve_mode.as_deref(),
                args.from.as_deref(),
                args.to.as_deref(),
            ),
            Some(ReportCommand::Runway(args)) => {
                commands::report::run_runway(commands::report::RunwayCommandArgs {
                    db: options.db.as_deref(),
                    group: args.group.as_deref(),
                    consolidated: args.consolidated,
                    include: args.include.as_deref(),
                    months: args.months,
                    mode: &args.mode,
                    scenario: &args.scenario,
                    ownership_mode: &args.ownership_mode,
                    reserve_mode: args.reserve_mode.as_deref(),
                    salary_monthly_minor: args.salary_monthly_minor,
                    dividends_monthly_minor: args.dividends_monthly_minor,
                    include_joint_expenses: args.include_joint_expenses,
                    from: args.from.as_deref(),
                    to: args.to.as_deref(),
                })
            }
            Some(ReportCommand::Reserves(args)) => commands::report::run_reserves(
                options.db.as_deref(),
                &args.group,
                args.reserve_mode.as_deref(),
                args.from.as_deref(),
                args.to.as_deref(),
            ),
            Some(ReportCommand::Domains(args)) => commands::report::run_domains(
                options.db.as_deref(),
                args.include.as_deref(),
                args.months,
                args.from.as_deref(),
                args.to.as_deref(),
                &args.ownership_mode,
            ),
            Some(ReportCommand::Categories(args)) => commands::report::run_categories(
                options.db.as_deref(),
                &args.group,
                &args.mode,
                args.months,
                args.limit,
                args.to.as_deref(),
            ),
            Some(ReportCommand::Audit(args)) => commands::report::run_audit(
                options.db.as_deref(),
                &args.account,
                args.months,
                args.limit,
                args.to.as_deref(),
            ),
            Some(ReportCommand::Summary(args)) => commands::report::run_summary(
                options.db.as_deref(),
                args.months,
                args.to.as_deref(),
            ),
            None => unreachable!("report help path should return before dispatch"),
        },
        None => unreachable!("root help path should return before dispatch"),
    }
}

fn print_help(path: &[&str]) {
    let mut command = Cli::command().subcommand_required(true);
    for name in path {
        let subcommand = command
            .find_subcommand_mut(name)
            .unwrap_or_else(|| panic!("missing help subcommand: {}", path.join(" ")))
            .clone();
        command = subcommand;
    }
    command.print_help().expect("print fin root help");
    println!();
}

fn output_format(toon: bool) -> OutputFormat {
    if toon {
        OutputFormat::Toon
    } else {
        OutputFormat::Json
    }
}

fn group_help_path(command: Option<&Command>) -> Option<&'static [&'static str]> {
    match command {
        Some(Command::Config(ConfigArgs { command: None })) => Some(&["config"]),
        Some(Command::Rules(RulesArgs { command: None })) => Some(&["rules"]),
        Some(Command::Sanitize(SanitizeArgs { command: None })) => Some(&["sanitize"]),
        Some(Command::View(ViewArgs { command: None })) => Some(&["view"]),
        Some(Command::Edit(EditArgs { command: None })) => Some(&["edit"]),
        Some(Command::Domains(DomainsArgs { command: None })) => Some(&["domains"]),
        Some(Command::Report(ReportArgs { command: None })) => Some(&["report"]),
        _ => None,
    }
}

fn main() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            error.print().expect("print clap output");
            std::process::exit(error.exit_code());
        }
    };
    if cli.command.is_none() {
        print_help(&[]);
        return;
    }
    if let Some(path) = group_help_path(cli.command.as_ref()) {
        print_help(path);
        return;
    }
    let format = output_format(cli.toon);
    let start = Instant::now();
    let options = GlobalOptions { db: cli.db.clone() };

    let result = execute(cli.command, &options);
    let exit_code = match result {
        Ok(command) => emit_success(
            command.tool,
            &command.data,
            start,
            command.meta,
            command.exit_code,
            format,
        ),
        Err(failure) => emit_error(failure.tool, &failure.error, start, format),
    };

    std::process::exit(exit_code.as_i32());
}
