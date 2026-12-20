//! Export a date range of the 30-minute Activity schedule to a colour-coded `.xlsx`
//! workbook, one day per column. Each slot is shaded by its 1–5 exertion, green (1) to
//! red (5); sleep (exertion 0) is left white. Fatigue ratings go in three fixed rows —
//! AM (after 8:00 AM), Midday (after 12:00 PM) and PM (after 8:00 PM).
//!
//! Built directly as a standard OpenXML ZIP archive (PKZIP 2.0 Stored) so no extra
//! Cargo dependencies are required, and verified in unit tests by reading the generated
//! workbook back through `calamine`.

use crate::db::get_data_dir;
use chrono::{Duration, NaiveDate};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::fmt::Write as _;
use tauri::State;

const MAX_EXPORT_DAYS: i64 = 366;

#[derive(Clone)]
struct SlotCell {
    name: String,
    style: u8,
    load: f64,
}

#[derive(sqlx::FromRow)]
struct RangeSlotRow {
    log_date: String,
    slot_index: i64,
    activity_name: String,
    category_name: String,
    exertion: i64,
    phys_primary: i64,
    soc_primary: i64,
    cog_primary: i64,
    sens_primary: i64,
    phys_secondary: Option<i64>,
    soc_secondary: Option<i64>,
    cog_secondary: Option<i64>,
    sens_secondary: Option<i64>,
    score_physical: Option<i64>,
    score_social: Option<i64>,
    score_cognitive: Option<i64>,
    score_sensory: Option<i64>,
}

/// Effective area score for one slot: explicit slot override wins, else the higher of
/// the primary and secondary categories (mirrors `pacing.rs` and `load.ts`).
fn effective_area_score(override_: Option<i64>, primary: i64, secondary: Option<i64>) -> f64 {
    let score = override_.unwrap_or_else(|| primary.max(secondary.unwrap_or(0)));
    exertion_factor(score)
}

#[derive(sqlx::FromRow)]
struct RangeFatigueRow {
    log_date: String,
    slot_index: i64,
    rating: f64,
}

// Style indices matching `styles_xml()` below.
const ST_HEADER: u8 = 1;
const ST_TIME_HOUR: u8 = 2;
const ST_TIME_HALF: u8 = 3;
/// Exertion 1..=5, green to red (index = exertion - 1).
const ST_EXERTION: [u8; 5] = [4, 5, 6, 14, 15];
const ST_SLEEP: u8 = 7;
const ST_EMPTY: u8 = 8;
const ST_FATIGUE_LABEL: u8 = 9;
const ST_FATIGUE_VAL: u8 = 10;
const ST_SUM_LABEL: u8 = 11;
const ST_SUM_VAL: u8 = 12;
const ST_KEY_LABEL: u8 = 13;

fn slot_time_label(slot_index: i64) -> String {
    let h24 = slot_index / 2;
    let mins = if slot_index % 2 == 0 { "00" } else { "30" };
    let ampm = if h24 < 12 { "AM" } else { "PM" };
    let h12 = if h24 % 12 == 0 { 12 } else { h24 % 12 };
    format!("{}:{} {}", h12, mins, ampm)
}

fn col_letter(mut col_zero_based: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (col_zero_based % 26) as u8) as char);
        if col_zero_based < 26 {
            break;
        }
        col_zero_based = col_zero_based / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn exertion_style(category_name: &str, activity_name: &str, exertion: i64) -> u8 {
    if exertion == 0
        || activity_name.trim().eq_ignore_ascii_case("sleep")
        || category_name.to_lowercase().contains("sleep")
    {
        return ST_SLEEP;
    }
    ST_EXERTION[(exertion.clamp(1, 5) - 1) as usize]
}

/// The three fatigue rows: label, the slot whose row they follow, and the slot range
/// (half-open) of ratings they collect. Boundaries sit halfway between the anchors
/// (10:00 AM and 4:00 PM).
const FATIGUE_PERIODS: [(&str, i64, i64, i64); 3] = [
    ("Fatigue AM", 16, 0, 20),
    ("Fatigue Midday", 24, 20, 32),
    ("Fatigue PM", 40, 32, 48),
];

