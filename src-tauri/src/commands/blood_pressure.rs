use crate::models::BloodPressure;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::{BTreeMap, HashSet};
use tauri::State;

#[derive(Serialize, sqlx::FromRow)]
pub struct BpDailyAvg {
    pub log_date: String,
    pub avg_systolic: Option<f64>,
    pub avg_diastolic: Option<f64>,
}

/// Daily-averaged blood pressure over the last `days` days, oldest first — the
/// dashboard's short BP history. Calibration-adjusted like the Cardio chart.
#[tauri::command]
pub async fn get_bp_history(
    pool: State<'_, SqlitePool>,
    days: i64,
) -> Result<Vec<BpDailyAvg>, String> {
    let series = load_bp_series(&pool).await?;
    let cutoff = (chrono::Local::now().date_naive() - chrono::Duration::days(days.max(0)))
        .format("%Y-%m-%d")
        .to_string();
    Ok(daily_means(&series.adjusted, &cutoff)
        .into_iter()
        .map(|(log_date, sys, dia)| BpDailyAvg {
            log_date,
            avg_systolic: Some(sys),
            avg_diastolic: Some(dia),
        })
        .collect())
}

/// Mean systolic / diastolic per day for readings on or after `from`, oldest first.
fn daily_means(readings: &[BpPoint], from: &str) -> Vec<(String, f64, f64)> {
    let mut by_day: BTreeMap<&str, (f64, f64, f64)> = BTreeMap::new();
    for r in readings.iter().filter(|r| r.log_date.as_str() >= from) {
        let e = by_day.entry(r.log_date.as_str()).or_insert((0.0, 0.0, 0.0));
        e.0 += r.systolic;
        e.1 += r.diastolic;
        e.2 += 1.0;
    }
    by_day
        .into_iter()
        .map(|(d, (s, di, n))| (d.to_string(), s / n, di / n))
        .collect()
}

// ── Calibration adjustment ──
//
// The watch doesn't measure BP absolutely: it is recalibrated against a cuff every ~30
// days, and each recalibration shifts the level of its later readings. A cuff reading is
// a measurement in its own right (the reference), so only `source = 'watch'` readings
// are adjusted. Display/analysis only — the stored readings are never changed.
//
// Model, fit separately for systolic and diastolic by Huber-robust least squares:
//   - A smooth curve T(t) is the true BP (piecewise-linear spline, a knot every 30 days,
//     second differences penalised). A gradual change stays in T; a level jump at a
//     calibration can't be fitted by a smooth curve cheaply, so it lands in the bias.
//   - A watch reading is T(t) + bias_p, where p is the calibration period it falls in.
//     Cuff readings are T(t). The adjusted watch reading is raw − bias_p.
//   - Cuff readings anchor the absolute level and get 5x the weight of a watch day, so a
//     single cuff reading isn't outvoted by weeks of watch readings. Readings recorded at
//     a calibration (the cuff it was calibrated to, and the watch reading just before) are
//     fed in as observations too, which measures that calibration's step directly rather
//     than inferring it from the surrounding series.
//   - Watch rows that exactly duplicate a cuff reading on the same date are exported copies
//     of the cuff entry (Samsung Health carries the cuff readings entered for calibration);
//     they are dropped from the analysis series so the same measurement isn't counted
//     twice and isn't adjusted as a watch reading.
//   - With no cuff readings at all there is no absolute anchor: the biases are centred on
//     their reading-weighted mean, so the overall watch mean is preserved (the previous
//     level-shift behaviour).
//
// Limits: if a real BP change happens exactly at a calibration, it is indistinguishable
// from calibration error unless cuff/watch readings were recorded at that calibration.
// Trends within a period are kept.

const KNOT_SPACING_DAYS: f64 = 30.0;
const SMOOTH_PENALTY: f64 = 10.0;
const CUFF_WEIGHT: f64 = 5.0;
const HUBER_K: f64 = 1.345;
const ROBUST_ITERS: usize = 8;
const GAUGE_PENALTY: f64 = 1e6;
const RIDGE: f64 = 1e-8;
const WATCH: &str = "watch";

