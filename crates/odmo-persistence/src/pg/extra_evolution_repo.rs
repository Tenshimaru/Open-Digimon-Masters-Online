use std::collections::HashMap;

use anyhow::bail;
use odmo_application::game::ExtraEvolutionRepository;
use odmo_types::{ExtraEvolutionMaterial, ExtraEvolutionNpc, ExtraEvolutionRecipe};

use super::PgRepository;
use super::convert::i32_to_u16;

impl ExtraEvolutionRepository for PgRepository {
    fn extra_evolution_npcs(&self) -> anyhow::Result<Vec<ExtraEvolutionNpc>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await?;

            let npc_rows: Vec<(i64, i32)> =
                sqlx::query_as("SELECT id, npc_id FROM extra_evolution_npcs ORDER BY npc_id")
                    .fetch_all(&mut *tx)
                    .await?;
            if npc_rows.is_empty() {
                tx.commit().await?;
                return Ok(Vec::new());
            }

            let recipe_rows: Vec<(i64, i64, i32, i32, i32, i32, i64, i32)> = sqlx::query_as(
                "SELECT id, npc_row_id, exchange_type, object_id, material_type, \
                 need_material_value, price, way_type \
                 FROM extra_evolution_recipes ORDER BY npc_row_id, id",
            )
            .fetch_all(&mut *tx)
            .await?;

            let material_rows: Vec<(i64, i16, i32, i32)> = sqlx::query_as(
                "SELECT recipe_row_id, material_scope, material_id, amount \
                 FROM extra_evolution_materials ORDER BY recipe_row_id, id",
            )
            .fetch_all(&mut *tx)
            .await?;

            tx.commit().await?;

            let mut materials_by_recipe: HashMap<
                i64,
                (Vec<ExtraEvolutionMaterial>, Vec<ExtraEvolutionMaterial>),
            > = HashMap::new();
            for (recipe_row_id, material_scope, material_id, amount) in material_rows {
                let entry = materials_by_recipe
                    .entry(recipe_row_id)
                    .or_insert_with(|| (Vec::new(), Vec::new()));
                let material = ExtraEvolutionMaterial {
                    material_id,
                    amount,
                };
                match material_scope {
                    1 => entry.0.push(material),
                    2 => entry.1.push(material),
                    other => bail!(
                        "corrupt extra_evolution_materials.material_scope={other} on recipe_row_id={recipe_row_id}"
                    ),
                }
            }

            let mut recipes_by_npc: HashMap<i64, Vec<ExtraEvolutionRecipe>> = HashMap::new();
            for (
                recipe_row_id,
                npc_row_id,
                exchange_type,
                object_id,
                material_type,
                need_material_value,
                price,
                way_type,
            ) in recipe_rows
            {
                let (main_materials, sub_materials) = materials_by_recipe
                    .remove(&recipe_row_id)
                    .unwrap_or_else(|| (Vec::new(), Vec::new()));
                recipes_by_npc
                    .entry(npc_row_id)
                    .or_default()
                    .push(ExtraEvolutionRecipe {
                        exchange_type: i32_to_u16(
                            exchange_type,
                            "extra_evolution_recipes.exchange_type",
                        )?,
                        object_id,
                        material_type: i32_to_u16(
                            material_type,
                            "extra_evolution_recipes.material_type",
                        )?,
                        need_material_value,
                        price,
                        way_type: i32_to_u16(way_type, "extra_evolution_recipes.way_type")?,
                        main_materials,
                        sub_materials,
                    });
            }

            Ok(npc_rows
                .into_iter()
                .map(|(npc_row_id, npc_id)| ExtraEvolutionNpc {
                    npc_id,
                    recipes: recipes_by_npc.remove(&npc_row_id).unwrap_or_default(),
                })
                .collect())
        })
    }
}