fn fatigue_period(slot_index: i64) -> usize {
    FATIGUE_PERIODS
        .iter()
        .position(|&(_, _, lo, hi)| slot_index >= lo && slot_index < hi)
        .unwrap_or(FATIGUE_PERIODS.len() - 1)
}

fn exertion_factor(exertion: i64) -> f64 {
    match exertion {
        0 => 0.0,
        1 => 0.5,
        2 => 0.7,
        3 => 1.0,
        4 => 1.5,
        5 => 2.0,
        _ => 1.0,
    }
}

fn cell_str(col: usize, row: usize, style: u8, text: &str) -> String {
    format!(
        r#"<c r="{}{}" s="{}" t="inlineStr"><is><t>{}</t></is></c>"#,
        col_letter(col),
        row,
        style,
        xml_escape(text)
    )
}

fn cell_num(col: usize, row: usize, style: u8, value: f64) -> String {
    format!(r#"<c r="{}{}" s="{}"><v>{:.4}</v></c>"#, col_letter(col), row, style, value)
}

fn cell_blank(col: usize, row: usize, style: u8) -> String {
    format!(r#"<c r="{}{}" s="{}"/>"#, col_letter(col), row, style)
}

fn styles_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <numFmts count="1">
    <numFmt numFmtId="164" formatCode="0.0"/>
  </numFmts>
  <fonts count="5">
    <font><sz val="11"/><color rgb="FF25332F"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FF25332F"/><name val="Calibri"/></font>
    <font><sz val="10"/><color rgb="FF647873"/><name val="Calibri"/></font>
    <font><b/><i/><sz val="10"/><color rgb="FF4B568C"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FF3B467A"/><name val="Calibri"/></font>
  </fonts>
  <fills count="12">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="gray125"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFDCEAE6"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFF4F8F7"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFF9FBFA"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFB9E2B5"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFDDEDB0"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFFFEDA8"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFEAECF7"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFEEF3F1"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFFCCB9A"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFF4A6A0"/></patternFill></fill>
  </fills>
  <borders count="2">
    <border><left/><right/><top/><bottom/><diagonal/></border>
    <border>
      <left style="thin"><color rgb="FFD9E2DF"/></left>
      <right style="thin"><color rgb="FFD9E2DF"/></right>
      <top style="thin"><color rgb="FFD9E2DF"/></top>
      <bottom style="thin"><color rgb="FFD9E2DF"/></bottom>
      <diagonal/>
    </border>
  </borders>
  <cellStyleXfs count="1">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
  </cellStyleXfs>
  <cellXfs count="16">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
    <xf numFmtId="0" fontId="1" fillId="3" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
    <xf numFmtId="0" fontId="2" fillId="4" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="5" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="6" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="7" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1"/>
    <xf numFmtId="0" fontId="3" fillId="8" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
    <xf numFmtId="164" fontId="4" fillId="8" borderId="1" xfId="0" applyNumberFormat="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
    <xf numFmtId="0" fontId="1" fillId="9" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
    <xf numFmtId="164" fontId="1" fillId="9" borderId="1" xfId="0" applyNumberFormat="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
    <xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="10" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
    <xf numFmtId="0" fontId="0" fillId="11" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
  </cellXfs>
</styleSheet>"#
}

const CONTENT_TYPES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#;

const ROOT_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

const WORKBOOK_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Activity" sheetId="1" r:id="rId1"/>
  </sheets>
</workbook>"#;

const WORKBOOK_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

// ── Minimal PKZIP 2.0 (Stored) writer ──

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut cd: Vec<(u32, u32, u32, &str)> = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let offset = buf.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_bytes = name.as_bytes();

        // Local file header
        buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // compression: stored
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        buf.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date (1980-01-01)
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(data);

        cd.push((offset, crc, size, name));
    }

    let cd_offset = buf.len() as u32;
    for (offset, crc, size, name) in &cd {
        let name_bytes = name.as_bytes();
        buf.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // compression: stored
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        buf.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
        buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
        buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        buf.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        buf.extend_from_slice(&offset.to_le_bytes());
        buf.extend_from_slice(name_bytes);
    }
    let cd_size = buf.len() as u32 - cd_offset;
    let count = cd.len() as u16;

    // End of central directory
    buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