/// One calibration event: when it happened, plus (when recorded) the cuff reading the
/// watch was calibrated against and the watch's own reading just before.
#[derive(Debug, Clone)]
pub struct Calibration {
    pub stamp: String,
    pub cuff_sys: Option<f64>,
    pub cuff_dia: Option<f64>,
    pub watch_sys: Option<f64>,
    pub watch_dia: Option<f64>,
}

/// One reading. `systolic`/`diastolic` are REAL so an adjusted copy can carry fractions.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct BpPoint {
    pub log_date: String,
    pub time_taken: Option<String>,
    pub systolic: f64,
    pub diastolic: f64,
    pub source: Option<String>,
}

/// One calibration period and what was added to its watch readings (mmHg).
#[derive(Debug, Serialize)]
pub struct BpPeriod {
    /// Date of the calibration that opened the period; None before the first one.
    pub from: Option<String>,
    pub sys: f64,
    pub dia: f64,
    /// Days with watch readings in this period.
    pub days: i64,
}

#[derive(Debug, Serialize)]
pub struct BpSeries {
    /// Every reading as measured, oldest first (duplicate exported cuff rows dropped).
    pub raw: Vec<BpPoint>,
    /// The same readings with the watch ones adjusted for calibration.
    pub adjusted: Vec<BpPoint>,
    pub periods: Vec<BpPeriod>,
}

/// One observation of the model: a watch day mean (with its period) or a cuff reading.
#[derive(Debug, Clone)]
struct Obs {
    /// Days since the earliest observation.
    t: f64,
    /// Calibration period index; ignored for cuff readings.
    period: usize,
    sys: f64,
    dia: f64,
    cuff: bool,
}

fn stamp(date: &str, time: Option<&str>) -> String {
    format!("{} {}", date, time.unwrap_or("00:00"))
}

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.total_cmp(b));
    let m = xs.len() / 2;
    if xs.len() % 2 == 1 { xs[m] } else { (xs[m - 1] + xs[m]) / 2.0 }
}

/// Days since 1970-01-01 for the date part of a stamp (None if it won't parse).
fn day_index(date: &str) -> Option<i64> {
    let d = chrono::NaiveDate::parse_from_str(date.get(..10)?, "%Y-%m-%d").ok()?;
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    Some(d.signed_duration_since(epoch).num_days())
}

/// Time of day as a fraction of a day, from the "HH:MM" part of a stamp.
fn time_fraction(stamp: &str) -> f64 {
    let t = stamp.get(11..16).unwrap_or("");
    match (
        t.get(0..2).and_then(|s| s.parse::<f64>().ok()),
        t.get(3..5).and_then(|s| s.parse::<f64>().ok()),
    ) {
        (Some(h), Some(m)) => (h * 60.0 + m) / 1440.0,
        _ => 0.0,
    }
}

/// Knots every KNOT_SPACING_DAYS covering [0, span].
fn knots_for(span: f64) -> Vec<f64> {
    let mut knots = vec![0.0];
    while *knots.last().unwrap() < span {
        knots.push(knots.last().unwrap() + KNOT_SPACING_DAYS);
    }
    knots
}

/// Piecewise-linear hat basis at `t` (linear extrapolation at the ends).
fn basis(t: f64, knots: &[f64]) -> Vec<f64> {
    let mut b = vec![0.0; knots.len()];
    if knots.len() == 1 {
        b[0] = 1.0;
        return b;
    }
    let last = knots.len() - 1;
    if t <= knots[0] {
        b[0] = 1.0;
        return b;
    }
    if t >= knots[last] {
        let w = (t - knots[last - 1]) / (knots[last] - knots[last - 1]);
        b[last] = w;
        b[last - 1] = 1.0 - w;
        return b;
    }
    for i in 0..last {
        if t >= knots[i] && t <= knots[i + 1] {
            let w = (t - knots[i]) / (knots[i + 1] - knots[i]);
            b[i] = 1.0 - w;
            b[i + 1] = w;
            break;
        }
    }
    b
}

