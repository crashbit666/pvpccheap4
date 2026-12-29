-- Phones that tell whether they are at home, for the rules that only run
-- when somebody is ("only_home" in the config). No position is stored.
CREATE TABLE phones (
    id SERIAL PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    installation_id TEXT NOT NULL,
    name TEXT NOT NULL,
    at_home BOOLEAN NOT NULL,
    seen_at TIMESTAMP NOT NULL,
    UNIQUE (user_id, installation_id)
);
