-- Consolidated Baseline 002: World entities (mobs, ground drops), canonical map portals, and NPC shops.

CREATE TABLE IF NOT EXISTS map_mobs (
    id BIGSERIAL PRIMARY KEY,
    map_id SMALLINT NOT NULL,
    channel SMALLINT NOT NULL DEFAULT 0 CHECK (channel BETWEEN 0 AND 255),
    handler INT NOT NULL CHECK (handler >= 0),
    type_id INT NOT NULL,
    model INT NOT NULL,
    name VARCHAR(64) NOT NULL,
    level SMALLINT NOT NULL DEFAULT 1 CHECK (level BETWEEN 1 AND 255),
    x INT NOT NULL DEFAULT 0,
    y INT NOT NULL DEFAULT 0,
    previous_x INT NOT NULL DEFAULT 0,
    previous_y INT NOT NULL DEFAULT 0,
    current_hp INT NOT NULL DEFAULT 100 CHECK (current_hp >= 0),
    max_hp INT NOT NULL DEFAULT 100 CHECK (max_hp > 0),
    current_ds INT NOT NULL DEFAULT 100 CHECK (current_ds >= 0),
    max_ds INT NOT NULL DEFAULT 100 CHECK (max_ds >= 0),
    alive BOOLEAN NOT NULL DEFAULT TRUE,
    respawn BOOLEAN NOT NULL DEFAULT TRUE,
    active_debuffs JSONB NOT NULL DEFAULT '[]'::jsonb,
    UNIQUE (map_id, channel, handler)
);

CREATE TABLE IF NOT EXISTS map_drops (
    id BIGSERIAL PRIMARY KEY,
    map_id SMALLINT NOT NULL,
    channel SMALLINT NOT NULL DEFAULT 0 CHECK (channel BETWEEN 0 AND 255),
    handler INT NOT NULL CHECK (handler >= 0),
    owner_character_id BIGINT REFERENCES characters(id) ON DELETE SET NULL,
    owner_handler INT NOT NULL DEFAULT 0 CHECK (owner_handler >= 0),
    item_id INT NOT NULL,
    amount INT NOT NULL DEFAULT 1 CHECK (amount > 0),
    x INT NOT NULL DEFAULT 0,
    y INT NOT NULL DEFAULT 0,
    owner_expires_at_unix BIGINT NOT NULL DEFAULT 0 CHECK (owner_expires_at_unix >= 0),
    expires_at_unix BIGINT NOT NULL DEFAULT 0 CHECK (expires_at_unix >= 0),
    bits_drop BOOLEAN NOT NULL DEFAULT FALSE,
    no_owner BOOLEAN NOT NULL DEFAULT FALSE,
    collected BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (map_id, channel, handler)
);

CREATE INDEX IF NOT EXISTS idx_map_drops_active
    ON map_drops (map_id, channel, handler)
    WHERE NOT collected;

CREATE INDEX IF NOT EXISTS idx_map_drops_expires
    ON map_drops (expires_at_unix)
    WHERE NOT collected AND expires_at_unix > 0;

CREATE INDEX IF NOT EXISTS idx_map_drops_collected
    ON map_drops (id)
    WHERE collected;