/// Gaussian elimination with partial pivoting for one right-hand side.
fn solve_dense(mut a: Vec<Vec<f64>>, rhs: &[f64]) -> Vec<f64> {
    let n = rhs.len();
    let mut b = rhs.to_vec();
    for col in 0..n {
        let mut piv = col;
        for r in (col + 1)..n {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-12 {
            continue;
        }
        if piv != col {
            a.swap(col, piv);
            b.swap(col, piv);
        }
        let diag = a[col][col];
        for r in (col + 1)..n {
            let f = a[r][col] / diag;
            if f == 0.0 {
                continue;
            }
            for c in col..n {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for col in (0..n).rev() {
        if a[col][col].abs() < 1e-12 {
            continue;
        }
        let mut s = b[col];
        for c in (col + 1)..n {
            s -= a[col][c] * x[c];
        }
        x[col] = s / a[col][col];
    }
    x
}

/// Fit the smooth true curve and the per-period watch biases, returning the correction
/// added to each period's watch readings (`-bias`).
fn fit_bias(
    obs: &[Obs],
    periods: usize,
    counts: &[usize],
    span: f64,
    has_cuff: bool,
) -> (Vec<f64>, Vec<f64>) {
    if obs.is_empty() || periods == 0 {
        return (vec![0.0; periods], vec![0.0; periods]);
    }
    let knots = knots_for(span);
    let k = knots.len();
    let nt = k + periods;
    let base: Vec<f64> = obs.iter().map(|o| if o.cuff { CUFF_WEIGHT } else { 1.0 }).collect();
    let mut weights = base.clone();
    let mut coef_s = vec![0.0; nt];
    let mut coef_d = vec![0.0; nt];

    for it in 0..=ROBUST_ITERS {
        let mut ata = vec![vec![0.0f64; nt]; nt];
        let mut aty_s = vec![0.0f64; nt];
        let mut aty_d = vec![0.0f64; nt];
        for (o, w) in obs.iter().zip(&weights) {
            let b = basis(o.t, &knots);
            let mut xs: Vec<(usize, f64)> = Vec::with_capacity(4);
            for (a, v) in b.iter().enumerate() {
                if *v != 0.0 {
                    xs.push((a, *v));
                }
            }
            if !o.cuff {
                xs.push((k + o.period, 1.0));
            }
            for &(a, va) in &xs {
                for &(c, vc) in &xs {
                    ata[a][c] += w * va * vc;
                }
                aty_s[a] += w * va * o.sys;
                aty_d[a] += w * va * o.dia;
            }
        }
        // Smoothness: penalise the spline's second differences.
        for i in 0..k.saturating_sub(2) {
            let p = [(i, 1.0), (i + 1, -2.0), (i + 2, 1.0)];
            for &(a, va) in &p {
                for &(b, vb) in &p {
                    ata[a][b] += SMOOTH_PENALTY * va * vb;
                }
            }
        }
        // Without cuff readings the level is free: pin the reading-weighted mean of the
        // biases to zero so the watch series keeps its overall average.
        if !has_cuff {
            let total = counts.iter().sum::<usize>().max(1) as f64;
            let g: Vec<f64> = counts.iter().map(|c| *c as f64 / total).collect();
            for a in 0..periods {
                for b in 0..periods {
                    ata[k + a][k + b] += GAUGE_PENALTY * g[a] * g[b];
                }
            }
        }
        for a in 0..nt {
            ata[a][a] += RIDGE;
        }

        coef_s = solve_dense(ata.clone(), &aty_s);
        coef_d = solve_dense(ata, &aty_d);
        if it == ROBUST_ITERS {
            break;
        }

        // Huber reweighting, scaled by the median absolute residual per channel.
        let res: Vec<(f64, f64)> = obs
            .iter()
            .map(|o| {
                let b = basis(o.t, &knots);
                let mut ps = 0.0;
                let mut pd = 0.0;
                for (a, v) in b.iter().enumerate() {
                    ps += v * coef_s[a];
                    pd += v * coef_d[a];
                }
                if !o.cuff {
                    ps += coef_s[k + o.period];
                    pd += coef_d[k + o.period];
                }
                (o.sys - ps, o.dia - pd)
            })
            .collect();
        let sigma_s = (1.4826 * median(res.iter().map(|r| r.0.abs()).collect())).max(0.5);
        let sigma_d = (1.4826 * median(res.iter().map(|r| r.1.abs()).collect())).max(0.5);
        let mut max_change = 0.0f64;
        for (i, (rs, rd)) in res.iter().enumerate() {
            let z = (rs.abs() / (HUBER_K * sigma_s)).max(rd.abs() / (HUBER_K * sigma_d));
            let hw = if z > 1.0 { 1.0 / z } else { 1.0 };
            let w = base[i] * hw;
            max_change = max_change.max((w - weights[i]).abs());
            weights[i] = w;
        }
        if max_change < 1e-4 {
            break;
        }
    }

    let mut add_s: Vec<f64> = (0..periods).map(|p| -coef_s[k + p]).collect();
    let mut add_d: Vec<f64> = (0..periods).map(|p| -coef_d[k + p]).collect();
    if !has_cuff {
        let total = counts.iter().sum::<usize>().max(1) as f64;
        let cs: f64 = (0..periods).map(|p| add_s[p] * counts[p] as f64).sum::<f64>() / total;
        let cd: f64 = (0..periods).map(|p| add_d[p] * counts[p] as f64).sum::<f64>() / total;
        for p in 0..periods {
            add_s[p] -= cs;
            add_d[p] -= cd;
        }
    }
    (add_s, add_d)
}

/// Drop watch rows that exactly duplicate a cuff reading on the same date. The Health
/// Sync BP export carries the cuff readings entered for calibration as well as the
/// watch's own readings; without this they'd be counted twice and treated as watch rows.
fn drop_duplicate_cuff_rows(readings: &mut Vec<BpPoint>) {
    let key = |r: &BpPoint| (r.log_date.clone(), r.systolic.round() as i64, r.diastolic.round() as i64);
    let manual: HashSet<(String, i64, i64)> = readings
        .iter()
        .filter(|r| r.source.as_deref() != Some(WATCH))
        .map(|r| key(r))
        .collect();
    readings.retain(|r| r.source.as_deref() != Some(WATCH) || !manual.contains(&key(r)));
}

fn adjust_for_calibration(readings: &[BpPoint], cals: &[Calibration]) -> (Vec<BpPoint>, Vec<BpPeriod>) {
    let period_of = |r: &BpPoint| {
        let t = stamp(&r.log_date, r.time_taken.as_deref());
        cals.iter().filter(|c| t >= c.stamp).count()
    };
    let is_watch = |r: &BpPoint| r.source.as_deref() == Some(WATCH);
    let n_periods = cals.len() + 1;

    // Watch daily means, per period (a calibration day can sit in two).
    let mut by_day: BTreeMap<(usize, String), (f64, f64, f64)> = BTreeMap::new();
    let mut counts = vec![0usize; n_periods];
    for r in readings.iter().filter(|r| is_watch(r)) {
        let p = period_of(r);
        counts[p] += 1;
        let e = by_day.entry((p, r.log_date.clone())).or_insert((0.0, 0.0, 0.0));
        e.0 += r.systolic;
        e.1 += r.diastolic;
        e.2 += 1.0;
    }
    let watch_days: Vec<(usize, String, f64, f64)> = by_day
        .iter()
        .map(|((p, d), (s, di, n))| (*p, d.clone(), s / n, di / n))
        .collect();

    // Cuff readings as daily means (manual rows), oldest first.
    let mut cuff_by_day: BTreeMap<String, (f64, f64, f64)> = BTreeMap::new();
    for r in readings.iter().filter(|r| !is_watch(r)) {
        let e = cuff_by_day.entry(r.log_date.clone()).or_insert((0.0, 0.0, 0.0));
        e.0 += r.systolic;
        e.1 += r.diastolic;
        e.2 += 1.0;
    }

    // Absolute day numbers, then shifted so the earliest observation is day 0.
    let mut raw_obs: Vec<(f64, usize, f64, f64, bool)> = Vec::new();
    for (p, d, s, di) in &watch_days {
        if let Some(day) = day_index(d) {
            raw_obs.push((day as f64, *p, *s, *di, false));
        }
    }
    for (d, (s, di, n)) in &cuff_by_day {
        if let Some(day) = day_index(d) {
            raw_obs.push((day as f64, 0, s / n, di / n, true));
        }
    }
    for (j, c) in cals.iter().enumerate() {
        let Some(day) = day_index(&c.stamp) else {
            continue;
        };
        let t = day as f64 + time_fraction(&c.stamp);
        if let (Some(cs), Some(cd)) = (c.cuff_sys, c.cuff_dia) {
            raw_obs.push((t, 0, cs, cd, true));
        }
        if let (Some(ws), Some(wd)) = (c.watch_sys, c.watch_dia) {
            // The watch reading just before recalibration belongs to the period it closes.
            raw_obs.push((t, j, ws, wd, false));
        }
    }
    let t0 = raw_obs.iter().map(|o| o.0).fold(f64::INFINITY, f64::min);
    let t1 = raw_obs.iter().map(|o| o.0).fold(f64::NEG_INFINITY, f64::max);
    let (t0, span) = if raw_obs.is_empty() { (0.0, 0.0) } else { (t0, t1 - t0) };
    let obs: Vec<Obs> = raw_obs
        .iter()
        .map(|o| Obs { t: o.0 - t0, period: o.1, sys: o.2, dia: o.3, cuff: o.4 })
        .collect();
    let has_cuff = obs.iter().any(|o| o.cuff);
    let (add_s, add_d) = fit_bias(&obs, n_periods, &counts, span, has_cuff);

    let periods = (0..n_periods)
        .map(|p| BpPeriod {
            from: if p == 0 {
                None
            } else {
                Some(cals[p - 1].stamp.get(..10).unwrap_or(&cals[p - 1].stamp).to_string())
            },
            sys: add_s[p],
            dia: add_d[p],
            days: watch_days.iter().filter(|d| d.0 == p).count() as i64,
        })
        .collect();
    let adjusted = readings
        .iter()
        .map(|r| {
            if !is_watch(r) {
                return r.clone();
            }
            let p = period_of(r);
            BpPoint { systolic: r.systolic + add_s[p], diastolic: r.diastolic + add_d[p], ..r.clone() }
        })
        .collect();
    (adjusted, periods)
}

/// Every reading, raw and calibration-adjusted. The whole history is needed: the spline
/// is fit across all of it, and cuff readings anywhere anchor the level.
pub async fn load_bp_series(pool: &SqlitePool) -> Result<BpSeries, String> {
    let mut raw: Vec<BpPoint> = sqlx::query_as(
        "SELECT log_date, time_taken, CAST(systolic AS REAL) AS systolic, \
                CAST(diastolic AS REAL) AS diastolic, source FROM blood_pressure \
         WHERE systolic IS NOT NULL AND diastolic IS NOT NULL \
         ORDER BY log_date, COALESCE(time_taken, '00:00'), reading_num",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("DB error bp: {}", e))?;
    drop_duplicate_cuff_rows(&mut raw);

    type CalRow = (String, Option<String>, Option<i64>, Option<i64>, Option<i64>, Option<i64>);
    let rows: Vec<CalRow> = sqlx::query_as(
        "SELECT cal_date, cal_time, cuff_systolic, cuff_diastolic, watch_systolic, watch_diastolic \
         FROM watch_calibration",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("DB error calibrations: {}", e))?;
    let mut cals: Vec<Calibration> = rows
        .into_iter()
        .map(|(d, t, cs, cd, ws, wd)| Calibration {
            stamp: stamp(&d, t.as_deref()),
            cuff_sys: cs.map(|v| v as f64),
            cuff_dia: cd.map(|v| v as f64),
            watch_sys: ws.map(|v| v as f64),
            watch_dia: wd.map(|v| v as f64),
        })
        .collect();
    cals.sort_by(|a, b| a.stamp.cmp(&b.stamp));
    let (adjusted, periods) = adjust_for_calibration(&raw, &cals);
    Ok(BpSeries { raw, adjusted, periods })
}

#[tauri::command]
pub async fn get_bp_series(pool: State<'_, SqlitePool>) -> Result<BpSeries, String> {
    load_bp_series(&pool).await
}

#[tauri::command]
pub async fn get_bp_for_date(
    pool: State<'_, SqlitePool>,
    date: String,
) -> Result<Vec<BloodPressure>, String> {
    sqlx::query_as::<_, BloodPressure>(
        // Chronological, not by reading_num: the sync appends watch readings as it
        // finds them, so an early-morning synced reading can carry a higher
        // reading_num than a manual one taken that afternoon. Undated readings last.
        "SELECT * FROM blood_pressure WHERE log_date = ?
         ORDER BY COALESCE(time_taken, '99:99'), reading_num"
    )
    .bind(&date)
    .fetch_all(&*pool)
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn upsert_bp(
    pool: State<'_, SqlitePool>,
    bp: BloodPressure,
) -> Result<i64, String> {
    sqlx::query(
        "INSERT INTO blood_pressure (log_date, reading_num, time_taken, systolic, diastolic, pulse, notes, source)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(log_date, reading_num) DO UPDATE SET
         time_taken=excluded.time_taken, systolic=excluded.systolic,
         diastolic=excluded.diastolic, pulse=excluded.pulse,
         notes=excluded.notes, source=excluded.source"
    )
    .bind(&bp.log_date).bind(bp.reading_num).bind(&bp.time_taken)
    .bind(bp.systolic).bind(bp.diastolic).bind(bp.pulse)
    .bind(&bp.notes).bind(&bp.source)
    .execute(&*pool)
    .await
    .map(|r| r.last_insert_rowid())
    .map_err(|e| e.to_string())
}

/// Permanently remove a single BP reading (systolic/diastolic are NOT NULL, so a
/// soft-delete by nulling them isn't possible — this deletes the row outright).
#[tauri::command]
pub async fn delete_bp(
    pool: State<'_, SqlitePool>,
    log_date: String,
    reading_num: i64,
) -> Result<(), String> {
    sqlx::query("DELETE FROM blood_pressure WHERE log_date = ? AND reading_num = ?")
        .bind(&log_date).bind(reading_num)
        .execute(&*pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(date: &str, sys: f64, dia: f64, source: Option<&str>) -> BpPoint {
        BpPoint {
            log_date: date.into(),
            time_taken: Some("08:00".into()),
            systolic: sys,
            diastolic: dia,
            source: source.map(Into::into),
        }
    }

    fn days(from: u32, to: u32, sys: f64, dia: f64) -> Vec<BpPoint> {
        (from..=to).map(|d| reading(&format!("2026-09-{:02}", d), sys, dia, Some("watch"))).collect()
    }

    fn date_at(day: u32) -> String {
        (chrono::NaiveDate::from_ymd_opt(2026, 9, 1).unwrap() + chrono::Duration::days(day as i64))
            .format("%Y-%m-%d")
            .to_string()
    }

    fn cal(stamp: &str) -> Calibration {
        Calibration {
            stamp: stamp.into(),
            cuff_sys: None,
            cuff_dia: None,
            watch_sys: None,
            watch_dia: None,
        }
    }

    #[test]
    fn removes_a_calibration_step_and_keeps_the_mean() {
        // 10 days at 130/80, calibration on the 11th, 10 days at 110/70, no cuff readings.
        let mut rs = days(1, 10, 130.0, 80.0);
        rs.extend(days(11, 20, 110.0, 70.0));
        let (adj, periods) = adjust_for_calibration(&rs, &[cal("2026-09-11 07:00")]);
        for r in &adj {
            assert!((r.systolic - 120.0).abs() < 0.01 && (r.diastolic - 75.0).abs() < 0.01, "{:?}", r);
        }
        assert_eq!(periods.len(), 2);
        assert!((periods[0].sys + 10.0).abs() < 0.01 && (periods[1].sys - 10.0).abs() < 0.01);
    }

    #[test]
    fn a_short_period_is_still_adjusted() {
        let mut rs = days(1, 10, 130.0, 80.0);
        rs.extend(days(11, 12, 110.0, 70.0));
        let (adj, periods) = adjust_for_calibration(&rs, &[cal("2026-09-11 07:00")]);
        // Only two days after the calibration: the model can't tell a step from a fall, so
        // it may share the difference with the trend — but the two periods end up level
        // with each other and the overall mean is unchanged.
        let mean_of = |lo: &str, hi: &str| {
            let v: Vec<f64> = adj
                .iter()
                .filter(|r| r.log_date.as_str() >= lo && r.log_date.as_str() <= hi)
                .map(|r| r.systolic)
                .collect();
            v.iter().sum::<f64>() / v.len() as f64
        };
        assert!((mean_of("2026-09-01", "2026-09-10") - mean_of("2026-09-11", "2026-09-12")).abs() < 0.05);
        let raw_mean = rs.iter().map(|r| r.systolic).sum::<f64>() / rs.len() as f64;
        let adj_mean = adj.iter().map(|r| r.systolic).sum::<f64>() / adj.len() as f64;
        assert!((raw_mean - adj_mean).abs() < 1e-6);
        assert_eq!(periods.len(), 2);
    }

    #[test]
    fn cuff_readings_anchor_the_level() {
        // Watch reads 130/80 for 10 days; one cuff reading says 120/70.
        let mut rs = days(1, 10, 130.0, 80.0);
        let mut cuff = reading("2026-09-05", 120.0, 70.0, None);
        cuff.time_taken = None;
        rs.push(cuff);
        let (adj, _) = adjust_for_calibration(&rs, &[]);
        for r in adj.iter().filter(|r| r.source.is_some()) {
            assert!((r.systolic - 120.0).abs() < 0.05 && (r.diastolic - 70.0).abs() < 0.05, "{:?}", r);
        }
        // The cuff row is a measurement in its own right and stays as taken.
        let cuff_after = adj.iter().find(|r| r.source.is_none()).unwrap();
        assert_eq!((cuff_after.systolic, cuff_after.diastolic), (120.0, 70.0));
    }

    #[test]
    fn recorded_calibration_readings_give_the_step() {
        let mut rs = days(1, 10, 130.0, 80.0);
        rs.extend(days(11, 20, 115.0, 75.0));
        let c = Calibration {
            stamp: "2026-09-11 07:00".into(),
            cuff_sys: Some(115.0),
            cuff_dia: Some(75.0),
            watch_sys: Some(130.0),
            watch_dia: Some(80.0),
        };
        let (adj, _) = adjust_for_calibration(&rs, &[c]);
        for r in &adj {
            assert!((r.systolic - 115.0).abs() < 0.05 && (r.diastolic - 75.0).abs() < 0.05, "{:?}", r);
        }
    }

    #[test]
    fn a_real_trend_survives_with_cuff_anchors() {
        // Watch and cuff agree on a steady rise of 20 mmHg over 60 days.
        let mut rs: Vec<BpPoint> = (0..=60u32)
            .map(|d| reading(&date_at(d), 120.0 + d as f64 / 3.0, 75.0 + d as f64 / 6.0, Some("watch")))
            .collect();
        for d in [0u32, 30, 60] {
            let mut c = reading(&date_at(d), 120.0 + d as f64 / 3.0, 75.0 + d as f64 / 6.0, None);
            c.time_taken = None;
            rs.push(c);
        }
        let (adj, _) = adjust_for_calibration(&rs, &[]);
        for a in adj.iter().filter(|r| r.source.is_some()) {
            let orig = rs.iter().find(|r| r.log_date == a.log_date).unwrap();
            assert!((a.systolic - orig.systolic).abs() < 1.0, "{:?} vs {:?}", a, orig);
        }
    }

    #[test]
    fn drops_watch_rows_that_duplicate_a_cuff_reading() {
        let mut rs = vec![
            reading("2026-04-01", 136.0, 89.0, Some("watch")),
            reading("2026-04-01", 135.0, 88.0, Some("watch")),
            reading("2026-04-01", 136.0, 89.0, None),
            reading("2026-04-01", 131.0, 85.0, Some("watch")),
        ];
        drop_duplicate_cuff_rows(&mut rs);
        let left: Vec<f64> = rs.iter().map(|r| r.systolic).collect();
        assert_eq!(left, vec![135.0, 136.0, 131.0]);
    }
}
