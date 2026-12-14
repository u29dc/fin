# FIN release comparison · 14 December 2026

The previous installed release and the updated release ran against the same synthetic database. The fixture generator used a transaction scale of 20 and produced 56,125 journal entries and 112,250 postings. Each pair alternated invocation order. One initial pair was discarded. Timings are median milliseconds from process launch through JSON capture, including startup. Machine load and caching affect these figures.

| Command | Runs per release | Previous | Updated | Speedup |
| --- | ---: | ---: | ---: | ---: |
| `view transactions --limit 50` | 9 | 43.69 | 5.71 | 7.65× |
| `view transactions --group personal --limit 50` | 13 | 20.08 | 5.85 | 3.44× |
| `view transactions --group personal --limit 1000` | 13 | 33.31 | 12.25 | 2.72× |
| `report summary` | 5 | 519.37 | 360.44 | 1.44× |
| `report cashflow --group business --months 24` | 5 | 139.73 | 88.49 | 1.58× |

Each pair's initial data payloads matched after excluding the generation timestamp. These comparisons include dependency changes. They measure the CLI only.

## Checks

- `bun run util:check` passed with an isolated FIN home, 187 Rust tests, 25 Bun tests and both contract snapshots unchanged.
- Regression tests cover opening balances in dormant accounts, overlapping parent and child selections, reversed scope expansion for missing groups and the count remaining after pagination.
- The production Bun build returned HTTP 200 for the dashboard, transactions, overview and API status against a synthetic local Unix socket. The existing large client chunk warning remains.
- `cargo audit` and `bun audit` reported no advisories on the final locks. The production web server uses Bun 1.4 or newer and defaults to loopback.

Run `bun run util:bench:baseline <fixture-directory> <output-directory>` for the separate small debug workload. Explicit temporary paths keep the previous benchmark evidence intact.
