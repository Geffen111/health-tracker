use crate::models::{ActivityCategory, ActivityEntry, ActivityFatigueRating, ActivitySlot, ActivityType};
use sqlx::SqlitePool;
use tauri::State;

fn valid_exertion(value: i64) -> Result<i64, String> {
    if (0..=5).contains(&value) {
        Ok(value)
    } else {
        Err("Exertion must be between 0 and 5.".to_string())
    }
}

fn valid_score(value: i64, area: &str) -> Result<i64, String> {
    if (0..=5).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{} score must be between 0 and 5.", area))
    }
}

fn is_sleep_name(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("sleep")
}

fn legacy_cost(value: i64) -> &'static str {
    match value {
        0 | 1 | 2 => "Low",
        3 => "Medium",
        _ => "High",
    }
}

#[tauri::command]
pub async fn list_activity_categories(pool: State<'_, SqlitePool>) -> Result<Vec<ActivityCategory>, String> {
    sqlx::query_as::<_, ActivityCategory>("SELECT * FROM activity_categories ORDER BY sort_order, name")
        .fetch_all(&*pool)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_activity_types(
    pool: State<'_, SqlitePool>,
    category_id: Option<i64>,
) -> Result<Vec<ActivityType>, String> {
    if let Some(cat_id) = category_id {
        sqlx::query_as::<_, ActivityType>(
            "SELECT * FROM activity_types WHERE category_id = ? ORDER BY name"
        )
        .bind(cat_id)
        .fetch_all(&*pool)
        .await
        .map_err(|e| e.to_string())
    } else {
        sqlx::query_as::<_, ActivityType>("SELECT * FROM activity_types ORDER BY name")
            .fetch_all(&*pool)
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn get_activities_for_date(
    pool: State<'_, SqlitePool>,
    date: String,
) -> Result<Vec<ActivityEntry>, String> {
    sqlx::query_as::<_, ActivityEntry>(
        "SELECT * FROM activity_log WHERE log_date = ? ORDER BY duration_hours DESC"
    )
    .bind(&date)
    .fetch_all(&*pool)
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn add_activity_entry(pool: State<'_, SqlitePool>, entry: ActivityEntry) -> Result<i64, String> {
    sqlx::query(
        "INSERT INTO activity_log (log_date, activity_type_id, duration_hours, energy_cost, exertion, notes)
         VALUES (?, ?, ?, ?, ?, ?)"
    )
    .bind(&entry.log_date).bind(entry.activity_type_id).bind(entry.duration_hours)
    .bind(legacy_cost(entry.exertion)).bind(entry.exertion).bind(&entry.notes)
    .execute(&*pool)
    .await
    .map(|r| r.last_insert_rowid())
    .map_err(|e| e.to_string())
}

/// Upsert a single day's duration for one activity type. Energy cost is taken
/// from the activity type's default (auto-detected — the UI no longer asks).
/// A duration of 0 (or less) clears any existing entry for that day+type.
#[tauri::command]
pub async fn set_activity_duration(
    pool: State<'_, SqlitePool>,
    log_date: String,
    activity_type_id: i64,
    duration_hours: f64,
    exertion: Option<i64>,
) -> Result<(), String> {
    let existing: Option<(i64, i64)> = sqlx::query_as(
        "SELECT id, exertion FROM activity_log WHERE log_date = ? AND activity_type_id = ?")
        .bind(&log_date).bind(activity_type_id)
        .fetch_optional(&*pool).await.map_err(|e| e.to_string())?;

    if duration_hours <= 0.0 {
        if let Some((id, _)) = existing {
            sqlx::query("DELETE FROM activity_log WHERE id = ?")
                .bind(id).execute(&*pool).await.map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let energy: Option<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT name, default_energy_cost, default_exertion FROM activity_types WHERE id = ?")
        .bind(activity_type_id)
        .fetch_optional(&*pool).await.map_err(|e| e.to_string())?;
    let (type_name, default_cost, default_exertion) = energy.unwrap_or((String::new(), Some("Medium".to_string()), 3));
    let is_sleep = is_sleep_name(&type_name);
    let default_exertion = if is_sleep { 0 } else { exertion.unwrap_or(default_exertion).clamp(0, 5) };
    let energy_cost = legacy_cost(default_exertion).to_string();
    let _ = default_cost;

    match existing {
        Some((id, existing_exertion)) => {
            let selected_exertion = if is_sleep { 0 } else { exertion.unwrap_or(existing_exertion).clamp(0, 5) };
            let energy_cost = legacy_cost(selected_exertion).to_string();
            sqlx::query("UPDATE activity_log SET duration_hours = ?, energy_cost = ?, exertion = ? WHERE id = ?")
                .bind(duration_hours).bind(&energy_cost).bind(selected_exertion).bind(id)
                .execute(&*pool).await.map_err(|e| e.to_string())?;
        }
        None => {
            sqlx::query(
                "INSERT INTO activity_log (log_date, activity_type_id, duration_hours, energy_cost, exertion)
                 VALUES (?, ?, ?, ?, ?)")
                .bind(&log_date).bind(activity_type_id).bind(duration_hours).bind(&energy_cost).bind(default_exertion)
                .execute(&*pool).await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_activity_entry(pool: State<'_, SqlitePool>, id: i64) -> Result<(), String> {
    sqlx::query("DELETE FROM activity_log WHERE id = ?")
        .bind(id)
        .execute(&*pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ── 30-minute activity slots ──
//
// Each day has 48 half-hour slots (`slot_index` 0..47 = 00:00..23:30). Setting or
// clearing a slot updates `activity_slots` and rebuilds that day's rows in
// `activity_log` (0.5 h per slot) inside one transaction, so Pacing, weekly summaries,
// and load bars stay in sync while older days that predate slots remain untouched.

#[tauri::command]
pub async fn get_activity_slots_for_date(
    pool: State<'_, SqlitePool>,
    date: String,
) -> Result<Vec<ActivitySlot>, String> {
    sqlx::query_as::<_, ActivitySlot>(
        "SELECT log_date, slot_index, activity_type_id, exertion, applied_exertion, \
                secondary_type_id, physical_score, social_score, cognitive_score, sensory_score \
         FROM activity_slots WHERE log_date = ? ORDER BY slot_index",
    )
    .bind(&date)
    .fetch_all(&*pool)
    .await
    .map_err(|e| e.to_string())
}

/// Write one slot and rebuild the day's `activity_log` roll-up from all its slots.
/// `secondary_type_id` names an optional second activity in the same half hour and the
/// four `*_score` values are optional per-occurrence load overrides (0-5); NULL lets the
/// category scores apply. Returns the day's rebuilt log rows.
pub(crate) async fn write_activity_slot(
    pool: &SqlitePool,
    log_date: &str,
    slot_index: i64,
    activity_type_id: Option<i64>,
    exertion: Option<i64>,
    secondary_type_id: Option<i64>,
    physical_score: Option<i64>,
    social_score: Option<i64>,
    cognitive_score: Option<i64>,
    sensory_score: Option<i64>,
) -> Result<Vec<ActivityEntry>, String> {
    if !(0..48).contains(&slot_index) {
        return Err(format!("Invalid slot_index: {} (expected 0..47).", slot_index));
    }
    if let Some(value) = exertion {
        valid_exertion(value)?;
    }
    for (value, area) in [
        (physical_score, "Physical"),
        (social_score, "Social"),
        (cognitive_score, "Cognitive"),
        (sensory_score, "Sensory"),
    ] {
        if let Some(v) = value {
            valid_score(v, area)?;
        }
    }

    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;

    match activity_type_id {
        Some(tid) => {
            let type_info: Option<(String, i64)> = sqlx::query_as(
                "SELECT name, default_exertion FROM activity_types WHERE id = ?",
            )
            .bind(tid)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            let (type_name, default_exertion) = type_info.unwrap_or((String::new(), 3));
            let (stored_override, applied_exertion) = if is_sleep_name(&type_name) {
                (None, 0)
            } else {
                (exertion, exertion.unwrap_or(default_exertion))
            };
            // A second activity must exist and differ from the primary one.
            let secondary = match secondary_type_id {
                Some(sid) if sid == tid => None,
                Some(sid) => {
                    let found: Option<(i64,)> =
                        sqlx::query_as("SELECT id FROM activity_types WHERE id = ?")
                            .bind(sid)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(|e| e.to_string())?;
                    if found.is_none() {
                        return Err(format!("Secondary activity {} not found.", sid));
                    }
                    Some(sid)
                }
                None => None,
            };
            sqlx::query(
                "INSERT INTO activity_slots (log_date, slot_index, activity_type_id, exertion, applied_exertion,
                   secondary_type_id, physical_score, social_score, cognitive_score, sensory_score)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(log_date, slot_index) DO UPDATE SET
                   activity_type_id = excluded.activity_type_id,
                   exertion = excluded.exertion,
                   applied_exertion = excluded.applied_exertion,
                   secondary_type_id = excluded.secondary_type_id,
                   physical_score = excluded.physical_score,
                   social_score = excluded.social_score,
                   cognitive_score = excluded.cognitive_score,
                   sensory_score = excluded.sensory_score",
            )
            .bind(log_date)
            .bind(slot_index)
            .bind(tid)
            .bind(stored_override)
            .bind(applied_exertion)
            .bind(secondary)
            .bind(physical_score)
            .bind(social_score)
            .bind(cognitive_score)
            .bind(sensory_score)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
        None => {
            sqlx::query("DELETE FROM activity_slots WHERE log_date = ? AND slot_index = ?")
                .bind(log_date)
                .bind(slot_index)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
    }

    // Rebuild the day's rolled-up rows in `activity_log` from its slots (0.5 h each).
    // Secondary activity and per-slot score overrides are carried over so Pacing, the
    // weekly summary and the dashboard compute the same load as the Activity page.
    sqlx::query("DELETE FROM activity_log WHERE log_date = ?")
        .bind(log_date)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    sqlx::query(
        "INSERT INTO activity_log (log_date, activity_type_id, secondary_type_id, duration_hours, energy_cost, exertion,
           physical_score, social_score, cognitive_score, sensory_score)
         SELECT src.log_date,
                src.activity_type_id,
                src.secondary_type_id,
                COUNT(*) * 0.5,
                CASE WHEN src.exertion <= 2 THEN 'Low' WHEN src.exertion = 3 THEN 'Medium' ELSE 'High' END,
                src.exertion,
                src.physical_score, src.social_score, src.cognitive_score, src.sensory_score
         FROM (
           SELECT s.log_date, s.activity_type_id, s.secondary_type_id,
                  s.applied_exertion AS exertion,
                  s.physical_score, s.social_score, s.cognitive_score, s.sensory_score
           FROM activity_slots s
           JOIN activity_types at ON at.id = s.activity_type_id
           WHERE s.log_date = ?
         ) AS src
         GROUP BY src.log_date, src.activity_type_id, src.secondary_type_id, src.exertion,
                  src.physical_score, src.social_score, src.cognitive_score, src.sensory_score",
    )
    .bind(log_date)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    tx.commit().await.map_err(|e| e.to_string())?;

    sqlx::query_as::<_, ActivityEntry>(
        "SELECT * FROM activity_log WHERE log_date = ? ORDER BY duration_hours DESC",
    )
    .bind(log_date)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_activity_slot(
    pool: State<'_, SqlitePool>,
    log_date: String,
    slot_index: i64,
    activity_type_id: Option<i64>,
    exertion: Option<i64>,
    secondary_type_id: Option<i64>,
    physical_score: Option<i64>,
    social_score: Option<i64>,
    cognitive_score: Option<i64>,
    sensory_score: Option<i64>,
) -> Result<Vec<ActivityEntry>, String> {
    write_activity_slot(
        &pool,
        &log_date,
        slot_index,
        activity_type_id,
        exertion,
        secondary_type_id,
        physical_score,
        social_score,
        cognitive_score,
        sensory_score,
    )
    .await
}

// ── Intraday fatigue ratings (anchored to a 30-minute slot) ──

#[tauri::command]
pub async fn get_activity_fatigue_for_date(
    pool: State<'_, SqlitePool>,
    date: String,
) -> Result<Vec<ActivityFatigueRating>, String> {
    sqlx::query_as::<_, ActivityFatigueRating>(
        "SELECT log_date, slot_index, CAST(rating AS REAL) AS rating
         FROM activity_fatigue_ratings WHERE log_date = ? ORDER BY slot_index",
    )
    .bind(&date)
    .fetch_all(&*pool)
    .await
    .map_err(|e| e.to_string())
}

async fn write_activity_fatigue(
    pool: &SqlitePool,
    log_date: &str,
    slot_index: i64,
    rating: Option<f64>,
) -> Result<(), String> {
    if !(0..48).contains(&slot_index) {
        return Err(format!("Invalid slot_index: {} (expected 0..47).", slot_index));
    }
    match rating {
        Some(r) => {
            if !r.is_finite() || !(0.0..=10.0).contains(&r) {
                return Err("Fatigue rating must be between 0.0 and 10.0.".into());
            }
            let rounded = (r * 10.0).round() / 10.0;
            sqlx::query(
                "INSERT INTO activity_fatigue_ratings (log_date, slot_index, rating)
                 VALUES (?, ?, ?)
                 ON CONFLICT(log_date, slot_index) DO UPDATE SET rating = excluded.rating",
            )
            .bind(log_date)
            .bind(slot_index)
            .bind(rounded)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        None => {
            sqlx::query("DELETE FROM activity_fatigue_ratings WHERE log_date = ? AND slot_index = ?")
                .bind(log_date)
                .bind(slot_index)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn set_activity_fatigue_rating(
    pool: State<'_, SqlitePool>,
    log_date: String,
    slot_index: i64,
    rating: Option<f64>,
) -> Result<(), String> {
    write_activity_fatigue(&pool, &log_date, slot_index, rating).await
}
// ── Category & activity-type management ──
//
// Categories and types were seed-only until now: the migrations created them and nothing in
// the app could add, rename or retune one. These commands make both editable. Deletes are
// refused while anything still points at the row, so a category can never be orphaned and a
// logged day can never lose the activity it referenced.

/// Energy costs an activity type may default to — the factors applied in `pacing.rs`.

fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("Name cannot be empty.".into());
    }
    Ok(n.to_string())
}

/// The four load-area score arguments shared by category create/update.
fn valid_area_scores(scores: [i64; 4]) -> Result<[i64; 4], String> {
    let names = ["Physical", "Social", "Cognitive", "Sensory"];
    for (i, &v) in scores.iter().enumerate() {
        valid_score(v, names[i])?;
    }
    Ok(scores)
}

/// An activity type plus how many logged entries reference it, so the UI can show usage and
/// disable deletion of a type that is in use.
#[derive(Debug, serde::Serialize, sqlx::FromRow)]
pub struct ActivityTypeUsage {
    pub id: i64,
    pub name: String,
    pub category_id: i64,
    pub default_energy_cost: Option<String>,
    pub default_exertion: i64,
    pub archived: bool,
    pub entry_count: i64,
}

#[tauri::command]
pub async fn list_activity_types_with_usage(
    pool: State<'_, SqlitePool>,
) -> Result<Vec<ActivityTypeUsage>, String> {
    sqlx::query_as::<_, ActivityTypeUsage>(
        "SELECT at.id, at.name, at.category_id, at.default_energy_cost, at.default_exertion, at.archived, \
                CAST(COUNT(DISTINCT al.log_date) AS INTEGER) AS entry_count \
         FROM activity_types at \
         LEFT JOIN activity_log al ON al.activity_type_id = at.id OR al.secondary_type_id = at.id \
         GROUP BY at.id ORDER BY at.name",
    )
    .fetch_all(&*pool)
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_activity_category(
    pool: State<'_, SqlitePool>,
    name: String,
    physical_score: i64,
    social_score: i64,
    cognitive_score: i64,
    sensory_score: i64,
) -> Result<i64, String> {
    let name = clean_name(&name)?;
    let [physical_score, social_score, cognitive_score, sensory_score] =
        valid_area_scores([physical_score, social_score, cognitive_score, sensory_score])?;
    sqlx::query(
        "INSERT INTO activity_categories (name, physical_score, social_score, cognitive_score, sensory_score)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&name)
    .bind(physical_score)
    .bind(social_score)
    .bind(cognitive_score)
    .bind(sensory_score)
    .execute(&*pool)
    .await
    .map(|r| r.last_insert_rowid())
    .map_err(|e| if e.to_string().contains("UNIQUE") {
        format!("A category called '{}' already exists.", name)
    } else {
        e.to_string()
    })
}

#[tauri::command]
pub async fn update_activity_category(
    pool: State<'_, SqlitePool>,
    id: i64,
    name: String,
    physical_score: i64,
    social_score: i64,
    cognitive_score: i64,
    sensory_score: i64,
) -> Result<(), String> {
    let name = clean_name(&name)?;
    let [physical_score, social_score, cognitive_score, sensory_score] =
        valid_area_scores([physical_score, social_score, cognitive_score, sensory_score])?;
    sqlx::query(
        "UPDATE activity_categories SET name = ?, physical_score = ?, social_score = ?, \
         cognitive_score = ?, sensory_score = ? WHERE id = ?",
    )
    .bind(&name)
    .bind(physical_score)
    .bind(social_score)
    .bind(cognitive_score)
    .bind(sensory_score)
    .bind(id)
    .execute(&*pool)
    .await
    .map_err(|e| if e.to_string().contains("UNIQUE") {
        format!("A category called '{}' already exists.", name)
    } else {
        e.to_string()
    })?;
    Ok(())
}

/// Refused while any activity type still belongs to the category — deleting it would leave
/// those types pointing at a missing row, and every load figure that uses them would break.
#[tauri::command]
pub async fn delete_activity_category(pool: State<'_, SqlitePool>, id: i64) -> Result<(), String> {
    let used: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM activity_types WHERE category_id = ?")
        .bind(id)
        .fetch_one(&*pool).await.map_err(|e| e.to_string())?;
    if used.0 > 0 {
        return Err(format!(
            "{} {} still in this category. Move {} to another category first.",
            used.0,
            if used.0 == 1 { "activity is" } else { "activities are" },
            if used.0 == 1 { "it" } else { "them" },
        ));
    }
    sqlx::query("DELETE FROM activity_categories WHERE id = ?")
        .bind(id).execute(&*pool).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn create_activity_type(
    pool: State<'_, SqlitePool>,
    name: String,
    category_id: i64,
    default_exertion: i64,
) -> Result<i64, String> {
    let name = clean_name(&name)?;
    let default_exertion = if is_sleep_name(&name) { 0 } else { valid_exertion(default_exertion)? };
    let default_energy_cost = legacy_cost(default_exertion);
    sqlx::query("INSERT INTO activity_types (name, category_id, default_energy_cost, default_exertion) VALUES (?, ?, ?, ?)")
        .bind(&name).bind(category_id).bind(default_energy_cost).bind(default_exertion)
        .execute(&*pool)
        .await
        .map(|r| r.last_insert_rowid())
        .map_err(|e| if e.to_string().contains("UNIQUE") {
            format!("An activity called '{}' already exists.", name)
        } else {
            e.to_string()
        })
}

/// Editing the default exertion here changes the DEFAULT applied to future entries. Days already
/// logged keep the value stored on their `activity_log` rows, so history doesn't shift under you.
#[tauri::command]
pub async fn update_activity_type(
    pool: State<'_, SqlitePool>,
    id: i64,
    name: String,
    category_id: i64,
    default_exertion: i64,
) -> Result<(), String> {
    let name = clean_name(&name)?;
    let default_exertion = if is_sleep_name(&name) { 0 } else { valid_exertion(default_exertion)? };
    let default_energy_cost = legacy_cost(default_exertion);
    sqlx::query("UPDATE activity_types SET name = ?, category_id = ?, default_energy_cost = ?, default_exertion = ? WHERE id = ?")
        .bind(&name).bind(category_id).bind(default_energy_cost).bind(default_exertion).bind(id)
        .execute(&*pool)
        .await
        .map_err(|e| if e.to_string().contains("UNIQUE") {
            format!("An activity called '{}' already exists.", name)
        } else {
            e.to_string()
        })?;
    Ok(())
}

/// Hide an obsolete activity from new daily slot pickers while preserving all historical data.
#[tauri::command]
pub async fn set_activity_type_archived(
    pool: State<'_, SqlitePool>,
    id: i64,
    archived: bool,
) -> Result<(), String> {
    sqlx::query("UPDATE activity_types SET archived = ? WHERE id = ?")
        .bind(archived)
        .bind(id)
        .execute(&*pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Refused while any day has this activity logged, so deleting from the manage panel can
/// never silently erase entries out of the history.
#[tauri::command]
pub async fn delete_activity_type(pool: State<'_, SqlitePool>, id: i64) -> Result<(), String> {
    let used: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM (
           SELECT log_date FROM activity_log WHERE activity_type_id = ? OR secondary_type_id = ?
           UNION
           SELECT log_date FROM activity_slots WHERE activity_type_id = ? OR secondary_type_id = ?
         )",
    )
        .bind(id).bind(id).bind(id).bind(id)
        .fetch_one(&*pool).await.map_err(|e| e.to_string())?;
    if used.0 > 0 {
        return Err(format!(
            "This activity is logged on {} {}. Clear those entries first if you really want it gone.",
            used.0,
            if used.0 == 1 { "day" } else { "days" },
        ));
    }
    sqlx::query("DELETE FROM activity_types WHERE id = ?")
        .bind(id).execute(&*pool).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn slots_sync_half_hour_totals_into_activity_log() {
        let pool = pool().await;
        let walking: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Walking'")
            .fetch_one(&pool).await.unwrap();
        let phone: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Phone'")
            .fetch_one(&pool).await.unwrap();

        // Older day with total-only activity_log should stay untouched.
        sqlx::query("INSERT INTO activity_log (log_date, activity_type_id, duration_hours, energy_cost, exertion) VALUES ('2026-10-01', ?, 2.0, 'High', 5)")
            .bind(walking.0).execute(&pool).await.unwrap();

        // Log 3 slots of Walking (1.5 h) and 1 slot of Phone (0.5 h) on 2026-10-02.
        write_activity_slot(&pool, "2026-10-02", 12, Some(walking.0), None, None, None, None, None, None).await.unwrap();
        write_activity_slot(&pool, "2026-10-02", 13, Some(walking.0), None, None, None, None, None, None).await.unwrap();
        write_activity_slot(&pool, "2026-10-02", 14, Some(walking.0), None, None, None, None, None, None).await.unwrap();
        let entries = write_activity_slot(&pool, "2026-10-02", 15, Some(phone.0), None, None, None, None, None, None).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].activity_type_id, walking.0);
        assert!((entries[0].duration_hours - 1.5).abs() < 1e-9);
        assert_eq!(entries[0].energy_cost.as_deref(), Some("High"));
        assert_eq!(entries[1].activity_type_id, phone.0);
        assert!((entries[1].duration_hours - 0.5).abs() < 1e-9);
        assert_eq!(entries[1].energy_cost.as_deref(), Some("Low"));

        // Reassign slot 14 from Walking to Phone -> 1.0 h each.
        let entries = write_activity_slot(&pool, "2026-10-02", 14, Some(phone.0), None, None, None, None, None, None).await.unwrap();
        let by_id = |id: i64| entries.iter().find(|e| e.activity_type_id == id).unwrap().duration_hours;
        assert!((by_id(walking.0) - 1.0).abs() < 1e-9);
        assert!((by_id(phone.0) - 1.0).abs() < 1e-9);

        // Clearing all slots removes that day's activity_log rows while leaving 2026-10-01 intact.
        for s in [12, 13, 14, 15] {
            write_activity_slot(&pool, "2026-10-02", s, None, None, None, None, None, None, None).await.unwrap();
        }
        let remaining: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM activity_log WHERE log_date = '2026-10-02'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(remaining.0, 0);
        let older: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM activity_log WHERE log_date = '2026-10-01'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(older.0, 1);
    }

    #[tokio::test]
    async fn slot_exertion_overrides_default_and_splits_rollup() {
        let pool = pool().await;
        let walking: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Walking'")
            .fetch_one(&pool).await.unwrap();

        write_activity_slot(&pool, "2026-10-03", 12, Some(walking.0), None, None, None, None, None, None).await.unwrap();
        let entries = write_activity_slot(&pool, "2026-10-03", 13, Some(walking.0), Some(2), None, None, None, None, None).await.unwrap();

        assert_eq!(entries.len(), 2);
        let default_row = entries.iter().find(|e| e.exertion == 5).unwrap();
        let override_row = entries.iter().find(|e| e.exertion == 2).unwrap();
        assert!((default_row.duration_hours - 0.5).abs() < 1e-9);
        assert!((override_row.duration_hours - 0.5).abs() < 1e-9);
        assert_eq!(default_row.energy_cost.as_deref(), Some("High"));
        assert_eq!(override_row.energy_cost.as_deref(), Some("Low"));
    }

    #[tokio::test]
    async fn rejects_out_of_range_slot_index() {
        let pool = pool().await;
        assert!(write_activity_slot(&pool, "2026-10-02", -1, None, None, None, None, None, None, None).await.is_err());
        assert!(write_activity_slot(&pool, "2026-10-02", 48, None, None, None, None, None, None, None).await.is_err());
    }

    #[tokio::test]
    async fn saves_updates_and_deletes_intraday_fatigue_ratings() {
        let pool = pool().await;
        write_activity_fatigue(&pool, "2026-10-02", 18, Some(6.5)).await.unwrap();
        write_activity_fatigue(&pool, "2026-10-02", 28, Some(8.24)).await.unwrap();
        assert!(write_activity_fatigue(&pool, "2026-10-02", 18, Some(10.5)).await.is_err());
        assert!(write_activity_fatigue(&pool, "2026-10-02", 18, Some(-0.1)).await.is_err());

        let rows: Vec<ActivityFatigueRating> = sqlx::query_as(
            "SELECT log_date, slot_index, CAST(rating AS REAL) AS rating FROM activity_fatigue_ratings ORDER BY slot_index",
        )
        .fetch_all(&pool).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert!((rows[0].rating - 6.5).abs() < 1e-9);
        assert!((rows[1].rating - 8.2).abs() < 1e-9);

        write_activity_fatigue(&pool, "2026-10-02", 18, None).await.unwrap();
        let remaining: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM activity_fatigue_ratings")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(remaining.0, 1);
    }

    #[tokio::test]
    async fn sleep_activity_uses_zero_exertion_and_adds_zero_load() {
        let pool = pool().await;
        let sleep: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Sleep'")
            .fetch_one(&pool).await.unwrap();
        // Move Sleep temporarily into a high-score category to verify Sleep adds 0 load
        // regardless of the category's area scores (exertion 0 -> factor 0).
        let movement: (i64,) = sqlx::query_as("SELECT id FROM activity_categories WHERE name = 'Movement & outdoors'")
            .fetch_one(&pool).await.unwrap();
        sqlx::query("UPDATE activity_types SET category_id = ? WHERE id = ?")
            .bind(movement.0).bind(sleep.0).execute(&pool).await.unwrap();

        let entries = write_activity_slot(&pool, "2026-10-04", 0, Some(sleep.0), Some(4), None, None, None, None, None).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].exertion, 0);

        let load_sql = format!(
            "SELECT CAST(COALESCE(SUM({load}), 0) AS REAL)
             FROM activity_log al
             JOIN activity_types at ON al.activity_type_id = at.id
             JOIN activity_categories ac ON at.category_id = ac.id
             {secondary}
             WHERE al.log_date = '2026-10-04'",
            load = crate::commands::pacing::load_expr(),
            secondary = crate::commands::pacing::SECONDARY_JOINS
        );
        let load: (f64,) = sqlx::query_as(&load_sql).fetch_one(&pool).await.unwrap();
        assert!(load.0.abs() < 1e-9, "Sleep load should be 0, got {}", load.0);
    }

    #[tokio::test]
    async fn archive_toggles_without_losing_logged_history() {
        let pool = pool().await;
        let walking: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Walking'")
            .fetch_one(&pool).await.unwrap();
        write_activity_slot(&pool, "2026-10-05", 12, Some(walking.0), None, None, None, None, None, None).await.unwrap();

        sqlx::query("UPDATE activity_types SET archived = 1 WHERE id = ?")
            .bind(walking.0).execute(&pool).await.unwrap();

        let archived: (bool,) = sqlx::query_as("SELECT archived FROM activity_types WHERE id = ?")
            .bind(walking.0).fetch_one(&pool).await.unwrap();
        assert!(archived.0);

        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM activity_log WHERE activity_type_id = ? AND log_date = '2026-10-05'")
            .bind(walking.0).fetch_one(&pool).await.unwrap();
        assert_eq!(count.0, 1);
    }
}
