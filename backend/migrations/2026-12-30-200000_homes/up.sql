-- A home has its devices, rules, phones, zone and tariff, and can be shared.
-- Every user owns at least one; an empty name is "my home" in the app's language.
CREATE TABLE homes (
    id SERIAL PRIMARY KEY,
    owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL DEFAULT '',
    zone TEXT NOT NULL DEFAULT 'peninsula',
    tariff TEXT NOT NULL DEFAULT 'pvpc',
    tariff_margin DOUBLE PRECISION NOT NULL DEFAULT 0,
    created_at TIMESTAMP NOT NULL DEFAULT NOW()
);
CREATE INDEX idx_homes_owner_id ON homes(owner_id);
INSERT INTO homes (owner_id, zone, tariff, tariff_margin)
    SELECT id, zone, tariff, tariff_margin FROM users ORDER BY id;

-- The people it is shared with (not the owner)
CREATE TABLE home_members (
    home_id INTEGER NOT NULL REFERENCES homes(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    joined_at TIMESTAMP NOT NULL,
    PRIMARY KEY (home_id, user_id)
);
CREATE INDEX idx_home_members_user_id ON home_members(user_id);

-- Single-use codes; only their SHA-256 is stored
CREATE TABLE home_invites (
    id SERIAL PRIMARY KEY,
    home_id INTEGER NOT NULL REFERENCES homes(id) ON DELETE CASCADE,
    code_hash TEXT NOT NULL UNIQUE,
    created_at TIMESTAMP NOT NULL,
    expires_at TIMESTAMP NOT NULL,
    used_at TIMESTAMP
);

-- Each device is in a home, whichever provider account it comes from
ALTER TABLE devices ADD COLUMN home_id INTEGER REFERENCES homes(id) ON DELETE CASCADE;
UPDATE devices d SET home_id = h.id
    FROM user_integrations i JOIN homes h ON h.owner_id = i.user_id
    WHERE i.id = d.integration_id;
ALTER TABLE devices ALTER COLUMN home_id SET NOT NULL;
ALTER TABLE devices ADD CONSTRAINT devices_id_home_id_key UNIQUE (id, home_id);
CREATE INDEX idx_devices_home_id ON devices(home_id);

-- A rule is in its device's home, and moves with it
ALTER TABLE automation_rules ADD COLUMN home_id INTEGER;
UPDATE automation_rules r SET home_id = d.home_id FROM devices d WHERE d.id = r.device_id;
ALTER TABLE automation_rules ALTER COLUMN home_id SET NOT NULL;
ALTER TABLE automation_rules ADD CONSTRAINT automation_rules_device_home_fkey
    FOREIGN KEY (device_id, home_id) REFERENCES devices(id, home_id)
    ON UPDATE CASCADE ON DELETE CASCADE;
CREATE INDEX idx_automation_rules_home_id ON automation_rules(home_id);
ALTER TABLE automation_rules DROP COLUMN user_id;

-- A phone can watch several homes: one row for each
ALTER TABLE phones ADD COLUMN home_id INTEGER REFERENCES homes(id) ON DELETE CASCADE;
UPDATE phones p SET home_id = h.id FROM homes h WHERE h.owner_id = p.user_id;
ALTER TABLE phones ALTER COLUMN home_id SET NOT NULL;
ALTER TABLE phones DROP CONSTRAINT phones_user_id_installation_id_key;
ALTER TABLE phones ADD CONSTRAINT phones_home_id_installation_id_key UNIQUE (home_id, installation_id);

ALTER TABLE users DROP COLUMN zone, DROP COLUMN tariff, DROP COLUMN tariff_margin;
