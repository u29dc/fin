use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

type Row = BTreeMap<String, String>;
const HEADERS: [&str; 18] = [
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
    "Name",
    "Balance",
    "Counter Account",
    "Category",
    "Domain",
    "Native Transaction ID",
    "Clean Description",
    "Counter Splits",
];

struct Runtime {
    temp: TempDir,
}
impl Runtime {
    fn new() -> Self {
        let this = Self {
            temp: tempdir().unwrap(),
        };
        fs::create_dir_all(this.path("data")).unwrap();
        fs::create_dir_all(this.path("imports/inbox/bank")).unwrap();
        fs::create_dir_all(this.path("imports/inbox/pot")).unwrap();
        fs::create_dir_all(this.path("imports/inbox/joint")).unwrap();
        fs::write(
            this.path("data/fin.config.toml"),
            r#"
[financial]
joint_share_you=0.5
[[accounts]]
id="Assets:Personal:Bank"
group="personal"
type="asset"
provider="monzo"
inbox_folder="bank"
[[accounts]]
id="Assets:Personal:Pot"
group="personal"
type="asset"
provider="monzo"
inbox_folder="pot"
[[accounts]]
id="Assets:Joint:Bank"
group="joint"
type="asset"
provider="monzo"
inbox_folder="joint"
[[banks]]
name="monzo"
[banks.columns]
"#,
        )
        .unwrap();
        fs::write(this.path("data/fin.rules.json"), "{\"rules\":[]}").unwrap();
        let initial = this.run(&["import"]);
        assert_eq!(initial["ok"], true, "{initial}");
        this
    }
    fn path(&self, p: &str) -> PathBuf {
        self.temp.path().join(p)
    }
    fn db(&self) -> Connection {
        Connection::open(self.path("data/fin.db")).unwrap()
    }
    fn run(&self, args: &[&str]) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_fin"))
            .env("FIN_HOME", self.temp.path())
            .env_remove("DB_PATH")
            .env_remove("FIN_CONFIG_PATH")
            .env_remove("FIN_RULES_PATH")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
    }
    fn derived(&self, folder: &str, name: &str, rows: &[Row]) {
        let quote = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
        let mut lines = vec![
            HEADERS
                .iter()
                .map(|h| quote(h))
                .collect::<Vec<_>>()
                .join(","),
        ];
        for row in rows {
            lines.push(
                HEADERS
                    .iter()
                    .map(|h| quote(row.get(*h).map(String::as_str).unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        fs::write(
            self.path(&format!("imports/inbox/{folder}/{name}")),
            lines.join("\n") + "\n",
        )
        .unwrap();
    }
    fn native(&self, name: &str, body: &str) {
        fs::write(
            self.path(&format!("imports/inbox/bank/{name}")),
            format!("Date,Time,Amount,Currency,Description,Name,Transaction ID,Balance\n{body}\n"),
        )
        .unwrap();
    }
    fn count(&self) -> i64 {
        self.db()
            .query_row("SELECT COUNT(*) FROM journal_entries", [], |r| r.get(0))
            .unwrap()
    }
    fn sum(&self, account: &str) -> i64 {
        self.db()
            .query_row(
                "SELECT COALESCE(SUM(amount_minor),0) FROM postings WHERE account_id=?1",
                [account],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn import_ok(&self) -> Value {
        let result = self.run(&["import"]);
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(result["data"]["entryErrors"], json!([]), "{result}");
        result["data"].clone()
    }
}
fn row(id: &str) -> Row {
    let mut row = Row::new();
    for (k, v) in [
        ("Derived ID", id),
        ("Date", "2026-09-12"),
        ("Date Precision", "day"),
        ("Amount", "-12.34"),
        ("Currency", "GBP"),
        ("Description", "Synthetic payment"),
        ("Source File", "statements/synthetic.pdf"),
        ("Source Page", "2"),
        ("Source Row", "1"),
        ("Counter Account", "Expenses:Other"),
    ] {
        row.insert(k.into(), v.into());
    }
    row.insert("Source SHA256".into(), "a".repeat(64));
    row
}
fn failed(value: &Value) {
    assert!(
        value["ok"] == false
            || value["data"]["entryErrors"]
                .as_array()
                .is_some_and(|v| !v.is_empty()),
        "expected failure: {value}"
    );
}

#[test]
fn stable_ids_preserve_same_day_repeats_and_date_precision_across_filenames() {
    let rt = Runtime::new();
    let mut second = row("pdf:two");
    second.insert("Source Row".into(), "2".into());
    rt.derived("bank", "first.csv", &[row("pdf:one"), second.clone()]);
    let first = rt.import_ok();
    assert_eq!(first["derivedTransactionsCreated"], 2);
    assert_eq!(rt.count(), 2);
    assert_eq!(rt.sum("Assets:Personal:Bank"), -2468);
    let dated = rt.run(&["view", "ledger", "--from=2026-09-12", "--to=2026-09-12"]);
    assert_eq!(dated["data"]["entries"].as_array().unwrap().len(), 2);
    assert_eq!(dated["data"]["entries"][0]["posted_at"], "2026-09-12");
    let bank = dated["data"]["entries"][0]["postings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["account_id"] == "Assets:Personal:Bank")
        .unwrap();
    assert_eq!(bank["provider_txn_id"], Value::Null);
    assert_eq!(
        bank["derived_provenance"]["evidence"]["date_precision"],
        "day"
    );
    rt.derived("bank", "renamed.csv", &[row("pdf:one"), second]);
    let repeated = rt.import_ok();
    assert_eq!(repeated["derivedTransactionsSkipped"], 2);
    assert_eq!(repeated["journalEntriesCreated"], 0);
    assert_eq!(rt.count(), 2);
}

#[test]
fn amount_opposites_across_accounts_are_never_automatically_paired() {
    let rt = Runtime::new();
    let mut incoming = row("pdf:pot");
    incoming.insert("Amount".into(), "12.34".into());
    incoming.insert("Counter Account".into(), "Equity:Transfers".into());
    let mut outgoing = row("pdf:bank");
    outgoing.insert("Counter Account".into(), "Equity:Transfers".into());
    rt.derived("bank", "bank.csv", &[outgoing]);
    rt.derived("pot", "pot.csv", &[incoming]);
    let result = rt.import_ok();
    assert_eq!(result["transferPairsCreated"], 0);
    assert_eq!(rt.count(), 2);
    assert_eq!(rt.sum("Assets:Personal:Bank"), -1234);
    assert_eq!(rt.sum("Assets:Personal:Pot"), 1234);
    assert_eq!(rt.sum("Equity:Transfers"), 0);
}

#[test]
fn explicit_native_upgrade_preserves_history_overrides_and_prevents_double_counting() {
    let rt = Runtime::new();
    let original = row("pdf:one");
    rt.derived("bank", "first.csv", std::slice::from_ref(&original));
    rt.import_ok();
    let id: String = rt
        .db()
        .query_row("SELECT id FROM journal_entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rt.run(&[
            "edit",
            "transaction",
            &id,
            "--description=Reviewed merchant",
            "--account=Expenses:Housing:Rent"
        ])["ok"],
        true
    );
    assert_eq!(
        rt.run(&["domains", "set", &id, "--domain=HOUSEHOLD"])["ok"],
        true
    );
    let mut mapping = original;
    mapping.insert("Native Transaction ID".into(), "txn_actual".into());
    rt.derived("bank", "mapping.csv", std::slice::from_ref(&mapping));
    rt.native(
        "native.csv",
        "12/09/2026,09:30:00,-12.34,GBP,Native shop,Native shop,txn_actual,100.00",
    );
    let result = rt.import_ok();
    assert_eq!(result["nativeTransactionsReconciled"], 1);
    assert_eq!(result["journalEntriesCreated"], 0);
    assert_eq!(rt.count(), 1);
    let stored: (String, String, String, String) = rt
        .db()
        .query_row(
            "SELECT id,posted_at,description,raw_description FROM journal_entries",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        stored,
        (
            id,
            "2026-09-12T09:30:00".into(),
            "Reviewed merchant".into(),
            "Synthetic payment".into()
        )
    );
    assert_eq!(rt.sum("Expenses:Housing:Rent"), 1234);
    assert_eq!(rt.sum("Assets:Personal:Bank"), -1234);
    let domain: String = rt
        .db()
        .query_row("SELECT domain_id FROM journal_entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(domain, "HOUSEHOLD");
    let native_json: String = rt
        .db()
        .query_row("SELECT native_record_json FROM derived_sources", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(native_json.contains("Native shop"));
    rt.derived("bank", "mapping-renamed.csv", &[mapping]);
    rt.native(
        "native-renamed.csv",
        "12/09/2026,09:30:00,-12.34,GBP,Native shop,Native shop,txn_actual,100.00",
    );
    assert_eq!(rt.import_ok()["nativeTransactionsReconciled"], 0);
    assert_eq!(rt.count(), 1);
    rt.native(
        "native-only-repeat.csv",
        "12/09/2026,09:30:00,-12.34,GBP,Native shop,Native shop,txn_actual,100.00",
    );
    assert_eq!(rt.import_ok()["journalEntriesCreated"], 0);
    rt.native(
        "native-only-conflict.csv",
        "12/09/2026,09:30:00,-12.35,GBP,Native shop,Native shop,txn_actual,99.99",
    );
    let conflict = rt.run(&["import"]);
    failed(&conflict);
    assert!(conflict.to_string().contains("changed bank metadata"));
    assert_eq!(rt.count(), 1);
    assert_eq!(rt.sum("Assets:Personal:Bank"), -1234);
}

#[test]
fn ordinary_native_overlap_is_rejected_even_when_amount_differs() {
    let rt = Runtime::new();
    rt.derived("bank", "first.csv", &[row("pdf:one")]);
    rt.import_ok();
    rt.native(
        "native.csv",
        "12/09/2026,09:30:00,-99.99,GBP,Unknown match,Merchant,txn_new,100.00",
    );
    let result = rt.run(&["import"]);
    failed(&result);
    assert!(result.to_string().contains("overlaps derived coverage"));
    assert_eq!(rt.count(), 1);
}

#[test]
fn native_mapping_cannot_shrink_protected_derived_coverage() {
    let rt = Runtime::new();
    let mut first = row("pdf:first");
    first.insert("Date".into(), "2026-09-01".into());
    rt.derived("bank", "first.csv", &[first.clone(), row("pdf:last")]);
    rt.import_ok();
    first.insert("Native Transaction ID".into(), "txn_first".into());
    rt.derived("bank", "mapping.csv", &[first]);
    rt.native(
        "native.csv",
        "01/09/2026,09:30:00,-12.34,GBP,Shop,Shop,txn_first,100.00\n06/09/2026,09:30:00,-99.99,GBP,Unknown,Merchant,txn_unmapped,0.01",
    );
    let result = rt.run(&["import"]);
    failed(&result);
    assert!(result.to_string().contains("overlaps derived coverage"));
    assert_eq!(rt.count(), 2);
    let native_count: i64 = rt
        .db()
        .query_row(
            "SELECT COUNT(*) FROM postings WHERE provider_txn_id IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(native_count, 0);
}

#[test]
fn precision_dates_money_and_required_evidence_are_strict_and_atomic() {
    for (field, bad) in [
        ("Date Precision", ""),
        ("Date Precision", "timestamp"),
        ("Date", "2026-02-30"),
        ("Date", "12/09/2026"),
        ("Amount", "1e3"),
        ("Amount", "0.001"),
        ("Amount", "NaN"),
        ("Amount", "1,000.00"),
        ("Source SHA256", "bad"),
        ("Source Row", "0"),
        ("Currency", "USD"),
        ("Counter Account", "Expenses:Missing"),
    ] {
        let rt = Runtime::new();
        let mut invalid = row("pdf:bad");
        invalid.insert(field.into(), bad.into());
        rt.derived("bank", "bad.csv", &[row("pdf:valid"), invalid]);
        let result = rt.run(&["import"]);
        failed(&result);
        assert_eq!(rt.count(), 0, "{field} accepted: {result}");
        assert!(result.to_string().contains("row 3"), "{result}");
    }
}

#[test]
fn changing_stable_identity_metadata_or_native_balance_is_rejected() {
    for field in [
        "Amount",
        "Description",
        "Balance",
        "Source SHA256",
        "Source Page",
        "Counter Account",
    ] {
        let rt = Runtime::new();
        let original = row("pdf:one");
        rt.derived("bank", "first.csv", std::slice::from_ref(&original));
        rt.import_ok();
        let mut changed = original;
        changed.insert(
            field.into(),
            match field {
                "Amount" => "-12.35".into(),
                "Balance" => "5.00".into(),
                "Source SHA256" => "b".repeat(64),
                "Source Page" => "3".into(),
                "Counter Account" => "Equity:Transfers".into(),
                _ => "Different".into(),
            },
        );
        rt.derived("bank", "changed.csv", &[changed]);
        failed(&rt.run(&["import"]));
        assert_eq!(rt.count(), 1);
        assert_eq!(rt.sum("Assets:Personal:Bank"), -1234);
    }
    let rt = Runtime::new();
    let mut original = row("pdf:one");
    original.insert("Balance".into(), "100.00".into());
    rt.derived("bank", "first.csv", std::slice::from_ref(&original));
    rt.import_ok();
    original.insert("Native Transaction ID".into(), "txn_actual".into());
    rt.derived("bank", "mapping.csv", &[original]);
    rt.native(
        "native.csv",
        "12/09/2026,09:30:00,-12.34,GBP,Shop,Shop,txn_actual,99.99",
    );
    failed(&rt.run(&["import"]));
    assert_eq!(rt.count(), 1);
    let count: i64 = rt
        .db()
        .query_row(
            "SELECT COUNT(*) FROM postings WHERE provider_txn_id IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn mapping_rejects_ambiguous_native_ids_and_wrong_dates_without_changes() {
    for body in [
        "12/09/2026,09:30:00,-12.34,GBP,Shop,Shop,txn_actual,100.00\n12/09/2026,09:30:00,-12.34,GBP,Shop,Shop,txn_actual,100.00",
        "13/09/2026,09:30:00,-12.34,GBP,Shop,Shop,txn_actual,100.00",
    ] {
        let rt = Runtime::new();
        let mut original = row("pdf:one");
        rt.derived("bank", "first.csv", std::slice::from_ref(&original));
        rt.import_ok();
        original.insert("Native Transaction ID".into(), "txn_actual".into());
        rt.derived("bank", "mapping.csv", &[original]);
        rt.native("native.csv", body);
        failed(&rt.run(&["import"]));
        assert_eq!(rt.count(), 1);
    }
}

#[test]
fn full_export_and_sql_cascade_cannot_delete_derived_provenance() {
    let rt = Runtime::new();
    rt.derived("bank", "first.csv", &[row("pdf:one")]);
    rt.import_ok();
    rt.native(
        "native.csv",
        "13/09/2026,09:30:00,-2.00,GBP,Shop,Shop,txn_new,98.00",
    );
    failed(&rt.run(&["import", "--full-export"]));
    assert_eq!(rt.count(), 1);
    let db = rt.db();
    db.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    assert!(db.execute("DELETE FROM journal_entries", []).is_err());
    assert_eq!(rt.count(), 1);
}

#[test]
fn version_seven_migration_preserves_existing_journal_and_bank_identity() {
    let rt = Runtime::new();
    rt.native(
        "old.csv",
        "01/09/2026,09:30:00,-2.00,GBP,Shop,Shop,txn_old,98.00",
    );
    rt.import_ok();
    let before: String = rt
        .db()
        .query_row("SELECT id FROM journal_entries", [], |r| r.get(0))
        .unwrap();
    rt.db()
        .execute_batch("DROP TABLE derived_sources; PRAGMA user_version=7;")
        .unwrap();
    rt.derived("bank", "new.csv", &[row("pdf:one")]);
    rt.import_ok();
    assert_eq!(rt.count(), 2);
    let exists:bool=rt.db().query_row("SELECT EXISTS(SELECT 1 FROM postings WHERE journal_entry_id=?1 AND provider_txn_id='txn_old')",[before],|r|r.get(0)).unwrap();
    assert!(exists);
    let version: i64 = rt
        .db()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 8);
}

#[test]
fn mixed_rent_deposit_split_preserves_cash_and_reports_only_rent_as_spending() {
    let rt = Runtime::new();
    let mut split = row("pdf:rent-deposit");
    split.remove("Counter Account");
    split.insert("Amount".into(), "-3000.00".into());
    split.insert("Description".into(), "Rent and refundable deposit".into());
    split.insert("Counter Splits".into(),json!([{"account_id":"Expenses:Housing:Rent","amount_minor":120000},{"account_id":"Equity:Transfers","amount_minor":180000}]).to_string());
    rt.derived("bank", "split.csv", std::slice::from_ref(&split));
    rt.import_ok();
    assert_eq!(rt.count(), 1);
    assert_eq!(rt.sum("Assets:Personal:Bank"), -300000);
    assert_eq!(rt.sum("Expenses:Housing:Rent"), 120000);
    assert_eq!(rt.sum("Equity:Transfers"), 180000);
    let count: i64 = rt
        .db()
        .query_row("SELECT COUNT(*) FROM postings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 3);
    let cashflow = rt.run(&[
        "report",
        "cashflow",
        "--group=personal",
        "--from=2026-09-12",
        "--to=2026-09-12",
    ]);
    assert_eq!(cashflow["data"]["totals"]["expenses"], 120000, "{cashflow}");
    let reserves = rt.run(&[
        "report",
        "reserves",
        "--group=personal",
        "--reserve-mode=conservative",
        "--from=2026-09-12",
        "--to=2026-09-12",
    ]);
    assert_eq!(
        reserves["data"]["expenseReserveMonthlyBasisMinor"], 120000,
        "{reserves}"
    );
    let burn = rt.run(&[
        "report",
        "burn",
        "--include=personal",
        "--from=2026-09-12",
        "--to=2026-09-12",
    ]);
    assert_eq!(
        burn["data"]["transfersExcluded"]["total_minor"], 180000,
        "{burn}"
    );
    let total = burn["data"]["recurringBaseline"]["total_minor"]
        .as_i64()
        .unwrap()
        + burn["data"]["periodicObligations"]["total_minor"]
            .as_i64()
            .unwrap()
        + burn["data"]["nonRecurring"]["total_minor"]
            .as_i64()
            .unwrap();
    assert_eq!(total, 120000);
    rt.derived("bank", "split-repeat.csv", &[split]);
    assert_eq!(rt.import_ok()["derivedTransactionsSkipped"], 1);
    assert_eq!(rt.count(), 1);
}

#[test]
fn invalid_splits_roll_back_whole_batch() {
    for splits in [
        json!([{"account_id":"Expenses:Housing:Rent","amount_minor":100},{"account_id":"Equity:Transfers","amount_minor":200}]),
        json!([{"account_id":"Expenses:Housing:Rent","amount_minor":1200.0},{"account_id":"Equity:Transfers","amount_minor":1800}]),
        json!([{"account_id":"Assets:Personal:Pot","amount_minor":1000},{"account_id":"Equity:Transfers","amount_minor":234}]),
    ] {
        let rt = Runtime::new();
        let mut bad = row("pdf:split");
        bad.remove("Counter Account");
        bad.insert("Counter Splits".into(), splits.to_string());
        rt.derived("bank", "bad.csv", &[row("pdf:valid"), bad]);
        failed(&rt.run(&["import"]));
        assert_eq!(rt.count(), 0);
    }
}

#[test]
fn benign_same_path_native_skip_does_not_block_a_new_file() {
    let rt = Runtime::new();
    let old = "01/09/2026,09:30:00,-2.00,GBP,Shop,Shop,txn_old,98.00";
    rt.native("old.csv", old);
    rt.import_ok();
    rt.native("old.csv", old);
    rt.native(
        "new.csv",
        "02/09/2026,09:30:00,-3.00,GBP,Shop,Shop,txn_new,95.00",
    );
    let result = rt.import_ok();
    assert_eq!(result["journalEntriesCreated"], 1);
    assert_eq!(result["skippedFiles"].as_array().unwrap().len(), 1);
    assert_eq!(rt.count(), 2);
    assert_eq!(rt.sum("Assets:Personal:Bank"), -500);
}

#[test]
fn expense_refunds_reduce_cost_with_signed_ownership_rounding_but_income_does_not() {
    let rt = Runtime::new();
    let mut payment = row("pdf:payment");
    payment.insert("Amount".into(), "-100.00".into());
    let mut refund = row("pdf:refund");
    refund.insert("Amount".into(), "70.25".into());
    let mut salary = row("pdf:salary");
    salary.insert("Amount".into(), "500.00".into());
    salary.insert("Counter Account".into(), "Income:Salary".into());
    let mut transfer = row("pdf:transfer");
    transfer.insert("Amount".into(), "100.00".into());
    transfer.insert("Counter Account".into(), "Equity:Transfers".into());
    rt.derived("bank", "credits.csv", &[payment, refund, salary, transfer]);
    let mut joint_refund = row("pdf:joint-refund");
    joint_refund.insert("Amount".into(), "1.01".into());
    rt.derived("joint", "credit.csv", &[joint_refund]);
    rt.import_ok();
    for (ownership, expected) in [("gross", 2874), ("user-share", 2924)] {
        let burn = rt.run(&[
            "report",
            "burn",
            "--include=personal,joint",
            "--from=2026-09-12",
            "--to=2026-09-12",
            &format!("--ownership-mode={ownership}"),
        ]);
        assert_eq!(burn["ok"], true, "{burn}");
        assert_eq!(
            burn["data"]["nonRecurring"]["total_minor"], expected,
            "{burn}"
        );
        assert_eq!(burn["data"]["recurringBaseline"]["total_minor"], 0);
        assert_eq!(burn["data"]["transfersExcluded"]["total_minor"], 0);
    }
    let cashflow = rt.run(&[
        "report",
        "cashflow",
        "--group=personal",
        "--from=2026-09-12",
        "--to=2026-09-12",
    ]);
    assert_eq!(cashflow["data"]["totals"]["expenses"], 2975, "{cashflow}");
    assert_eq!(cashflow["data"]["totals"]["income"], 50000, "{cashflow}");
    let reserves = rt.run(&[
        "report",
        "reserves",
        "--group=personal",
        "--reserve-mode=conservative",
        "--from=2026-09-12",
        "--to=2026-09-12",
    ]);
    assert_eq!(
        reserves["data"]["expenseReserveMonthlyBasisMinor"], 2975,
        "{reserves}"
    );
}

#[test]
fn refunds_reduce_recurring_cost_without_creating_recurring_signals() {
    let rt = Runtime::new();
    let mut rows = Vec::new();
    for month in ["07", "08", "09"] {
        let mut payment = row(&format!("pdf:monthly-{month}"));
        payment.insert("Date".into(), format!("2026-{month}-12"));
        payment.insert("Amount".into(), "-100.00".into());
        payment.insert("Name".into(), "Monthly vendor".into());
        rows.push(payment);
        let mut refund_only = row(&format!("pdf:refund-only-{month}"));
        refund_only.insert("Date".into(), format!("2026-{month}-12"));
        refund_only.insert("Amount".into(), "1.00".into());
        refund_only.insert("Name".into(), "Refund without spending history".into());
        rows.push(refund_only);
        let mut one_off = row(&format!("pdf:one-off-{month}"));
        one_off.insert("Date".into(), format!("2026-{month}-12"));
        one_off.insert(
            "Amount".into(),
            match month {
                "07" => "-10.00",
                "08" => "2.00",
                _ => "3.00",
            }
            .into(),
        );
        one_off.insert("Name".into(), "One purchase then refunds".into());
        rows.push(one_off);
    }
    let mut refund = row("pdf:monthly-refund");
    refund.insert("Date".into(), "2026-08-20".into());
    refund.insert("Amount".into(), "25.00".into());
    refund.insert("Name".into(), "Monthly vendor".into());
    rows.push(refund);
    rt.derived("bank", "recurrence.csv", &rows);
    rt.import_ok();
    let burn = rt.run(&[
        "report",
        "burn",
        "--include=personal",
        "--from=2026-07-01",
        "--to=2026-09-30",
    ]);
    assert_eq!(burn["ok"], true, "{burn}");
    assert_eq!(
        burn["data"]["recurringBaseline"]["total_minor"], 27500,
        "{burn}"
    );
    assert_eq!(burn["data"]["nonRecurring"]["total_minor"], 200, "{burn}");
    let runway = rt.run(&[
        "report",
        "runway",
        "--mode=two-pool",
        "--months=3",
        "--to=2026-09-30",
        "--scenario=custom",
        "--salary-monthly-minor=0",
        "--dividends-monthly-minor=0",
        "--include-joint-expenses=false",
    ]);
    assert_eq!(runway["ok"], true, "{runway}");
    assert_eq!(
        runway["data"]["twoPool"]["personal_pool"]["recurring_burn_minor"], 9166,
        "{runway}"
    );
}
