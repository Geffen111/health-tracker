-- Optional readings taken at a calibration: the cuff reading the watch was calibrated
-- against, and the watch's own reading just before it was recalibrated. When recorded
-- they anchor the calibration adjustment directly instead of inferring the step from
-- the watch series; older rows keep NULL and are still estimated.
ALTER TABLE watch_calibration ADD COLUMN cuff_systolic INTEGER;
ALTER TABLE watch_calibration ADD COLUMN cuff_diastolic INTEGER;
ALTER TABLE watch_calibration ADD COLUMN watch_systolic INTEGER;
ALTER TABLE watch_calibration ADD COLUMN watch_diastolic INTEGER;
