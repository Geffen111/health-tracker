-- Exact tablet breakdown chosen when logging a dose: JSON object mapping
-- medication_supplies.id -> tablet count (e.g. {"1": 1, "2": 1} for one 8 mg
-- and one 4 mg tablet). NULL for older or single-strength doses, which fall
-- back to splitting dose_amount across the med's supplies largest-first.
ALTER TABLE medication_doses ADD COLUMN tablet_counts TEXT;
