-- Consolidated Baseline 003: Guilds, character guild link, mailbox, and cross-service portal bridge.
-- Enforces foreign keys across accounts, servers, characters, and guilds.

CREATE TABLE IF NOT EXISTS guilds (
    id INT PRIMARY KEY CHECK (id > 0),
    name VARCHAR(64) NOT NULL,
    notice TEXT NOT NULL DEFAULT '',
    leader_id BIGINT REFERENCES characters(id) ON DELETE SET NULL,
    snapshot JSONB NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_guilds_lower_name
    ON guilds (LOWER(name));

CREATE INDEX IF NOT EXISTS idx_guilds_leader
    ON guilds (leader_id)
    WHERE leader_id IS NOT NULL;

ALTER TABLE characters
    ADD COLUMN IF NOT EXISTS guild_id INT REFERENCES guilds(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_characters_guild_id
    ON characters (guild_id)
    WHERE guild_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS mails (
    id BIGSERIAL PRIMARY KEY,
    recipient_character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    sender_name VARCHAR(64) NOT NULL,
    mail_type INT NOT NULL DEFAULT 101 CHECK (mail_type BETWEEN 0 AND 65535),
    is_read BOOLEAN NOT NULL DEFAULT FALSE,
    has_withdrawn BOOLEAN NOT NULL DEFAULT FALSE,
    title VARCHAR(128) NOT NULL DEFAULT '',
    message TEXT NOT NULL DEFAULT '',
    bits BIGINT NOT NULL DEFAULT 0 CHECK (bits >= 0),
    items JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at_unix BIGINT NOT NULL DEFAULT 0 CHECK (created_at_unix BETWEEN 0 AND 4294967295),
    expires_at_unix BIGINT NOT NULL DEFAULT 0 CHECK (expires_at_unix BETWEEN 0 AND 4294967295)
);

CREATE INDEX IF NOT EXISTS idx_mails_recipient_recent
    ON mails (recipient_character_id, created_at_unix DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_mails_expires_active
    ON mails (recipient_character_id, expires_at_unix)
    WHERE expires_at_unix > 0;

CREATE INDEX IF NOT EXISTS idx_mails_expires_global
    ON mails (expires_at_unix)
    WHERE expires_at_unix > 0;

-- Transfer tickets (account service -> character service handoff)
CREATE TABLE IF NOT EXISTS transfer_tickets (
    account_id BIGINT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    token TEXT NOT NULL,
    server_id INT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_transfer_tickets_created_at
    ON transfer_tickets (created_at);

-- Game session tickets (character service -> game service handoff; reused across map swaps)
CREATE TABLE IF NOT EXISTS game_session_tickets (
    account_id BIGINT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    token TEXT NOT NULL,
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_game_session_tickets_character
    ON game_session_tickets (character_id);

CREATE INDEX IF NOT EXISTS idx_game_session_tickets_created_at
    ON game_session_tickets (created_at);

-- Social notifications (FIFO inbox per character)
CREATE TABLE IF NOT EXISTS social_notifications (
    id BIGSERIAL PRIMARY KEY,
    character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_social_notifications_character_fifo
    ON social_notifications (character_id, created_at, id);

CREATE INDEX IF NOT EXISTS idx_social_notifications_created_at
    ON social_notifications (created_at);

-- Live map presence (who is on which map/channel)
CREATE TABLE IF NOT EXISTS map_presence (
    character_id BIGINT PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
    map_id SMALLINT NOT NULL,
    channel SMALLINT NOT NULL CHECK (channel BETWEEN 0 AND 255),
    name TEXT NOT NULL,
    model INT NOT NULL,
    partner_model INT NOT NULL,
    x INT NOT NULL,
    y INT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_map_presence_map_channel
    ON map_presence (map_id, channel);

CREATE INDEX IF NOT EXISTS idx_map_presence_updated_at
    ON map_presence (updated_at);
