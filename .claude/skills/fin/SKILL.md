---
name: fin
description: >-
    Autonomous personal finance analysis powered by the `fin` CLI toolbelt.
    Use this skill to query financial data, analyze spending patterns, check
    runway and reserves, investigate transactions, and produce comprehensive
    financial reports across personal, business, and joint accounts.
compatibility: >-
    Designed for Claude Code with Bash access. Requires the installed CLI at
    $HOME/.tools/fin/fin and runtime files at
    $HOME/.tools/fin/data/fin.config.toml,
    $HOME/.tools/fin/data/fin.rules.json, and
    $HOME/.tools/fin/data/fin.db.
allowed-tools: Bash Read Write WebSearch
---

## Invocation

Use the installed binary directly:

    "$HOME/.tools/fin/fin" <command>

If `"$HOME/.tools/fin/fin"` is missing or not executable, return a blocked
prerequisite and stop.

Launch terminal UI when interactive exploration is useful:

    "$HOME/.tools/fin/fin" start

Non-interactive commands emit one JSON envelope to stdout by default.
Use `--toon` only when the same structured envelope is useful in Toon form.
Treat stderr as logs/errors only.
Bare `"$HOME/.tools/fin/fin"` prints clap help; it does not emit JSON.
`"$HOME/.tools/fin/fin" start` is interactive-only.

## Orientation

1. Run base checks:

- `"$HOME/.tools/fin/fin" tools`
- `"$HOME/.tools/fin/fin" health`
- `"$HOME/.tools/fin/fin" config show`

2. If health is blocked, follow each check's `fix` guidance.

## Self-Describing CLI

Run `"$HOME/.tools/fin/fin" tools` when uncertain about command signatures or
parameters.
Treat this as the runtime source of truth.

## Common Workflows

### Quick financial snapshot

1. `"$HOME/.tools/fin/fin" report summary`
2. `"$HOME/.tools/fin/fin" report runway --group=personal`
3. `"$HOME/.tools/fin/fin" report cashflow --group=personal --months=6`

### Investigate spending

1. `"$HOME/.tools/fin/fin" report categories --group=personal --mode=median`
2. `"$HOME/.tools/fin/fin" report audit --account=<category-account-id>`
3. `"$HOME/.tools/fin/fin" view transactions --group=personal --from=<YYYY-MM-DD>`

### Check financial health

1. `"$HOME/.tools/fin/fin" report runway --group=personal`
2. `"$HOME/.tools/fin/fin" report reserves --group=business`
3. `"$HOME/.tools/fin/fin" report health --group=personal`

### Explore in TUI

1. `"$HOME/.tools/fin/fin" start`
2. Use `left`/`right` to change routes
3. Use `tab`/`shift+tab` to switch navigation vs main focus
4. Use `cmd+p` or `ctrl+p` to open command palette
5. On Transactions, use `cmd+f` or `ctrl+f` to filter rows
6. Use `r` to refresh and `q` to quit

### Import new data

Use this full workflow when the user asks to import fresh exports, check
Downloads, or says a short command like "check and import stuff from Downloads".
Do the discovery, matching, renaming, inbox staging, import, sanitization checks,
and verification without requiring the user to restate the account structure.

1. Orient and capture the live account map:

- `"$HOME/.tools/fin/fin" tools`
- `"$HOME/.tools/fin/fin" health`
- `"$HOME/.tools/fin/fin" config show`
- `"$HOME/.tools/fin/fin" view accounts`

2. Inspect fresh source files:

- Look in `$HOME/Downloads` for recent `.csv`, `.pdf`, and `.Pdf` exports.
- Prefer file modification time, provider headers, CSV columns, and PDF titles
  over filenames. Export filenames may be generic or misleading.
- Use `pdf-oxide` or `pdftotext` to inspect statements. Extract only the facts
  needed to classify the account and verify balances.
- Do not persist or report private identifiers from source documents, such as
  account numbers, addresses, client names, IBANs, or statement references.

3. Match exports to configured accounts:

- Use `config show` as the source of truth for account ids, providers, groups,
  and inbox folders.
