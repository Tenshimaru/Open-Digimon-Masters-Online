use std::collections::{HashMap, HashSet};
use std::path::Path;

use odmo_types::RandomBoxReward;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MapBoundsRecord {
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub resurrection_map_id: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DigitamaGradeRequirementRecord {
    pub grade: u8,
    pub req_item_id: i32,
    pub req_count: u16,
    #[serde(default)]
    pub limit_level: u8,
    #[serde(default)]
    pub view_warning: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DigitamaHatchRecord {
    pub digimon_id: i32,
    #[serde(default)]
    pub grades: Vec<DigitamaGradeRequirementRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ScanRewardRecord {
    pub item_id: i32,
    pub count: i32,
    #[serde(default)]
    pub rank: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ScannableItemRecord {
    pub item_id: i32,
    pub type_l: u16,
    pub scan_price: u32,
    #[serde(default)]
    pub drop_type: u16,
    #[serde(default)]
    pub drop_count: u16,
    #[serde(default)]
    pub rewards: Vec<ScanRewardRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GotchaMachineEntryRecord {
    pub use_item_id: i32,
    pub use_item_count: u16,
    #[serde(default)]
    pub limit_flag: u8,
    pub enabled: bool,
    #[serde(default)]
    pub min_lv: u8,
    #[serde(default)]
    pub max_lv: u8,
    #[serde(default)]
    pub group_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct ArenaDailyRuleRecord {
    #[serde(default)]
    pub valid_ticket_item_ids: Vec<i32>,
    #[serde(default)]
    pub max_daily_tier_points: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UnionPartRecord {
    pub part_id: i32,
    #[serde(default)]
    pub bound_item_id: i32,
    #[serde(default)]
    pub unbound_item_id: i32,
    #[serde(default)]
    pub cost: u32,
    #[serde(default)]
    pub field_04: u32,
    #[serde(default)]
    pub field_05: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SkillTableRecord {
    pub skill_id: u32,
    #[serde(default)]
    pub max_lv: u16,
    #[serde(default)]
    pub use_hp: u16,
    #[serde(default)]
    pub use_ds: u16,
    #[serde(default)]
    pub target: u16,
    #[serde(default)]
    pub att_type: u16,
    #[serde(default)]
    pub att_range: f32,
    #[serde(default)]
    pub att_sphere: u16,
    #[serde(default)]
    pub cooldown_ms: u32,
    #[serde(default)]
    pub skill_type: u16,
    #[serde(default)]
    pub limit_lv: u16,
    #[serde(default)]
    pub skill_group: u16,
    #[serde(default)]
    pub skill_rank: u16,
    #[serde(default)]
    pub memory_skill: u16,
    #[serde(default)]
    pub req_memory_chips: u16,
}

#[derive(Debug, Clone, Deserialize)]
struct RawRandomBoxPoolEntry {
    item_id: i32,
    #[serde(default = "default_one_u16")]
    amount: u16,
    #[serde(default)]
    weight_hint: u32,
}

fn default_one_u16() -> u16 {
    1
}

#[derive(Debug, Clone, Deserialize)]
struct RawRandomBoxPool {
    #[serde(default)]
    pool: Vec<RawRandomBoxPoolEntry>,
}

#[derive(Debug, Deserialize)]
struct RawTableCatalogBundle {
    #[serde(default)]
    map_bounds: HashMap<String, MapBoundsRecord>,
    #[serde(default)]
    evo_digitama: HashMap<String, DigitamaHatchRecord>,
    #[serde(default)]
    scannable_items: HashMap<String, ScannableItemRecord>,
    #[serde(default)]
    returnable_digitama: HashMap<String, i64>,
    #[serde(default)]
    incubator_catalysts: Vec<i32>,
    #[serde(default)]
    memory_chip_items: Vec<i32>,
    #[serde(default)]
    memory_chips_by_skill: HashMap<String, Vec<i32>>,
    #[serde(default)]
    gotcha_machines: HashMap<String, Vec<GotchaMachineEntryRecord>>,
    #[serde(default)]
    arena_daily: ArenaDailyRuleRecord,
    #[serde(default)]
    union_hacking: HashMap<String, UnionPartRecord>,
    #[serde(default)]
    skills: HashMap<String, SkillTableRecord>,
    #[serde(default)]
    random_box_pools: HashMap<String, RawRandomBoxPool>,
}

/// Indexed runtime catalog loaded from extracted client binary tables for
/// server-authoritative economy, hatch, movement, gacha, union, and skill validation.
#[derive(Debug, Clone, Default)]
pub struct TableCatalog {
    map_bounds: HashMap<i16, MapBoundsRecord>,
    evo_digitama: HashMap<i32, DigitamaHatchRecord>,
    scannable_items: HashMap<i32, ScannableItemRecord>,
    returnable_digitama: HashMap<i32, i64>,
    incubator_catalysts: HashSet<i32>,
    memory_chip_items: HashSet<i32>,
    memory_chips_by_skill: HashMap<u32, Vec<i32>>,
    gotcha_machines: HashMap<u32, Vec<GotchaMachineEntryRecord>>,
    arena_valid_tickets: HashSet<i32>,
    arena_max_daily_points: i32,
    union_parts: HashMap<i32, UnionPartRecord>,
    skills: HashMap<u32, SkillTableRecord>,
    random_box_pools: HashMap<i32, Vec<RandomBoxReward>>,
}

impl TableCatalog {
    pub fn from_json_file(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let path = path.as_ref();
        let raw = std::fs::read_to_string(path).map_err(|error| {
            anyhow::anyhow!("failed reading runtime table catalog '{}': {error}", path.display())
        })?;
        Self::from_json_str(&raw).map_err(|error| {
            anyhow::anyhow!("invalid runtime table catalog '{}': {error}", path.display())
        })
    }

    pub fn from_json_str(raw: &str) -> anyhow::Result<Self> {
        let parsed: RawTableCatalogBundle = serde_json::from_str(raw)?;

        let mut map_bounds = HashMap::with_capacity(parsed.map_bounds.len());
        for (key, value) in parsed.map_bounds {
            if let Ok(map_id) = key.parse::<i16>()
                && map_id > 0
            {
                map_bounds.insert(map_id, value);
            }
        }

        let mut evo_digitama = HashMap::with_capacity(parsed.evo_digitama.len());
        for (key, value) in parsed.evo_digitama {
            if let Ok(item_id) = key.parse::<i32>()
                && item_id > 0
            {
                evo_digitama.insert(item_id, value);
            }
        }

        let mut scannable_items = HashMap::with_capacity(parsed.scannable_items.len());
        for (key, value) in parsed.scannable_items {
            if let Ok(item_id) = key.parse::<i32>()
                && item_id > 0
            {
                scannable_items.insert(item_id, value);
            }
        }

        let mut returnable_digitama = HashMap::with_capacity(parsed.returnable_digitama.len());
        for (key, price) in parsed.returnable_digitama {
            if let Ok(item_id) = key.parse::<i32>()
                && item_id > 0
                && price > 0
            {
                returnable_digitama.insert(item_id, price);
            }
        }

        let incubator_catalysts = parsed
            .incubator_catalysts
            .into_iter()
            .filter(|&id| id > 0)
            .collect();
        let memory_chip_items = parsed
            .memory_chip_items
            .into_iter()
            .filter(|&id| id > 0)
            .collect();

        let mut memory_chips_by_skill = HashMap::with_capacity(parsed.memory_chips_by_skill.len());
        for (key, items) in parsed.memory_chips_by_skill {
            if let Ok(skill_code) = key.parse::<u32>()
                && skill_code > 0
            {
                memory_chips_by_skill.insert(skill_code, items);
            }
        }

        let mut gotcha_machines = HashMap::with_capacity(parsed.gotcha_machines.len());
        for (key, entries) in parsed.gotcha_machines {
            if let Ok(npc_id) = key.parse::<u32>()
                && npc_id > 0
            {
                gotcha_machines.insert(npc_id, entries);
            }
        }

        let arena_valid_tickets = parsed
            .arena_daily
            .valid_ticket_item_ids
            .into_iter()
            .filter(|&id| id > 0)
            .collect();
        let arena_max_daily_points = parsed.arena_daily.max_daily_tier_points.max(1);

        let mut union_parts = HashMap::with_capacity(parsed.union_hacking.len());
        for (key, value) in parsed.union_hacking {
            if let Ok(part_id) = key.parse::<i32>()
                && part_id > 0
            {
                union_parts.insert(part_id, value);
            }
        }

        let mut skills = HashMap::with_capacity(parsed.skills.len());
        for (key, value) in parsed.skills {
            if let Ok(skill_id) = key.parse::<u32>()
                && skill_id > 0
            {
                skills.insert(skill_id, value);
            }
        }

        let mut random_box_pools = HashMap::with_capacity(parsed.random_box_pools.len());
        for (key, raw_pool) in parsed.random_box_pools {
            if let Ok(product_id) = key.parse::<i32>() {
                let pool: Vec<RandomBoxReward> = raw_pool
                    .pool
                    .into_iter()
                    .filter(|entry| entry.item_id > 0)
                    .map(|entry| RandomBoxReward {
                        item_id: entry.item_id,
                        amount: entry.amount.max(1),
                        weight: entry.weight_hint.max(1),
                    })
                    .collect();
                if !pool.is_empty() {
                    random_box_pools.insert(product_id, pool);
                }
            }
        }

        Ok(Self {
            map_bounds,
            evo_digitama,
            scannable_items,
            returnable_digitama,
            incubator_catalysts,
            memory_chip_items,
            memory_chips_by_skill,
            gotcha_machines,
            arena_valid_tickets,
            arena_max_daily_points,
            union_parts,
            skills,
            random_box_pools,
        })
    }

    pub fn map_bounds(&self, map_id: i16) -> Option<&MapBoundsRecord> {
        self.map_bounds.get(&map_id)
    }

    pub fn map_ids(&self) -> impl Iterator<Item = i16> + '_ {
        self.map_bounds.keys().copied()
    }

    pub fn digitama(&self, egg_item_id: i32) -> Option<&DigitamaHatchRecord> {
        self.evo_digitama.get(&egg_item_id)
    }

    pub fn scannable_item(&self, item_id: i32) -> Option<&ScannableItemRecord> {
        self.scannable_items.get(&item_id)
    }

    pub fn returnable_digitama_price(&self, item_id: i32) -> Option<i64> {
        self.returnable_digitama.get(&item_id).copied()
    }

    pub fn is_incubator_catalyst(&self, item_id: i32) -> bool {
        self.incubator_catalysts.contains(&item_id)
    }

    pub fn is_memory_chip(&self, item_id: i32) -> bool {
        self.memory_chip_items.contains(&item_id)
    }

    pub fn memory_chips_for_skill(&self, skill_code: u32) -> Option<&[i32]> {
        self.memory_chips_by_skill.get(&skill_code).map(Vec::as_slice)
    }

    pub fn match_gotcha_entry(
        &self,
        npc_id: u32,
        item_id: i32,
        tamer_level: u8,
    ) -> Option<&GotchaMachineEntryRecord> {
        let entries = self.gotcha_machines.get(&npc_id)?;
        entries.iter().find(|entry| {
            entry.enabled
                && entry.use_item_id == item_id
                && (entry.min_lv == 0 || tamer_level >= entry.min_lv)
                && (entry.max_lv == 0 || tamer_level <= entry.max_lv)
        })
    }

    pub fn is_valid_arena_ticket(&self, item_id: i32) -> bool {
        self.arena_valid_tickets.is_empty() || self.arena_valid_tickets.contains(&item_id)
    }

    pub fn arena_max_daily_points(&self) -> i32 {
        if self.arena_max_daily_points > 0 {
            self.arena_max_daily_points
        } else {
            80
        }
    }

    pub fn is_valid_union_part(&self, part_id: i32, grade: i16) -> bool {
        let Some(part) = self.union_parts.get(&part_id) else {
            return false;
        };
        if !(1..=5).contains(&grade) {
            return false;
        }
        let bit = 1u32 << u32::try_from(grade - 1).unwrap_or(0);
        part.field_05 == 0 || (part.field_05 & bit) != 0
    }

    pub fn skill(&self, skill_code: u32) -> Option<&SkillTableRecord> {
        self.skills.get(&skill_code)
    }

    pub fn random_box_pool(&self, product_id: i32) -> Option<&[RandomBoxReward]> {
        self.random_box_pools.get(&product_id).map(Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_workspace_table_catalog_bundle() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/catalogs/pack03_ground_truth.json");
        if !path.is_file() {
            return;
        }
        let catalog = TableCatalog::from_json_file(&path).expect("load table catalog");
        assert!(catalog.map_bounds(105).is_some());
        assert!(catalog.map_bounds(3).is_some());
        assert_eq!(catalog.arena_max_daily_points(), 80);
        assert!(catalog.is_valid_arena_ticket(6642));
        assert!(!catalog.is_valid_arena_ticket(5101));
        assert_eq!(catalog.returnable_digitama_price(5101), None);
        assert!(catalog.scannable_item(5101).is_none());
        assert!(catalog.is_valid_union_part(1, 1) || !catalog.union_parts.is_empty());
        assert_eq!(catalog.random_box_pools.len(), 335);
    }
}
