-- Consolidated Baseline 001: Core accounts, servers, server configuration, and characters.
-- Idempotent DDL with referential integrity, domain CHECK constraints, and case-insensitive uniqueness.

CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE IF NOT EXISTS accounts (
    id BIGSERIAL PRIMARY KEY,
    username VARCHAR(32) NOT NULL UNIQUE,
    password_hash VARCHAR(255) NOT NULL,
    email VARCHAR(128) NOT NULL,
    access_level SMALLINT NOT NULL DEFAULT 0 CHECK (access_level IN (0, 1, 2)),
    secondary_password VARCHAR(255),
    suspension_remaining_seconds BIGINT CHECK (
        suspension_remaining_seconds IS NULL
        OR (suspension_remaining_seconds >= 0 AND suspension_remaining_seconds <= 4294967295)
    ),
    suspension_reason VARCHAR(255),
    welcome_sent BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_accounts_lower_username
    ON accounts (LOWER(username));

CREATE TABLE IF NOT EXISTS servers (
    id INT PRIMARY KEY CHECK (id >= 0),
    name VARCHAR(64) NOT NULL,
    maintenance BOOLEAN NOT NULL DEFAULT FALSE,
    overloaded BOOLEAN NOT NULL DEFAULT FALSE,
    is_new BOOLEAN NOT NULL DEFAULT FALSE,
    character_count SMALLINT NOT NULL DEFAULT 0 CHECK (character_count BETWEEN 0 AND 255)
);

CREATE TABLE IF NOT EXISTS server_config (
    key VARCHAR(64) PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE SEQUENCE IF NOT EXISTS character_general_handler_seq
    START WITH 14000
    INCREMENT BY 1
    MINVALUE 10001;

CREATE TABLE IF NOT EXISTS characters (
    id BIGSERIAL PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    slot SMALLINT NOT NULL CHECK (slot BETWEEN 0 AND 255),
    name VARCHAR(32) NOT NULL,
    model INT NOT NULL DEFAULT 80001,
    level SMALLINT NOT NULL DEFAULT 1 CHECK (level BETWEEN 1 AND 255),
    current_experience BIGINT NOT NULL DEFAULT 0 CHECK (current_experience >= 0),
    general_handler INT NOT NULL DEFAULT 0 CHECK (general_handler >= 0),
    partner_handler INT NOT NULL DEFAULT 0 CHECK (partner_handler >= 0),

    -- World & partner coordinates
    current_map_id SMALLINT NOT NULL DEFAULT 105,
    current_x INT NOT NULL DEFAULT 39375,
    current_y INT NOT NULL DEFAULT 30935,
    current_z REAL NOT NULL DEFAULT 0.0,
    partner_current_x INT NOT NULL DEFAULT 39375,
    partner_current_y INT NOT NULL DEFAULT 30935,
    partner_current_z REAL NOT NULL DEFAULT 0.0,

    -- Tamer resources, state, and currencies
    hp INT NOT NULL DEFAULT 1000 CHECK (hp > 0),
    ds INT NOT NULL DEFAULT 1000 CHECK (ds > 0),
    current_hp INT NOT NULL DEFAULT 1000 CHECK (current_hp >= 0),
    current_ds INT NOT NULL DEFAULT 1000 CHECK (current_ds >= 0),
    state SMALLINT NOT NULL DEFAULT 0 CHECK (state BETWEEN 0 AND 255),
    channel SMALLINT NOT NULL DEFAULT 0 CHECK (channel BETWEEN 0 AND 255),
    current_condition INT NOT NULL DEFAULT 0,
    xgauge INT NOT NULL DEFAULT 0 CHECK (xgauge >= 0),
    xcrystals SMALLINT NOT NULL DEFAULT 0 CHECK (xcrystals >= 0),
    bits BIGINT NOT NULL DEFAULT 0 CHECK (bits >= 0),
    server_experience INT NOT NULL DEFAULT 1000 CHECK (server_experience >= 0),
    premium INT NOT NULL DEFAULT 0 CHECK (premium >= 0),
    silk INT NOT NULL DEFAULT 0 CHECK (silk >= 0),
    membership_seconds BIGINT NOT NULL DEFAULT 0 CHECK (membership_seconds BETWEEN 0 AND 4294967295),
    digimon_slots SMALLINT NOT NULL DEFAULT 7 CHECK (digimon_slots BETWEEN 1 AND 255),
    archive_slots INT NOT NULL DEFAULT 7 CHECK (archive_slots >= 0),
    current_title INT NOT NULL DEFAULT 0 CHECK (current_title BETWEEN 0 AND 65535),
    damage_skin_id INT NOT NULL DEFAULT 0,
    deck_buff_id INT NOT NULL DEFAULT 0,
    jump_booster_count INT NOT NULL DEFAULT 0 CHECK (jump_booster_count >= 0),

    -- Active partner snapshot columns (kept in sync with partner_slots)
    partner_current_slot SMALLINT NOT NULL DEFAULT 1 CHECK (partner_current_slot BETWEEN 1 AND 255),
    partner_name VARCHAR(64) NOT NULL DEFAULT '',
    partner_level SMALLINT NOT NULL DEFAULT 1 CHECK (partner_level BETWEEN 1 AND 255),
    partner_model INT NOT NULL DEFAULT 31001,
    partner_current_type INT NOT NULL DEFAULT 31001,
    partner_hp INT NOT NULL DEFAULT 1000 CHECK (partner_hp > 0),
    partner_ds INT NOT NULL DEFAULT 1000 CHECK (partner_ds > 0),
    partner_current_hp INT NOT NULL DEFAULT 1000 CHECK (partner_current_hp >= 0),
    partner_current_ds INT NOT NULL DEFAULT 1000 CHECK (partner_current_ds >= 0),
    partner_exp BIGINT NOT NULL DEFAULT 0 CHECK (partner_exp >= 0),
    partner_transcendence_exp BIGINT NOT NULL DEFAULT 0 CHECK (partner_transcendence_exp >= 0),
    partner_memory_skills JSONB NOT NULL DEFAULT '[0,0,0,0]'::jsonb,

    -- Structured JSONB aggregates
    inventory JSONB NOT NULL DEFAULT '{"bits":0,"size":30,"items":[]}'::jsonb,
    warehouse JSONB NOT NULL DEFAULT '{"bits":0,"size":21,"items":[]}'::jsonb,
    extra_inventory JSONB NOT NULL DEFAULT '{"bits":0,"size":200,"items":[]}'::jsonb,
    account_warehouse JSONB DEFAULT '{"bits":0,"size":14,"items":[]}'::jsonb,
    seal_list JSONB NOT NULL DEFAULT '{"seal_leader_id":0,"seals":[]}'::jsonb,
    guild_snapshot JSONB,
    xai_snapshot JSONB,
    active_buffs JSONB NOT NULL DEFAULT '[]'::jsonb,
    friends JSONB NOT NULL DEFAULT '[]'::jsonb,
    foes JSONB NOT NULL DEFAULT '[]'::jsonb,
    friended_character_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    friend_list JSONB NOT NULL DEFAULT '[]'::jsonb,
    map_regions JSONB NOT NULL DEFAULT '[]'::jsonb,
    equipment JSONB NOT NULL DEFAULT '[]'::jsonb,
    digivice JSONB NOT NULL DEFAULT '{}'::jsonb,
    daily_reward JSONB NOT NULL DEFAULT '{}'::jsonb,
    attendance JSONB NOT NULL DEFAULT '{}'::jsonb,
    available_channels JSONB NOT NULL DEFAULT '[{"channel":0,"load":1},{"channel":1,"load":1},{"channel":2,"load":1}]'::jsonb,
    partner_slots JSONB NOT NULL DEFAULT '[]'::jsonb,
    encyclopedia JSONB NOT NULL DEFAULT '{"entries":[]}'::jsonb,
    union_hack_slots JSONB NOT NULL DEFAULT '[]'::jsonb,
    quest_progress JSONB NOT NULL DEFAULT '{}'::jsonb,
    npc_repurchase_log JSONB NOT NULL DEFAULT '[]'::jsonb,
    hatch_state JSONB NOT NULL DEFAULT '{}'::jsonb,
    digimon_archive JSONB NOT NULL DEFAULT '[]'::jsonb,
    user_settings JSONB NOT NULL DEFAULT '[]'::jsonb,
    owned_titles JSONB NOT NULL DEFAULT '[]'::jsonb,
    cash_shop_history JSONB NOT NULL DEFAULT '[]'::jsonb,
    reward_storage JSONB NOT NULL DEFAULT '[]'::jsonb,
    gift_storage JSONB NOT NULL DEFAULT '[]'::jsonb,
    tamer_shop_listings JSONB NOT NULL DEFAULT '[]'::jsonb,
    season_pass JSONB NOT NULL DEFAULT '{}'::jsonb,

    UNIQUE (account_id, slot)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_characters_lower_name
    ON characters (LOWER(name));

CREATE INDEX IF NOT EXISTS idx_characters_name_trgm
    ON characters USING GIN (name gin_trgm_ops);

CREATE INDEX IF NOT EXISTS idx_characters_map_channel
    ON characters (current_map_id, channel);
