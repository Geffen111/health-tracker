use serde::{Deserialize, Serialize};
use sqlx::FromRow;

// ── Daily Log ──

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct DailyLog {
    // The frontend builds a fresh log object (no id) when saving a brand-new
    // day, so `id` must be optional for deserialization; the DB assigns it via
    // AUTOINCREMENT and the upsert never binds it.
    #[serde(default)]
    pub id: i64,
    pub log_date: String,
    pub day_name: Option<String>,
    pub fatigue_desc: Option<String>,
    pub fatigue_rating: Option<f64>,
    pub headache_desc: Option<String>,
    pub headache_rating: Option<f64>,
    pub headache_duration_hours: Option<f64>,
    pub other_symptoms: Option<String>,
    pub my_sleep_rating: Option<f64>,
    pub phone_sleep_rating: Option<f64>,
    pub sleep_avg: Option<f64>,
    pub sleep_time_head_on_pillow: Option<f64>,
    pub sleep_actual_asleep: Option<f64>,
    pub sleep_rem: Option<f64>,
    pub sleep_deep: Option<f64>,
    pub sleep_awake: Option<f64>,
    /// 'manual' when the breakdown was typed in on the Sleep page — the watch
    /// sync then leaves it alone. NULL means the sync owns it.
    pub sleep_source: Option<String>,
    pub steps: Option<i64>,
    pub activity_calories: Option<f64>,
    pub ave_resting_hr: Option<i64>,
    pub ave_hr: Option<i64>,
    pub hr_min: Option<i64>,
    pub hr_max: Option<i64>,
    pub rostered_hours: Option<f64>,
    pub sick_leave_hours: Option<f64>,
    pub office_hours: Option<f64>,
    pub wfh_hours: Option<f64>,
    pub alcohol_std_drinks: Option<f64>,
    pub multivitamin: Option<bool>,
    pub vitamin_c: Option<bool>,
    pub add_meds: Option<String>,
    pub compression_socks: Option<bool>,
    pub notes: Option<String>,
}

/// Just the sleep-stage columns of a daily log. Written by the Sleep page when
/// the watch sync misses a night (or gets one wrong) and the breakdown has to be
/// typed in by hand.
#[derive(Debug, Serialize, Deserialize)]
pub struct SleepBreakdown {
    pub log_date: String,
    pub sleep_time_head_on_pillow: Option<f64>,
    pub sleep_actual_asleep: Option<f64>,
    pub sleep_rem: Option<f64>,
    pub sleep_deep: Option<f64>,
    pub sleep_awake: Option<f64>,
}

// ── Medications ──

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct Medication {
    pub id: i64,
    pub name: String,
    pub short_code: Option<String>,
    pub default_dose: Option<f64>,
    pub dose_unit: Option<String>,
    pub category: Option<String>,
    pub active: Option<bool>,
    pub notes: Option<String>,
    /// Typical time of day, "07:00". Used to pre-fill the dose form.
    pub default_time: Option<String>,
    /// 'regular' (daily, scheduled) or 'occasional' (PRN / as-needed).
    pub med_type: Option<String>,
    /// Optional repeat schedule for a non-daily med: every N days/weeks/months
    /// (migration 20240713). NULL = no schedule reminder.
    #[serde(default)]
    pub repeat_every: Option<i64>,
    /// 'day' | 'week' | 'month' — unit for `repeat_every`.
    #[serde(default)]
    pub repeat_unit: Option<String>,
    /// YYYY-MM-DD anchor (a known dose date / starting point). The next due date counts
    /// from the later of this and the med's latest logged dose.
    #[serde(default)]
    pub repeat_anchor: Option<String>,
}

/// One tablet strength / script of a medication, with its own count (migration 20240704).
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct MedicationSupply {
    pub id: i64,
    pub medication_id: i64,
    pub strength: Option<f64>,
    pub label: Option<String>,
    pub base_count: f64,
    pub base_at: String,
    pub base_local: String,
    pub in_use_since: String,
    pub box_size: Option<f64>,
    pub boxes_per_fill: f64,
    pub warn_days: i64,
    pub repeats_left: Option<i64>,
    pub needs_script: bool,
    pub script_expiry: Option<String>,
    pub created_at: String,
}

/// One script fill / top-up of a supply.
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct MedicationFill {
    pub id: i64,
    pub medication_id: i64,
    pub supply_id: Option<i64>,
    pub fill_date: String,
    pub quantity: f64,
    pub note: Option<String>,
    pub created_at: String,
}

