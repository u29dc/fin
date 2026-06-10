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

fn run_toon(home: &Path, args: &[&str]) -> Value {
    let output = run_command(home, args);

    assert!(
        output.status.success(),
        "command failed: fin {}\nstdout:\n{}\nstderr:\n{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let stdout = String::from_utf8(output.stdout).expect("toon stdout utf-8");
    toon_format::decode_default(stdout.trim_end()).expect("decode toon envelope")
}

fn data_keys(document: &Value) -> BTreeSet<String> {
    document["data"]
        .as_object()
        .expect("data object")
        .keys()
        .cloned()
        .collect()
}

fn without_elapsed(mut document: Value) -> Value {
    if let Some(meta) = document["meta"].as_object_mut() {
        meta.remove("elapsed");
    }
    document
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
fn help_surface_exposes_toon_not_text_or_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_fin"))
        .arg("--help")
        .output()
        .expect("run fin --help");

    assert!(output.status.success(), "help command should succeed");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--toon"));
    assert!(!stdout.contains("--text"));
    assert!(!stdout.contains("--format"));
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
fn group_invocation_prints_group_help_instead_of_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_fin"))
        .arg("view")
        .output()
        .expect("run fin view");

    assert!(output.status.success(), "group help should succeed");
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr for group invocation"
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
fn parse_error_uses_native_clap_stderr() {
    let fixture = fixture_home();
    let output = run_command(&fixture.home, &["report", "cashflow"]);

    assert!(
        !output.status.success(),
        "parse failure should exit nonzero"
    );
    assert!(
        output.stdout.is_empty(),
        "parse error should not write stdout"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("required arguments"));
    assert!(stderr.contains("Usage:"));
}

#[test]
fn toon_success_decodes_to_envelope() {
    let fixture = fixture_home();
    let document = run_toon(&fixture.home, &["--toon", "version"]);

    assert_eq!(document["ok"], Value::Bool(true));
    assert_eq!(
        document["meta"]["tool"],
        Value::String("version".to_owned())
    );
    assert!(
        document["data"]["sdk"]
            .as_str()
            .is_some_and(|value| value.contains("fin-sdk v"))
    );
}

#[test]
fn toon_orientation_commands_match_default_json_shape() {
    let fixture = fixture_home();

    for args in [vec!["tools"], vec!["health"]] {
        let json = without_elapsed(run_json(&fixture.home, &args));
        let mut toon_args = args.to_vec();
        toon_args.push("--toon");
        let toon = without_elapsed(run_toon(&fixture.home, &toon_args));

        assert_eq!(toon, json, "toon parity drift for fin {}", args.join(" "));
    }
}

#[test]
fn removed_text_flag_is_rejected() {
    let fixture = fixture_home();
    let output = run_command(&fixture.home, &["--text", "version"]);

    assert!(
        !output.status.success(),
        "removed --text flag should exit nonzero"
    );
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--text"));
}

#[test]
fn removed_format_flag_is_rejected() {
    let fixture = fixture_home();
    let output = run_command(
        &fixture.home,
        &[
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
        !output.status.success(),
        "removed --format flag should exit nonzero"
    );
    assert!(output.stdout.is_empty());

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--format"));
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
