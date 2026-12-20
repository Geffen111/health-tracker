# Health Tracker — project guide

Local-first Tauri v2 + SvelteKit 5 desktop app replacing a CFS/ME Fatigue Log spreadsheet.
Built on the same stack and conventions as the **Family Finance** app (`../family-finances`)
— consult that repo's `CLAUDE.md` for patterns not yet documented here. See `PLAN.md` for
the phase roadmap, PEM formulas, and calibration params (source of truth — keep it updated).

## Stack
- **Shell:** Tauri v2 (Rust backend, `src-tauri/`)
- **Frontend:** SvelteKit 5 (runes) + TypeScript + Chart.js (`src/routes/`), static adapter → `build/`
- **DB:** SQLite via `sqlx` (bundled), embedded migrations in `src-tauri/migrations/`
- **Package manager:** pnpm

## Verifying changes (do before committing)
The Windows toolchain isn't on PATH in non-interactive shells, and pnpm 11 tries to
reinstall before each run — disable that:
```bash
# Frontend type-check (keep at 0 errors):
CI=true npm_config_verify_deps_before_run=false pnpm check
# Rust backend (catches type errors without a full link):
cd src-tauri && RUSTFLAGS="" cargo check
# Run with hot reload:
pnpm tauri dev
```

## Database
- **The data folder is chosen per machine**, recorded in `location.json` in local app data
  (`db::local_dir()`, next to `secrets.json`), never in the synced folder. With nothing recorded,
  an existing `%OneDrive%\Apps\HealthTracker\health.db` is adopted silently; otherwise the first
  launch shows `DataSetup.svelte`. See `src-tauri/src/db/mod.rs`, `commands/data_location.rs`.
- **The pool is opened late.** `setup` only opens it when the folder is known and not locked;
  until `get_startup_state` is `ready`, `+layout.svelte` renders no page, so nothing may call a
  command taking `State<SqlitePool>` before then.
- **`health.lock`** (db/lock.rs) in the data folder: machine name + heartbeat every 2 min,
  removed on exit, stale after 10 min. A fresh lock from another computer blocks launch
  ("open anyway" overrides); if another computer takes over, the window gets `data-lock-lost`.
  It exists because a synced SQLite file open on two PCs leaves conflict copies (`health-<PC>.db`).
- **Migrations are embedded** via `sqlx::migrate!("./migrations")` — never read from disk at
  runtime (`CARGO_MANIFEST_DIR` only exists on the build machine).

## Backend layout (`src-tauri/src/commands/`)
`daily_log`, `medications` (+ dose logging, day note), `blood_pressure`, `activity`, `pacing`
(descriptive activity/exertion history), `dashboard`, `food` (food & drink log, groups), `food_tags` (categories/flags, AI tagging, merge/split clean-ups), `food_dataset` (built-in food list for tagging without AI, `food_dataset.tsv`),
`exposures` (exposures of note + photo attachments), `weekly` (Monday-to-Sunday summaries; `weekly_text` writes the words without AI), `health_notes` (dated appointment/test
notes + `get_timeline_events`, the merged event list for the dashboard Timeline), `import_xlsx` (one-time spreadsheet
import via calamine). Register new commands in `src-tauri/src/lib.rs`.

## Conventions / gotchas
- Dates stored `YYYY-MM-DD`; spreadsheet dates are Excel serials (convert on import).
- XLSX import is idempotent: upsert by `log_date` (`ON CONFLICT DO UPDATE`).
- Svelte 5: `<slot>` is deprecated — use `{@render children()}` (one warning remains in
  `+layout.svelte`).
- Frontend calls the backend via `invoke('<command>', { ... })` from `@tauri-apps/api/core`.
- **Date-scoped pages carry their day in `?date=YYYY-MM-DD`** (`$lib/dateParam.ts`): initialise
  `selectedDate` with `dateFromUrl($page.url)` and call `pushDate()` from the day arrows, so a
  link from one page to another lands on the same day. Link across with `dateHref()`.
  The date between the arrows is a `<DayPicker onpick={goDay}>` (opens a calendar); each page
  has one `goDay(date)` that the arrows and the picker both go through.
