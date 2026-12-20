//! Pacing — descriptive activity/exertion history.
//!
//! This module replaces the old PEM risk model (`commands/pem.rs`), which predicted a
//! next-day fatigue score and a Low/Medium/High risk band. Migration
//! 20240622_retire_pem_predictions.sql records the measurements that retired it: over
//! 102 consecutive-day pairs the prediction scored RMSE 1.88 against actual next-day
//! fatigue while a constant scored 1.90, and every exertion input was uncorrelated with
//! the next day (|r| <= 0.10). Nothing here predicts forward — these commands only
//! report what was logged.
//!
//! "Load" has one definition, kept in step with `src/lib/load.ts`:
//!   per area (physical / social / cognitive / sensory),
//!   load_area = duration_hours x area-score factor x exertion factor
//!   total     = physical + social + cognitive + sensory
//! The factor curve is the same 1-5 table for both: 0 -> 0.0, 1 -> 0.5, 2 -> 0.7,
//! 3 -> 1.0, 4 -> 1.5, 5 -> 2.0. Area scores come from the activity's category; a log
//! row with `secondary_type_id` takes the higher of the primary and secondary category
//! scores per area (both happen in the same time block, so the hour isn't counted
//! twice), and an explicit row-level `*_score` overrides that for the one occurrence.
//! NULL overrides follow the category scores, so retuning a category recomputes all
//! non-overridden history.

use serde::Serialize;
use sqlx::SqlitePool;
use tauri::State;

/// Exertion falls back to the activity type's default when an entry has none (older
/// rows predate the auto-fill). Sleep always resolves to 0 (off the 1-5 scale).
pub(crate) const EFFECTIVE_EXERTION_EXPR: &str = "CASE WHEN LOWER(TRIM(at.name)) = 'sleep' THEN 0 \
     ELSE COALESCE(al.exertion, at.default_exertion, \
       CASE LOWER(COALESCE(al.energy_cost, at.default_energy_cost, 'Medium')) \
         WHEN 'low' THEN 2 WHEN 'high' THEN 5 ELSE 3 END) END";

/// The 1-5 factor curve shared by exertion and area scores (0 = none, no load).
fn factor(expr: &str) -> String {
    format!(
        "CASE {expr} WHEN 0 THEN 0.0 WHEN 1 THEN 0.5 WHEN 2 THEN 0.7 WHEN 3 THEN 1.0 \
         WHEN 4 THEN 1.5 WHEN 5 THEN 2.0 ELSE 1.0 END"
    )
}

/// The four load areas, in display order.
pub(crate) const AREAS: [&str; 4] = ["physical", "social", "cognitive", "sensory"];

/// Effective score of one area on an `activity_log` row: the per-occurrence override if
/// present, else the higher of the primary and secondary activities' category scores.
fn area_score_expr(area: &str) -> String {
    format!("COALESCE(al.{a}_score, MAX(ac.{a}_score, COALESCE(ac2.{a}_score, 0)))", a = area)
}

/// Load contributed in one area by an `activity_log` row. Requires the aliases `al`
/// (log), `at`/`ac` (primary type/category) and `at2`/`ac2` (secondary, LEFT JOINed).
pub(crate) fn area_load_expr(area: &str) -> String {
    format!(
        "al.duration_hours * {} * {}",
        factor(EFFECTIVE_EXERTION_EXPR),
        factor(&area_score_expr(area))
    )
}

/// Total load of an `activity_log` row — the sum of the four areas.
pub(crate) fn load_expr() -> String {
    let parts: Vec<String> = AREAS.iter().map(|a| area_load_expr(a)).collect();
    format!("({})", parts.join(" + "))
}

/// Joins a log row to its optional secondary activity's category. Spread after the
/// primary joins in every query that uses the load expressions.
pub(crate) const SECONDARY_JOINS: &str = "LEFT JOIN activity_types at2 ON at2.id = al.secondary_type_id \
     LEFT JOIN activity_categories ac2 ON ac2.id = at2.category_id";

/// One day's logged activity, rolled up. Purely descriptive.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct DailyLoad {
    pub log_date: String,
    pub physical_load: f64,
    pub social_load: f64,
    pub cognitive_load: f64,
    pub sensory_load: f64,
    pub total_load: f64,
    pub total_hours: f64,
    pub high_energy_hours: f64,
}

