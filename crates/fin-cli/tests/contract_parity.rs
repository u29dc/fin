use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fin_sdk::ToolMeta;
use fin_sdk::testing::fixture::{FixtureBuildOptions, materialize_fixture_home};
use serde_json::Value;
use tempfile::{TempDir, tempdir};

struct FixtureRuntime {
    _temp: TempDir,
    home: PathBuf,
}

fn fixture_home() -> FixtureRuntime {
    let temp = tempdir().expect("tempdir");
    let fixture = materialize_fixture_home(temp.path(), &FixtureBuildOptions::default())
        .expect("materialize fixture");
    FixtureRuntime {
        _temp: temp,
        home: fixture.paths.home_dir,
    }
}

fn run_command(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fin"))
        .env("FIN_HOME", home)
        .args(args)
        .output()
        .expect("run fin")
}

fn run_json(home: &Path, args: &[&str]) -> Value {
    let output = run_command(home, args);

    assert!(
        output.status.success(),
        "command failed: fin {}\nstdout:\n{}\nstderr:\n{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    serde_json::from_slice(&output.stdout).expect("parse json envelope")
}

fn data_keys(document: &Value) -> BTreeSet<String> {
    document["data"]
        .as_object()
        .expect("data object")
        .keys()
        .cloned()
        .collect()
}

fn tools_registry(home: &Path) -> BTreeMap<String, ToolMeta> {
    let tools = run_json(home, &["tools"]);
    let entries: Vec<ToolMeta> =
        serde_json::from_value(tools["data"]["tools"].clone()).expect("tool registry");
    entries
        .into_iter()
        .map(|tool| (tool.name.clone(), tool))
        .collect()
}

#[test]
fn help_surface_exposes_text_not_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_fin"))
        .arg("--help")
        .output()
        .expect("run fin --help");

    assert!(output.status.success(), "help command should succeed");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--text"));
    assert!(!stdout.contains("--json"));
}

#[test]
fn bare_invocation_prints_help_instead_of_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_fin"))
        .output()
        .expect("run fin");

    assert!(output.status.success(), "bare fin should succeed");
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr for bare invocation"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("Commands:"));
    assert!(!stdout.trim_start().starts_with('{'));
}

#[test]
fn default_json_success_writes_envelope_to_stdout() {
    let fixture = fixture_home();
    let output = run_command(&fixture.home, &["version"]);

    assert!(
        output.status.success(),
        "version failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr for default JSON output"
    );

    let document: Value = serde_json::from_slice(&output.stdout).expect("parse version json");
    assert_eq!(document["ok"], Value::Bool(true));
    assert_eq!(
        document["meta"]["tool"],
        Value::String("version".to_owned())
    );
}

#[test]
fn default_json_parse_error_writes_envelope_to_stdout() {
    let fixture = fixture_home();
    let output = run_command(&fixture.home, &["report", "cashflow"]);

    assert!(
        !output.status.success(),
        "parse failure should exit nonzero"
    );
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr for default JSON parse error"
    );

    let document: Value = serde_json::from_slice(&output.stdout).expect("parse error json");
    assert_eq!(document["ok"], Value::Bool(false));
    assert_eq!(
        document["meta"]["tool"],
        Value::String("cli.parse".to_owned())
    );
    assert_eq!(
        document["error"]["code"],
        Value::String("RUNTIME_ERROR".to_owned())
    );
    assert!(
        document["error"]["message"]
            .as_str()
            .expect("error message")
            .contains("required arguments")
    );
}

#[test]
fn text_success_writes_human_output_to_stdout() {
    let fixture = fixture_home();
    let output = run_command(&fixture.home, &["--text", "version"]);

    assert!(
        output.status.success(),
        "version --text failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr for text output"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("fin-sdk v"));
}

