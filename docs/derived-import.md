# Derived statement imports

`fin import` accepts a clearly labelled reconstruction CSV alongside native exports. Put it in the configured account's `inbox_folder`; account identity comes from configuration, not its filename. A `Derived ID` header selects the derived parser regardless of the account's native provider.

These rows retain date-only precision, separate reconstruction identities and PDF evidence. They are not native bank exports. The importer never pairs them by amount. Use a database snapshot and an isolated `FIN_HOME` for preview; there is no import dry-run flag. Stage copies because successfully processed files move into the FIN archive.

## CSV schema

Use UTF-8, standard comma-separated CSV with quoted fields as needed. Header order is free. Required columns must be present and nonempty on every row. Unknown/duplicate headers and invalid rows fail the batch with file and CSV-row context. Blank lines are ignored by the CSV reader. Ledger changes in a mixed native/derived batch are atomic; schema initialization/migration may occur before parsing.

| Column | Required | Meaning |
| --- | --- | --- |
| `Derived ID` | Yes | Stable, namespaced ID such as `pdf:statement-2026:page-2:row-3`. ASCII letters/digits and `-_:./`, containing a colon; maximum 256 characters. Scoped to the configured account, independent of CSV filename. |
| `Date` | Yes | Valid Gregorian `YYYY-MM-DD`, year 0001–9999. |
| `Date Precision` | Yes | Literal `day`. FIN stores `posted_at` as exactly the date, without inventing midnight. |
| `Amount` | Yes | Signed decimal amount in major currency units. One or two fraction digits optional; no grouping, exponent or floating-point special syntax. Exact integer minor-unit parsing. |
| `Currency` | Yes | Three uppercase letters, matching the existing account and counter-accounts' currency. Amounts use two-decimal minor units. |
| `Description` | Yes | Original extracted transaction description; retained independently of normalized display text. |
| `Source File` | Yes | Original PDF/source reference, which may be a vault-relative path. |
| `Source SHA256` | Yes | 64 lowercase hexadecimal characters identifying the source. The importer validates the hash syntax; the extraction workflow verifies source content against it. |
| `Source Page` | Yes | Positive one-based source page number. |
| `Source Row` | Yes | Positive one-based transaction row number on the source page, as documented by the extraction workflow. |
| `Name` | No | Known counterparty. Leave empty if unknown. |
| `Balance` | No | Known running bank balance, using the same exact decimal grammar as Amount. |
| `Counter Account` | No | Existing active non-asset chart account, such as `Expenses:Food:Groceries`, `Income:Interest` or `Equity:Transfers`. No new asset or counter-account is created by the row. |
| `Category` | No | FIN rule-category vocabulary, not a claim about an unavailable bank-native category. Prefer an explicit Counter Account when classification is already reviewed. |
| `Domain` | No | Existing FIN semantic domain, such as `HOUSEHOLD` or `SAVING`. |
| `Clean Description` | No | Separately reviewed display name. The raw description remains unchanged. |
| `Native Transaction ID` | No | An explicit verified mapping to exactly one native CSV row in the same import batch; see reconciliation below. Leave empty for initial PDF recovery. |
| `Counter Splits` | No | JSON array of `{ "account_id": "...", "amount_minor": 123 }`. Only outgoing payments split among existing expense accounts and internal-transfer equity accounts are supported. Entries must have distinct accounts and positive integer amounts summing exactly to the negative source amount. At least two entries; incompatible with Counter Account or Category. |

When Counter Account, Category, Domain or Clean Description are absent, existing rules/structural defaults apply. Unavailable bank IDs and timestamps must not be invented. A defaulted FIN category is not native bank metadata. The original submitted row is retained unchanged as evidence even when later explicit journal edits refine its classification.

## Internal transfers and mixed payments

Use `Counter Account=Equity:Transfers` for a verified single-side movement to another owned account or an unrepresented pot. This records the real bank movement without inventing a second bank balance and excludes it from spending. Supply both account sides independently when both are evidenced; opposing equity counter-postings cancel without automatic amount matching. They remain separate journals with their actual source dates.

