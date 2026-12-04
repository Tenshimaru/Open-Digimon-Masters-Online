-- Draft Baseline 007 (DB-Cycle 4 — Hot-Churn JSONB Aggregate Normalization):
-- Replaces full-blob JSONB rewrites on `characters` and `guilds` with normalized,
-- FK-enforced, BYTEA-compact child tables for O(1) slot/partner/seal/quest/relation updates
-- and true account-wide shared storage (`account_warehouses` + `account_warehouse_items`).

-- =============================================================================
-- 1. Normalized Guild Tables (replaces guilds.snapshot & characters.guild_snapshot fan-out)
-- =============================================================================

ALTER TABLE guilds
    ADD COLUMN IF NOT EXISTS level SMALLINT NOT NULL DEFAULT 1 CHECK (level BETWEEN 1 AND 255),
    ADD COLUMN IF NOT EXISTS current_experience INT NOT NULL DEFAULT 0 CHECK (current_experience >= 0),
    ADD COLUMN IF NOT EXISTS extra_slots INT NOT NULL DEFAULT 0 CHECK (extra_slots >= 0),
    ADD COLUMN IF NOT EXISTS rank_position SMALLINT NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS guild_members (
    guild_id INT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    character_id BIGINT NOT NULL UNIQUE REFERENCES characters(id) ON DELETE CASCADE,
    authority SMALLINT NOT NULL DEFAULT 5 CHECK (authority BETWEEN 1 AND 5),
    contribution INT NOT NULL DEFAULT 0 CHECK (contribution >= 0),
    joined_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (guild_id, character_id)
);

CREATE TABLE IF NOT EXISTS guild_authorities (
    guild_id INT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    class_id SMALLINT NOT NULL CHECK (class_id BETWEEN 1 AND 5),
    title VARCHAR(64) NOT NULL DEFAULT '',
    duty VARCHAR(128) NOT NULL DEFAULT '',
    PRIMARY KEY (guild_id, class_id)
);

