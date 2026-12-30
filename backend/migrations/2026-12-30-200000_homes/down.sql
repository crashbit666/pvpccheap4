-- Back to one home per user: the first one's zone and tariff
ALTER TABLE users
    ADD COLUMN zone TEXT NOT NULL DEFAULT 'peninsula',
    ADD COLUMN tariff TEXT NOT NULL DEFAULT 'pvpc',
    ADD COLUMN tariff_margin DOUBLE PRECISION NOT NULL DEFAULT 0;
UPDATE users u SET zone = h.zone, tariff = h.tariff, tariff_margin = h.tariff_margin
    FROM (SELECT DISTINCT ON (owner_id) * FROM homes ORDER BY owner_id, id) h
    WHERE h.owner_id = u.id;

-- Only the owners' phones, in their first home
DELETE FROM phones p WHERE p.home_id <> (SELECT min(id) FROM homes WHERE owner_id = p.user_id)
    OR NOT EXISTS (SELECT 1 FROM homes WHERE owner_id = p.user_id);
ALTER TABLE phones DROP COLUMN home_id;
ALTER TABLE phones ADD CONSTRAINT phones_user_id_installation_id_key UNIQUE (user_id, installation_id);

ALTER TABLE automation_rules ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
UPDATE automation_rules r SET user_id = h.owner_id FROM homes h WHERE h.id = r.home_id;
ALTER TABLE automation_rules ALTER COLUMN user_id SET NOT NULL;
CREATE INDEX idx_automation_rules_user_id ON automation_rules(user_id);
ALTER TABLE automation_rules DROP COLUMN home_id;

ALTER TABLE devices DROP COLUMN home_id;
DROP TABLE home_invites;
DROP TABLE home_members;
DROP TABLE homes;
