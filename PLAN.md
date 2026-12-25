# Health Tracker — Plan & Architecture

A Tauri v2 + SvelteKit 5 Windows desktop app that replaces the CFS/ME Fatigue Log
spreadsheet (`Fatigue_Log_V6.xlsx`). Same stack and conventions as the Family Finance
app (`../family-finances`), which is the reference implementation.

> This file is the source of truth for the project plan. The original multi-phase plan
> was lost once when a build session's context was interrupted — keep this file updated
> after each phase so it can never be lost again.

## Architecture & data flow

```
Samsung Health App (Android)
  → Health Sync app (Google Play)
  → Google Drive CSV export (steps, HR, sleep)
  → Health Tracker auto-import scheduler
      ↓
Daily entries (steps, HR, sleep stages) auto-populated
  + Manual entry (fatigue, headache, BP, meds, work hours, activities)
      ↓
DailySummary (category hours from ActivityLog)
      ↓
Pacing view → activity & fatigue history → Dashboard
```

- **DB:** `%OneDrive%\Apps\HealthTracker\health.db` (OneDrive sync across devices); falls
  back to `dirs::data_dir()/health-tracker/`. See `src-tauri/src/db/mod.rs`.
- **Migrations** are embedded via `sqlx::migrate!("./migrations")` — never read from disk
  at runtime.