#[test]
fn text_format_tsv_applies_to_transactions() {
    let fixture = fixture_home();
    let output = run_command(
        &fixture.home,
        &[
            "--text",
            "--format",
            "tsv",
            "view",
            "transactions",
            "--group",
            "personal",
            "--limit",
            "5",
        ],
    );

    assert!(
        output.status.success(),
        "transactions TSV failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr for transactions TSV output"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines = stdout.trim_end().lines().collect::<Vec<_>>();
    assert_eq!(
        lines.first(),
        Some(&"date\tdomain\taccount\tamount\tdescription\tid")
    );
    assert_eq!(lines.len(), 6);
    assert_eq!(lines[1].split('\t').count(), 6);
    assert!(
        !stdout.trim_start().starts_with('{'),
        "TSV output should not be a JSON envelope"
    );
}

#[test]
fn invalid_text_format_fails_during_parse() {
    let fixture = fixture_home();
    let output = run_command(
        &fixture.home,
        &[
            "--text",
            "--format",
            "nope",
            "view",
            "transactions",
            "--group",
            "personal",
            "--limit",
            "5",
        ],
    );

    assert!(
        !output.status.success(),
        "invalid format should exit nonzero"
    );
    assert!(
        output.stdout.is_empty(),
        "parse error should not write text-mode stdout"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid value"));
    assert!(stderr.contains("nope"));
    assert!(stderr.contains("tsv"));
}

#[test]
fn text_format_is_rejected_for_unsupported_commands() {
    let fixture = fixture_home();
    let output = run_command(&fixture.home, &["--text", "--format", "tsv", "version"]);

    assert!(
        !output.status.success(),
        "unsupported format target should exit nonzero"
    );
    assert!(
        output.stdout.is_empty(),
        "unsupported format target should not write stdout"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--format"));
    assert!(stderr.contains("view transactions"));
}

#[test]
fn tools_snapshot_matches_golden_file() {
    let fixture = fixture_home();
    let mut tools = run_json(&fixture.home, &["tools"]);
    tools["meta"]["elapsed"] = Value::from(0);

    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/tools.json");
    if std::env::var("UPDATE_GOLDEN").as_deref() == Ok("1") {
        fs::create_dir_all(golden_path.parent().expect("golden parent")).expect("golden dir");
        fs::write(
            &golden_path,
            serde_json::to_string_pretty(&tools).expect("serialize tools snapshot"),
        )
        .expect("write golden snapshot");
    }

    let expected = fs::read_to_string(&golden_path).expect("read golden snapshot");
    let expected: Value = serde_json::from_str(&expected).expect("parse golden snapshot");

    assert_eq!(tools, expected);
}

#[test]
fn registry_metadata_matches_real_command_payloads() {
    let fixture = fixture_home();
    let registry = tools_registry(&fixture.home);

    let orientation = ["version", "tools", "health"];
    for name in orientation {
        assert!(
            registry.contains_key(name),
            "missing orientation tool: {name}"
        );
    }

    let tools_entry = registry.get("tools").expect("tools entry");
    assert!(tools_entry.read_only);
    assert!(tools_entry.supports_json);
    assert!(!tools_entry.interactive_only);

    let tui_entry = registry.get("tui.start").expect("tui.start entry");
    assert!(!tui_entry.supports_json);
    assert!(tui_entry.interactive_only);

    let tx_list = run_json(
        &fixture.home,
        &[
            "view",
            "transactions",
            "--group",
            "personal",
            "--limit",
            "5",
        ],
    );
    let entry_id = tx_list["data"]["transactions"][0]["id"]
        .as_str()
        .expect("transaction id")
        .to_owned();

    let category_list = run_json(
        &fixture.home,
        &[
            "report",
            "categories",
            "--group",
            "personal",
            "--mode",
            "breakdown",
            "--months",
            "6",
            "--limit",
            "5",
        ],
    );
    let audit_account = category_list["data"]["categories"][0]["category"]
        .as_str()
        .expect("audit account")
        .to_owned();

    let samples: Vec<(&str, Vec<Vec<String>>)> = vec![
        ("version", vec![vec!["version".into()]]),
        (
            "tools",
            vec![vec!["tools".into()], vec!["tools".into(), "version".into()]],
        ),
        ("health", vec![vec!["health".into()]]),
        ("config.show", vec![vec!["config".into(), "show".into()]]),
        (
            "config.validate",
            vec![vec!["config".into(), "validate".into()]],
        ),
        ("rules.show", vec![vec!["rules".into(), "show".into()]]),
        (
            "rules.validate",
            vec![vec!["rules".into(), "validate".into()]],
        ),
        ("import", vec![vec!["import".into()]]),
        (
            "sanitize.discover",
            vec![vec![
                "sanitize".into(),
                "discover".into(),
                "--min".into(),
                "2".into(),
            ]],
        ),
        (
            "sanitize.migrate",
            vec![vec![
                "sanitize".into(),
                "migrate".into(),
                "--dry-run".into(),
            ]],
        ),
        (
            "sanitize.recategorize",
            vec![vec![
                "sanitize".into(),
                "recategorize".into(),
                "--dry-run".into(),
            ]],
        ),
        (
            "view.accounts",
            vec![vec![
                "view".into(),
                "accounts".into(),
                "--group".into(),
                "personal".into(),
            ]],
        ),
        (
            "view.transactions",
            vec![
                vec![
                    "view".into(),
                    "transactions".into(),
                    "--group".into(),
                    "personal".into(),
                    "--limit".into(),
                    "5".into(),
                ],
                vec![
                    "view".into(),
                    "transactions".into(),
                    "--domain".into(),
                    "UNKNOWN".into(),
                    "--limit".into(),
                    "5".into(),
                ],
            ],
        ),
        (
            "view.ledger",
            vec![vec![
                "view".into(),
                "ledger".into(),
                "--limit".into(),
                "5".into(),
            ]],
        ),
        ("view.balance", vec![vec!["view".into(), "balance".into()]]),
        (
            "view.void",
            vec![vec![
                "view".into(),
                "void".into(),
                entry_id.clone(),
                "--dry-run".into(),
            ]],
        ),
        (
            "edit.transaction",
            vec![vec![
                "edit".into(),
                "transaction".into(),
                entry_id.clone(),
                "--description".into(),
                "contract parity test".into(),
                "--dry-run".into(),
            ]],
        ),
        (
            "domains.audit",
            vec![vec![
                "domains".into(),
                "audit".into(),
                "--limit".into(),
                "5".into(),
            ]],
        ),
        (
            "domains.set",
            vec![vec![
                "domains".into(),
                "set".into(),
                entry_id,
                "--domain".into(),
                "UNKNOWN".into(),
                "--dry-run".into(),
            ]],
        ),
        (
            "report.burn",
            vec![vec![
                "report".into(),
                "burn".into(),
                "--include".into(),
                "business,personal,joint".into(),
                "--months".into(),
                "6".into(),
                "--ownership-mode".into(),
                "user-share".into(),
            ]],
        ),
        (
            "report.cashflow",
            vec![vec![
                "report".into(),
                "cashflow".into(),
                "--group".into(),
                "personal".into(),
                "--months".into(),
                "6".into(),
            ]],
        ),
        (
            "report.domains",
            vec![vec![
                "report".into(),
                "domains".into(),
                "--include".into(),
                "business,personal,joint".into(),
                "--months".into(),
                "12".into(),
                "--ownership-mode".into(),
                "gross".into(),
            ]],
        ),
        (
            "report.health",
            vec![vec![
                "report".into(),
                "health".into(),
                "--group".into(),
                "personal".into(),
            ]],
        ),
        (
            "report.runway",
            vec![
                vec![
                    "report".into(),
                    "runway".into(),
                    "--group".into(),
                    "personal".into(),
                ],
                vec![
                    "report".into(),
                    "runway".into(),
                    "--consolidated".into(),
                    "--include".into(),
                    "business,personal".into(),
                ],
                vec![
                    "report".into(),
                    "runway".into(),
                    "--mode".into(),
                    "two-pool".into(),
                    "--months".into(),
                    "12".into(),
                    "--ownership-mode".into(),
                    "user-share".into(),
                ],
            ],
        ),
        (
            "report.reserves",
            vec![vec![
                "report".into(),
                "reserves".into(),
                "--group".into(),
                "business".into(),
            ]],
        ),
        (
            "report.categories",
            vec![
                vec![
                    "report".into(),
                    "categories".into(),
                    "--group".into(),
                    "personal".into(),
                    "--mode".into(),
                    "breakdown".into(),
                    "--months".into(),
                    "6".into(),
                    "--limit".into(),
                    "5".into(),
                ],
                vec![
                    "report".into(),
                    "categories".into(),
                    "--group".into(),
                    "personal".into(),
                    "--mode".into(),
                    "median".into(),
                    "--months".into(),
                    "6".into(),
                    "--limit".into(),
                    "5".into(),
                ],
            ],
        ),
        (
            "report.audit",
            vec![vec![
                "report".into(),
                "audit".into(),
                "--account".into(),
                audit_account,
                "--months".into(),
                "6".into(),
                "--limit".into(),
                "5".into(),
            ]],
        ),
        (
            "report.summary",
            vec![vec![
                "report".into(),
                "summary".into(),
                "--months".into(),
                "12".into(),
            ]],
        ),
    ];

    for (tool_name, invocations) in samples {
        let tool = registry
            .get(tool_name)
            .unwrap_or_else(|| panic!("missing {tool_name}"));
        assert!(
            tool.supports_json,
            "contract test only covers JSON-capable tools: {tool_name}"
        );

        let mut observed = BTreeSet::new();
        for invocation in invocations {
            let refs = invocation.iter().map(String::as_str).collect::<Vec<_>>();
            let output = run_json(&fixture.home, &refs);
            observed.extend(data_keys(&output));
        }

        let expected = tool.output_fields.iter().cloned().collect::<BTreeSet<_>>();
        assert_eq!(observed, expected, "output field drift for {tool_name}");
    }
}
