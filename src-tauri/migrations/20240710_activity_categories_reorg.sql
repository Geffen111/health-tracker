-- Reorganise activity categories from intensity-split buckets ("Physical - High",
-- "Social - Medium", etc.) into clean life-domain categories now that per-activity and
-- per-occurrence intensity is handled on the 1-5 exertion scale (with Sleep at 0).
-- Known activities are re-homed by name; custom categories and custom activities stay intact.

ALTER TABLE activity_categories ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 100;

-- Preserve an existing "Sleep" category ID by renaming it to "Sleep & rest" if needed.
UPDATE activity_categories
SET name = 'Sleep & rest'
WHERE name = 'Sleep'
  AND NOT EXISTS (SELECT 1 FROM activity_categories WHERE name = 'Sleep & rest');

INSERT OR IGNORE INTO activity_categories (name, energy_weight, load_group, sort_order) VALUES
    ('Sleep & rest',          0.0, 'sensory',   10),
    ('Household',             0.7, 'physical',  20),
    ('Care & family',         1.0, 'sensory',   30),
    ('Movement & outdoors',   0.9, 'physical',  40),
    ('Errands & travel',      0.8, 'physical',  50),
    ('Work & admin',          1.2, 'cognitive', 60),
    ('Screen & media',        0.6, 'sensory',   70),
    ('Hobbies & creative',    0.5, 'cognitive', 80),
    ('Social & visitors',     1.0, 'sensory',   90),
    ('Health & appointments', 1.0, 'sensory',  100),
    ('Stress & hard moments', 1.3, 'sensory',  110);

UPDATE activity_categories SET energy_weight = 0.0, load_group = 'sensory',   sort_order = 10  WHERE name = 'Sleep & rest';
UPDATE activity_categories SET energy_weight = 0.7, load_group = 'physical',  sort_order = 20  WHERE name = 'Household';
UPDATE activity_categories SET energy_weight = 1.0, load_group = 'sensory',   sort_order = 30  WHERE name = 'Care & family';
UPDATE activity_categories SET energy_weight = 0.9, load_group = 'physical',  sort_order = 40  WHERE name = 'Movement & outdoors';
UPDATE activity_categories SET energy_weight = 0.8, load_group = 'physical',  sort_order = 50  WHERE name = 'Errands & travel';
UPDATE activity_categories SET energy_weight = 1.2, load_group = 'cognitive', sort_order = 60  WHERE name = 'Work & admin';
UPDATE activity_categories SET energy_weight = 0.6, load_group = 'sensory',   sort_order = 70  WHERE name = 'Screen & media';
UPDATE activity_categories SET energy_weight = 0.5, load_group = 'cognitive', sort_order = 80  WHERE name = 'Hobbies & creative';
UPDATE activity_categories SET energy_weight = 1.0, load_group = 'sensory',   sort_order = 90  WHERE name = 'Social & visitors';
UPDATE activity_categories SET energy_weight = 1.0, load_group = 'sensory',   sort_order = 100 WHERE name = 'Health & appointments';
UPDATE activity_categories SET energy_weight = 1.3, load_group = 'sensory',   sort_order = 110 WHERE name = 'Stress & hard moments';

-- Move known seeded & user activities into their domain categories.
UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Sleep & rest')
WHERE name IN ('Sleep', 'Dozing/Resting/Nothing');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Household')
WHERE name IN ('Breakfast / morning routine', 'Showering/Bathroom', 'Bedtime routine', 'Cooking', 'Cleaning', 'Ironing');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Care & family')
WHERE name IN ('Time with Augie', 'Playing with Augie', 'School routine with Augie', 'Family dinner time', 'Family hangout time', 'Augie''s Friends Over');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Movement & outdoors')
WHERE name IN ('Walking', 'Swimming', 'Yard Work', 'Sauna');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Errands & travel')
WHERE name IN ('Shopping', 'Driving', 'Train travel');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Work & admin')
WHERE name IN ('Work at Office', 'Work from Home', 'Admin - Emails/Bills');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Screen & media')
WHERE name IN ('Phone', 'Watching TV', 'Gaming', 'Computer Use', 'Smart Home');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Hobbies & creative')
WHERE name IN ('Reading', 'Guitar / Music', 'Model Ship', 'Recording', 'AI use');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Social & visitors')
WHERE name IN ('Visitors Over', 'Visiting Neighbours', 'Café/Restaurant', 'Cafe', 'Cinema', 'Socialising out of the house');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Health & appointments')
WHERE name IN ('Appointments');

UPDATE activity_types
SET category_id = (SELECT id FROM activity_categories WHERE name = 'Stress & hard moments')
WHERE name IN ('Anxiety', 'Family Stress', 'Work Stress');

-- Ensure Sleep exists with zero exertion on fresh installs as well.
INSERT OR IGNORE INTO activity_types (name, category_id, default_energy_cost, default_exertion, archived)
VALUES ('Sleep', (SELECT id FROM activity_categories WHERE name = 'Sleep & rest'), 'Low', 0, 0);

UPDATE activity_types
SET default_exertion = 0, default_energy_cost = 'Low'
WHERE LOWER(TRIM(name)) = 'sleep';

-- Add intensity-specific Augie presets when Augie activities are present so variable
-- moments (quiet bedtime reading vs active play vs bath/bedtime struggle) are easy to pick.
INSERT OR IGNORE INTO activity_types (name, category_id, default_energy_cost, default_exertion, archived)
SELECT 'Augie - Quiet time / reading', id, 'Low', 2, 0
FROM activity_categories
WHERE name = 'Care & family'
  AND EXISTS (SELECT 1 FROM activity_types WHERE name LIKE '%Augie%');

INSERT OR IGNORE INTO activity_types (name, category_id, default_energy_cost, default_exertion, archived)
SELECT 'Augie - Active play', id, 'High', 4, 0
FROM activity_categories
WHERE name = 'Care & family'
  AND EXISTS (SELECT 1 FROM activity_types WHERE name LIKE '%Augie%');

INSERT OR IGNORE INTO activity_types (name, category_id, default_energy_cost, default_exertion, archived)
SELECT 'Augie - Bath / bedtime', id, 'High', 4, 0
FROM activity_categories
WHERE name = 'Care & family'
  AND EXISTS (SELECT 1 FROM activity_types WHERE name LIKE '%Augie%');

-- Remove obsolete legacy categories only when no activity type points to them.
DELETE FROM activity_categories
WHERE name IN (
    'Physical / Active', 'Physical - High', 'Physical - Medium', 'Physical - Low',
    'Domestic', 'Domestic - High', 'Domestic - Medium', 'Domestic - Low',
    'Cognitive / Active', 'Cognitive - High', 'Cognitive - Medium', 'Cognitive - Low',
    'Social', 'Social - High', 'Social - Medium', 'Social - Low',
    'Screen / Sedentary', 'Screen - Active', 'Hobby / Creative'
)
  AND NOT EXISTS (
      SELECT 1 FROM activity_types WHERE activity_types.category_id = activity_categories.id
  );
