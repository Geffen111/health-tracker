-- Activity exertion is now a 1-5 scale.
-- `default_exertion` is the type-level default for future occurrences. `activity_slots` keeps both
-- an optional explicit override (`exertion`) and the effective value used for that occurrence
-- (`applied_exertion`). The applied value is snapshotted when the slot is written so retuning a
-- type default cannot rewrite earlier history on a later slot edit.
-- Existing Low/Medium/High values map to 2/3/5, preserving historical load.

ALTER TABLE activity_types ADD COLUMN default_exertion INTEGER NOT NULL DEFAULT 3
  CHECK (default_exertion BETWEEN 1 AND 5);

UPDATE activity_types
SET default_exertion = CASE LOWER(COALESCE(default_energy_cost, 'Medium'))
    WHEN 'low' THEN 2
    WHEN 'high' THEN 5
    ELSE 3
END;

ALTER TABLE activity_log ADD COLUMN exertion INTEGER NOT NULL DEFAULT 3
  CHECK (exertion BETWEEN 1 AND 5);

UPDATE activity_log
SET exertion = CASE LOWER(COALESCE(energy_cost, (
      SELECT default_energy_cost FROM activity_types WHERE activity_types.id = activity_log.activity_type_id
    )))
    WHEN 'low' THEN 2
    WHEN 'high' THEN 5
    ELSE 3
END;

ALTER TABLE activity_slots ADD COLUMN exertion INTEGER
  CHECK (exertion IS NULL OR exertion BETWEEN 1 AND 5);

-- NULL while history is being reconstructed, then filled from activity_log where possible.
ALTER TABLE activity_slots ADD COLUMN applied_exertion INTEGER
  CHECK (applied_exertion IS NULL OR applied_exertion BETWEEN 1 AND 5);

UPDATE activity_slots
SET applied_exertion = exertion
WHERE exertion IS NOT NULL;

-- Reconstruct the effective values of auto-default slots from the persisted activity_log
-- roll-up. The log is authoritative because it was built from these slots at the time they
-- were last edited; an explicit slot override is removed from the corresponding log count.
CREATE TEMP TABLE activity_exertion_needed AS
WITH log_counts AS (
    SELECT log_date, activity_type_id, exertion,
           CAST(ROUND(SUM(duration_hours * 2.0)) AS INTEGER) AS slot_count
    FROM activity_log
    GROUP BY log_date, activity_type_id, exertion
),
explicit_counts AS (
    SELECT log_date, activity_type_id, exertion, COUNT(*) AS slot_count
    FROM activity_slots
    WHERE exertion IS NOT NULL
    GROUP BY log_date, activity_type_id, exertion
)
SELECT l.log_date,
       l.activity_type_id,
       l.exertion,
       MAX(l.slot_count - COALESCE(e.slot_count, 0), 0) AS slot_count
FROM log_counts l
LEFT JOIN explicit_counts e
  ON e.log_date = l.log_date
 AND e.activity_type_id = l.activity_type_id
 AND e.exertion = l.exertion
WHERE MAX(l.slot_count - COALESCE(e.slot_count, 0), 0) > 0;

CREATE TEMP TABLE activity_exertion_units AS
WITH RECURSIVE numbers(n) AS (
    SELECT 1
    UNION ALL
    SELECT n + 1 FROM numbers WHERE n < 48
)
SELECT n.log_date,
       n.activity_type_id,
       n.exertion,
       ROW_NUMBER() OVER (
           PARTITION BY n.log_date, n.activity_type_id
           ORDER BY n.exertion, seq.n
       ) AS slot_rank
FROM activity_exertion_needed n
JOIN numbers seq ON seq.n <= n.slot_count;

CREATE TEMP TABLE activity_unresolved_slots AS
SELECT rowid AS row_id,
       ROW_NUMBER() OVER (
           PARTITION BY log_date, activity_type_id
           ORDER BY slot_index
       ) AS slot_rank
FROM activity_slots
WHERE applied_exertion IS NULL;

UPDATE activity_slots
SET applied_exertion = (
    SELECT units.exertion
    FROM activity_unresolved_slots listed
    JOIN activity_exertion_units units
      ON units.log_date = activity_slots.log_date
     AND units.activity_type_id = activity_slots.activity_type_id
     AND units.slot_rank = listed.slot_rank
    WHERE listed.row_id = activity_slots.rowid
)
WHERE applied_exertion IS NULL;

-- If a log is missing or inconsistent, keep the current type default rather than inventing a value.
UPDATE activity_slots
SET applied_exertion = COALESCE(
    (SELECT default_exertion FROM activity_types WHERE id = activity_slots.activity_type_id),
    3
)
WHERE applied_exertion IS NULL;

DROP TABLE activity_unresolved_slots;
DROP TABLE activity_exertion_units;
DROP TABLE activity_exertion_needed;
