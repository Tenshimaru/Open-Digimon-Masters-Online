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
            sqlx::query!("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await?;

            let rank_rows = sqlx::query!(
                "SELECT id, ceiling_type, weight FROM combine_ranks WHERE variant = $1 ORDER BY id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            let rank_rewards = sqlx::query!(
                "SELECT r.rank_row_id, r.item_id, r.amount, r.grade \
                 FROM combine_rank_rewards r \
                 JOIN combine_ranks k ON k.id = r.rank_row_id \
                 WHERE k.variant = $1 ORDER BY r.id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            let item_list_rows = sqlx::query!(
                "SELECT item_id, group_id FROM combine_items WHERE variant = $1 ORDER BY id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            let group_rows = sqlx::query!(
                "SELECT id, group_id FROM combine_groups WHERE variant = $1 ORDER BY id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            let group_members = sqlx::query!(
                "SELECT m.group_row_id, m.member_id \
                 FROM combine_group_members m \
                 JOIN combine_groups g ON g.id = m.group_row_id \
                 WHERE g.variant = $1 ORDER BY m.id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            let ceil_rows = sqlx::query!(
                "SELECT id, ceiling_type FROM combine_ceils WHERE variant = $1 ORDER BY id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            let ceil_entries = sqlx::query!(
                "SELECT e.ceil_row_id, e.tier, e.value_a, e.value_b \
                 FROM combine_ceil_entries e \
                 JOIN combine_ceils c ON c.id = e.ceil_row_id \
                 WHERE c.variant = $1 ORDER BY e.id",
                variant
            )
            .fetch_all(&mut *tx)
            .await?;

            tx.commit().await?;

            let mut rewards_by_rank: HashMap<i64, Vec<DigiCombineReward>> = HashMap::new();
            for r in rank_rewards {
                rewards_by_rank
                    .entry(r.rank_row_id)
                    .or_default()
                    .push(DigiCombineReward {
                        item_id: r.item_id,
                        amount: i32_to_u16(r.amount, "combine_rank_rewards.amount")?,
                        grade: i16_to_u8(r.grade, "combine_rank_rewards.grade")?,
                    });
            }

            let rank_rows = rank_rows
                .into_iter()
                .map(|r| {
                    Ok(DigiCombineRank {
                        ceiling_type: i16_to_u8(r.ceiling_type, "combine_ranks.ceiling_type")?,
                        weight: i64_to_u32(r.weight, "combine_ranks.weight")?,
                        rewards: rewards_by_rank.remove(&r.id).unwrap_or_default(),
                    })
                })
                .collect::<anyhow::Result<Vec<_>>>()?;

            let item_list = item_list_rows
                .into_iter()
                .map(|r| DigiCombineItem {
                    item_id: r.item_id,
                    group_id: r.group_id,
                })
                .collect();

            let mut members_by_group: HashMap<i64, Vec<i32>> = HashMap::new();
            for m in group_members {
                members_by_group
                    .entry(m.group_row_id)
                    .or_default()
                    .push(m.member_id);
            }

            let item_groups = group_rows
                .into_iter()
                .map(|r| DigiCombineGroup {
                    group_id: r.group_id,
                    members: members_by_group.remove(&r.id).unwrap_or_default(),
                })
                .collect();

            let mut entries_by_ceil: HashMap<i64, Vec<CombineCeilingEntry>> = HashMap::new();
            for e in ceil_entries {
                entries_by_ceil
                    .entry(e.ceil_row_id)
                    .or_default()
                    .push(CombineCeilingEntry {
                        tier: i16_to_u8(e.tier, "combine_ceil_entries.tier")?,
                        value_a: i16_to_u8(e.value_a, "combine_ceil_entries.value_a")?,
                        value_b: i32_to_u16(e.value_b, "combine_ceil_entries.value_b")?,
                    });
            }

            let ceil_groups = ceil_rows
                .into_iter()
                .map(|r| {
                    Ok(DigiCombineCeil {
                        ceiling_type: i16_to_u8(r.ceiling_type, "combine_ceils.ceiling_type")?,
                        entries: entries_by_ceil.remove(&r.id).unwrap_or_default(),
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
