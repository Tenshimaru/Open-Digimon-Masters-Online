//! Combat skill, boss-alert, and world-entry notification builders for Cycle 15 (`C15-C` & `C15-D`).

use odmo_protocol::game::{
    AdvertBossCountNoticePacket, AdvertBossCreateNoticePacket, AdvertBossDieNoticePacket,
    DebugInsufficientRangePacket, DigimonSkillLimitOpenPacket, DigimonSkillPointInitPacket,
    GameDiedAlreadyPacket, GameEventNoticePacket, GameHealUpPacket, GameStartMessagePacket,
    GameTingPacket, GameTwoAllMsgBody, GameTwoAllMsgPacket, GameTwoXGuageUpdatePacket,
    ItemSkillBatchPacket, MonsterNatualExpPacket,
    SkillActiveEffectPacket, SkillAddChipPacket, SkillAroundHit, SkillAroundSkillAniPacket,
    SkillAroundSkillPacket, SkillChipCoolTimePacket, SkillErrorPacket,
    SkillMonsterSkillEffectPacket, SkillMonsterSkillTarget, SkillRangeAttacker,
    SkillRangePersistEndPacket, SkillRangeSkillDmgPacket, SkillRangeTarget, SkillRemoveChipPacket,
    SyncConditionPacket, TamerOptionPacket,
};
use odmo_protocol::opcode::game as game_opcode;

/// Build a combat heal-up notification (`1023`) for a tamer or partner entity.
pub fn encode_heal_up(handler_id: u32, value_a: u32, value_b: u32, value_c: u32) -> Vec<u8> {
    GameHealUpPacket {
        handler_id,
        value_a,
        value_b,
        value_c,
    }
    .encode()
}

/// Build a target-already-dead combat notice (`1052`).
pub fn encode_died_already(reserved: u16) -> Vec<u8> {
    GameDiedAlreadyPacket { reserved }.encode()
}

/// Build a combat ting/alert notification (`1053`).
pub fn encode_game_ting(handler_id: u32) -> Vec<u8> {
    GameTingPacket { handler_id }.encode()
}

/// Build a world-boss count announcement (`1059`).
pub fn encode_boss_count(first: u32, second: u32, third: u32) -> Vec<u8> {
    AdvertBossCountNoticePacket {
        first,
        second,
        third,
    }
    .encode()
}

/// Build a world-boss spawn announcement (`1060`).
pub fn encode_boss_create(
    map_id: u32,
    channel_id: u32,
    monster_id: u32,
    created_count: u32,
) -> Vec<u8> {
    AdvertBossCreateNoticePacket {
        map_id,
        channel_id,
        monster_id,
        created_count,
    }
    .encode()
}

/// Build a world-boss defeat announcement (`1061`).
pub fn encode_boss_die(first: u32, second: u32) -> Vec<u8> {
    AdvertBossDieNoticePacket { first, second }.encode()
}

/// Build a skill execution error notice (`1106`).
pub fn encode_skill_error(kind: u8, code: u16) -> Vec<u8> {
    SkillErrorPacket { kind, code }.encode()
}

/// Build an area-of-effect skill dispatch (`1110`).
pub fn encode_around_skill(
    caster: u32,
    skill_id: u32,
    attack_param: u32,
    hits: Vec<SkillAroundHit>,
) -> Vec<u8> {
    SkillAroundSkillPacket {
        caster,
        skill_id,
        attack_param,
        hits,
    }
    .encode()
}

/// Build an area-of-effect skill animation duration notice (`1111`).
pub fn encode_around_skill_ani(flag: u8, seconds: u32) -> Vec<u8> {
    SkillAroundSkillAniPacket { flag, seconds }.encode()
}

/// Build a range-skill damage notification (`1116`).
pub fn encode_range_skill_dmg(
    caster: u32,
    flag: u8,
    primary_target: u32,
    attackers: Vec<SkillRangeAttacker>,
    targets: Vec<SkillRangeTarget>,
) -> Vec<u8> {
    SkillRangeSkillDmgPacket {
        caster,
        flag,
        primary_target,
        attackers,
        targets,
    }
    .encode()
}

/// Build an active skill visual effect notice (`1117`).
pub fn encode_active_skill_effect(slot: u32, skill_id: u32, level: u16) -> Vec<u8> {
    SkillActiveEffectPacket {
        slot,
        skill_id,
        level,
    }
    .encode()
}

