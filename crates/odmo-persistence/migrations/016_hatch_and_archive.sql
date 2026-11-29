-- Persist incubator hatch state and digimon archive entries for characters.
ALTER TABLE characters
    ADD COLUMN IF NOT EXISTS hatch_state JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN IF NOT EXISTS digimon_archive JSONB NOT NULL DEFAULT '[]'::jsonb;