/// One (day, activity type) pair — the grain the activity chart buckets into weeks or
/// months, and groups by either category or individual activity. Hours belong to the
/// primary activity; a secondary activity only contributes to load.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ActivityHistoryRow {
    pub log_date: String,
    pub category: String,
    pub activity_type: String,
    pub energy_cost: Option<String>,
    pub exertion: i64,
    pub hours: f64,
    pub load: f64,
}

/// Per-day activity load per area for every day with logged activity, oldest first.
/// `from` is an inclusive `YYYY-MM-DD` bound; omit it for the full history.
#[tauri::command]
pub async fn get_daily_loads(
    pool: State<'_, SqlitePool>,
    from: Option<String>,
) -> Result<Vec<DailyLoad>, String> {
    let sql = format!(
        "SELECT al.log_date, \
           CAST(COALESCE(SUM({phys}), 0) AS REAL) AS physical_load, \
           CAST(COALESCE(SUM({soc}), 0) AS REAL) AS social_load, \
           CAST(COALESCE(SUM({cog}), 0) AS REAL) AS cognitive_load, \
           CAST(COALESCE(SUM({sens}), 0) AS REAL) AS sensory_load, \
           CAST(COALESCE(SUM({load}), 0) AS REAL) AS total_load, \
           CAST(COALESCE(SUM(al.duration_hours), 0) AS REAL) AS total_hours, \
           CAST(COALESCE(SUM(CASE WHEN {eff} >= 4 THEN al.duration_hours END), 0) AS REAL) AS high_energy_hours \
         FROM activity_log al \
         JOIN activity_types at ON al.activity_type_id = at.id \
         JOIN activity_categories ac ON at.category_id = ac.id \
         {secondary} \
         WHERE al.log_date >= ? \
         GROUP BY al.log_date ORDER BY al.log_date",
        phys = area_load_expr("physical"),
        soc = area_load_expr("social"),
        cog = area_load_expr("cognitive"),
        sens = area_load_expr("sensory"),
        load = load_expr(),
        eff = EFFECTIVE_EXERTION_EXPR,
        secondary = SECONDARY_JOINS
    );
    sqlx::query_as::<_, DailyLoad>(&sql)
        .bind(from.unwrap_or_default())
        .fetch_all(&*pool)
        .await
        .map_err(|e| e.to_string())
}

