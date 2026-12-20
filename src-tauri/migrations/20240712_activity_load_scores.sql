-- Activity load is now four per-domain scores per category (0-5: Physical, Social,
-- Cognitive, Sensory) instead of one energy weight feeding a single load group.
--
-- Load in a domain = hours x domain-score factor x exertion factor, with the same
-- factor curve for both (0 = none, 1 = 0.5, 2 = 0.7, 3 = 1.0, 4 = 1.5, 5 = 2.0).
-- Total load is the sum of the four domains, so a category that draws on several
-- domains counts in each bar. `energy_weight` and `load_group` are retired.
--
-- A slot (and the activity_log roll-up row it produces) can name an optional secondary
-- activity: the slot then takes the higher of the two activities' scores per domain
-- (both happen in the same half hour, so the hour is not counted twice). It can also
-- carry explicit per-occurrence scores that override the category/combined value for
-- that slot only. NULL overrides follow the category scores, so retuning a category
-- still recomputes all non-overridden history.
--
-- Seed defaults for the standard categories were tuned for a four-domain split; any
-- other (custom) category gets its old single group's weight mapped onto one domain
-- (round(3 x weight), since a score of 3 is the neutral 1.0 factor).

ALTER TABLE activity_categories ADD COLUMN physical_score INTEGER NOT NULL DEFAULT 0
    CHECK (physical_score BETWEEN 0 AND 5);
ALTER TABLE activity_categories ADD COLUMN social_score INTEGER NOT NULL DEFAULT 0
    CHECK (social_score BETWEEN 0 AND 5);
ALTER TABLE activity_categories ADD COLUMN cognitive_score INTEGER NOT NULL DEFAULT 0
    CHECK (cognitive_score BETWEEN 0 AND 5);
ALTER TABLE activity_categories ADD COLUMN sensory_score INTEGER NOT NULL DEFAULT 0
    CHECK (sensory_score BETWEEN 0 AND 5);

ALTER TABLE activity_slots ADD COLUMN secondary_type_id INTEGER;
ALTER TABLE activity_slots ADD COLUMN physical_score INTEGER
    CHECK (physical_score IS NULL OR physical_score BETWEEN 0 AND 5);
ALTER TABLE activity_slots ADD COLUMN social_score INTEGER
    CHECK (social_score IS NULL OR social_score BETWEEN 0 AND 5);
ALTER TABLE activity_slots ADD COLUMN cognitive_score INTEGER
    CHECK (cognitive_score IS NULL OR cognitive_score BETWEEN 0 AND 5);
ALTER TABLE activity_slots ADD COLUMN sensory_score INTEGER
    CHECK (sensory_score IS NULL OR sensory_score BETWEEN 0 AND 5);

ALTER TABLE activity_log ADD COLUMN secondary_type_id INTEGER;
ALTER TABLE activity_log ADD COLUMN physical_score INTEGER
    CHECK (physical_score IS NULL OR physical_score BETWEEN 0 AND 5);
ALTER TABLE activity_log ADD COLUMN social_score INTEGER
    CHECK (social_score IS NULL OR social_score BETWEEN 0 AND 5);
ALTER TABLE activity_log ADD COLUMN cognitive_score INTEGER
    CHECK (cognitive_score IS NULL OR cognitive_score BETWEEN 0 AND 5);
ALTER TABLE activity_log ADD COLUMN sensory_score INTEGER
    CHECK (sensory_score IS NULL OR sensory_score BETWEEN 0 AND 5);

-- Generic backfill for custom categories: the old bucket gets the weight as a score.
UPDATE activity_categories SET
    physical_score  = CASE WHEN load_group = 'physical'
        THEN MIN(5, CAST(ROUND(COALESCE(energy_weight, 0) * 3) AS INTEGER)) ELSE 0 END,
    cognitive_score = CASE WHEN load_group = 'cognitive'
        THEN MIN(5, CAST(ROUND(COALESCE(energy_weight, 0) * 3) AS INTEGER)) ELSE 0 END,
    sensory_score   = CASE WHEN load_group = 'sensory'
        THEN MIN(5, CAST(ROUND(COALESCE(energy_weight, 0) * 3) AS INTEGER)) ELSE 0 END,
    social_score    = 0;

-- Standard categories: explicit four-domain defaults (editable on the Activity page).
UPDATE activity_categories SET physical_score = 0, social_score = 0, cognitive_score = 0, sensory_score = 0 WHERE name = 'Sleep & rest';
UPDATE activity_categories SET physical_score = 3, social_score = 1, cognitive_score = 1, sensory_score = 0 WHERE name = 'Household';
UPDATE activity_categories SET physical_score = 2, social_score = 3, cognitive_score = 2, sensory_score = 1 WHERE name = 'Care & family';
UPDATE activity_categories SET physical_score = 4, social_score = 1, cognitive_score = 0, sensory_score = 1 WHERE name = 'Movement & outdoors';
UPDATE activity_categories SET physical_score = 1, social_score = 1, cognitive_score = 2, sensory_score = 2 WHERE name = 'Errands & travel';
UPDATE activity_categories SET physical_score = 0, social_score = 1, cognitive_score = 4, sensory_score = 1 WHERE name = 'Work & admin';
UPDATE activity_categories SET physical_score = 0, social_score = 0, cognitive_score = 2, sensory_score = 3 WHERE name = 'Screen & media';
UPDATE activity_categories SET physical_score = 1, social_score = 0, cognitive_score = 3, sensory_score = 1 WHERE name = 'Hobbies & creative';
UPDATE activity_categories SET physical_score = 1, social_score = 4, cognitive_score = 1, sensory_score = 2 WHERE name = 'Social & visitors';
UPDATE activity_categories SET physical_score = 1, social_score = 1, cognitive_score = 2, sensory_score = 2 WHERE name = 'Health & appointments';
UPDATE activity_categories SET physical_score = 1, social_score = 2, cognitive_score = 4, sensory_score = 2 WHERE name = 'Stress & hard moments';

ALTER TABLE activity_categories DROP COLUMN energy_weight;
ALTER TABLE activity_categories DROP COLUMN load_group;