- **Source spreadsheet:** `%OneDrive%\Health\Fatigue_Log_V6.xlsx` (V6 is current, not V4/V5).
- **Health Sync CSVs (Phase 7):** five folders under a Drive root (default `G:\My Drive`):
  `Health Sync Steps` (`Date,Time,Steps` → SUM/day), `Health Sync Heart rate`
  (`Date,Time,Heart rate,Source` → mean/min/max → `ave_hr`/`hr_min`/`hr_max`),
  `Health Sync Energy burned` (`Date,Time,Active/Resting/Total calories` → active → `activity_calories`),
  `Health Sync Sleep` (`Date,Time,Duration in seconds,Sleep stage` → asleep/rem/deep/awake/on-pillow
  hours, attributed to the **wake day**), `Health Sync Blood pressure`
  (`Date,Time,Diastolic,Systolic,Heart rate,Comment` → rows in `blood_pressure`, keyed on the
  reading's minute). COALESCE-upsert into `daily_logs`; resting HR left untouched.
  See `commands/csv_import.rs`.
- **Which CSVs still need reading is tracked per file** (mtime + size, in a machine-local
  `csv_state.json`), not by a single "last sync" timestamp. A Health Sync CSV carries the time
  the *phone* uploaded it, always earlier than the moment Google Drive hands it to a given PC,
  so a run-time watermark permanently skipped every file that arrived late — which was most of
  them on a machine that had been switched off. The state must stay machine-local: each PC's
  Drive client materialises the same files at its own pace.
- **Blood pressure has two owners.** The sync creates rows with `source = 'watch'` and only ever
  matches against those (same date + `HH:MM`), refreshing their numbers and leaving their note
  alone. A hand-typed row — `source` holding a device name, or NULL — is never updated or
  deleted by it, so an arm-cuff reading taken minutes after a watch reading survives as its own
  reading. That is the point: the two are there to be compared.

## Status

| Phase | Description | Status |
|-------|-------------|--------|
| 1 | Scaffold — Tauri v2 + SvelteKit 5 + sqlx + SQLite, dark sidebar, 6 migrations | ✅ Done, builds clean |
| 2 | XLSX import engine (calamine, serial-date conversion, idempotent upsert by `log_date`); `/import` page | ✅ Done + **run & verified 2026-06-26** |
| 3 | Pages: daily, sleep, activity, cardio, work, medication | ✅ Done |
| 4 | PEM model rewrite to match spreadsheet formulas exactly (33 calibration params) | ✅ Done |
| 5 | Token-based CSS overhaul (adopt Meridian design system) | ✅ Done — full Meridian theme implemented 2026-06-27 |
| 6 | Settings page — Google Drive CSV path, calibration viewer, data export (CSV/JSON), collapsible import | ✅ Done 2026-06-27 |
| 7 | Google Drive CSV auto-import (Samsung Health via Health Sync — steps/HR/sleep/energy) | ✅ Done 2026-06-27 — `commands/csv_import.rs`, on-launch + Sync now |
| 7b | Blood pressure from the same source, per-file change tracking, `pulse`/`source`/note on a reading | ✅ Done 2026-08-25 — migration `20240624`, one-off backfill of 74 days |
| 8 | Dose-logging UI (frontend for `get_doses_for_date` / `upsert_dose`) | ⬜ TODO |
| 9 | Chart.js integration (replace static SVG trends with interactive charts) | ✅ Done 2026-06-27 — Chart.svelte wrapper, Dashboard compare-signals dual-line chart, Sleep 30-day selectable-metric chart, Dashboard sleep sparkline |

| 10 | AI Ask + Insights (OpenRouter, like Family Finance) | ✅ Done 2026-06-27 — `/ask` route, NL→SQL `ask_question`, `get_insights`/`refresh_insights`, API key in Settings |
| 11 | Entry restructure — day carried in `?date=`; Daily Log rebuilt as two dated columns (previous day + selected day) absorbing resting HR and BP; Cardio becomes analysis-only | ✅ Done 2026-07-28 |
| 12 | Retire the PEM risk model; `/pem-model` → `/pacing` (descriptive activity & fatigue history) | ✅ Done 2026-08-19 — see "Retired: the PEM risk model" below |
| 13 | Activity & category management — categories/types editable in-app, `load_group` made explicit | ✅ Done 2026-08-19 |
| 14 | Food & Drink page (`/food`, items + groups, descriptive fatigue-alongside-food table); Exposures of note on Activity (with photo attachments stored as BLOBs); Medication day note; occasional meds logged as "added"; chart/view settings remembered per page | ✅ Done 2026-09-28 — migrations `20240625`–`20240627` |
| 15 | Dashboard **Timeline** (was Compare signals): 30D–All ranges, 7-day average toggle, calories instead of steps, event strip of medication changes / exposures / health notes with hover detail and per-type toggles; **Health notes** on Activity (appointment / test / other); medical entries from the Obsidian Health-Records Timeline seeded once | ✅ Done 2026-10-02 — migration `20240629`. 2026-10-03: one strip row per marker type; "Hide from timeline" on exposures, health notes and medication history (migration `20240630`). Markers show headings only and click through to their page/day; date picker on every day-arrow page |
| 15 | Food & drink chart on Pacing; meal-photo recognition on the Food page (OpenRouter vision model, suggestions only — nothing logged until picked); native controls follow the dark theme (`color-scheme`) | ✅ Done 2026-09-28 |
| 17 | Sleep chart: 7-day average of the plotted metric, legend toggles remembered; Food: time row before logging a recent meal, editable time on any logged entry, date picker on the right; Medication **supply & scripts** (opt-in "x days left" badge, "Script filled" adds boxes x box size, repeats left + new-script flag, fill list with undo); Pacing **Signal check** generalised to any measure vs any other (same/next day, meds and food flags as on/off days) | ✅ Done 2026-10-19 — migration `20240702`; script expiry + Dashboard supply banner (`20240703`). 2026-10-26: supply per tablet strength/script, counted down by logged doses (`20240704`), medication rows on two lines |
| 18 | Activity load rework — four area scores (physical/social/cognitive/sensory), optional secondary activity per slot, per-slot load-mix override | ✅ Done 2026-12-20 — migration `20240712_activity_load_scores.sql`, see section below |
| 16 | Weekly summary (`/weekly`) — Rust computes the week's figures against an 8-week baseline, the model writes them up; generated on the first launch after a week ends, Dashboard banner + sidebar dot, older weeks collapsed | ✅ Done 2026-10-01 — migration `20240628`, `commands/weekly.rs` |
| 19 | Medication repeat schedules — optional "every N days/weeks/months from a date" for non-daily meds (e.g. weekly/monthly jabs); next due counted from the later of the anchor and latest logged dose; due/overdue badge and row highlight on Medication, Dashboard banner on the due date | ✅ Done 2026-12-26 — migration `20240713_medication_repeat.sql`, `list_medication_due` |
| 20 | Planned dose changes — dated "Dose plan" steps per medication (set dose up/down or cease) with optional note; reminded on the change date and while overdue on Medication and Dashboard, applied on the Medication page (updates usual dose / ceases, logged to history) | ✅ Done 2026-12-26 — migration `20240714_medication_dose_steps.sql` |

**AI integration (Phase 10):** OpenRouter (`deepseek/deepseek-v4-flash`), mirroring Family
Finance. `commands/ai.rs` (shared client), `commands/ask.rs` (hybrid text-to-SQL — schema sent,
not data; SELECT-only validation), `commands/insights.rs` (aggregates → model → cached in
`ai_insights`, migration 20240611), `commands/settings.rs` (API key in `<data_dir>/settings.json`).
Key is entered on the Settings page. Privacy: only the schema + small aggregated results are sent
to the model, never raw row-level health data.

**2026-06-27 (Claude Code), smaller wins after the OpenCode handover:** data export is now
genuinely wired (`commands/export.rs` → `export_csv`/`export_json`, writing to
`<data_dir>/exports/`); the `watch_calibration` table/commands are now surfaced as
**blood-pressure-monitor calibration** (every ~30 days) on the Cardio page with manual
date/time entry + a "Last calibrated: …" note — the misleading "Watch synced" sidebar block
was removed; the orphaned `/import` route was deleted (import lives in Settings).

## Import status (verified 2026-06-26)

Source `Copy of Fatigue_Log_V5 26 June.xlsx` (misnamed — actually V6) imported into
`health.db`. Verified row counts: **daily_logs 126** (2026-02-21 → 06-26), **activity_log
425**, **blood_pressure 215**, **medication_doses 726** (6 meds auto-created), pem_calibration 57.

Importer bugs fixed during this import (`commands/import_xlsx.rs`):
- **Dates** arrive as `Data::DateTime`, not `Float` — `get_date` now reads the serial from either.
- **Med/BP times** are time-formatted cells (DateTime/float), unreadable as text — added
  `cell_time_string` (Excel day-fraction → "HH:MM"); used for med + BP times.
- **Med doses** now import whenever a dose value is present (time optional) — previously the
  guard required a parseable time string, so 0 doses imported.
- **Activity re-import is idempotent** — `DELETE FROM activity_log` first (plain INSERT, no
  unique key); daily/BP/calibration already upsert.
- **Empty trailing rows** in a sheet's used range are skipped via `date_cell_empty` (was
  producing hundreds of bogus "errors").