CREATE TABLE IF NOT EXISTS guild_history (
    id BIGSERIAL PRIMARY KEY,
    guild_id INT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    historic_type SMALLINT NOT NULL CHECK (historic_type BETWEEN 0 AND 255),
    date_utc_seconds BIGINT NOT NULL DEFAULT 0 CHECK (date_utc_seconds BETWEEN 0 AND 4294967295),
    master_class SMALLINT NOT NULL DEFAULT 1 CHECK (master_class BETWEEN 0 AND 255),
    master_name VARCHAR(32) NOT NULL DEFAULT '',
    member_class SMALLINT NOT NULL DEFAULT 5 CHECK (member_class BETWEEN 0 AND 255),
    member_name VARCHAR(32) NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_guild_history_recent
    ON guild_history (guild_id, date_utc_seconds DESC, id DESC);

-- =============================================================================
-- 2. Normalized Item Containers & True Account-Wide Warehouse
--    container_kind:
--      0 = inventory, 1 = warehouse, 2 = extra_inventory,
--      3 = equipment, 4 = reward_storage, 5 = gift_storage, 6 = npc_repurchase_log
-- =============================================================================

CREATE TABLE IF NOT EXISTS character_containers (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    container_kind SMALLINT NOT NULL CHECK (container_kind BETWEEN 0 AND 6),
    size_slots INT NOT NULL DEFAULT 0 CHECK (size_slots BETWEEN 0 AND 65535),
    PRIMARY KEY (character_id, container_kind)
);

CREATE TABLE IF NOT EXISTS character_items (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    container_kind SMALLINT NOT NULL CHECK (container_kind BETWEEN 0 AND 6),
    slot_idx SMALLINT NOT NULL CHECK (slot_idx >= 0),
    item_id INT NOT NULL CHECK (item_id > 0),
    amount INT NOT NULL CHECK (amount > 0),
    record_bytes BYTEA NOT NULL CHECK (octet_length(record_bytes) = 69),
    PRIMARY KEY (character_id, container_kind, slot_idx)
);

CREATE INDEX IF NOT EXISTS idx_character_items_item_lookup
    ON character_items (character_id, container_kind, item_id);

CREATE TABLE IF NOT EXISTS account_warehouses (
    account_id BIGINT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    size_slots INT NOT NULL DEFAULT 14 CHECK (size_slots BETWEEN 0 AND 65535),
    bits BIGINT NOT NULL DEFAULT 0 CHECK (bits >= 0)
);

CREATE TABLE IF NOT EXISTS account_warehouse_items (
    account_id BIGINT NOT NULL REFERENCES account_warehouses(account_id) ON DELETE CASCADE,
    slot_idx SMALLINT NOT NULL CHECK (slot_idx >= 0),
    item_id INT NOT NULL CHECK (item_id > 0),
    amount INT NOT NULL CHECK (amount > 0),
    record_bytes BYTEA NOT NULL CHECK (octet_length(record_bytes) = 69),
    PRIMARY KEY (account_id, slot_idx)
);

CREATE INDEX IF NOT EXISTS idx_account_warehouse_items_item_lookup
    ON account_warehouse_items (account_id, item_id);

-- =============================================================================
-- 3. Normalized Partner Roster (single source of truth replacing partner_* + partner_slots)
-- =============================================================================

CREATE TABLE IF NOT EXISTS character_partners (
    id BIGSERIAL PRIMARY KEY,
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    slot SMALLINT NOT NULL CHECK (slot BETWEEN 1 AND 255),
    is_active BOOLEAN NOT NULL DEFAULT FALSE,
    digimon_type INT NOT NULL CHECK (digimon_type > 0),
    model INT NOT NULL CHECK (model > 0),
    name VARCHAR(64) NOT NULL DEFAULT '',
    level SMALLINT NOT NULL DEFAULT 1 CHECK (level BETWEEN 1 AND 255),
    size SMALLINT NOT NULL DEFAULT 12000 CHECK (size >= 0),
    hatch_grade SMALLINT NOT NULL DEFAULT 3 CHECK (hatch_grade BETWEEN 1 AND 6),
    experience BIGINT NOT NULL DEFAULT 0 CHECK (experience >= 0),
    transcendence_exp BIGINT NOT NULL DEFAULT 0 CHECK (transcendence_exp >= 0),
    hp INT NOT NULL DEFAULT 1000 CHECK (hp > 0),
    ds INT NOT NULL DEFAULT 1000 CHECK (ds > 0),
    current_hp INT NOT NULL DEFAULT 1000 CHECK (current_hp >= 0),
    current_ds INT NOT NULL DEFAULT 1000 CHECK (current_ds >= 0),
    at INT NOT NULL DEFAULT 100 CHECK (at >= 0),
    de INT NOT NULL DEFAULT 100 CHECK (de >= 0),
    fs INT NOT NULL DEFAULT 100 CHECK (fs >= 0),
    ev INT NOT NULL DEFAULT 0 CHECK (ev >= 0),
    cc INT NOT NULL DEFAULT 0 CHECK (cc >= 0),
    ms INT NOT NULL DEFAULT 250 CHECK (ms >= 0),
    as_value INT NOT NULL DEFAULT 1000 CHECK (as_value >= 0),
    ht INT NOT NULL DEFAULT 0 CHECK (ht >= 0),
    ar INT NOT NULL DEFAULT 0 CHECK (ar >= 0),
    bl INT NOT NULL DEFAULT 0 CHECK (bl >= 0),
    clone_level INT NOT NULL DEFAULT 1 CHECK (clone_level BETWEEN 1 AND 65535),
    clone_stats JSONB NOT NULL DEFAULT '{}'::jsonb,
    ride_unlocked BOOLEAN NOT NULL DEFAULT FALSE,
    ride_speed INT NOT NULL DEFAULT 0 CHECK (ride_speed >= 0),
    evolutions JSONB NOT NULL DEFAULT '[]'::jsonb,
    active_buffs JSONB NOT NULL DEFAULT '[]'::jsonb,
    detail_skills JSONB NOT NULL DEFAULT '[]'::jsonb,
    detail_enchants JSONB NOT NULL DEFAULT '[]'::jsonb,
    UNIQUE (character_id, slot)
);

-- Guarantees at most one active partner per character at the database constraint layer.
CREATE UNIQUE INDEX IF NOT EXISTS idx_character_partners_active
    ON character_partners (character_id)
    WHERE is_active;

-- =============================================================================
-- 4. Normalized Seals, Active Quests, and Bidirectional Social Relations
-- =============================================================================

CREATE TABLE IF NOT EXISTS character_seals (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    seal_id INT NOT NULL CHECK (seal_id > 0),
    sequential_id SMALLINT NOT NULL DEFAULT 0 CHECK (sequential_id >= 0),
    amount SMALLINT NOT NULL DEFAULT 0 CHECK (amount >= 0),
    favorite BOOLEAN NOT NULL DEFAULT FALSE,
    is_leader BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (character_id, seal_id)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_character_seals_leader
    ON character_seals (character_id)
    WHERE is_leader;

CREATE TABLE IF NOT EXISTS character_active_quests (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    quest_id SMALLINT NOT NULL CHECK (quest_id > 0),
    goal_0 SMALLINT NOT NULL DEFAULT 0 CHECK (goal_0 >= 0),
    goal_1 SMALLINT NOT NULL DEFAULT 0 CHECK (goal_1 >= 0),
    goal_2 SMALLINT NOT NULL DEFAULT 0 CHECK (goal_2 >= 0),
    goal_3 SMALLINT NOT NULL DEFAULT 0 CHECK (goal_3 >= 0),
    goal_4 SMALLINT NOT NULL DEFAULT 0 CHECK (goal_4 >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, quest_id)
);

-- relation_kind: 0 = friend, 1 = foe/block
CREATE TABLE IF NOT EXISTS character_relations (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    target_character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    relation_kind SMALLINT NOT NULL CHECK (relation_kind IN (0, 1)),
    memo VARCHAR(255) NOT NULL DEFAULT '',
    is_favorite BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, target_character_id, relation_kind),
    CHECK (character_id <> target_character_id)
);

-- Accelerates O(deg) login/logout friend-online broadcast queries ("who has me as a friend?").
CREATE INDEX IF NOT EXISTS idx_character_relations_reverse
    ON character_relations (target_character_id, relation_kind)
    WHERE relation_kind = 0;

-- Compact BYTEA bitmaps on `characters` (319B map regions + 1152B completed quest bitmap)
-- allowing O(1) wire serialization while avoiding JSON integer-array bloat (~4x smaller).
ALTER TABLE characters
    ADD COLUMN IF NOT EXISTS map_regions_bytes BYTEA
        CHECK (map_regions_bytes IS NULL OR octet_length(map_regions_bytes) = 319),
    ADD COLUMN IF NOT EXISTS completed_quests_bitmap BYTEA
        CHECK (completed_quests_bitmap IS NULL OR octet_length(completed_quests_bitmap) = 1152);