/// Every logged activity by day and type, oldest first — the feed for the activity
/// chart. ~900 rows over the full history, so it is fetched whole and bucketed
/// client-side rather than paged.
#[tauri::command]
pub async fn get_activity_history(
    pool: State<'_, SqlitePool>,
    from: Option<String>,
) -> Result<Vec<ActivityHistoryRow>, String> {
    let sql = format!(
        "SELECT al.log_date, ac.name AS category, at.name AS activity_type, \
           COALESCE(al.energy_cost, at.default_energy_cost) AS energy_cost, \
           CAST({eff} AS INTEGER) AS exertion, \
           CAST(SUM(al.duration_hours) AS REAL) AS hours, \
           CAST(SUM({load}) AS REAL) AS load \
         FROM activity_log al \
         JOIN activity_types at ON al.activity_type_id = at.id \
         JOIN activity_categories ac ON at.category_id = ac.id \
         {secondary} \
         WHERE al.log_date >= ? \
         GROUP BY al.log_date, ac.name, at.name, {eff} \
         ORDER BY al.log_date",
        secondary = SECONDARY_JOINS,
        load = load_expr(),
        eff = EFFECTIVE_EXERTION_EXPR
    );
    sqlx::query_as::<_, ActivityHistoryRow>(&sql)
        .bind(from.unwrap_or_default())
        .fetch_all(&*pool)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::activity::write_activity_slot;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    fn area_totals_sql(date: &str) -> String {
        format!(
            "SELECT CAST(SUM({p}) AS REAL), CAST(SUM({s}) AS REAL), CAST(SUM({c}) AS REAL), \
                    CAST(SUM({se}) AS REAL), CAST(SUM({t}) AS REAL) \
             FROM activity_log al \
             JOIN activity_types at ON al.activity_type_id = at.id \
             JOIN activity_categories ac ON at.category_id = ac.id \
             {secondary} WHERE al.log_date = '{}'",
            date,
            p = area_load_expr("physical"),
            s = area_load_expr("social"),
            c = area_load_expr("cognitive"),
            se = area_load_expr("sensory"),
            t = load_expr(),
            secondary = SECONDARY_JOINS
        )
    }

    #[tokio::test]
    async fn load_uses_category_scores_per_area_and_secondary_takes_the_higher() {
        let pool = pool().await;
        let walking: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Walking'")
            .fetch_one(&pool).await.unwrap();
        let visitors: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Visitors Over'")
            .fetch_one(&pool).await.unwrap();

        // Movement & outdoors (4/1/0/1) with exertion 3 (factor 1.0), one 30-min slot.
        write_activity_slot(&pool, "2026-10-10", 12, Some(walking.0), Some(3), None, None, None, None, None)
            .await.unwrap();
        let day: (f64, f64, f64, f64, f64) = sqlx::query_as(&area_totals_sql("2026-10-10")).fetch_one(&pool).await.unwrap();
        // 0.5 h x 1.0 exertion: phys 1.5 (score 4), social 0.5 (score 1), cognitive 0,
        // sensory 0.5 (score 1), each x 0.5 h, so 0.75 / 0.25 / 0 / 0.25; total 1.25.
        assert!((day.0 - 0.75).abs() < 1e-9, "phys {}", day.0);
        assert!((day.1 - 0.25).abs() < 1e-9, "soc {}", day.1);
        assert!(day.2.abs() < 1e-9, "cog {}", day.2);
        assert!((day.3 - 0.25).abs() < 1e-9, "sens {}", day.3);
        assert!((day.4 - 1.25).abs() < 1e-9, "total {}", day.4);

        // Slot 13: same primary + Visitors Over (1/4/1/2) as secondary -> max per area
        // becomes 4/4/1/2 (factors 1.5/1.5/0.5/0.7), x 0.5 h = 0.75/0.75/0.25/0.35.
        write_activity_slot(&pool, "2026-10-10", 13, Some(walking.0), Some(3), Some(visitors.0), None, None, None, None)
            .await.unwrap();
        let day: (f64, f64, f64, f64, f64) = sqlx::query_as(&area_totals_sql("2026-10-10")).fetch_one(&pool).await.unwrap();
        assert!((day.0 - 1.5).abs() < 1e-9, "phys {}", day.0);
        assert!((day.1 - 1.0).abs() < 1e-9, "soc {}", day.1);
        assert!((day.2 - 0.25).abs() < 1e-9, "cog {}", day.2);
        assert!((day.3 - 0.6).abs() < 1e-9, "sens {}", day.3);
    }

    #[tokio::test]
    async fn per_slot_score_override_replaces_the_combined_scores() {
        let pool = pool().await;
        let tv: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Watching TV'")
            .fetch_one(&pool).await.unwrap();
        let family: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Playing with Augie'")
            .fetch_one(&pool).await.unwrap();
        // Screen & media (0/0/2/3) + Care & family (2/3/2/1) = 2/3/2/3; override social to 5.
        // Exertion 1 -> factor 0.5; 0.5 h.
        write_activity_slot(&pool, "2026-10-11", 12, Some(tv.0), Some(1), Some(family.0), None, Some(5), None, None)
            .await.unwrap();
        let sql = format!(
            "SELECT CAST(SUM({s}) AS REAL), CAST(SUM({p}) AS REAL), CAST(SUM({se}) AS REAL) \
             FROM activity_log al \
             JOIN activity_types at ON al.activity_type_id = at.id \
             JOIN activity_categories ac ON at.category_id = ac.id \
             {secondary} WHERE al.log_date = '2026-10-11'",
            s = area_load_expr("social"),
            p = area_load_expr("physical"),
            se = area_load_expr("sensory"),
            secondary = SECONDARY_JOINS
        );
        let (soc, phys, sens): (f64, f64, f64) = sqlx::query_as(&sql).fetch_one(&pool).await.unwrap();
        // social 5 -> 2.0 => 0.5; physical 2 -> 0.7 => 0.175; sensory 3 -> 1.0 => 0.25.
        assert!((soc - 0.5).abs() < 1e-9, "soc {}", soc);
        assert!((phys - 0.175).abs() < 1e-9, "phys {}", phys);
        assert!((sens - 0.25).abs() < 1e-9, "sens {}", sens);
    }
}