/// One slot in a medication's default dose schedule (e.g. Dexamphetamine has 3).
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct MedicationScheduleItem {
    pub id: i64,
    pub medication_id: i64,
    pub sort_order: i64,
    pub label: Option<String>,
    pub dose_amount: Option<f64>,
    pub time_of_day: Option<String>,
    pub bulk_routine: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct MedicationDose {
    // New doses are logged without an id (assigned by the DB); see DailyLog.
    #[serde(default)]
    pub id: i64,
    pub medication_id: i64,
    pub log_date: String,
    pub time_taken: Option<String>,
    pub dose_amount: Option<f64>,
    pub notes: Option<String>,
    /// Optional JSON map `{"<supply_id>": tablets}` of the exact tablets chosen for this
    /// dose (migration 20240706). NULL falls back to splitting `dose_amount` largest-first.
    #[serde(default)]
    pub tablet_counts: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct MedicationHistoryEntry {
    pub id: i64,
    pub medication_id: Option<i64>,
    pub medication_name: String,
    pub event_type: String,
    pub event_date: String,
    pub detail: Option<String>,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    #[serde(default)]
    pub hide_from_timeline: bool,
}

// ── Watch calibration ──

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct WatchCalibration {
    pub id: i64,
    pub cal_date: String,
    pub cal_time: Option<String>,
    pub notes: Option<String>,
    /// Cuff reading the watch was calibrated against, and the watch's own reading
    /// just before recalibration (optional; used to anchor the BP adjustment).
    pub cuff_systolic: Option<i64>,
    pub cuff_diastolic: Option<i64>,
    pub watch_systolic: Option<i64>,
    pub watch_diastolic: Option<i64>,
}

// ── Blood Pressure ──

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct BloodPressure {
    // New readings are added without an id (assigned by the DB); see DailyLog.
    #[serde(default)]
    pub id: i64,
    pub log_date: String,
    pub reading_num: i64,
    pub time_taken: Option<String>,
    pub systolic: i64,
    pub diastolic: i64,
    /// Pulse the monitor reported with this reading, when it gave one.
    #[serde(default)]
    pub pulse: Option<i64>,
    pub notes: Option<String>,
    /// 'watch' on a synced row; the device name on a hand-typed one; NULL when a
    /// manual row records no device. Only 'watch' rows are the sync's to touch.
    #[serde(default)]
    pub source: Option<String>,
}

// ── Activity ──

fn default_exertion() -> i64 { 3 }

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ActivityCategory {
    pub id: i64,
    pub name: String,
    /// Per-domain intensity 0-5 (0 = doesn't draw on that domain). Load in a domain =
    /// hours x domain score factor x exertion factor. Edited on the Activity page.
    pub physical_score: i64,
    pub social_score: i64,
    pub cognitive_score: i64,
    pub sensory_score: i64,
    #[serde(default)]
    pub sort_order: i64,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ActivityType {
    pub id: i64,
    pub name: String,
    pub category_id: i64,
    pub default_energy_cost: Option<String>,
    /// 0 (no load, e.g. Sleep) or 1 (very light) to 5 (very hard). Drives the default load for new entries.
    #[serde(default = "default_exertion")]
    pub default_exertion: i64,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ActivityEntry {
    pub id: i64,
    pub log_date: String,
    pub activity_type_id: i64,
    pub duration_hours: f64,
    pub energy_cost: Option<String>,
    /// Effective exertion for this row (1-5), already resolved from the slot or type default.
    #[serde(default = "default_exertion")]
    pub exertion: i64,
    pub notes: Option<String>,
    /// Optional second activity logged in the same slot; load takes the higher score per domain.
    #[serde(default)]
    pub secondary_type_id: Option<i64>,
    /// Explicit per-occurrence load scores (0-5) overriding the category/secondary values.
    #[serde(default)]
    pub physical_score: Option<i64>,
    #[serde(default)]
    pub social_score: Option<i64>,
    #[serde(default)]
    pub cognitive_score: Option<i64>,
    #[serde(default)]
    pub sensory_score: Option<i64>,
}

/// One 30-minute slot on the Activity schedule (slot_index 0..47 = 00:00..23:30).
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ActivitySlot {
    pub log_date: String,
    pub slot_index: i64,
    pub activity_type_id: i64,
    /// Optional per-slot override. NULL means use the activity type's default.
    pub exertion: Option<i64>,
    pub applied_exertion: Option<i64>,
    /// Optional second activity in the same slot (load = higher score per domain).
    pub secondary_type_id: Option<i64>,
    /// Explicit per-slot load scores (0-5); NULL follows the category/secondary scores.
    pub physical_score: Option<i64>,
    pub social_score: Option<i64>,
    pub cognitive_score: Option<i64>,
    pub sensory_score: Option<i64>,
}

/// An intraday fatigue rating (0.0–10.0) anchored to a 30-minute slot on the Activity page.
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ActivityFatigueRating {
    pub log_date: String,
    pub slot_index: i64,
    pub rating: f64,
}

// The PEM risk model's types (PemCalibration, PemPrediction) were removed with the
// model itself — see migration 20240622. Activity load is now computed on demand in
// commands/pacing.rs and never stored.

// ── AI: Ask & Insights ──

#[derive(Debug, Serialize, Deserialize)]
pub struct AskResponse {
    /// Plain-English answer for the user.
    pub answer: String,
    /// The read-only SQL the model generated and we executed ("the working").
    pub sql: String,
    /// What the query computes, in one line.
    pub explanation: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// True if more rows existed than we returned.
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthInsights {
    pub summary: String,
    pub patterns: Vec<InsightItem>,
    pub anomalies: Vec<InsightItem>,
    pub recommendations: Vec<InsightItem>,
    #[serde(default)]
    pub period_label: String,
    #[serde(default)]
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightItem {
    pub title: String,
    pub detail: String,
    pub severity: String,
    pub icon: String,
}