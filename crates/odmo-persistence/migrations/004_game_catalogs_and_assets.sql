-- Consolidated Baseline 004: Gameplay catalogs (DigiSummon, ExtraEvolution, Combine, RandomBox)
-- and server-owned static asset catalogs (evolution, item, digimon).

CREATE TABLE IF NOT EXISTS digi_summon_products (
    id BIGSERIAL PRIMARY KEY,
    product_id INT NOT NULL UNIQUE,
    string_id INT NOT NULL DEFAULT 0,
    draw_count INT NOT NULL DEFAULT 1 CHECK (draw_count > 0),
    rank INT NOT NULL DEFAULT 0 CHECK (rank >= 0),
    remaining_daily_limit INT NOT NULL DEFAULT 0 CHECK (remaining_daily_limit >= 0),
    icon TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS digi_summon_tickets (
    id BIGSERIAL PRIMARY KEY,
    product_row_id BIGINT NOT NULL REFERENCES digi_summon_products(id) ON DELETE CASCADE,
    item_id INT NOT NULL,
    cost INT NOT NULL DEFAULT 1 CHECK (cost > 0),
    UNIQUE (product_row_id, item_id)
);

CREATE INDEX IF NOT EXISTS idx_digi_summon_tickets_product
    ON digi_summon_tickets (product_row_id);

CREATE TABLE IF NOT EXISTS digi_summon_rewards (
    id BIGSERIAL PRIMARY KEY,
    product_row_id BIGINT NOT NULL REFERENCES digi_summon_products(id) ON DELETE CASCADE,
    item_list_id INT NOT NULL DEFAULT 0,
    item_id INT NOT NULL,
    grade INT NOT NULL DEFAULT 0 CHECK (grade >= 0),
    amount INT NOT NULL DEFAULT 1 CHECK (amount > 0),
    weight INT NOT NULL DEFAULT 0 CHECK (weight >= 0),
    reward_group INT NOT NULL DEFAULT 0,
    group_code INT NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_digi_summon_rewards_product
    ON digi_summon_rewards (product_row_id);

CREATE TABLE IF NOT EXISTS extra_evolution_npcs (
    id BIGSERIAL PRIMARY KEY,
    npc_id INT NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS extra_evolution_recipes (
    id BIGSERIAL PRIMARY KEY,
    npc_row_id BIGINT NOT NULL REFERENCES extra_evolution_npcs(id) ON DELETE CASCADE,
    exchange_type INT NOT NULL CHECK (exchange_type BETWEEN 0 AND 65535),
    object_id INT NOT NULL,
    material_type INT NOT NULL CHECK (material_type BETWEEN 0 AND 65535),
    need_material_value INT NOT NULL DEFAULT 0 CHECK (need_material_value >= 0),
    price BIGINT NOT NULL DEFAULT 0 CHECK (price >= 0),
    way_type INT NOT NULL DEFAULT 1 CHECK (way_type BETWEEN 0 AND 65535)
);

CREATE INDEX IF NOT EXISTS idx_extra_evolution_recipes_npc
    ON extra_evolution_recipes (npc_row_id, exchange_type, object_id);

CREATE TABLE IF NOT EXISTS extra_evolution_materials (
    id BIGSERIAL PRIMARY KEY,
    recipe_row_id BIGINT NOT NULL REFERENCES extra_evolution_recipes(id) ON DELETE CASCADE,
    material_scope SMALLINT NOT NULL CHECK (material_scope IN (1, 2)),
    material_id INT NOT NULL,
    amount INT NOT NULL DEFAULT 1 CHECK (amount > 0)
);

CREATE INDEX IF NOT EXISTS idx_extra_evolution_materials_recipe
    ON extra_evolution_materials (recipe_row_id, material_scope);

-- Digi Combine (variant = 0) and Union Combine (variant = 1)
CREATE TABLE IF NOT EXISTS combine_ranks (
    id BIGSERIAL PRIMARY KEY,
    variant SMALLINT NOT NULL CHECK (variant IN (0, 1)),
    ceiling_type SMALLINT NOT NULL CHECK (ceiling_type BETWEEN 0 AND 255),
    weight BIGINT NOT NULL DEFAULT 0 CHECK (weight BETWEEN 0 AND 4294967295)
);

CREATE INDEX IF NOT EXISTS idx_combine_ranks_variant
    ON combine_ranks (variant);

CREATE TABLE IF NOT EXISTS combine_rank_rewards (
    id BIGSERIAL PRIMARY KEY,
    rank_row_id BIGINT NOT NULL REFERENCES combine_ranks(id) ON DELETE CASCADE,
    item_id INT NOT NULL,
    amount INT NOT NULL DEFAULT 1 CHECK (amount BETWEEN 1 AND 65535),
    grade SMALLINT NOT NULL DEFAULT 0 CHECK (grade BETWEEN 0 AND 255)
);

CREATE INDEX IF NOT EXISTS idx_combine_rank_rewards_rank
    ON combine_rank_rewards (rank_row_id);

CREATE TABLE IF NOT EXISTS combine_items (
    id BIGSERIAL PRIMARY KEY,
    variant SMALLINT NOT NULL CHECK (variant IN (0, 1)),
    item_id INT NOT NULL,
    group_id INT NOT NULL,
    UNIQUE (variant, item_id, group_id)
);

CREATE INDEX IF NOT EXISTS idx_combine_items_variant
    ON combine_items (variant, item_id);

CREATE TABLE IF NOT EXISTS combine_groups (
    id BIGSERIAL PRIMARY KEY,
    variant SMALLINT NOT NULL CHECK (variant IN (0, 1)),
    group_id INT NOT NULL,
    UNIQUE (variant, group_id)
);

CREATE TABLE IF NOT EXISTS combine_group_members (
    id BIGSERIAL PRIMARY KEY,
    group_row_id BIGINT NOT NULL REFERENCES combine_groups(id) ON DELETE CASCADE,
    member_id INT NOT NULL,
    UNIQUE (group_row_id, member_id)
);

CREATE INDEX IF NOT EXISTS idx_combine_group_members_group
    ON combine_group_members (group_row_id);

CREATE TABLE IF NOT EXISTS combine_ceils (
    id BIGSERIAL PRIMARY KEY,
    variant SMALLINT NOT NULL CHECK (variant IN (0, 1)),
    ceiling_type SMALLINT NOT NULL CHECK (ceiling_type BETWEEN 0 AND 255),
    UNIQUE (variant, ceiling_type)
);

CREATE TABLE IF NOT EXISTS combine_ceil_entries (
    id BIGSERIAL PRIMARY KEY,
    ceil_row_id BIGINT NOT NULL REFERENCES combine_ceils(id) ON DELETE CASCADE,
    tier SMALLINT NOT NULL CHECK (tier BETWEEN 0 AND 255),
    value_a SMALLINT NOT NULL DEFAULT 0 CHECK (value_a BETWEEN 0 AND 255),
    value_b INT NOT NULL DEFAULT 0 CHECK (value_b BETWEEN 0 AND 65535),
    UNIQUE (ceil_row_id, tier)
);

CREATE INDEX IF NOT EXISTS idx_combine_ceil_entries_ceil
    ON combine_ceil_entries (ceil_row_id);

-- Random box weighted reward pool (canonical default matching JSON dev seed)
CREATE TABLE IF NOT EXISTS random_box_rewards (
    id BIGSERIAL PRIMARY KEY,
    sort_order INT NOT NULL UNIQUE,
    item_id INT NOT NULL,
    amount INT NOT NULL DEFAULT 1 CHECK (amount BETWEEN 1 AND 65535),
    weight BIGINT NOT NULL DEFAULT 0 CHECK (weight BETWEEN 0 AND 4294967295)
);

INSERT INTO random_box_rewards (sort_order, item_id, amount, weight)
VALUES
    (1, 5201, 1, 70),
    (2, 5202, 1, 25),
    (3, 5203, 2,  5)
ON CONFLICT (sort_order) DO UPDATE SET
    item_id = EXCLUDED.item_id,
    amount = EXCLUDED.amount,
    weight = EXCLUDED.weight;

-- Server-owned asset catalogs
CREATE TABLE IF NOT EXISTS evolution_assets (
    base_type INT PRIMARY KEY,
    payload JSONB NOT NULL
);

CREATE TABLE IF NOT EXISTS item_assets (
    item_id INT PRIMARY KEY,
    payload JSONB NOT NULL
);

CREATE TABLE IF NOT EXISTS digimon_assets (
    digimon_id INT PRIMARY KEY,
    payload JSONB NOT NULL
);
