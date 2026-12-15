-- Allow exertion = 0 (off the 1-5 scale, zero load) for Sleep and similar zero-load rest.
-- SQLite cannot alter CHECK constraints in place, so we rebuild the three activity tables
-- while preserving every row, ID, and index.

CREATE TABLE activity_types_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    category_id INTEGER NOT NULL REFERENCES activity_categories(id),
    default_energy_cost TEXT DEFAULT 'Medium',
    default_exertion INTEGER NOT NULL DEFAULT 3 CHECK (default_exertion BETWEEN 0 AND 5),
    archived INTEGER NOT NULL DEFAULT 0
);

INSERT INTO activity_types_new (id, name, category_id, default_energy_cost, default_exertion, archived)
SELECT id,
       name,
       category_id,
       CASE WHEN LOWER(TRIM(name)) = 'sleep' THEN 'Low' ELSE default_energy_cost END,
       CASE WHEN LOWER(TRIM(name)) = 'sleep' THEN 0 ELSE default_exertion END,
       0
FROM activity_types;

DROP TABLE activity_types;
ALTER TABLE activity_types_new RENAME TO activity_types;

CREATE TABLE activity_log_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    log_date TEXT NOT NULL,
    activity_type_id INTEGER NOT NULL REFERENCES activity_types(id),
    duration_hours REAL NOT NULL,
    energy_cost TEXT,
    notes TEXT,
    exertion INTEGER NOT NULL DEFAULT 3 CHECK (exertion BETWEEN 0 AND 5)
);

INSERT INTO activity_log_new (id, log_date, activity_type_id, duration_hours, energy_cost, notes, exertion)
SELECT al.id,
       al.log_date,
       al.activity_type_id,
       al.duration_hours,
       CASE WHEN LOWER(TRIM(COALESCE(at.name, ''))) = 'sleep' THEN 'Low' ELSE al.energy_cost END,
       al.notes,
       CASE WHEN LOWER(TRIM(COALESCE(at.name, ''))) = 'sleep' THEN 0 ELSE al.exertion END
FROM activity_log al
LEFT JOIN activity_types at ON at.id = al.activity_type_id;

DROP TABLE activity_log;
ALTER TABLE activity_log_new RENAME TO activity_log;
CREATE INDEX IF NOT EXISTS idx_activity_log_date ON activity_log(log_date);

CREATE TABLE activity_slots_new (
    log_date TEXT NOT NULL,
    slot_index INTEGER NOT NULL CHECK (slot_index >= 0 AND slot_index < 48),
    activity_type_id INTEGER NOT NULL REFERENCES activity_types(id),
    exertion INTEGER CHECK (exertion IS NULL OR exertion BETWEEN 0 AND 5),
    applied_exertion INTEGER CHECK (applied_exertion IS NULL OR applied_exertion BETWEEN 0 AND 5),
    PRIMARY KEY (log_date, slot_index)
);

INSERT INTO activity_slots_new (log_date, slot_index, activity_type_id, exertion, applied_exertion)
SELECT s.log_date,
       s.slot_index,
       s.activity_type_id,
       CASE WHEN LOWER(TRIM(COALESCE(at.name, ''))) = 'sleep' THEN NULL ELSE s.exertion END,
       CASE WHEN LOWER(TRIM(COALESCE(at.name, ''))) = 'sleep' THEN 0 ELSE s.applied_exertion END
FROM activity_slots s
LEFT JOIN activity_types at ON at.id = s.activity_type_id;

DROP TABLE activity_slots;
ALTER TABLE activity_slots_new RENAME TO activity_slots;
CREATE INDEX IF NOT EXISTS idx_activity_slots_type ON activity_slots(activity_type_id);