## Feature backlog (user notes, 2026-06-26)

Grouped by what they touch. IDs match the user's note numbers.

### A. Data model / backend — ✅ DONE 2026-06-26 (migrations 08–10, commands wired)

Also fixed a data-loss bug found here: `upsert_daily_log` overwrote *every* column, so a
partial save from one page (e.g. Work hours) wiped another page's fields (sleep/steps/meds)
for that day. The `ON CONFLICT` now `COALESCE`s — a null incoming field leaves the stored
value as-is, so each page safely contributes its slice of the day. (The importer has its own
upsert and is unaffected.)

- **A1 — Medication history & lifecycle (#4).** New `medication_history` table recording
  started/ceased events with dates + free text ("Ceased medication X on …"). When a med's
  `active` flag (or default dose) changes, append a history row and surface an in-app banner
  noting the change. History entries must be editable.
- **A2 — Additional/ad-hoc meds migration (#3).** Migrate the `daily_logs.add_meds` free-text
  column into proper `medications` + `medication_doses` rows (e.g. migraine, hay-fever meds).
  Support adding new meds beyond the seeded 6, each with editable default dose.
- **A3 — Heart-rate fields (#6).** Add `hr_min` / `hr_max` columns to `daily_logs` (keep
  `ave_resting_hr`, `ave_hr`). These will be synced from the watch later (Phase 7).
- **A4 — Watch-calibration log (#5).** New table for watch-calibration events (date + time);
  used to flag the ~30-day recalibration.
- **A5 — Merge work notes into daily notes (#1).** Work page should not have its own notes;
  consolidate into the single `daily_logs.notes` ("Other Daily Notes"). No schema change
  (work notes already share `notes`).

### B. Interaction / UX — ✅ DONE 2026-06-27 (Meridian design implemented)
- **B1 — Medication management UI (#3).** Current meds list (Regular + PRN) with "Add dose record"
  editable inline form, cease/restart toggle with history banner.
- **B2 — Cardio page rework (#5, #6).** Variable BP readings via "Add reading" control with delete,
  daily average, HR block with resting/average/min/max, "Log watch calibration" button with
  days-since display and overdue nudge.
- **B3 — Day navigation (#7).** Back/forward day arrows on Daily Log, Sleep, Activity, Cardio, Work.
- **B4 — Sleep trend selector (#8).** 30-day trend chart with selectable metric
  (Asleep/REM/Deep/Awake/Rating) via segmented toggle.
- **B5 — Dashboard comparison viz (#9).** Compare signals card with metric pickers and
  range selector (Chart.js integration TBD).
- **B6 — Import tucked into Settings (#2).** Collapsible "Import data" section in Settings with
  path input and idempotent-import notes.

### C. Cross-cutting
- **C1 — Date display format (#11).** Show dates as **DD/MM/YY** everywhere; keep ISO
  `YYYY-MM-DD` in the DB. Add a shared formatter.
- **C2 — Claude Design handover (#10).** ✅ Brief prepared 2026-06-26 at
  `../health-tracker-design-handoff/README.md` (sibling folder, out of this git root per the
  Family Finance design-handoff convention). Greenfield design brief: app context, ME/CFS
  design principles, per-screen requirements (incl. all the UX notes), data dictionary, PEM
  context. Awaiting Claude Design comps (`.dc.html` + screenshots + ICONS.md) to come back,
  then section B implementation.

## Retired: the PEM risk model (2026-08-19)

The `predicted_pem_risk` score and the `predicted_next_day_fatigue` estimate were removed,
along with `pem_predictions`, `pem_calibration` and the 33 calibration params. Migration
`20240622_retire_pem_predictions.sql` carries the full rationale; the measurements, taken
over the whole activity era (2026-05-08 → 08-18, 102 consecutive-day pairs — double the 52
the June refit used):

| Predicting next-day fatigue | RMSE |
|---|---|
| Shipped model (in-sample) | 1.88 |
| "Always guess the mean (5.9)" | 1.90 |
| "Tomorrow = today" | 2.05 |

- Across 88 predictions the model emitted **Medium 66x, High 22x, Low 0x** against an actual
  41 High / 40 Medium / 7 Low. It never once predicted a good day; output spanned 3.6–8.1
  against an actual 2.5–9.5.
- Correlation with next-day fatigue: today's fatigue +0.371, calories +0.098, work hours
  +0.078, steps +0.077, sleep −0.062, high-energy hours −0.022, activity hours −0.097.
  Every exertion input is noise.
- **Reverse causation dominates.** Steps vs *same-day* fatigue is −0.222 and calories −0.270,
  both stronger than any forward effect: low exertion follows a bad day rather than preceding
  one, so a load→risk formula fights the sign.
- `recovery_debt` was computed from the same day's `fatigue_rating`, so the 0.457 same-day
  correlation that justified the June refit was largely self-reference.
- Fatigue autocorrelation: +0.37 at lag 1, +0.19 at lag 2, −0.03 at lag 3. No recoverable
  delayed-PEM structure at daily resolution.
- Best honest model by leave-one-out CV is today's fatigue alone (CV R² 0.104, RMSE 1.73).
  Too weak to display as a number, so nothing predicts forward any more.

This is a null result about **daily aggregates**, not about pacing. The likely reasons the
signal is absent: pacing already compresses the exertion range, daily totals are too coarse
for what triggers PEM, and reverse causation swamps the forward effect. A finer-grained
record (an explicit "did I overdo it?" flag, or intensity peaks rather than daily sums) is
the data-collection change that could carry signal — not another model on the same inputs.

### What replaced it

`commands/pacing.rs` — `get_daily_loads` and `get_activity_history`, both purely descriptive
and computed on demand (nothing is stored). Load is `duration x area-score factor x exertion
factor` summed over physical, social, cognitive and sensory (since the 2026-12-20 rework below;
originally a single category weight), kept in step with `src/lib/load.ts` so a day reads the
same everywhere.

The `/pem-model` route became `/pacing`:
- Headline tiles — 7-day fatigue with week-on-week delta, 7-day activity hours, days since a
  bad day (fatigue ≥ 8), bad days in the last 30.
- **Activity over time** — stacked bars of hours per week or month, grouped by category or by
  individual activity, with average fatigue overlaid on a right axis. The activity picker
  ranks by *load*, not hours, so demanding work surfaces above screen time; chips isolate a
  chosen few (e.g. Yard Work + Walking).
- **Fatigue over time** — daily rating plus a 7-day rolling average.
- **Signal check** — the correlations above, recomputed live from the log each time the page
  opens, so the honesty survives as the data grows. Since 2026-10-19
  (`$lib/components/Relationships.svelte`) any numeric measure can be the outcome (deep sleep,
  resting HR, BP…), same day or next day; medications (a day with a dose logged vs a day with
  other doses but not this one) and food flags/categories are on/off days, shown as the
  outcome's mean with vs without (>= 5 days each side). Click a row for a scatter, or the
  outcome over time with the "on" days shaded.
- **Recent days** — 14 days of fatigue, hours, high-energy hours, steps and longest activity.

Dashboard: the risk gauge now shows today's *logged* fatigue; recovery debt became
"Activity · last 7 days"; the "Risk · last 7 days" dots (which were **hardcoded**, not real
data) became actual banded fatigue dots; `crash_count_30d` became `bad_days_30d`.

## Activity categories & types (2026-08-19)

Categories and activity types were **seed-only** until now: the migrations created them and
nothing in the app could add, rename or retune one. Both are now managed from a collapsible
**Manage activities & categories** panel at the bottom of the Activity page.

- Categories: name, `energy_weight`, `load_group`, and `sort_order` (reorganised into 11 domain
  categories in migration `20240710_activity_categories_reorg.sql`, replacing the legacy
  Low/Medium/High split buckets).
- Activity types: name, category, `default_exertion` (`0` for Sleep/no-load; `1–5` scale otherwise;
  migrated from `default_energy_cost`), `archived` flag (hides from daily slot pickers while keeping
  history intact), plus a count of days logged.
- Individual 30-minute slots can override the type default for one occurrence via
  `activity_slots.exertion`; omitted means “use the activity default”. `Sleep` stays off the 1–5
  scale and is always `0` (`0.0` load). `activity_slots.applied_exertion` snapshots the value used
  when the slot was last written, and `activity_log.exertion` carries that value into the rolled-up
  rows, so Pacing, Dashboard, exports and the weekly summary all read one consistent history even if
  the type default is retuned later.
- Load is now duration x category `energy_weight` x exertion factor (`0=0.0`, `1=0.5`, `2=0.7`,
  `3=1.0`, `4=1.5`, `5=2.0`). `default_energy_cost` / `energy_cost` remain in the schema for
  backwards compatibility and are derived from exertion, but new calculations must use exertion.
- Commands live in `commands/activity.rs`: `create/update/delete_activity_category`,
  `create/update/set_activity_type_archived/delete_activity_type`, `list_activity_types_with_usage`.

**`load_group` is new** (migration `20240623_activity_category_load_group.sql`). Which load
bucket a category fed used to be inferred from substrings of its *name*, duplicated in
`BUCKET_EXPR` (`commands/pacing.rs`) and `computeDayLoad` (`src/lib/load.ts`). That made the
mapping invisible, fragile (renaming "Domestic" would silently move it to sensory) and
unsettable for any category the user added. It is now a stored, editable column with values
`physical` | `cognitive` | `sensory`. The migration backfills exactly what the name rules
produced — verified identical across all 104 days of history.

Guards, so the manage panel can't corrupt the log:
- A category with activity types still in it cannot be deleted.
- An activity type logged on any day cannot be deleted (the button is disabled and says why).
- Names are UNIQUE; the duplicate error is surfaced in the panel rather than failing silently.
- Editing a type's energy cost changes the DEFAULT for future entries only — `activity_log`
  rows keep the cost stored on them, so history doesn't shift underfoot. Editing a category's
  `energy_weight` or `load_group` *does* apply to history, since load is computed on demand.

## Activity load: four area scores (2026-12-20)

The single category `energy_weight` + `load_group` (one bucket per category) was retired in
migration `20240712_activity_load_scores.sql`. It double-counted with the type-level default
exertion (weights were all 1.0 in practice) and couldn't express an activity that draws on more
than one kind of energy.

- **Categories store four 0–5 scores** — `physical_score`, `social_score`, `cognitive_score`,
  `sensory_score` (0 = doesn't draw on that area, 3 = normal weight, 5 = very high), editable in
  the Manage panel. Standard categories have tuned defaults; the migration backfilled custom ones
  from the old weight/group. `energy_weight` and `load_group` columns are dropped.
- **Load per area** = `duration_hours x area-score factor x exertion factor`, both using the same
  curve (`0=0.0`, `1=0.5`, `2=0.7`, `3=1.0`, `4=1.5`, `5=2.0`). Total load is the sum of the four
  areas, so a category that draws on several areas counts in each. The three load bars became
  four (Physical / Social / Cognitive / Sensory), and the `pacing.rs` daily-load fields are
  `physical_load`, `social_load`, `cognitive_load`, `sensory_load`, `total_load`.
- **Secondary activity per slot** (`activity_slots.secondary_type_id`, carried into
  `activity_log`): an optional second activity in the same half hour. Hours belong to the primary
  (charts don't double-count time); each area takes `max(primary category score, secondary
  category score)`. Slot UI: the `+` button beside the copy/clear actions opens a compact select
  under the primary.
- **Per-slot load-mix override** (`activity_slots.*_score`, carried into `activity_log`): the
  sliders button opens four 0–5 selectors prefilled with the effective scores; any changed value
  is stored as an override for that slot only, with a `custom` marker and Reset. NULL overrides
  follow the category/secondary scores, so retuning a category still recomputes all
  non-overridden history; overrides and the secondary copy with the slot's copy button.
- `activity_log` rows are still the roll-up (0.5 h per slot) and now group by secondary activity
  and overrides too. The load expressions require `SECONDARY_JOINS` (`at2`/`ac2` LEFT JOINs) in
  every query; `weekly.rs`, `pacing.rs`, `activity_xlsx.rs` and the sleep test all include them.
- `delete_activity_type` / usage counts now include rows where the type is the secondary activity.

## Sharing with other people (2026-10-09)

Goal: one codebase anyone with fatigue can install, with the setup-specific parts optional.
No separate "lite" branch — switches instead (`commands/features.rs`).

1. ✅ **Data folder per machine + two-computer lock** — first-run folder choice (local or a
   detected cloud folder, or an existing one), `health.lock` heartbeat, Settings → Data folder.
2. ✅ **Feature switches** — first-run "what do you want to track?", module toggles in Settings,
   Advanced section (watch sync, health records folder with picker + setup instructions, AI
   features with a master switch and one switch per feature, spreadsheet import). New users get
   modules on, Advanced off; an existing install gets everything on.
3. ✅ **Weekly summary without AI** — `weekly_text.rs` writes headline, overview and sections
   from `WeekMetrics`; the Weekly page and banner show for everyone, AI is an upgrade.
4. ✅ **Built-in food list** — `food_dataset.tsv` (168 entries, ~850 names) tags new items when
   the AI tagger is off (`tag_source = 'dataset'`, shown as "Auto"); 95/100 of the real list matched.
5. ⏳ Sweep for assumptions specific to this log (e.g. the weekly prompt's exertion finding),
   then signed installers, auto-update and a getting-started guide.

## Family Finance patterns to follow

1. CSS token system — `:root` + `:global(.dark)` with `--bg-primary`, `--accent`, `--radius-card`, etc.
2. Settings stored in a `settings.json` in the data dir — `save_api_key`/`get_api_key` pattern.
3. Component library — Toast, searchable combobox, theme via Svelte stores.
4. Butter (headings) + Figtree (body) font pairing.
5. CSV import with header auto-detection and upsert dedup.

## Verifying changes (Windows; toolchain not on PATH in non-interactive shells)

```bash
# Frontend type-check (keep at 0 errors):
CI=true npm_config_verify_deps_before_run=false pnpm check
# Rust backend:
cd src-tauri && RUSTFLAGS="" cargo check
# Run the app with hot reload:
pnpm tauri dev
```