- **Activity load has one definition, in two places.** `area_load_expr()`/`load_expr()`/
  `SECONDARY_JOINS` in `commands/pacing.rs` (also used by `weekly.rs` and `activity.rs`), the slot
  load in `activity_xlsx.rs`, and `computeDayLoad`/`areaScores` in `src/lib/load.ts` must stay in
  step. Load is four areas — physical, social, cognitive, sensory:
  `load_area = hours x area-score factor x exertion factor`, total = sum of the four. Both use the
  same factor curve (0=0.0, 1=0.5, 2=0.7, 3=1.0, 4=1.5, 5=2.0). Area scores are 0–5 per category
  (`activity_categories.*_score`, edited on the Activity page); a log row with `secondary_type_id`
  takes the **higher** of the primary and secondary category scores per area (hours stay with the
  primary), and an explicit row-level `*_score` overrides that for the one occurrence. NULL
  overrides follow the category scores. The effective exertion is `activity_log.exertion`;
  slot-based days carry it in `activity_slots.applied_exertion` (a snapshot of the override or type
  default when the slot was last written). Legacy Low/Medium/High maps to 2/3/5 only for
  migrations/imports; new code reads exertion. Sleep is exertion 0 → factor 0 → no load. Never
  bucket by the category name.
- **Nothing predicts forward.** The PEM risk model and its next-day fatigue estimate were
  removed in migration 20240622 after measuring no better than a constant (see PLAN.md).
  Exertion has no measurable correlation with the next day's fatigue in this log, and low
  activity *follows* a bad day rather than preceding it. Don't reintroduce a risk score,
  crash flag or predicted-fatigue number without new evidence — describe, don't forecast.
- **One editor per column.** The Daily Log owns entry for `daily_logs`; Cardio, Sleep and the
  Dashboard display those fields read-only. Two autosaving editors for one column is how you
  get edits that quietly revert.
- **The CSV import tracks files individually, never by a clock.** `csv_state.json` (machine-local,
  next to `secrets.json`) maps each file to `mtime:size`; a file is re-read when that changes.
  Do not reintroduce a "last sync" watermark: a Health Sync CSV's mtime is when the *phone*
  uploaded it, which is always before Google Drive delivers it to a given PC, so every
  late-arriving file fell behind the line and was skipped forever. The state has to stay
  machine-local for the same reason — one PC having read a file says nothing about another.
- **The launch CSV import gates the page.** `+layout.svelte` renders no route until the
  auto-import finishes: a child's `onMount` runs before the layout's, so a page mounted
  alongside it reads pre-import data (and the Daily Log autosaves those stale totals back).
- **`blood_pressure.source` decides who may touch a row.** `'watch'` = created by the sync, which
  refreshes its numbers but never its note. Anything else (a device name, or NULL) was typed in
  and the sync leaves it entirely alone — a cuff reading minutes after a watch reading is a
  second reading, not a correction. Readings are displayed in `time_taken` order; `reading_num`
  is only an identity key.
- **BP is calibration-adjusted for analysis**, in one place: `load_bp_series` in
  `commands/blood_pressure.rs`, used by the Cardio chart (default; "As measured" toggle), the
  weekly summary and the dashboard BP averages. Model: a smooth true-BP trend (penalised
  piecewise-linear spline, knots every 30 days) plus one watch `bias_p` per calibration
  period, fit by Huber-robust least squares. Cuff (manual) readings are the absolute
  reference (weighted x5) and recorded calibration readings (`cuff_*` / `watch_*` on
  `watch_calibration`) anchor the step directly; watch rows that exactly duplicate a cuff
  reading on the same date are dropped as exported copies. Adjusted watch reading = raw −
  bias_p. With no cuff readings at all the biases are centred on their reading-weighted mean
  so the raw watch mean is kept. Only `source = 'watch'` rows move; stored readings never
  change. There is no re-extraction — this is all read-time.
- **View settings persist via `$lib/viewState.ts`** (localStorage, key `view:<page>`): a page
  reads `recallView()` at init and writes `rememberView()` from an `$effect`. Chart ranges,
  metric picks, tabs — never data. Validate recalled values (`oneOf`) since options change.
- **File drops are HTML drops.** `dragDropEnabled: false` in `tauri.conf.json` so pages get
  dropped photos as ordinary `drop` events; `+layout.svelte` refuses drops anywhere that isn't
  a drop zone (otherwise the webview navigates to the file). Drop zones must `preventDefault`.
- **Exposure photos live in the DB** (`exposure_attachments.data` BLOB, base64 over IPC).
  `$lib/images.ts` shrinks anything large to a <=2000px JPEG first — the DB syncs via OneDrive.
- **Photo recognition uses a separate vision model** (`settings::vision_model()`, default
  `ai::VISION_MODEL`); the text model can't see images. The meal photo is sent to OpenRouter
  and never stored; suggestions are only logged once picked.