/// Build a memory skill chip equip notice (`1118`).
pub fn encode_add_skill_chip(entity_slot: u32, chip_id: u32, item_id: u32) -> Vec<u8> {
    SkillAddChipPacket {
        entity_slot,
        chip_id,
        item_id,
    }
    .encode()
}

/// Build a memory skill chip removal notice (`1119`).
pub fn encode_remove_skill_chip(chip_id: u32) -> Vec<u8> {
    SkillRemoveChipPacket { chip_id }.encode()
}

/// Build a memory skill chip cooldown sync notice (`1121`).
pub fn encode_skill_chip_cooltime(tamer_slot: u32, partner_slot: u32) -> Vec<u8> {
    SkillChipCoolTimePacket {
        tamer_slot,
        partner_slot,
    }
    .encode()
}

/// Build a monster raid skill effect broadcast (`1123`).
pub fn encode_monster_skill_effect(
    caster: u32,
    skill_id: u32,
    targets: Vec<SkillMonsterSkillTarget>,
) -> Vec<u8> {
    SkillMonsterSkillEffectPacket {
        caster,
        skill_id,
        targets,
    }
    .encode()
}

/// Build a persistent range-skill termination notice (`1124`).
pub fn encode_range_persist_end(id: u32) -> Vec<u8> {
    SkillRangePersistEndPacket { id }.encode()
}

/// Build a tamer item-skill apply (`1330`), expire (`1331`), or remove (`1332`) notice.
pub fn encode_tamer_item_skill_apply(index: u32, skill_id: u32) -> Vec<u8> {
    ItemSkillBatchPacket {
        index,
        skill_ids: vec![skill_id],
    }
    .encode_on(game_opcode::TAMER_ITEM_SKILL_APPLY)
}

pub fn encode_tamer_item_skill_expire(skill_ids: Vec<u32>) -> Vec<u8> {
    ItemSkillBatchPacket {
        index: 0,
        skill_ids,
    }
    .encode_on(game_opcode::TAMER_ITEM_SKILL_EXPIRE)
}

pub fn encode_tamer_item_skill_remove(skill_ids: Vec<u32>) -> Vec<u8> {
    ItemSkillBatchPacket {
        index: 0,
        skill_ids,
    }
    .encode_on(game_opcode::TAMER_ITEM_SKILL_REMOVE)
}

/// Build a monster natural EXP notice (`1602`).
pub fn encode_monster_natural_exp(a: u8, b: u8, c: u16) -> Vec<u8> {
    MonsterNatualExpPacket { a, b, c }.encode()
}

/// Build a 4-byte diagnostic notice (`3001`).
pub fn encode_combat_diag_3001(code: u32) -> Vec<u8> {
    let mut writer = odmo_protocol::PacketWriter::new(game_opcode::DEBUG_LOSE_TARGET);
    writer.write_u32(code);
    writer.finalize()
}

/// Build an insufficient-range diagnostic notice (`3002`).
pub fn encode_insufficient_range(first: u32, second: u32) -> Vec<u8> {
    DebugInsufficientRangePacket { first, second }.encode()
}

/// Build a Digimon skill-point reset notice (`3213`).
pub fn encode_skill_point_init(records: Vec<[u8; 28]>) -> Vec<u8> {
    DigimonSkillPointInitPacket { records }.encode()
}

/// Build a Digimon skill-level cap expansion notice (`3245`).
pub fn encode_skill_limit_open(
    state: u32,
    digimon_index: u32,
    skill_blob: Vec<u8>,
    skill_index: u32,
    expected_value: u32,
) -> Vec<u8> {
    DigimonSkillLimitOpenPacket {
        state,
        digimon_index,
        skill_blob,
        skill_index,
        expected_value,
    }
    .encode()
}

// ---------------------------------------------------------------------------
// C15-D: World Entry Notices, Tamer/Digimon Sync, Global Msg & X-Gauge
// ---------------------------------------------------------------------------

/// Build a world-entry welcome message batch (`1047`).
pub fn encode_game_start_messages(messages: Vec<String>) -> Vec<u8> {
    GameStartMessagePacket { messages }.encode()
}

/// Build a game event notice (`1062`).
pub fn encode_game_event_notice(first: u16, second: u32) -> Vec<u8> {
    GameEventNoticePacket { first, second }.encode()
}