A payment containing rent and a refundable deposit can retain one source identity, one bank posting and two counter-postings:

```json
[
  { "account_id": "Expenses:Housing:Rent", "amount_minor": 120000 },
  { "account_id": "Equity:Transfers", "amount_minor": 180000 }
]
```

For an Amount of `-3000.00`, cash falls by 300000 minor units, spending is 120000 and the transfer exclusion is 180000. This classifies the deposit as non-spending; it does not create a separate recoverable-deposit asset. Burn splits this derived journal only in its reporting view. Shared cashflow/category calculations include the expense portion, so reserves and runway inherit the same expense basis. Ordinary legacy/native transfer exclusions retain their existing behavior.

Expense refunds use a positive bank amount and the original expense counter-account. Burn recognizes balanced journals containing only positive asset postings and negative expense postings as signed cost reversals, for both native and derived history. Income and internal transfers never reduce burn. Credits use the same ownership-share rounding as costs and reduce the existing merchant's bucket, but never create recurrence observations; a refund without a recurring spending history remains a non-recurring credit. The `gross` ownership mode counts full joint amounts; it still nets expense refunds. Cashflow and reserves already net expense credits. A reporting window can show negative cost when it contains refunds for spending outside that window; no amount or date pairing is inferred and no ledger postings are changed.

## Repeat imports and later native reconciliation

The schema stores `(account_id, derived_id)` in `derived_sources`, separately from `postings.provider_txn_id`. Repeating identical evidence under any filename adds no transactions. Different Derived IDs preserve legitimate repeated same-day amounts. Reusing an identity with different amount, date, currency, balance, description, source, provenance or explicit classification fails; it is not an update mechanism.

To replace an unknown bank identity with verified native metadata:

1. Preserve the original derived row's fields and fill its `Native Transaction ID`.
2. Include the actual native CSV containing that ID in the same account inbox batch.
3. Import in append mode. The bank ID must identify exactly one native input row. Account, calendar date, amount and currency must match; known running balances must agree.

The importer upgrades the existing posting's native ID, timestamp precision and available balance. It preserves its journal ID, source description, normalized/manual description, category postings, domain, original derived evidence and all split postings. Native source metadata is retained separately as `native_record_json`. No second transaction is inserted. Repeating the same mapping is idempotent; changed native metadata or an ID already assigned to another posting requires explicit review. Ordinary native imports also validate previously reconciled bank metadata before deduplication.

An ordinary new native row within the earliest/latest date range of retained derived history for its account fails closed, even when its amount differs. This coverage remains protected after reconciliation, so mapping an endpoint cannot admit unmatched native history. Supply verified identity mappings in the same batch; already imported native IDs remain idempotent. FIN never guesses identity from date and amount, or silently resolves split/merged settlement ambiguity. A mapping to an already duplicated native posting is rejected; automatic journal merging is not supported.

`--full-export` rejects derived files and any touched account with retained derived provenance, including already upgraded rows. A restrictive foreign key also prevents ordinary deletion/cascade from destroying provenance. This workflow uses append and explicit identity reconciliation, not destructive replacement.

## Inspection and results

Schema version 8 adds `derived_sources` without rewriting existing journals/postings. `view ledger` adds optional `derived_provenance` on the relevant posting; transaction detail exposes the same evidence. Existing native results omit this optional field. Date-only values remain date-only throughout read models and display as a date with “time unavailable” in transaction detail.

Import output adds `derivedTransactionsCreated`, `derivedTransactionsSkipped` and `nativeTransactionsReconciled`. `totalTransactions` counts native plus derived input rows (mapping rows included), while `uniqueTransactions` and journal-created counts describe newly inserted transactions/journals. Mapping two input representations to an existing posting is an upgrade, not a new transaction. Inspect `entryErrors`, `skippedFiles`, resulting balances and provenance, not just process exit status. An already-imported native source path is a benign skip and does not block other new files.

Archive folders/names now use the actual Gregorian UTC date, including leap years. Existing archives are left unchanged.