- **The dashboard Timeline's event strip is a second chart** padded to the main chart's plot area
  (an inline plugin reports `chartArea`), so markers line up with dates. Events are descriptive
  markers only — same rule as Pacing.
  Each source (`exposures`, `health_notes`, `medication_history`) has a `hide_from_timeline`
  flag that `get_timeline_events` filters on — a new marker source needs one too.
- **Feature switches** (`commands/features.rs`, `$lib/stores/features.svelte.ts`): `features` in
  settings.json. Modules (sleep, activity, cardio, medication, food, work, pacing) default on;
  `health_sync`, `vault` and AI default off for a new user. Each AI feature needs `ai` **and** its
  own flag — use `aiOn('ai_…')` in the UI and `features::ai(|f| f.ai_…)` in Rust for anything that
  runs unasked (food tagging, the weekly pending check). A new page/feature that is specific to one
  setup or calls a model needs a switch. There is no default vault path any more.
- **Food tags: the tagger tags, the person owns.** `foods.tag_source` is NULL (untagged), 'ai',
  'dataset' (built-in list, used when the AI tagger is off) or 'user'. `tag_untagged` only ever
  touches NULL rows (on item create, Food page open, Tidy up, before each weekly summary), so a
  hand edit is never overwritten. The list matches whole words with plurals folded; category from
  the head of the name (before " - "/"with", last food named), flags unioned, modifiers add/remove. Clean-ups (merge/rename/split)
  rewrite `food_log`, so the model only suggests them and each is applied on accept.
  No FK enforcement in this DB: deleting a food/flag/category clears its link rows by hand.
- **Medication supply counts logged doses, per tablet strength.** `medication_supplies` has one
  row per strength/script (own box, repeats, expiry). On hand = `base_count` (counted at
  `base_at`/`base_local`) + fills entered since − the tablets in each dose logged after it;
  a dose is split over the med's strengths largest first (12 mg = 8 + 4). Days left divides by
  the average over the last 14 days with *any* dose logged (skips count), or the quick-add
  slots while there are < 3 such days. All of it is `supply_views` in `commands/medications.rs`
  — the page only displays `SupplyView`; don't recompute it in TS. `supplyAlerts()` in
  `$lib/medSupply.ts` (low/out, new script, expiry within 30 days) drives the row badges and the
  Dashboard banner.
- **Signal check correlates anything with anything** (`$lib/components/Relationships.svelte` on
  Pacing). A med is "off" only on a day with *other* doses logged, food only on a day with food
  logged — a day with nothing logged is unknown, not "without". Still descriptive: r, means, n.
- **Food vs fatigue is descriptive only**: mean fatigue on days an item was had / the day after,
  beside other tracked days. Same rule as Pacing — no scores, no forecasts.

- **Labs reads `lab_results` through `load_consolidated`/`consolidate` in `commands/labs.rs`.** One analyte name, duplicate rows merged, placeholder rows (`—`, `pending`) dropped; a numeric value left in text (`70 ⚠`) and reference bounds left only in `ref_text` (`< 4`, `30–500`, or the band marked normal in a descriptive range) are recovered at read time, so fixes apply without re-extracting. A result is "out of range" only by its extracted `flag`: a test's dot is orange when the latest date has a flagged result, blue when only an earlier date does.
- **Weekly summary: Rust owns the numbers, the model only writes prose.** `weekly.rs` builds
  `WeekMetrics` (scorecard vs the previous 8 weekly means, flagged at >= 1 SD; meds; food;
  exposures; new labs; changed vault notes; lag correlations with n shown) and the model
  narrates it — or, with the AI summary off (or after it fails, "Write it without AI"),
  `weekly_text::narrative` writes the same `Narrative` from templates (`model` = 'built-in').
  Stored in `weekly_summaries`, so old weeks never re-call the model. **Never
  generated automatically**: on Monday Sunday's data is often still being entered, so the
  layout only checks `get_pending_weekly` (last full week, no summary yet) after the launch
  import, and the Dashboard banner offers "Write summary" (`runPendingWeekly()`). A "missed" dose is
  *inferred* (current schedule slots minus doses logged, on days with any dose logged) — there
  is no skipped-dose record. Lab results are listed once: `reported_lab_keys` in the previous
  summary's metrics suppresses repeats. Same descriptive-only rule: no forecasts.

## Workflow
Git repo, `origin` = github.com/Geffen111/health-tracker. Solo project — commit and
push straight to `main`, no feature branch or PR. Keep changes scoped per phase;
update `PLAN.md` status after each phase.
