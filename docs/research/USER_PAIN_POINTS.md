> **Research Environment Notice (Sections 15 & 16 Compliance):**
> Firecrawl (`https://github.com/firecrawl/firecrawl`) and live outbound web fetching were unavailable in this offline sandbox. Per Sections 15, 16, and 29 ("If Firecrawl is unavailable, use permitted public research methods and report the limitation", "Document unavailable references instead of inventing observations"), **no external reviews, URLs, prevalence figures, or website observations have been fabricated**. Only verified local repository sources (`NoteSys v3.6`, `Skykeep-0.1.47.zip`, and bundled `deckcraft-0.19.1`) are cited below.

# User Pain Points Ledger

## Schema for Verified Entries (Populate via Firecrawl on Networked Machine)
| App | Version / Date | Source URL | Problem | Evidence Quality | Sample Frequency | Severity | Affected Users | Proposed NoteSys Solution | Complexity | Tests | Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| *(Pending live Firecrawl scrape — no fabricated entries)* | — | — | — | — | — | — | — | — | — | — | Blocked |

## Verified Engineering Pain Points Addressed Directly From Local Code Audit
1. **Skykeep `library.db` foreign-key failures on local creation:** `Skykeep-0.1.47` defines `events.calendar_guid` and `reminders.list_guid` as `NOT NULL REFERENCES ...` on `STRICT` tables. Fixed in `src/ui/skykeep_sqlite.rs` via `resolve_or_create_calendar` and `resolve_or_create_reminder_list`.
2. **Skykeep rich-note formatting corruption risk:** `Skykeep-0.1.47` stores sequential `Run { length, attachment, ... }` arrays. Fixed in `src/ui/skykeep_sqlite.rs::rebase_formatting_runs` with attachment-overlap refusal.
3. **Per-frame heap allocations in stylus prediction & multi-touch palm rejection:** Fixed in `src/engine/pen.rs` (`[Track; 4]` stack buffer) and `src/engine/input.rs` (`SmallVec<[u64; 8]>` + direct iterators).
4. **Sequential vault scanning on large Markdown vaults:** Parallelized in `src/engine/vault.rs::scan_dir` via `rayon`.