- Monzo CSV exports often need matching against Monzo statement PDFs. Use the
  PDF title, such as personal, business, joint, or savings/pots context, plus
  date range and balances to classify each CSV.
- Wise CSV exports can be matched from the `TransferWise ID` CSV header and the
  matching Wise statement PDF title/provider context.
- Vanguard may provide PDFs instead of structured CSVs. Treat the valuation PDF
  as the current investment account balance source. Treat the transaction
  listing PDF as the source for investment cash movements.

4. Stage files under the import inbox using account-specific folders:

- `business-monzo/business-monzo.csv`
- `business-wise/business-wise.csv`
- `personal-monzo/personal-monzo.csv`
- `personal-savings/personal-savings.csv`
- `joint-monzo/joint-monzo.csv`
- `personal-investments/<date>-vanguard-portfolio-valuation.pdf`
- `personal-investments/<date>-vanguard-transactions.csv`

Move or copy only files needed by the importer into
`$HOME/.tools/fin/imports/inbox/<folder>/`. Source statement PDFs used only for
matching can remain in Downloads. Vanguard valuation PDFs belong in the inbox
because the importer uses them for investment balances.

5. Generate Vanguard CSVs when needed:

- Convert the Vanguard transaction listing PDF into a CSV with this header:
  `Trade Date,Transaction Description,Net Amount`
- Include external investment cash movements only: deposits, regular deposits,
  withdrawals, direct credits, and funds transferred between Vanguard wrappers
  when they are needed to preserve cash movement parity.
- Exclude security buys, security sells, account fees, and cash interest unless
  the importer explicitly supports those as first-class rows.
- Preserve signs exactly: inflows positive, outflows negative.
- Validate the generated CSV against the PDF with a row count, date range, and
  newest rows before import.

6. Back up and import:

- Create a timestamped DB backup under `$HOME/.tools/fin/data/backups/` before
  mutating imports.
- Use `"$HOME/.tools/fin/fin" import --full-export` when importing complete
  account exports or when replacing previously imported source paths.
- Use `"$HOME/.tools/fin/fin" import` only for incremental inbox drops.
- Treat skipped files, entry errors, or partial full-export transfer errors as
  blockers. Do not continue to sanitization until the import is clean.

7. Check sanitization and ask before adding rules:

- `"$HOME/.tools/fin/fin" sanitize discover --unmapped`
- If unmapped descriptions exist, stop before changing rules. Report a compact
  confirmation list with raw description, affected account/group, count, latest
  date, total, and recommended clean name/category.
- Only update `$HOME/.tools/fin/data/fin.rules.json` after user confirmation.
  Never commit personal rule sets to the public repository.
- If there are no unmapped descriptions, run:
  `"$HOME/.tools/fin/fin" sanitize migrate --dry-run`
  `"$HOME/.tools/fin/fin" sanitize recategorize --dry-run`
- Apply `sanitize migrate` or `sanitize recategorize` only when the dry-run plan
  is understood and safe. Report when there is nothing to apply.

8. Verify live data:

- `"$HOME/.tools/fin/fin" health`
- `"$HOME/.tools/fin/fin" view accounts`
- `"$HOME/.tools/fin/fin" report summary`
- Compare live account balances and updated dates against source statements or
  latest CSV rows. For Vanguard, confirm the live investment balance matches the
  valuation PDF.
- Confirm the inbox is empty except ignored local metadata and list archived
  import files.
- Report files processed, import counts, skipped/error counts, sanitization
  status, final balances, backup path, and any residual uncertainty.

## Rules and Privacy

- Primary rules file: `$HOME/.tools/fin/data/fin.rules.json`.
- Legacy migration source: `$HOME/.tools/fin/data/fin.rules.ts`.
- Keep personal rule sets in home-folder runtime only.
- Repository should contain only sanitized examples (for example `fin.rules.example.json`).

## Expected Output

When returning financial analysis, include:

- Key metrics (runway, net worth, monthly burn, savings rate)
- Trends (month-over-month and period comparisons)
- Actionable insights (anomalies, concentration, reserve gaps)
- Explicit scope (group, accounts, date range, command outputs used)