/// Build the `.xlsx` bytes for `[from_date, to_date]` inclusive.
pub(crate) async fn build_activity_xlsx_bytes(
    pool: &SqlitePool,
    from_date: &str,
    to_date: &str,
) -> Result<Vec<u8>, String> {
    let start = NaiveDate::parse_from_str(from_date, "%Y-%m-%d")
        .map_err(|_| format!("Invalid start date: {}", from_date))?;
    let end = NaiveDate::parse_from_str(to_date, "%Y-%m-%d")
        .map_err(|_| format!("Invalid end date: {}", to_date))?;
    if end < start {
        return Err("End date must be on or after the start date.".into());
    }
    let span = (end - start).num_days() + 1;
    if span > MAX_EXPORT_DAYS {
        return Err(format!("Date range cannot exceed {} days.", MAX_EXPORT_DAYS));
    }

    let dates: Vec<NaiveDate> = (0..span).map(|i| start + Duration::days(i)).collect();
    let date_isos: Vec<String> = dates.iter().map(|d| d.format("%Y-%m-%d").to_string()).collect();

    let slot_rows: Vec<RangeSlotRow> = sqlx::query_as(
        "SELECT s.log_date, s.slot_index, at.name AS activity_name,
                ac.name AS category_name,
                CASE WHEN LOWER(TRIM(at.name)) = 'sleep' THEN 0
                     ELSE COALESCE(s.applied_exertion, s.exertion, at.default_exertion,
                       CASE LOWER(COALESCE(at.default_energy_cost, 'Medium'))
                         WHEN 'low' THEN 2 WHEN 'high' THEN 5 ELSE 3 END)
                END AS exertion,
                ac.physical_score AS phys_primary, ac.social_score AS soc_primary,
                ac.cognitive_score AS cog_primary, ac.sensory_score AS sens_primary,
                ac2.physical_score AS phys_secondary, ac2.social_score AS soc_secondary,
                ac2.cognitive_score AS cog_secondary, ac2.sensory_score AS sens_secondary,
                s.physical_score AS score_physical, s.social_score AS score_social,
                s.cognitive_score AS score_cognitive, s.sensory_score AS score_sensory
         FROM activity_slots s
         JOIN activity_types at ON at.id = s.activity_type_id
         JOIN activity_categories ac ON ac.id = at.category_id
         LEFT JOIN activity_types at2 ON at2.id = s.secondary_type_id
         LEFT JOIN activity_categories ac2 ON ac2.id = at2.category_id
         WHERE s.log_date >= ? AND s.log_date <= ?
         ORDER BY s.log_date, s.slot_index",
    )
    .bind(from_date)
    .bind(to_date)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let fatigue_rows: Vec<RangeFatigueRow> = sqlx::query_as(
        "SELECT log_date, slot_index, CAST(rating AS REAL) AS rating
         FROM activity_fatigue_ratings
         WHERE log_date >= ? AND log_date <= ?
         ORDER BY log_date, slot_index",
    )
    .bind(from_date)
    .bind(to_date)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut slots: HashMap<(String, i64), SlotCell> = HashMap::new();
    let mut has_early = false;
    let mut has_late = false;
    for r in slot_rows {
        if r.slot_index < 12 {
            has_early = true;
        }
        if r.slot_index >= 46 {
            has_late = true;
        }
        let style = exertion_style(&r.category_name, &r.activity_name, r.exertion);
        let area_load = effective_area_score(r.score_physical, r.phys_primary, r.phys_secondary)
            + effective_area_score(r.score_social, r.soc_primary, r.soc_secondary)
            + effective_area_score(r.score_cognitive, r.cog_primary, r.cog_secondary)
            + effective_area_score(r.score_sensory, r.sens_primary, r.sens_secondary);
        let load = 0.5 * exertion_factor(r.exertion) * area_load;
        slots.insert(
            (r.log_date, r.slot_index),
            SlotCell { name: r.activity_name, style, load },
        );
    }

    // Each rating lands in its period's row; when a day has several ratings in one
    // period, the one logged nearest the anchor time wins. The daily average below
    // still uses every rating.
    let mut fatigues: HashMap<(String, usize), (i64, f64)> = HashMap::new();
    let mut fatigue_all: HashMap<String, (f64, usize)> = HashMap::new();
    for r in fatigue_rows {
        let period = fatigue_period(r.slot_index);
        let anchor = FATIGUE_PERIODS[period].1;
        let dist = (r.slot_index - anchor).abs();
        let entry = fatigues.entry((r.log_date.clone(), period)).or_insert((i64::MAX, 0.0));
        if dist < entry.0 {
            *entry = (dist, r.rating);
        }
        let all = fatigue_all.entry(r.log_date).or_insert((0.0, 0));
        all.0 += r.rating;
        all.1 += 1;
    }

    // Chronological slots: always 6:00 AM–10:30 PM (12..=45); include early morning
    // (0..=11) or late night (46..=47) whenever any day in the range uses them.
    let mut ordered_slots: Vec<i64> = Vec::with_capacity(48);
    if has_early {
        ordered_slots.extend(0..12);
    }
    ordered_slots.extend(12..46);
    if has_late {
        ordered_slots.extend(46..48);
    }

    let mut sheet = String::with_capacity(16 * 1024);
    sheet.push_str(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetViews>
    <sheetView tabSelected="1" workbookViewId="0">
      <pane xSplit="1" ySplit="1" topLeftCell="B2" activePane="bottomRight" state="frozen"/>
    </sheetView>
  </sheetViews>
  <cols>
    <col min="1" max="1" width="16" customWidth="1"/>"#,
    );
    if !dates.is_empty() {
        let _ = write!(
            sheet,
            r#"<col min="2" max="{}" width="22" customWidth="1"/>"#,
            dates.len() + 1
        );
    }
    sheet.push_str("</cols><sheetData>");

    // Row 1: header (Time + one column per day)
    let mut row_num = 1usize;
    let _ = write!(sheet, r#"<row r="{}" ht="24" customHeight="1">"#, row_num);
    sheet.push_str(&cell_str(0, row_num, ST_HEADER, "Time"));
    for (i, d) in dates.iter().enumerate() {
        let label = d.format("%a %-d %b %Y").to_string();
        sheet.push_str(&cell_str(i + 1, row_num, ST_HEADER, &label));
    }
    sheet.push_str("</row>");

    // Per-day totals tracked while emitting rows
    let mut day_hours = vec![0.0f64; dates.len()];
    let mut day_load = vec![0.0f64; dates.len()];

    for slot_idx in ordered_slots {
        row_num += 1;
        let _ = write!(sheet, r#"<row r="{}" ht="20" customHeight="1">"#, row_num);
        let time_style = if slot_idx % 2 == 0 { ST_TIME_HOUR } else { ST_TIME_HALF };
        sheet.push_str(&cell_str(0, row_num, time_style, &slot_time_label(slot_idx)));

        for (i, iso) in date_isos.iter().enumerate() {
            if let Some(cell) = slots.get(&(iso.clone(), slot_idx)) {
                day_hours[i] += 0.5;
                day_load[i] += cell.load;
                sheet.push_str(&cell_str(i + 1, row_num, cell.style, &cell.name));
            } else {
                sheet.push_str(&cell_blank(i + 1, row_num, ST_EMPTY));
            }
        }
        sheet.push_str("</row>");

        // Fixed fatigue row (AM / Midday / PM) after its anchor slot
        if let Some(period) = FATIGUE_PERIODS.iter().position(|p| p.1 == slot_idx) {
            row_num += 1;
            let _ = write!(sheet, r#"<row r="{}" ht="20" customHeight="1">"#, row_num);
            sheet.push_str(&cell_str(0, row_num, ST_FATIGUE_LABEL, FATIGUE_PERIODS[period].0));
            for (i, iso) in date_isos.iter().enumerate() {
                if let Some(&(_, rating)) = fatigues.get(&(iso.clone(), period)) {
                    sheet.push_str(&cell_num(i + 1, row_num, ST_FATIGUE_VAL, rating));
                } else {
                    sheet.push_str(&cell_blank(i + 1, row_num, ST_FATIGUE_LABEL));
                }
            }
            sheet.push_str("</row>");
        }
    }

    // Blank separator row + summary rows
    row_num += 2;
    let _ = write!(sheet, r#"<row r="{}" ht="20" customHeight="1">"#, row_num);
    sheet.push_str(&cell_str(0, row_num, ST_SUM_LABEL, "Total hours"));
    for (i, &h) in day_hours.iter().enumerate() {
        sheet.push_str(&cell_num(i + 1, row_num, ST_SUM_VAL, h));
    }
    sheet.push_str("</row>");

    row_num += 1;
    let _ = write!(sheet, r#"<row r="{}" ht="20" customHeight="1">"#, row_num);
    sheet.push_str(&cell_str(0, row_num, ST_SUM_LABEL, "Total load"));
    for (i, &l) in day_load.iter().enumerate() {
        sheet.push_str(&cell_num(i + 1, row_num, ST_SUM_VAL, l));
    }
    sheet.push_str("</row>");

    if !fatigue_all.is_empty() {
        row_num += 1;
        let _ = write!(sheet, r#"<row r="{}" ht="20" customHeight="1">"#, row_num);
        sheet.push_str(&cell_str(0, row_num, ST_FATIGUE_LABEL, "Avg fatigue"));
        for (i, iso) in date_isos.iter().enumerate() {
            if let Some(&(sum, cnt)) = fatigue_all.get(iso) {
                let avg = sum / cnt as f64;
                sheet.push_str(&cell_num(i + 1, row_num, ST_FATIGUE_VAL, avg));
            } else {
                sheet.push_str(&cell_blank(i + 1, row_num, ST_FATIGUE_LABEL));
            }
        }
        sheet.push_str("</row>");
    }

    // Colour key row
    row_num += 2;
    let _ = write!(sheet, r#"<row r="{}" ht="20" customHeight="1">"#, row_num);
    sheet.push_str(&cell_str(0, row_num, ST_KEY_LABEL, "Key:"));
    for (n, &style) in ST_EXERTION.iter().enumerate() {
        sheet.push_str(&cell_str(n + 1, row_num, style, &format!("Exertion {}", n + 1)));
    }
    sheet.push_str(&cell_str(6, row_num, ST_SLEEP, "Sleep"));
    sheet.push_str(&cell_str(7, row_num, ST_FATIGUE_LABEL, "Fatigue"));
    sheet.push_str("</row>");

    sheet.push_str("</sheetData></worksheet>");

    Ok(build_zip(&[
        ("[Content_Types].xml", CONTENT_TYPES_XML.as_bytes()),
        ("_rels/.rels", ROOT_RELS_XML.as_bytes()),
        ("xl/workbook.xml", WORKBOOK_XML.as_bytes()),
        ("xl/_rels/workbook.xml.rels", WORKBOOK_RELS_XML.as_bytes()),
        ("xl/styles.xml", styles_xml().as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]))
}

#[tauri::command]
pub async fn export_activity_xlsx(
    pool: State<'_, SqlitePool>,
    from_date: String,
    to_date: String,
) -> Result<String, String> {
    let bytes = build_activity_xlsx_bytes(&pool, &from_date, &to_date).await?;
    let dir = get_data_dir().join("exports");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let filename = if from_date == to_date {
        format!("activity-{}.xlsx", from_date)
    } else {
        format!("activity-{}-to-{}.xlsx", from_date, to_date)
    };
    let path = dir.join(filename);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;

    // Open in Excel / default spreadsheet viewer (best-effort so export still reports the path).
    let _ = tauri_plugin_opener::open_path(&path, None::<&str>);
    Ok(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Data, Reader, Xlsx};
    use sqlx::sqlite::SqlitePoolOptions;
    use std::io::Cursor;

    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    #[test]
    fn column_letters_handle_single_and_double_letters() {
        assert_eq!(col_letter(0), "A");
        assert_eq!(col_letter(25), "Z");
        assert_eq!(col_letter(26), "AA");
        assert_eq!(col_letter(27), "AB");
    }

    #[test]
    fn sleep_category_stays_white_and_energy_levels_map_correctly() {
        assert_eq!(exertion_style("Sleep", "Nap", 1), ST_SLEEP);
        assert_eq!(exertion_style("Sleep & rest", "Dozing/Resting/Nothing", 5), ST_SLEEP);
        assert_eq!(exertion_style("Movement & outdoors", "Sleep", 3), ST_SLEEP);
        assert_eq!(exertion_style("Movement & outdoors", "Rest", 0), ST_SLEEP);
        assert_eq!(exertion_style("Screen / Sedentary", "TV", 1), ST_EXERTION[0]);
        assert_eq!(exertion_style("Screen / Sedentary", "Reading", 2), ST_EXERTION[1]);
        assert_eq!(exertion_style("Domestic", "Cooking", 3), ST_EXERTION[2]);
        assert_eq!(exertion_style("Domestic", "Cleaning", 4), ST_EXERTION[3]);
        assert_eq!(exertion_style("Physical / Active", "Walking", 5), ST_EXERTION[4]);
        assert_eq!(fatigue_period(14), 0);
        assert_eq!(fatigue_period(19), 0);
        assert_eq!(fatigue_period(20), 1);
        assert_eq!(fatigue_period(31), 1);
        assert_eq!(fatigue_period(32), 2);
        assert_eq!(fatigue_period(47), 2);
        assert!((exertion_factor(0) - 0.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn generated_xlsx_round_trips_through_calamine_with_days_and_fatigue() {
        let pool = pool().await;
        sqlx::query("INSERT OR IGNORE INTO activity_categories (name) VALUES ('Sleep')")
            .execute(&pool).await.unwrap();
        let sleep_cat: (i64,) = sqlx::query_as("SELECT id FROM activity_categories WHERE name = 'Sleep'")
            .fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO activity_types (name, category_id, default_energy_cost, default_exertion) VALUES ('Nap', ?, 'Low', 0)")
            .bind(sleep_cat.0).execute(&pool).await.unwrap();

        let walking: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Walking'")
            .fetch_one(&pool).await.unwrap();
        let nap: (i64,) = sqlx::query_as("SELECT id FROM activity_types WHERE name = 'Nap'")
            .fetch_one(&pool).await.unwrap();

        sqlx::query("INSERT INTO activity_slots (log_date, slot_index, activity_type_id) VALUES ('2026-12-01', 12, ?)")
            .bind(walking.0).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO activity_slots (log_date, slot_index, activity_type_id) VALUES ('2026-12-02', 12, ?)")
            .bind(nap.0).execute(&pool).await.unwrap();
        // Two AM ratings (6:00, 8:30): the one nearer 8:00 AM wins the AM row.
        sqlx::query("INSERT INTO activity_fatigue_ratings (log_date, slot_index, rating) VALUES ('2026-12-01', 12, 6.5), ('2026-12-01', 17, 5.0), ('2026-12-01', 30, 7.0)")
            .execute(&pool).await.unwrap();

        let bytes = build_activity_xlsx_bytes(&pool, "2026-12-01", "2026-12-02").await.unwrap();
        let mut wb: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(bytes)).unwrap();
        let range = wb.worksheet_range("Activity").unwrap();

        // Row 0: Header -> Time | Tue 1 Dec 2026 | Wed 2 Dec 2026
        assert_eq!(range.get((0, 0)), Some(&Data::String("Time".into())));
        assert_eq!(range.get((0, 1)), Some(&Data::String("Tue 1 Dec 2026".into())));
        assert_eq!(range.get((0, 2)), Some(&Data::String("Wed 2 Dec 2026".into())));

        // Row 1: 6:00 AM -> Walking | Nap
        assert_eq!(range.get((1, 0)), Some(&Data::String("6:00 AM".into())));
        assert_eq!(range.get((1, 1)), Some(&Data::String("Walking".into())));
        assert_eq!(range.get((1, 2)), Some(&Data::String("Nap".into())));

        // No fatigue row after 6:00 AM any more; AM row follows 8:00 AM (row 5 + 1).
        assert_eq!(range.get((2, 0)), Some(&Data::String("6:30 AM".into())));
        assert_eq!(range.get((5, 0)), Some(&Data::String("8:00 AM".into())));
        assert_eq!(range.get((6, 0)), Some(&Data::String("Fatigue AM".into())));
        assert_eq!(range.get((6, 1)), Some(&Data::Float(5.0)));
        // Midday row follows 12:00 PM: 8 more slots after 8:00 AM, plus the AM row.
        assert_eq!(range.get((15, 0)), Some(&Data::String("Fatigue Midday".into())));
        assert_eq!(range.get((15, 1)), Some(&Data::Float(7.0)));
        assert_eq!(range.get((32, 0)), Some(&Data::String("Fatigue PM".into())));
        assert!(matches!(range.get((32, 1)), None | Some(Data::Empty)));
    }
}
