-- Intraday fatigue ratings entered on the Activity schedule, anchored to a
-- 30-minute slot (`slot_index` 0..47) without taking up that slot's activity.
-- Kept separate from `daily_logs.fatigue_rating` (which Daily Log owns).

CREATE TABLE IF NOT EXISTS activity_fatigue_ratings (
    log_date TEXT NOT NULL,
    slot_index INTEGER NOT NULL CHECK (slot_index >= 0 AND slot_index < 48),
    rating REAL NOT NULL CHECK (rating >= 0.0 AND rating <= 10.0),
    PRIMARY KEY (log_date, slot_index)
);
