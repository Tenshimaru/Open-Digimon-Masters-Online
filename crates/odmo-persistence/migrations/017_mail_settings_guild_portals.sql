-- Persist user settings, mailbox records, guilds, and canonical map portals.

ALTER TABLE characters
    ADD COLUMN IF NOT EXISTS user_settings JSONB NOT NULL DEFAULT '[]'::jsonb;

ALTER TABLE characters
    ALTER COLUMN available_channels SET DEFAULT '[{"channel":0,"load":1},{"channel":1,"load":1},{"channel":2,"load":1}]'::jsonb;

UPDATE characters
   SET available_channels = '[{"channel":0,"load":1},{"channel":1,"load":1},{"channel":2,"load":1}]'::jsonb
 WHERE available_channels = '[{"channel":0,"load":1}]'::jsonb;

CREATE TABLE IF NOT EXISTS mails (
    id BIGSERIAL PRIMARY KEY,
    recipient_character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    sender_name VARCHAR(64) NOT NULL,
    mail_type INTEGER NOT NULL DEFAULT 101,
    is_read BOOLEAN NOT NULL DEFAULT FALSE,
    has_withdrawn BOOLEAN NOT NULL DEFAULT FALSE,
    title VARCHAR(128) NOT NULL DEFAULT '',
    message TEXT NOT NULL DEFAULT '',
    bits BIGINT NOT NULL DEFAULT 0,
    items JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at_unix BIGINT NOT NULL DEFAULT 0,
    expires_at_unix BIGINT NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_mails_recipient
    ON mails(recipient_character_id, created_at_unix, id);

CREATE INDEX IF NOT EXISTS idx_mails_expires
    ON mails(recipient_character_id, expires_at_unix);

CREATE TABLE IF NOT EXISTS guilds (
    id INTEGER PRIMARY KEY,
    name VARCHAR(64) UNIQUE NOT NULL,
    notice TEXT NOT NULL DEFAULT '',
    leader_id BIGINT NOT NULL,
    snapshot JSONB NOT NULL
);

CREATE TABLE IF NOT EXISTS portals (
    id INTEGER PRIMARY KEY,
    is_local BOOLEAN NOT NULL DEFAULT FALSE,
    destination_map_id SMALLINT NOT NULL,
    destination_x INTEGER NOT NULL,
    destination_y INTEGER NOT NULL
);

INSERT INTO portals (id, is_local, destination_map_id, destination_x, destination_y)
VALUES
    (3004,   FALSE, 105, 46521,  3374),
    (4001,   FALSE, 105, 39375, 30935),
    (10001,  FALSE, 102, 32615, 14930),
    (10002,  FALSE,   3, 18086, 18874),
    (20001,  FALSE, 1303, 68321, 39426),
    (20002,  FALSE, 1303, 68321, 39426),
    (105001, FALSE,   3, 19981, 14501),
    (105002, FALSE, 110,  8802, 20706),
    (110001, FALSE, 105, 20241, 35120),
    (200002, FALSE, 105, 14776,  9719)
ON CONFLICT (id) DO UPDATE SET
    is_local = EXCLUDED.is_local,
    destination_map_id = EXCLUDED.destination_map_id,
    destination_x = EXCLUDED.destination_x,
    destination_y = EXCLUDED.destination_y;
