# Statement importer validation, 12 September 2026

The complete, unchanged `bun run util:check` gate passed at 19:32:16 UTC with Bun 1.4.2 and Cargo 1.96.0, after the expense-refund correction. This includes formatting, strict Clippy checks, workspace compilation, 185 Rust tests, 25 Bun tests, web type checks, and the web and Rust release builds. No Rust tests were ignored. CLI and API contract checks ran without golden-update mode. Source hashes were unchanged during the gate. The dependency updates in `Cargo.lock`, `bun.lock`, and `package.json` were preserved.

The web production build retains its existing notice about a minified chunk exceeding 500 kB. The warning threshold and bundling configuration were not changed. Build installation was directed to an isolated temporary `FIN_HOME`.

## CLI and SDK baseline

`bun run util:bench:baseline` completed successfully at 19:32:57 UTC. The existing script materialized the synthetic `qa-001-benchmark-fixture` dataset: 48 months, eight asset accounts, 3,229 journal entries, 6,458 postings, and 240 transfer entries. No personal runtime or statement data was used.

The script uses debug CLI and SDK example binaries. Warm measurements include process startup, use three warmups followed by ten measured runs, and discard command output. They are not HTTP handler, daemon, or browser latency measurements.

| Operation | Warm mean | Standard deviation | Warm range |
| --- | ---: | ---: | ---: |
| Personal transactions, limit 1,000 | 26.24 ms | 0.42 ms | 25.45–26.70 ms |
| Business cashflow, 24 months | 21.92 ms | 0.34 ms | 21.22–22.59 ms |
| Summary report | 69.34 ms | 1.12 ms | 68.11–71.03 ms |
| SDK summary dashboard | 164.66 ms | 7.36 ms | 157.83–184.19 ms |

The script also records one initial invocation per operation in files named `*-cold.txt`; it does not reset operating-system caches. These single samples should not be treated as controlled cold-cache measurements. No earlier generated baseline was present in this checkout, so this run does not establish a performance improvement or regression.

Evidence:

- [Fixture materialization and counts](generated/fixture-materialization.json)
- [Warm measurements and individual runs](generated/warm.json)
- [Initial personal transaction invocation](generated/transactions-personal-cold.txt)
- [Initial business cashflow invocation](generated/cashflow-business-cold.txt)
- [Initial summary report invocation](generated/summary-report-cold.txt)
- [Initial SDK summary dashboard invocation](generated/summary-dashboard-cold.txt)

The standard synthetic fixture has two-posting journals. Correctness for split counterpostings, expense refunds, date-only records, retained provenance, native identity reconciliation, and rejected conflicting imports is covered by the importer and SDK regression tests in the full gate; this benchmark does not measure a separate split-heavy workload.
