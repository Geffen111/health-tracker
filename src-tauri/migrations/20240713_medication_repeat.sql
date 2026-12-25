-- Optional repeat schedule for medications that aren't taken every day (e.g. Ozempic
-- weekly, Omalizumab monthly). NULL repeat_every = no schedule reminder (daily meds use
-- the quick-add slots instead). The next due date is computed at read time from the
-- later of repeat_anchor and the latest logged dose (commands/medications.rs,
-- list_medication_due), so logging a dose advances it without storing a rollover.
ALTER TABLE medications ADD COLUMN repeat_every INTEGER;   -- every N ...
ALTER TABLE medications ADD COLUMN repeat_unit TEXT;      -- 'day' | 'week' | 'month'
ALTER TABLE medications ADD COLUMN repeat_anchor TEXT;    -- YYYY-MM-DD: a known dose / starting date
