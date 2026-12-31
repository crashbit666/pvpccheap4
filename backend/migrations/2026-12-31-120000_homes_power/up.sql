-- Contracted power of the home (kW), to work out the fixed part of the bill
-- and, in the Canaries, the IGIC rate. NULL until the owner sets it.
ALTER TABLE homes ADD COLUMN power_kw DOUBLE PRECISION;

-- The social bonus of the home ('none', 'vulnerable' or 'severe'), the yearly
-- energy it covers and what the home uses in a year (both from the bill)
ALTER TABLE homes ADD COLUMN social_bonus TEXT NOT NULL DEFAULT 'none';
ALTER TABLE homes ADD COLUMN social_limit_kwh INTEGER;
ALTER TABLE homes ADD COLUMN yearly_kwh DOUBLE PRECISION;
