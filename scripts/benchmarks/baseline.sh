#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
FIXTURE_HOME="${1:-$ROOT/target/bench-fixtures/benchmark-runtime}"
OUT_DIR="${2:-$ROOT/docs/benchmarks/generated}"
CLI_BIN="$ROOT/target/debug/fin"
SDK_EXAMPLE_BIN="$ROOT/target/debug/examples/read_fixture"

mkdir -p "$OUT_DIR"

# Publish paths relative to the synthetic fixture, even when it lives under a private home.
cargo run -q -p fin-sdk --example build_fixture -- "$FIXTURE_HOME" | bun -e '
  import { relative } from "node:path";
  const report = await Bun.stdin.json();
  const root = report.paths.home_dir;
  for (const [key, value] of Object.entries(report.paths)) {
    const path = relative(root, value);
    if (path === ".." || path.startsWith("../")) throw new Error("Path outside fixture");
    report.paths[key] = path || ".";
  }
  console.log(JSON.stringify(report, null, 2));
' > "$OUT_DIR/fixture-materialization.json"
cargo build -q -p fin-cli --bin fin
cargo build -q -p fin-sdk --example read_fixture

unset DB_PATH FIN_CONFIG_PATH FIN_RULES_PATH
export FIN_HOME="$FIXTURE_HOME"

run_cold() {
  local name="$1"
  shift
  local output="$OUT_DIR/$name-cold.txt"
  /usr/bin/time -lp "$@" > /dev/null 2> "$output"
}

run_cold "transactions-personal" "$CLI_BIN" view transactions --group personal --limit 1000
run_cold "cashflow-business" "$CLI_BIN" report cashflow --group business --months 24
run_cold "summary-report" "$CLI_BIN" report summary
run_cold "summary-dashboard" "$SDK_EXAMPLE_BIN" summary-dashboard "$FIXTURE_HOME"

hyperfine \
  --shell=none \
  --warmup 3 \
  --runs 10 \
  --export-json "$OUT_DIR/warm.json" \
  --command-name transactions-personal "\"$CLI_BIN\" view transactions --group personal --limit 1000" \
  --command-name cashflow-business "\"$CLI_BIN\" report cashflow --group business --months 24" \
  --command-name summary-report "\"$CLI_BIN\" report summary" \
  --command-name summary-dashboard "\"$SDK_EXAMPLE_BIN\" summary-dashboard \"$FIXTURE_HOME\""