CREATE INDEX IF NOT EXISTS idx_map_drops_owner
    ON map_drops (owner_character_id)
    WHERE owner_character_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS portals (
    id INT PRIMARY KEY,
    is_local BOOLEAN NOT NULL DEFAULT FALSE,
    destination_map_id SMALLINT NOT NULL,
    destination_x INT NOT NULL,
    destination_y INT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_portals_dest_map
    ON portals (destination_map_id);

INSERT INTO portals (id, is_local, destination_map_id, destination_x, destination_y)
VALUES
    (3004,   FALSE,  105, 46521,  3374),
    (4001,   FALSE,  105, 39375, 30935),
    (10001,  FALSE,  102, 32615, 14930),
    (10002,  FALSE,    3, 18086, 18874),
    (20001,  FALSE, 1303, 68321, 39426),
    (20002,  FALSE, 1303, 68321, 39426),
    (105001, FALSE,    3, 19981, 14501),
    (105002, FALSE,  110,  8802, 20706),
    (110001, FALSE,  105, 20241, 35120),
    (200002, FALSE,  105, 14776,  9719)
ON CONFLICT (id) DO UPDATE SET
    is_local = EXCLUDED.is_local,
    destination_map_id = EXCLUDED.destination_map_id,
    destination_x = EXCLUDED.destination_x,
    destination_y = EXCLUDED.destination_y;

CREATE TABLE IF NOT EXISTS npc_shops (
    npc_id INT NOT NULL,
    map_id SMALLINT NOT NULL,
    shop_type SMALLINT NOT NULL DEFAULT 1 CHECK (shop_type BETWEEN 0 AND 255),
    items JSONB NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (npc_id, map_id)
);

INSERT INTO npc_shops (npc_id, map_id, shop_type, items) VALUES
(
    90921,
    105,
    1,
    '[
        {"item_id": 40001, "buy_price": 100, "sell_price": 10}
    ]'::jsonb
),
(
    90924,
    105,
    1,
    '[
        {"item_id": 12001, "buy_price": 1000, "sell_price": 100},
        {"item_id": 12008, "buy_price": 1000, "sell_price": 100},
        {"item_id": 12015, "buy_price": 1000, "sell_price": 100},
        {"item_id": 12022, "buy_price": 1000, "sell_price": 100},
        {"item_id": 12029, "buy_price": 1000, "sell_price": 100},
        {"item_id": 12036, "buy_price": 1000, "sell_price": 100},
        {"item_id": 14001, "buy_price": 1000, "sell_price": 100},
        {"item_id": 14007, "buy_price": 1000, "sell_price": 100},
        {"item_id": 14013, "buy_price": 1000, "sell_price": 100},
        {"item_id": 14019, "buy_price": 1000, "sell_price": 100},
        {"item_id": 14025, "buy_price": 1000, "sell_price": 100},
        {"item_id": 14031, "buy_price": 1000, "sell_price": 100},
        {"item_id": 102,   "buy_price": 200,  "sell_price": 20},
        {"item_id": 104,   "buy_price": 400,  "sell_price": 40},
        {"item_id": 106,   "buy_price": 800,  "sell_price": 80},
        {"item_id": 111,   "buy_price": 4000, "sell_price": 400},
        {"item_id": 203,   "buy_price": 400,  "sell_price": 40},
        {"item_id": 205,   "buy_price": 800,  "sell_price": 80},
        {"item_id": 207,   "buy_price": 4000, "sell_price": 400},
        {"item_id": 302,   "buy_price": 200,  "sell_price": 20},
        {"item_id": 304,   "buy_price": 400,  "sell_price": 40},
        {"item_id": 306,   "buy_price": 800,  "sell_price": 80},
        {"item_id": 311,   "buy_price": 4000, "sell_price": 400},
        {"item_id": 401,   "buy_price": 1000, "sell_price": 100},
        {"item_id": 501,   "buy_price": 400,  "sell_price": 40},
        {"item_id": 503,   "buy_price": 800,  "sell_price": 80},
        {"item_id": 508,   "buy_price": 4000, "sell_price": 400}
    ]'::jsonb
),
(
    90927,
    105,
    1,
    '[
        {"item_id": 9000,  "buy_price": 2000,  "sell_price": 100},
        {"item_id": 19999, "buy_price": 1000,  "sell_price": 1},
        {"item_id": 47759, "buy_price": 10000, "sell_price": 1},
        {"item_id": 47761, "buy_price": 10000, "sell_price": 1},
        {"item_id": 47757, "buy_price": 10000, "sell_price": 1}
    ]'::jsonb
),
(
    90932,
    105,
    1,
    '[
        {"item_id": 9000,  "buy_price": 2000,  "sell_price": 100},
        {"item_id": 19999, "buy_price": 1000,  "sell_price": 1},
        {"item_id": 47759, "buy_price": 10000, "sell_price": 1},
        {"item_id": 47761, "buy_price": 10000, "sell_price": 1},
        {"item_id": 47757, "buy_price": 10000, "sell_price": 1}
    ]'::jsonb
),
(
    91208,
    105,
    14,
    '[
        {"item_id": 80901, "buy_price": 0, "sell_price": 0, "item_index": 87, "barter_item_id": 80907, "barter_count": 1}
    ]'::jsonb
)
ON CONFLICT (npc_id, map_id) DO UPDATE SET
    shop_type = EXCLUDED.shop_type,
    items = EXCLUDED.items;
