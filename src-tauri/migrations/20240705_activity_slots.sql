-- 30-minute time-block activity log (slot_index 0..47 = 00:00..23:30).
-- Each filled slot counts as 0.5 hours toward `activity_log`, which is kept in
-- sync whenever a day's slots change so Pacing, weekly summaries and load bars
-- continue reading `activity_log` while older days remain untouched.

CREATE TABLE IF NOT EXISTS activity_slots (
    log_date TEXT NOT NULL,
    slot_index INTEGER NOT NULL CHECK (slot_index >= 0 AND slot_index < 48),
    activity_type_id INTEGER NOT NULL REFERENCES activity_types(id),
    PRIMARY KEY (log_date, slot_index)
);

CREATE INDEX IF NOT EXISTS idx_activity_slots_type ON activity_slots(activity_type_id);
