-- Table-driven quest catalog for reward EXP, bits, and JSONB reward item lists.

CREATE TABLE IF NOT EXISTS quest_catalog (
    quest_id INTEGER PRIMARY KEY CHECK (quest_id > 0),
    reward_exp BIGINT NOT NULL DEFAULT 0 CHECK (reward_exp >= 0),
    reward_bits BIGINT NOT NULL DEFAULT 0 CHECK (reward_bits >= 0),
    reward_items JSONB NOT NULL DEFAULT '[]'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