/// Build a tamer condition sync notice (`1070`).
pub fn encode_sync_condition(
    handler: i32,
    condition: i32,
    shop_title: Option<String>,
) -> Vec<u8> {
    SyncConditionPacket {
        handler,
        condition,
        shop_title,
    }
    .encode()
}

/// Build a global-message failure notice (`1071`).
pub fn encode_msg_all_failure(code: u32) -> Vec<u8> {
    let mut writer = odmo_protocol::PacketWriter::new(game_opcode::MSG_ALL_FAILURE);
    writer.write_u32(code);
    writer.finalize()
}

/// Build a Digimon/tamer option value sync notice (`1313`).
pub fn encode_tamer_option_sync(target: u32, value: u32) -> Vec<u8> {
    TamerOptionPacket { target, value }.encode()
}

/// Build a server-wide global announcement (`16006`).
pub fn encode_global_announcement(body: GameTwoAllMsgBody) -> Vec<u8> {
    GameTwoAllMsgPacket { body }.encode()
}

/// Build an X-Gauge update notice (`16032`: `u32` gauge + `u16` crystals).
pub fn encode_x_gauge_update(x_gauge: u32, x_crystals: u16) -> Vec<u8> {
    let mut writer = odmo_protocol::PacketWriter::new(16032);
    writer.write_u32(x_gauge);
    writer.write_u16(x_crystals);
    writer.finalize()
}

/// Build a neon-display community notice (`16034`).
pub fn encode_neon_display(a: u16, name: String, b: u32, c: u32) -> Vec<u8> {
    GameTwoXGuageUpdatePacket { a, name, b, c }.encode()
}

#[cfg(test)]
mod tests {
    use super::*;
    use odmo_protocol::PacketReader;

    fn assert_opcode(frame: &[u8], expected: i16) {
        let raw = PacketReader::from_frame(frame).expect("valid framed packet");
        assert_eq!(raw.packet_type, expected);
    }

    #[test]
    fn c15_c_combat_skill_and_boss_notices_frame_cleanly() {
        assert_opcode(&encode_heal_up(100, 50, 25, 0), game_opcode::GAME_HEAL_UP);
        assert_opcode(&encode_died_already(0), game_opcode::GAME_DIED_ALREADY);
        assert_opcode(&encode_game_ting(100), game_opcode::GAME_TING);
        assert_opcode(&encode_boss_count(105, 0, 1), game_opcode::ADVERT_BOSS_COUNT);
        assert_opcode(
            &encode_boss_create(105, 0, 41001, 1),
            game_opcode::ADVERT_BOSS_CREATE,
        );
        assert_opcode(&encode_boss_die(105, 41001), game_opcode::ADVERT_BOSS_DIE);
        assert_opcode(&encode_skill_error(95, 1), game_opcode::SKILL_ERROR);
        assert_opcode(
            &encode_around_skill(100, 5001, 1, Vec::new()),
            game_opcode::SKILL_AROUND_SKILL,
        );
        assert_opcode(
            &encode_around_skill_ani(1, 3),
            game_opcode::SKILL_AROUND_SKILL_ANI,
        );
        assert_opcode(
            &encode_range_skill_dmg(100, 1, 200, Vec::new(), Vec::new()),
            game_opcode::SKILL_RANGE_SKILL_DMG,
        );
        assert_opcode(
            &encode_active_skill_effect(100, 5001, 10),
            game_opcode::SKILL_ACTIVE_SKILL_EFF,
        );
        assert_opcode(
            &encode_add_skill_chip(0, 12, 9001),
            game_opcode::SKILL_ADD_SKILL_CHIP,
        );
        assert_opcode(
            &encode_remove_skill_chip(12),
            game_opcode::SKILL_REMOVE_SKILL_CHIP,
        );
        assert_opcode(
            &encode_skill_chip_cooltime(10, 20),
            game_opcode::SKILL_CHIP_COOL_TIME,
        );
        assert_opcode(
            &encode_monster_skill_effect(200, 6001, Vec::new()),
            game_opcode::SKILL_MONSTER_SKILL_EFFECT,
        );
        assert_opcode(
            &encode_range_persist_end(77),
            game_opcode::SKILL_RANGE_PERSIST_END,
        );
        assert_opcode(
            &encode_tamer_item_skill_apply(1, 7001),
            game_opcode::TAMER_ITEM_SKILL_APPLY,
        );
        assert_opcode(
            &encode_tamer_item_skill_expire(vec![7001, 7002]),
            game_opcode::TAMER_ITEM_SKILL_EXPIRE,
        );
        assert_opcode(
            &encode_tamer_item_skill_remove(vec![7001]),
            game_opcode::TAMER_ITEM_SKILL_REMOVE,
        );
        assert_opcode(
            &encode_monster_natural_exp(1, 2, 300),
            game_opcode::MONSTER_NATUAL_EXP,
        );
        assert_opcode(&encode_combat_diag_3001(0), game_opcode::DEBUG_LOSE_TARGET);
        assert_opcode(
            &encode_insufficient_range(100, 200),
            game_opcode::DEBUG_INSUFFICIENT_RANGE,
        );
        assert_opcode(
            &encode_skill_point_init(vec![[0u8; 28]]),
            game_opcode::DIGIMON_SKILL_POINT_INIT,
        );
        assert_opcode(
            &encode_skill_limit_open(0, 1, vec![0u8; 28], 2, 15),
            game_opcode::SKILL_LIMIT_OPEN,
        );
    }

