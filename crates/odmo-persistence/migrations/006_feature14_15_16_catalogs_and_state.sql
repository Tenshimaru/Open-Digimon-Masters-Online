-- Draft Baseline 006 (Cycle 13–14 / post-DB-Cycle 3):
-- Feature 14 (DailyCheck, Events, Season Missions, Presets, DS Circuit),
-- Feature 15 (Full Multi-Map World & 878-Portal Progression Catalogs),
-- Feature 16 (Explore, DamageSkin, Recompense, Breakthrough, MakeLimit, D-Commerce).
-- Purely normalized relational tables: zero additional columns on `characters`.

-- =============================================================================
-- 1. Feature 15 Multi-Map World Catalogs & Portal Geometry Expansion
-- =============================================================================

CREATE TABLE IF NOT EXISTS world_maps (
    world_id INT PRIMARY KEY CHECK (world_id >= 0),
    world_type SMALLINT NOT NULL DEFAULT 0,
    ui_x SMALLINT NOT NULL DEFAULT 0,
    ui_y SMALLINT NOT NULL DEFAULT 0,
    titles JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE IF NOT EXISTS area_maps (
    map_id INT PRIMARY KEY CHECK (map_id >= 0),
    world_id INT NOT NULL REFERENCES world_maps(world_id) ON DELETE CASCADE,
    area_flags JSONB NOT NULL DEFAULT '{}'::jsonb,
    coords JSONB NOT NULL DEFAULT '{}'::jsonb,
    titles JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX IF NOT EXISTS idx_area_maps_world
    ON area_maps (world_id);

CREATE TABLE IF NOT EXISTS map_lists (
    map_id INT PRIMARY KEY CHECK (map_id >= 0),
    width INT NOT NULL DEFAULT 0 CHECK (width >= 0),
    height INT NOT NULL DEFAULT 0 CHECK (height >= 0),
    resurrection_map_id INT NOT NULL DEFAULT 105 CHECK (resurrection_map_id >= 0),
    map_name TEXT NOT NULL DEFAULT '',
    meta JSONB NOT NULL DEFAULT '{}'::jsonb
);

-- Non-breaking geometry expansion of `portals` (preserves 002 columns)
ALTER TABLE portals
    ADD COLUMN IF NOT EXISTS source_map_id SMALLINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS source_x INT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS source_y INT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS source_radius INT NOT NULL DEFAULT 0 CHECK (source_radius >= 0),
    ADD COLUMN IF NOT EXISTS destination_radius INT NOT NULL DEFAULT 0 CHECK (destination_radius >= 0),
    ADD COLUMN IF NOT EXISTS portal_kind SMALLINT NOT NULL DEFAULT 0 CHECK (portal_kind >= 0),
    ADD COLUMN IF NOT EXISTS target_kind SMALLINT NOT NULL DEFAULT 0 CHECK (target_kind >= 0),
    ADD COLUMN IF NOT EXISTS unique_object_id BIGINT NOT NULL DEFAULT 0 CHECK (unique_object_id >= 0);

CREATE INDEX IF NOT EXISTS idx_portals_source_map
    ON portals (source_map_id);

CREATE TABLE IF NOT EXISTS map_regions (
    map_id SMALLINT NOT NULL,
    region_idx SMALLINT NOT NULL CHECK (region_idx >= 0),
    region_id INT NOT NULL,
    bounds JSONB NOT NULL DEFAULT '{}'::jsonb,
    region_name TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (map_id, region_idx)
);

CREATE TABLE IF NOT EXISTS map_limit_evos (
    id BIGSERIAL PRIMARY KEY,
    map_id SMALLINT NOT NULL,
    bounds JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX IF NOT EXISTS idx_map_limit_evos_map
    ON map_limit_evos (map_id);

CREATE TABLE IF NOT EXISTS map_npcs (
    id BIGSERIAL PRIMARY KEY,
    map_id SMALLINT NOT NULL,
    npc_id INT NOT NULL CHECK (npc_id > 0),
    x INT NOT NULL DEFAULT 0,
    y INT NOT NULL DEFAULT 0,
    rot REAL NOT NULL DEFAULT 0.0
);

CREATE INDEX IF NOT EXISTS idx_map_npcs_map
    ON map_npcs (map_id, npc_id);

CREATE TABLE IF NOT EXISTS map_monster_spawns (
    map_id SMALLINT NOT NULL,
    monster_id INT NOT NULL CHECK (monster_id > 0),
    spawns JSONB NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (map_id, monster_id)
);

-- Feature 14 / 16 unified static live-ops & system catalogs
CREATE TABLE IF NOT EXISTS event_catalogs (
    catalog_kind SMALLINT NOT NULL CHECK (catalog_kind >= 0),
    group_id INT NOT NULL CHECK (group_id >= 0),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    PRIMARY KEY (catalog_kind, group_id)
);

-- =============================================================================
-- 2. Normalized Runtime State Tables (Features 14 & 16)
-- =============================================================================

CREATE TABLE IF NOT EXISTS character_daily_check_progress (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    group_id INT NOT NULL CHECK (group_id >= 0),
    current_day INT NOT NULL DEFAULT 1 CHECK (current_day >= 1),
    claimed_mask BYTEA NOT NULL CHECK (octet_length(claimed_mask) >= 1),
    next_reset_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, group_id)
);

CREATE TABLE IF NOT EXISTS character_damage_skins (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    skin_type SMALLINT NOT NULL CHECK (skin_type >= 0),
    skin_id INT NOT NULL CHECK (skin_id > 0),
    equipped_slot SMALLINT CHECK (equipped_slot IS NULL OR equipped_slot >= 0),
    unlocked_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, skin_id)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_character_damage_skins_equipped_slot
    ON character_damage_skins (character_id, equipped_slot)
    WHERE equipped_slot IS NOT NULL;

CREATE TABLE IF NOT EXISTS character_recompenses (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    reward_id INT NOT NULL CHECK (reward_id > 0),
    status SMALLINT NOT NULL DEFAULT 0 CHECK (status IN (0, 1)),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, reward_id)
);

CREATE INDEX IF NOT EXISTS idx_character_recompenses_pending
    ON character_recompenses (character_id, reward_id)
    WHERE status = 0;

CREATE TABLE IF NOT EXISTS character_presets (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    preset_slot SMALLINT NOT NULL CHECK (preset_slot >= 0),
    unlocked BOOLEAN NOT NULL DEFAULT FALSE,
    name VARCHAR(64) NOT NULL DEFAULT '',
    flags BYTEA NOT NULL DEFAULT E'\\x000000' CHECK (octet_length(flags) = 3),
    value INT NOT NULL DEFAULT 0,
    equips JSONB NOT NULL DEFAULT '[]'::jsonb,
    traits JSONB NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (character_id, preset_slot)
);

CREATE TABLE IF NOT EXISTS character_circuit_modules (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    module_index INT NOT NULL CHECK (module_index >= 0),
    flag SMALLINT NOT NULL DEFAULT 0,
    item_record BYTEA NOT NULL CHECK (octet_length(item_record) = 69),
    equipped_slot SMALLINT CHECK (equipped_slot IS NULL OR equipped_slot >= 0),
    PRIMARY KEY (character_id, module_index)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_character_circuit_equipped_slot
    ON character_circuit_modules (character_id, equipped_slot)
    WHERE equipped_slot IS NOT NULL;

CREATE TABLE IF NOT EXISTS character_season_missions (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    season_id INT NOT NULL CHECK (season_id >= 0),
    premium_purchased BOOLEAN NOT NULL DEFAULT FALSE,
    state_flag SMALLINT NOT NULL DEFAULT 0,
    missions JSONB NOT NULL DEFAULT '[]'::jsonb,
    rewards JSONB NOT NULL DEFAULT '[]'::jsonb,
    quest_flags JSONB NOT NULL DEFAULT '[]'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, season_id)
);

CREATE TABLE IF NOT EXISTS character_explore_slots (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    slot_key INT NOT NULL CHECK (slot_key >= 0),
    unlocked BOOLEAN NOT NULL DEFAULT TRUE,
    digimon_type INT NOT NULL DEFAULT 0 CHECK (digimon_type >= 0),
    flag SMALLINT NOT NULL DEFAULT 0,
    started_at_unix BIGINT NOT NULL DEFAULT 0 CHECK (started_at_unix >= 0),
    duration_secs INT NOT NULL DEFAULT 0 CHECK (duration_secs >= 0),
    pairs JSONB NOT NULL DEFAULT '[]'::jsonb,
    extra_a INT NOT NULL DEFAULT 0,
    extra_b INT NOT NULL DEFAULT 0,
    PRIMARY KEY (character_id, slot_key)
);

CREATE INDEX IF NOT EXISTS idx_character_explore_active
    ON character_explore_slots (character_id, started_at_unix)
    WHERE digimon_type > 0;

CREATE TABLE IF NOT EXISTS character_breakthroughs (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    partner_slot SMALLINT NOT NULL CHECK (partner_slot BETWEEN 1 AND 255),
    level INT NOT NULL DEFAULT 0 CHECK (level >= 0),
    exp INT NOT NULL DEFAULT 0 CHECK (exp >= 0),
    abilities JSONB NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (character_id, partner_slot)
);

CREATE TABLE IF NOT EXISTS character_make_limits (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    limit_key INT NOT NULL,
    used_count INT NOT NULL DEFAULT 0 CHECK (used_count >= 0),
    reset_key TEXT NOT NULL,
    PRIMARY KEY (character_id, limit_key, reset_key)
);

CREATE INDEX IF NOT EXISTS idx_character_make_limits_reset
    ON character_make_limits (character_id, reset_key);
