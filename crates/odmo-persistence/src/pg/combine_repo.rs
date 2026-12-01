use std::collections::HashMap;

use odmo_application::game::{DigiCombineRepository, UnionCombineRepository};
use odmo_types::{
    CombineCeilingEntry, DigiCombineCatalog, DigiCombineCeil, DigiCombineGroup, DigiCombineItem,
    DigiCombineRank, DigiCombineReward, UnionCombineCatalog,
};

use super::PgRepository;
use super::convert::{i16_to_u8, i32_to_u16, i64_to_u32};

/// Variant discriminator shared by Digi and Union combine catalogs.
const VARIANT_DIGI: i16 = 0;
const VARIANT_UNION: i16 = 1;

impl PgRepository {
    /// Load one combine catalog by its variant discriminator inside a single
    /// REPEATABLE READ READ ONLY snapshot transaction.
    fn combine_catalog(&self, variant: i16) -> anyhow::Result<DigiCombineCatalog> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await?;

            let rank_rows: Vec<(i64, i16, i64)> = sqlx::query_as(
                "SELECT id, ceiling_type, weight FROM combine_ranks WHERE variant = $1 ORDER BY id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            let rank_rewards: Vec<(i64, i32, i32, i16)> = sqlx::query_as(
                "SELECT r.rank_row_id, r.item_id, r.amount, r.grade \
                 FROM combine_rank_rewards r \
                 JOIN combine_ranks k ON k.id = r.rank_row_id \
                 WHERE k.variant = $1 ORDER BY r.id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            let item_list_rows: Vec<(i32, i32)> = sqlx::query_as(
                "SELECT item_id, group_id FROM combine_items WHERE variant = $1 ORDER BY id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            let group_rows: Vec<(i64, i32)> = sqlx::query_as(
                "SELECT id, group_id FROM combine_groups WHERE variant = $1 ORDER BY id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            let group_members: Vec<(i64, i32)> = sqlx::query_as(
                "SELECT m.group_row_id, m.member_id \
                 FROM combine_group_members m \
                 JOIN combine_groups g ON g.id = m.group_row_id \
                 WHERE g.variant = $1 ORDER BY m.id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            let ceil_rows: Vec<(i64, i16)> = sqlx::query_as(
                "SELECT id, ceiling_type FROM combine_ceils WHERE variant = $1 ORDER BY id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            let ceil_entries: Vec<(i64, i16, i16, i32)> = sqlx::query_as(
                "SELECT e.ceil_row_id, e.tier, e.value_a, e.value_b \
                 FROM combine_ceil_entries e \
                 JOIN combine_ceils c ON c.id = e.ceil_row_id \
                 WHERE c.variant = $1 ORDER BY e.id",
            )
            .bind(variant)
            .fetch_all(&mut *tx)
            .await?;

            tx.commit().await?;

            let mut rewards_by_rank: HashMap<i64, Vec<DigiCombineReward>> = HashMap::new();
            for (rank_row_id, item_id, amount, grade) in rank_rewards {
                rewards_by_rank
                    .entry(rank_row_id)
                    .or_default()
                    .push(DigiCombineReward {
                        item_id,
                        amount: i32_to_u16(amount, "combine_rank_rewards.amount")?,
                        grade: i16_to_u8(grade, "combine_rank_rewards.grade")?,
                    });
            }

            let rank_rows = rank_rows
                .into_iter()
                .map(|(row_id, ceiling_type, weight)| {
                    Ok(DigiCombineRank {
                        ceiling_type: i16_to_u8(ceiling_type, "combine_ranks.ceiling_type")?,
                        weight: i64_to_u32(weight, "combine_ranks.weight")?,
                        rewards: rewards_by_rank.remove(&row_id).unwrap_or_default(),
                    })
                })
                .collect::<anyhow::Result<Vec<_>>>()?;

            let item_list = item_list_rows
                .into_iter()
                .map(|(item_id, group_id)| DigiCombineItem { item_id, group_id })
                .collect();

            let mut members_by_group: HashMap<i64, Vec<i32>> = HashMap::new();
            for (group_row_id, member_id) in group_members {
                members_by_group
                    .entry(group_row_id)
                    .or_default()
                    .push(member_id);
            }

            let item_groups = group_rows
                .into_iter()
                .map(|(row_id, group_id)| DigiCombineGroup {
                    group_id,
                    members: members_by_group.remove(&row_id).unwrap_or_default(),
                })
                .collect();

            let mut entries_by_ceil: HashMap<i64, Vec<CombineCeilingEntry>> = HashMap::new();
            for (ceil_row_id, tier, value_a, value_b) in ceil_entries {
                entries_by_ceil
                    .entry(ceil_row_id)
                    .or_default()
                    .push(CombineCeilingEntry {
                        tier: i16_to_u8(tier, "combine_ceil_entries.tier")?,
                        value_a: i16_to_u8(value_a, "combine_ceil_entries.value_a")?,
                        value_b: i32_to_u16(value_b, "combine_ceil_entries.value_b")?,
                    });
            }

            let ceil_groups = ceil_rows
                .into_iter()
                .map(|(row_id, ceiling_type)| {
                    Ok(DigiCombineCeil {
                        ceiling_type: i16_to_u8(ceiling_type, "combine_ceils.ceiling_type")?,
                        entries: entries_by_ceil.remove(&row_id).unwrap_or_default(),
                    })
                })
                .collect::<anyhow::Result<Vec<_>>>()?;

            Ok(DigiCombineCatalog {
                rank_rows,
                item_list,
                item_groups,
                ceil_groups,
            })
        })
    }
}

impl DigiCombineRepository for PgRepository {
    fn digi_combine_catalog(&self) -> anyhow::Result<DigiCombineCatalog> {
        self.combine_catalog(VARIANT_DIGI)
    }
}

impl UnionCombineRepository for PgRepository {
    fn union_combine_catalog(&self) -> anyhow::Result<UnionCombineCatalog> {
        self.combine_catalog(VARIANT_UNION)
    }
}