    #[test]
    fn c15_d_world_entry_and_sync_notices_frame_cleanly() {
        assert_opcode(
            &encode_game_start_messages(vec!["Welcome to ODMO!".to_string()]),
            game_opcode::GAME_START_MESSAGE,
        );
        assert_opcode(&encode_game_event_notice(1, 2), game_opcode::GAME_EVENT);
        assert_opcode(
            &encode_sync_condition(100, 0, None),
            game_opcode::SYNC_CONDITION,
        );
        assert_opcode(&encode_msg_all_failure(1), game_opcode::MSG_ALL_FAILURE);
        assert_opcode(&encode_tamer_option_sync(100, 1), game_opcode::TAMER_OPTION);
        assert_opcode(
            &encode_global_announcement(GameTwoAllMsgBody::RandomMonsterCreate {
                monster_id: 41001,
                map_id: 105,
            }),
            game_opcode::GAMETWO_ALL_MSG,
        );
        assert_opcode(&encode_x_gauge_update(500, 10), 16032);
        assert_opcode(
            &encode_neon_display(1, "Tamer".to_string(), 500, 1000),
            game_opcode::GAMETWO_X_GUAGE_UPDATE,
        );
    }

    #[test]
    fn combat_heal_and_boss_announcements_encode_valid_frames_and_opcodes() {
        assert_opcode(
            &encode_heal_up(1001, 250, 100, 50),
            game_opcode::GAME_HEAL_UP,
        );
        assert_opcode(&encode_died_already(0), game_opcode::GAME_DIED_ALREADY);
        assert_opcode(&encode_game_ting(1001), game_opcode::GAME_TING);
        assert_opcode(
            &encode_boss_count(1, 2, 3),
            game_opcode::ADVERT_BOSS_COUNT,
        );
        assert_opcode(
            &encode_boss_create(105, 0, 51_001, 1),
            game_opcode::ADVERT_BOSS_CREATE,
        );
        assert_opcode(
            &encode_boss_die(105, 51_001),
            game_opcode::ADVERT_BOSS_DIE,
        );
    }

    #[test]
    fn skill_error_chip_and_empty_aoe_hit_lists_encode_cleanly() {
        assert_opcode(&encode_skill_error(1, 42), game_opcode::SKILL_ERROR);
        assert_opcode(
            &encode_around_skill(1001, 7001, 0, Vec::new()),
            game_opcode::SKILL_AROUND_SKILL,
        );
        assert_opcode(
            &encode_around_skill_ani(1, 3),
            game_opcode::SKILL_AROUND_SKILL_ANI,
        );
        assert_opcode(
            &encode_active_skill_effect(0, 7001, 5),
            game_opcode::SKILL_ACTIVE_SKILL_EFF,
        );
        assert_opcode(
            &encode_add_skill_chip(0, 1, 9001),
            game_opcode::SKILL_ADD_SKILL_CHIP,
        );
        assert_opcode(
            &encode_remove_skill_chip(1),
            game_opcode::SKILL_REMOVE_SKILL_CHIP,
        );
        assert_opcode(
            &encode_skill_chip_cooltime(0, 1),
            game_opcode::SKILL_CHIP_COOL_TIME,
        );
        assert_opcode(
            &encode_monster_skill_effect(2001, 8001, Vec::new()),
            game_opcode::SKILL_MONSTER_SKILL_EFFECT,
        );
    }
}
