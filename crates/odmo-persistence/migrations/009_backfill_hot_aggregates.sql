-- Migration 009 (DB-Cycle 4H): Idempotent backfill of legacy JSONB aggregates
-- into normalized hot-churn child tables and compact BYTEA columns.

-- 1. Backfill guild scalar columns from guilds.snapshot when still at defaults.
UPDATE guilds
SET
    level = GREATEST(1, LEAST(255, COALESCE((snapshot->>'level')::int, level)))::smallint,
    current_experience = GREATEST(0, COALESCE((snapshot->>'current_experience')::int, current_experience)),
    extra_slots = GREATEST(0, COALESCE((snapshot->>'extra_slots')::int, extra_slots)),
    rank_position = COALESCE((snapshot->>'rank_position')::smallint, rank_position)
WHERE jsonb_typeof(snapshot) = 'object'
  AND snapshot <> '{}'::jsonb;

-- 2. Backfill character_partners from characters.partner_slots for characters without normalized rows.
INSERT INTO character_partners (
    character_id, slot, is_active, digimon_type, model, name, level, size,
    hatch_grade, hp, ds, current_hp, current_ds, at, de, fs, ev, cc, ms,
    as_value, ht, ar, bl, clone_level, evolutions, active_buffs
)
SELECT
    c.id,
    GREATEST(1, LEAST(255, COALESCE((p->>'slot')::int, 1)))::smallint,
    GREATEST(1, LEAST(255, COALESCE((p->>'slot')::int, 1))) = GREATEST(1, c.partner_current_slot),
    GREATEST(1, COALESCE((p->>'digimon_type')::int, c.partner_current_type, 31001)),
    GREATEST(1, COALESCE((p->>'model')::int, c.partner_model, 31001)),
    COALESCE(p->>'name', c.partner_name, ''),
    GREATEST(1, LEAST(255, COALESCE((p->>'level')::int, 1)))::smallint,
    GREATEST(0, COALESCE((p->>'size')::int, 12000))::smallint,
    GREATEST(1, LEAST(6, COALESCE((p->>'hatch_grade')::int, 3)))::smallint,
    GREATEST(1, COALESCE((p->>'hp')::int, 1000)),
    GREATEST(1, COALESCE((p->>'ds')::int, 1000)),
    GREATEST(0, COALESCE((p->>'current_hp')::int, 1000)),
    GREATEST(0, COALESCE((p->>'current_ds')::int, 1000)),
    GREATEST(0, COALESCE((p->>'at')::int, 100)),
    GREATEST(0, COALESCE((p->>'de')::int, 100)),
    GREATEST(0, COALESCE((p->>'fs')::int, 100)),
    GREATEST(0, COALESCE((p->>'ev')::int, 0)),
    GREATEST(0, COALESCE((p->>'cc')::int, 0)),
    GREATEST(0, COALESCE((p->>'ms')::int, 250)),
    GREATEST(0, COALESCE((p->>'as_value')::int, 1000)),
    GREATEST(0, COALESCE((p->>'ht')::int, 0)),
    GREATEST(0, COALESCE((p->>'ar')::int, 0)),
    GREATEST(0, COALESCE((p->>'bl')::int, 0)),
    GREATEST(1, LEAST(65535, COALESCE((p->>'clone_level')::int, 1))),
    COALESCE(p->'evolutions', '[]'::jsonb),
    COALESCE(p->'active_buffs', '[]'::jsonb)
FROM characters c
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(c.partner_slots) = 'array' THEN c.partner_slots ELSE '[]'::jsonb END
) AS p
WHERE NOT EXISTS (
    SELECT 1 FROM character_partners cp WHERE cp.character_id = c.id
)
ON CONFLICT DO NOTHING;

-- 3. Backfill character_seals from characters.seal_list->'seals'.
INSERT INTO character_seals (
    character_id, seal_id, sequential_id, amount, favorite, is_leader
)
SELECT
    c.id,
    (s->>'seal_id')::int,
    GREATEST(0, COALESCE((s->>'sequential_id')::int, 0))::smallint,
    GREATEST(0, COALESCE((s->>'amount')::int, 0))::smallint,
    COALESCE((s->>'favorite')::boolean, FALSE),
    COALESCE((c.seal_list->>'seal_leader_id')::int, 0) > 0
        AND COALESCE((s->>'sequential_id')::int, 0) = COALESCE((c.seal_list->>'seal_leader_id')::int, 0)
FROM characters c
CROSS JOIN LATERAL jsonb_array_elements(
    CASE
        WHEN jsonb_typeof(c.seal_list) = 'object' AND jsonb_typeof(c.seal_list->'seals') = 'array'
        THEN c.seal_list->'seals'
        ELSE '[]'::jsonb
    END
) AS s
WHERE COALESCE((s->>'seal_id')::int, 0) > 0
ON CONFLICT DO NOTHING;

-- 4. Backfill character_active_quests from characters.quest_progress->'in_progress'.
INSERT INTO character_active_quests (
    character_id, quest_id, goal_0, goal_1, goal_2, goal_3, goal_4
)
SELECT
    c.id,
    (q->>'quest_id')::smallint,
    GREATEST(0, COALESCE((q->'goals'->>0)::int, 0))::smallint,
    GREATEST(0, COALESCE((q->'goals'->>1)::int, 0))::smallint,
    GREATEST(0, COALESCE((q->'goals'->>2)::int, 0))::smallint,
    GREATEST(0, COALESCE((q->'goals'->>3)::int, 0))::smallint,
    GREATEST(0, COALESCE((q->'goals'->>4)::int, 0))::smallint
FROM characters c
CROSS JOIN LATERAL jsonb_array_elements(
    CASE
        WHEN jsonb_typeof(c.quest_progress) = 'object' AND jsonb_typeof(c.quest_progress->'in_progress') = 'array'
        THEN c.quest_progress->'in_progress'
        ELSE '[]'::jsonb
    END
) AS q
WHERE COALESCE((q->>'quest_id')::int, 0) > 0
ON CONFLICT DO NOTHING;
