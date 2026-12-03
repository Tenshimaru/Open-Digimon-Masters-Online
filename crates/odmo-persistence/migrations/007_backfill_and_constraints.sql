-- Covering indexes for Cycle 14 normalized runtime tables (006_feature14_15_16_catalogs_and_state.sql).
-- Fully idempotent.

CREATE INDEX IF NOT EXISTS idx_character_explore_slots_unlocked
    ON character_explore_slots (character_id, slot_key)
    WHERE unlocked = TRUE;

CREATE INDEX IF NOT EXISTS idx_character_season_missions_updated
    ON character_season_missions (character_id, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_character_make_limits_reset
    ON character_make_limits (character_id, reset_key);

CREATE INDEX IF NOT EXISTS idx_character_presets_unlocked
    ON character_presets (character_id, preset_slot)
    WHERE unlocked = TRUE;
