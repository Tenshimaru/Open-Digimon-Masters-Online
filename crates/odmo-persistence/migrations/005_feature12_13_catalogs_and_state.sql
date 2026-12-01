-- Draft Baseline 005 (Cycle 12 / post-DB-Cycle 3):
-- Feature 12 (Encyclopedia, Digiclone, Transcendence, TimeCharge, Ride, Buffs)
-- and Feature 13 (Season Pass, Infinite War Arena, Attribute Arena, Dungeons, Ranking, World Boss Respawns).
-- Purely normalized relational tables: zero additional columns on `characters`.

-- =============================================================================
-- 1. Static Game Catalogs (bulk UNNEST upserted, startup-cached in memory)
-- =============================================================================

CREATE TABLE IF NOT EXISTS dbook_catalog_items (
    group_id INT PRIMARY KEY CHECK (group_id >= 0),
    compositions JSONB NOT NULL DEFAULT '[]'::jsonb,
    is_exception BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE IF NOT EXISTS dbook_decks (
    group_id INT PRIMARY KEY CHECK (group_id >= 0),
    options JSONB NOT NULL DEFAULT '[]'::jsonb
);

CREATE TABLE IF NOT EXISTS enchant_items (
    item_code INT PRIMARY KEY CHECK (item_code > 0),
    low_level SMALLINT NOT NULL CHECK (low_level >= 0),
    high_level SMALLINT NOT NULL CHECK (high_level >= low_level),
    need_money BIGINT NOT NULL CHECK (need_money >= 0)
);

CREATE TABLE IF NOT EXISTS enchant_stat_tiers (
    stat_idx SMALLINT NOT NULL CHECK (stat_idx >= 0),
    tier_idx SMALLINT NOT NULL CHECK (tier_idx >= 0),
    low_level SMALLINT NOT NULL CHECK (low_level >= 0),
    high_level SMALLINT NOT NULL CHECK (high_level >= low_level),
    grow_min INT NOT NULL CHECK (grow_min >= 0),
    grow_max INT NOT NULL CHECK (grow_max >= grow_min),
    norm_min INT NOT NULL CHECK (norm_min >= 0),
    norm_max INT NOT NULL CHECK (norm_max >= norm_min),
    special_val INT NOT NULL DEFAULT 0 CHECK (special_val >= 0),
    PRIMARY KEY (stat_idx, tier_idx)
);

CREATE TABLE IF NOT EXISTS transcend_needs (
    id BIGSERIAL PRIMARY KEY,
    hatch_grade SMALLINT NOT NULL CHECK (hatch_grade BETWEEN 1 AND 6),
    required_level SMALLINT NOT NULL CHECK (required_level BETWEEN 1 AND 255),
    required_scale SMALLINT NOT NULL CHECK (required_scale >= 0),
    required_clone_level INT NOT NULL CHECK (required_clone_level BETWEEN 0 AND 65535),
    max_exp BIGINT NOT NULL CHECK (max_exp > 0),
    bit_cost BIGINT NOT NULL DEFAULT 0 CHECK (bit_cost >= 0),
    UNIQUE (hatch_grade)
);

CREATE TABLE IF NOT EXISTS transcend_materials (
    material_kind SMALLINT NOT NULL CHECK (material_kind IN (0, 1)),
    material_id INT NOT NULL CHECK (material_id > 0),
    exp_value BIGINT NOT NULL CHECK (exp_value >= 0),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    PRIMARY KEY (material_kind, material_id)
);

CREATE TABLE IF NOT EXISTS transcend_corrects (
    correct_kind SMALLINT NOT NULL CHECK (correct_kind IN (0, 1)),
    tier_key INT NOT NULL CHECK (tier_key >= 0),
    multiplier_bps INT NOT NULL CHECK (multiplier_bps >= 0),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    PRIMARY KEY (correct_kind, tier_key)
);

CREATE TABLE IF NOT EXISTS digimon_rides (
    digimon_id INT PRIMARY KEY CHECK (digimon_id > 0),
    open_items JSONB NOT NULL DEFAULT '[]'::jsonb,
    change_ride INT NOT NULL DEFAULT 0,
    move_speed INT NOT NULL DEFAULT 0 CHECK (move_speed >= 0),
    ani_rate_run_raw INT NOT NULL DEFAULT 0,
    ride_type INT NOT NULL DEFAULT 0 CHECK (ride_type >= 0)
);

CREATE TABLE IF NOT EXISTS buff_definitions (
    buff_id INT PRIMARY KEY CHECK (buff_id > 0),
    body_id INT NOT NULL DEFAULT 0,
    category SMALLINT NOT NULL DEFAULT 0 CHECK (category >= 0),
    level SMALLINT NOT NULL DEFAULT 0 CHECK (level >= 0),
    value_a BIGINT NOT NULL DEFAULT 0,
    value_b BIGINT NOT NULL DEFAULT 0,
    flag SMALLINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS dungeon_definitions (
    dungeon_id INT PRIMARY KEY CHECK (dungeon_id > 0),
    map_id SMALLINT NOT NULL,
    max_entries INT NOT NULL DEFAULT 0 CHECK (max_entries >= 0),
    reset_period SMALLINT NOT NULL DEFAULT 0 CHECK (reset_period IN (0, 1, 2)),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX IF NOT EXISTS idx_dungeon_definitions_map
    ON dungeon_definitions (map_id);

CREATE TABLE IF NOT EXISTS season_pass_catalog (
    season_id INT PRIMARY KEY CHECK (season_id > 0),
    starts_at TIMESTAMPTZ NOT NULL,
    ends_at TIMESTAMPTZ NOT NULL CHECK (ends_at >= starts_at),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb
);

-- =============================================================================
-- 2. Normalized Runtime State Tables (FK-enforced, indexed for hot paths)
-- =============================================================================

CREATE TABLE IF NOT EXISTS character_time_charge_slots (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    slot_index SMALLINT NOT NULL CHECK (slot_index >= 0),
    status SMALLINT NOT NULL DEFAULT 0 CHECK (status IN (0, 1)),
    item_id INT NOT NULL DEFAULT 0 CHECK (item_id >= 0),
    item_record BYTEA NOT NULL CHECK (octet_length(item_record) = 69),
    remaining_secs INT NOT NULL DEFAULT 0 CHECK (remaining_secs >= 0),
    completed_at TIMESTAMPTZ,
    PRIMARY KEY (character_id, slot_index)
);

CREATE TABLE IF NOT EXISTS character_dungeon_enter_counts (
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    dungeon_id INT NOT NULL CHECK (dungeon_id > 0),
    used_count INT NOT NULL DEFAULT 0 CHECK (used_count >= 0),
    reset_key TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (character_id, dungeon_id, reset_key)
);

CREATE INDEX IF NOT EXISTS idx_character_dungeon_enter_reset
    ON character_dungeon_enter_counts (character_id, reset_key);

CREATE TABLE IF NOT EXISTS arena_period_scores (
    season_id INT NOT NULL CHECK (season_id >= 0),
    period_kind SMALLINT NOT NULL CHECK (period_kind IN (0, 1, 2, 3)),
    period_key INT NOT NULL,
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    points BIGINT NOT NULL DEFAULT 0 CHECK (points >= 0),
    prev_rank INT CHECK (prev_rank IS NULL OR prev_rank >= 1),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (season_id, period_kind, period_key, character_id)
);

CREATE INDEX IF NOT EXISTS idx_arena_period_leaderboard
    ON arena_period_scores (season_id, period_kind, period_key, points DESC, updated_at ASC);

CREATE INDEX IF NOT EXISTS idx_arena_period_character
    ON arena_period_scores (character_id);

CREATE TABLE IF NOT EXISTS arena_hall_of_fame (
    season_id INT NOT NULL CHECK (season_id >= 1),
    rank SMALLINT NOT NULL CHECK (rank >= 1),
    character_id BIGINT REFERENCES characters(id) ON DELETE SET NULL,
    tamer_name VARCHAR(64) NOT NULL,
    guild_name VARCHAR(64) NOT NULL DEFAULT '',
    points BIGINT NOT NULL CHECK (points >= 0),
    PRIMARY KEY (season_id, rank)
);

CREATE INDEX IF NOT EXISTS idx_arena_hof_character
    ON arena_hall_of_fame (character_id)
    WHERE character_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS ranking_dungeon_scores (
    dungeon_id INT NOT NULL CHECK (dungeon_id > 0),
    period_key INT NOT NULL,
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    best_score BIGINT NOT NULL DEFAULT 0 CHECK (best_score >= 0),
    best_time_ms INT NOT NULL DEFAULT 0 CHECK (best_time_ms >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (dungeon_id, period_key, character_id)
);

CREATE INDEX IF NOT EXISTS idx_ranking_dungeon_board
    ON ranking_dungeon_scores (dungeon_id, period_key, best_score DESC, best_time_ms ASC);

CREATE INDEX IF NOT EXISTS idx_ranking_dungeon_character
    ON ranking_dungeon_scores (character_id);

CREATE TABLE IF NOT EXISTS world_boss_respawn_state (
    map_id SMALLINT NOT NULL,
    channel SMALLINT NOT NULL CHECK (channel BETWEEN 0 AND 255),
    source_mob_type INT NOT NULL CHECK (source_mob_type > 0),
    target_mob_type INT NOT NULL CHECK (target_mob_type > 0),
    state SMALLINT NOT NULL DEFAULT 0 CHECK (state IN (0, 1, 2)),
    respawn_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (map_id, channel, source_mob_type)
);

CREATE INDEX IF NOT EXISTS idx_world_boss_respawn_active
    ON world_boss_respawn_state (map_id, channel, respawn_at)
    WHERE state <> 0;
