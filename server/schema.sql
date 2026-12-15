CREATE TABLE IF NOT EXISTS upload (
    id bigserial PRIMARY KEY,
    received_at timestamptz DEFAULT now(),
    source text,
    zone text,
    realm text,
    started_at timestamptz NULL,
    ended_at timestamptz NULL,
    sha256 text UNIQUE,
    next_raid text,
    note text
);

CREATE TABLE IF NOT EXISTS player_score (
    id bigserial PRIMARY KEY,
    upload_id bigint REFERENCES upload (id) ON DELETE CASCADE,
    name text,
    realm text,
    class text,
    role text,
    gear_score int,
    gear_tier text,
    damage bigint,
    healing bigint,
    overheal bigint,
    damage_taken bigint,
    deaths int,
    dps numeric,
    hps numeric,
    dtps numeric,
    dps_score numeric,
    heal_score numeric,
    tank_score numeric,
    dps_tier text,
    heal_tier text,
    tank_tier text,
    invite text,
    rubric jsonb,
    coach jsonb,
    coach_status text
);

CREATE INDEX IF NOT EXISTS player_score_name_idx ON player_score (name);
