-- Since when the phone is away (NULL at home): a rule can wait some hours
-- before pausing, e.g. to stop only during the holidays
ALTER TABLE phones ADD COLUMN away_since TIMESTAMP;
UPDATE phones SET away_since = seen_at WHERE NOT at_home;
