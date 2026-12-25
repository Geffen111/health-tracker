-- Planned dose changes for a medication (step up / step down / cease), e.g. a
-- Prednisolone taper or an Ozempic dose escalation. Each row is a dated step: on its
-- change_date it is reminded on the Medication page and Dashboard, and stays overdue
-- until applied (applied_at set) or deleted. Applying updates medications.default_dose
-- (or ceases the med) and logs it to medication_history.
CREATE TABLE IF NOT EXISTS medication_dose_steps (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    medication_id INTEGER NOT NULL REFERENCES medications(id) ON DELETE CASCADE,
    change_date TEXT NOT NULL,                   -- YYYY-MM-DD the new dose starts
    action TEXT NOT NULL DEFAULT 'dose',         -- 'dose' | 'cease'
    new_dose REAL,                               -- target default dose for 'dose' steps
    note TEXT,
    applied_at TEXT,                             -- NULL = still planned; UTC datetime when applied
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_medication_dose_steps_med ON medication_dose_steps(medication_id, change_date);
