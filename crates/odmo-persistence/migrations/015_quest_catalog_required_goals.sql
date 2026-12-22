-- Add table-driven completion goal requirements to quest_catalog.

ALTER TABLE quest_catalog
    ADD COLUMN IF NOT EXISTS required_goals JSONB NOT NULL DEFAULT '[]'::jsonb;
