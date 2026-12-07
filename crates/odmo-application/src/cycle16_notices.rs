//! Social, CashShop, Gate, MiniGame, and role-gated GM notification builders for Cycle 16 (`C16-B..F`).

use odmo_protocol::game::{
    BareStringNoticePacket, BuddyBanPacket, BuddyChangeNamePacket, BuddyOffPacket,
    CashBalanceNoticePacket, CashShopBuyRequestPacket, CashShopCartPacket, CashShopGiftPacket,
    ErrorMessageNoticePacket, FixedBlockNoticePacket, GmCoolResetPacket, GmHatchTryPacket,
    GmQuestPacket, GotchaMachineItemResultPacket, GuildChangeTNamePacket, GuildDeletedTamerPacket,
    GuildMemberLevelUpPacket, ItemCoatNoticePacket, ItemSmallNoticePacket,
    MacroSuccessNoticePacket, MasterChatBanUserPacket, MasterCheatLevelPacket,
    MasterConnCountInfoPacket, MasterConnPacket, MasterGmGuildSkillResetPacket,
    MasterInit2ndPassPacket, MasterInitSkillStatPacket, MasterInsertItemToShopPacket,
    MasterLieKillMonsterPacket, MasterMachineRunPacket, MasterPayCashPacket,
    MasterRankItemRunPacket, MasterSetMoneyPacket, MasterUserInfoNotFoundPacket,
    MasterUserListPacket, MgrPlayTimeSetPacket, Modern2140Packet, Modern2141Packet,
    Modern2143Packet, Modern3415Packet, Modern3417Packet, Modern3418Packet, Modern3419Packet,
    Modern3420Packet, PartnerScalePacket, PartyExpPacket, PiemonGameEndPacket,
    PiemonGameStartPacket, ProgressNoticePacket, RawNoticeBody, RawNoticePacket,
    RefreshMacroProtectorResultPacket, ScannerErrorPacket, ScannerReadPacket,
    ScannerReleasePacket, ServerMessageNoticePacket, SingleByteNoticePacket, Unknown3990Packet,
};
use odmo_protocol::opcode::game as game_opcode;

/// Minimum account `access_level` required to execute GM / Master commands (`C16-F`).
pub const GM_MIN_ACCESS_LEVEL: u8 = 1;

/// Configuration for anti-cheat challenge framing (`16035`).
///
/// Disabled by default so local development and automated verification runs
/// never emit anti-cheat challenge frames unless explicitly enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AntiCheatConfig {
    pub enabled: bool,
}

/// Error returned when a non-GM account attempts to invoke a role-gated GM command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GmAccessError {
    #[error("insufficient privilege: access_level {actual} < required {required}")]
    InsufficientPrivilege { actual: u8, required: u8 },
}

/// Role-gated dispatcher for `C16-F` GM / Master commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GmCommandGate {
    access_level: u8,
}

impl GmCommandGate {
    pub fn new(access_level: u8) -> Self {
        Self { access_level }
    }

    pub fn from_access_level(level: odmo_types::AccessLevel) -> Self {
        let numeric = match level {
            odmo_types::AccessLevel::Player => 0,
            odmo_types::AccessLevel::GameMaster => 1,
            odmo_types::AccessLevel::Administrator => 2,
        };
        Self::new(numeric)
    }

    pub fn require_gm(&self) -> Result<(), GmAccessError> {
        if self.access_level >= GM_MIN_ACCESS_LEVEL {
            Ok(())
        } else {
            Err(GmAccessError::InsufficientPrivilege {
                actual: self.access_level,
                required: GM_MIN_ACCESS_LEVEL,
            })
        }
    }

    pub fn encode_play_time_set(&self, packet: &MgrPlayTimeSetPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_set_money(&self, packet: &MasterSetMoneyPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_user_info_not_found(
        &self,
        packet: &MasterUserInfoNotFoundPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_user_info_present(&self, name: &str) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        let mut writer = odmo_protocol::PacketWriter::new(game_opcode::MASTER_USER_INFO);
        writer.write_modern_utf8_string(name);
        Ok(writer.finalize())
    }

    pub fn encode_user_list(&self, packet: &MasterUserListPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_cheat_level(
        &self,
        packet: &MasterCheatLevelPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_conn_count_info(
        &self,
        packet: &MasterConnCountInfoPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_init_skill_stat(
        &self,
        packet: &MasterInitSkillStatPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_partner_scale(
        &self,
        packet: &PartnerScalePacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_insert_item_to_shop(
        &self,
        packet: &MasterInsertItemToShopPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_init_2nd_pass(
        &self,
        packet: &MasterInit2ndPassPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_lie_kill_monster(
        &self,
        packet: &MasterLieKillMonsterPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_conn_count(&self, packet: &MasterConnPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_pay_cash(&self, packet: &MasterPayCashPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_hatch_try(&self, packet: &GmHatchTryPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_gm_quest(&self, packet: &GmQuestPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_cool_reset(&self, packet: &GmCoolResetPacket) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_machine_run(
        &self,
        packet: &MasterMachineRunPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_rank_item_run(
        &self,
        packet: &MasterRankItemRunPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_chat_ban_user(
        &self,
        packet: &MasterChatBanUserPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }

    pub fn encode_guild_skill_reset(
        &self,
        packet: &MasterGmGuildSkillResetPacket,
    ) -> Result<Vec<u8>, GmAccessError> {
        self.require_gm()?;
        Ok(packet.encode())
    }
}

// ---------------------------------------------------------------------------
// C16-B: Extended Guild, Party & Buddy Social Notifications (11 U1)
// ---------------------------------------------------------------------------

pub fn encode_guild_member_level_up(packet: &GuildMemberLevelUpPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_guild_change_tamer_name(packet: &GuildChangeTNamePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_guild_deleted_tamer(packet: &GuildDeletedTamerPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_guild_modern_2140(packet: &Modern2140Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_guild_modern_2141(packet: &Modern2141Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_guild_modern_2143(packet: &Modern2143Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_party_exp(packet: &PartyExpPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_party_notice_2318(value: u8) -> Vec<u8> {
    SingleByteNoticePacket { value }.encode()
}

pub fn encode_buddy_ban(packet: &BuddyBanPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_buddy_off(packet: &BuddyOffPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_buddy_change_name(packet: &BuddyChangeNamePacket) -> Vec<u8> {
    packet.encode()
}

// ---------------------------------------------------------------------------
// C16-C: CashShop Promotion/Cart/Balance & Macro Protector Auxiliary (11 U1)
// ---------------------------------------------------------------------------

pub fn encode_cash_balance_notice(packet: &CashBalanceNoticePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_macro_success(packet: &MacroSuccessNoticePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_buy_request(packet: &CashShopBuyRequestPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_gift(packet: &CashShopGiftPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_cart(packet: &CashShopCartPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_modern_3415(packet: &Modern3415Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_modern_3417(packet: &Modern3417Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_modern_3418(packet: &Modern3418Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_modern_3419(packet: &Modern3419Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_cash_shop_modern_3420(packet: &Modern3420Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_refresh_macro_protector(packet: &RefreshMacroProtectorResultPacket) -> Vec<u8> {
    packet.encode()
}

// ---------------------------------------------------------------------------
// C16-D: Gate, Account, Character Lifecycle Notices & Anti-Cheat Framing (8 U1)
// ---------------------------------------------------------------------------

pub fn encode_progress_notice_905(packet: &ProgressNoticePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_error_message_notice(packet: &ErrorMessageNoticePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_gate_notice_3305(word: u32) -> Vec<u8> {
    RawNoticePacket {
        opcode: game_opcode::NOTICE_3305,
        body: RawNoticeBody::Word(word),
    }
    .encode()
}

pub fn encode_gate_string_3309(packet: &BareStringNoticePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_gate_notice_9851(bytes: [u8; 32]) -> Vec<u8> {
    RawNoticePacket {
        opcode: game_opcode::NOTICE_9851,
        body: RawNoticeBody::Fixed32(bytes),
    }
    .encode()
}

pub fn encode_server_message_9923(packet: &ServerMessageNoticePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_server_message_9939(packet: &ServerMessageNoticePacket) -> Vec<u8> {
    packet.encode()
}

/// Encode anti-cheat challenge frame (`16035`) only when explicitly enabled in config.
pub fn encode_anticheat_challenge(
    config: AntiCheatConfig,
    packet: &FixedBlockNoticePacket,
) -> Option<Vec<u8>> {
    if !config.enabled {
        return None;
    }
    Some(packet.encode())
}

// ---------------------------------------------------------------------------
// C16-E: MiniGames (Piemon / ItemSmallNotice), Gotcha, ItemCoat & Scanner (13 U1)
// ---------------------------------------------------------------------------

pub fn encode_item_coat_all(packet: &ItemCoatNoticePacket) -> Vec<u8> {
    packet.encode_on(game_opcode::ITEM_COAT_ALL)
}

pub fn encode_scanner_read(packet: &ScannerReadPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_scanner_release(packet: &ScannerReleasePacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_scanner_error(packet: &ScannerErrorPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_gotcha_machine_item(packet: &GotchaMachineItemResultPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_gotcha_notice_3990(packet: &Unknown3990Packet) -> Vec<u8> {
    packet.encode()
}

pub fn encode_piemon_game_start(packet: &PiemonGameStartPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_piemon_game_end(packet: &PiemonGameEndPacket) -> Vec<u8> {
    packet.encode()
}

pub fn encode_item_small_notice(packet: &ItemSmallNoticePacket) -> Vec<u8> {
    packet.encode()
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
    fn c16_d_anticheat_challenge_is_gated_off_by_default() {
        let packet = FixedBlockNoticePacket {
            block: [0u8; 1024],
            value: 16,
        };
        assert!(encode_anticheat_challenge(AntiCheatConfig::default(), &packet).is_none());
        let enabled = encode_anticheat_challenge(AntiCheatConfig { enabled: true }, &packet)
            .expect("enabled challenge should emit");
        assert_opcode(&enabled, game_opcode::NOTICE_16035);
    }

    #[test]
    fn c16_f_gm_commands_enforce_access_level_gate() {
        let player_gate = GmCommandGate::new(0);
        assert_eq!(
            player_gate.encode_user_info_present("Target"),
            Err(GmAccessError::InsufficientPrivilege {
                actual: 0,
                required: GM_MIN_ACCESS_LEVEL,
            })
        );

        let gm_gate = GmCommandGate::new(1);
        let frame = gm_gate
            .encode_user_info_present("Target")
            .expect("GM account should pass gate");
        assert_opcode(&frame, game_opcode::MASTER_USER_INFO);
    }

    #[test]
    fn c16_b_c_d_e_core_notices_frame_cleanly() {
        assert_opcode(
            &encode_party_notice_2318(1),
            game_opcode::SINGLE_BYTE_NOTICE_2318,
        );
        assert_opcode(&encode_gate_notice_3305(0), game_opcode::NOTICE_3305);
        assert_opcode(
            &encode_gate_notice_9851([0u8; 32]),
            game_opcode::NOTICE_9851,
        );
    }

    #[test]
    fn gm_command_gate_from_access_level_maps_player_gm_and_admin_roles() {
        let player = GmCommandGate::from_access_level(odmo_types::AccessLevel::Player);
        assert_eq!(
            player.require_gm(),
            Err(GmAccessError::InsufficientPrivilege {
                actual: 0,
                required: GM_MIN_ACCESS_LEVEL,
            })
        );

        let gm = GmCommandGate::from_access_level(odmo_types::AccessLevel::GameMaster);
        assert_eq!(gm.require_gm(), Ok(()));

        let admin = GmCommandGate::from_access_level(odmo_types::AccessLevel::Administrator);
        assert_eq!(admin.require_gm(), Ok(()));
    }

    #[test]
    fn gm_command_gate_blocks_privileged_encoders_for_player_and_allows_admin() {
        let player = GmCommandGate::from_access_level(odmo_types::AccessLevel::Player);
        let admin = GmCommandGate::from_access_level(odmo_types::AccessLevel::Administrator);

        assert!(player.encode_user_info_present("Tamer").is_err());
        let info = admin
            .encode_user_info_present("Tamer")
            .expect("admin should pass GM gate");
        assert_opcode(&info, game_opcode::MASTER_USER_INFO);

        assert!(player.encode_user_info_present("").is_err());
        let empty_info = admin
            .encode_user_info_present("")
            .expect("admin empty target name should still frame cleanly");
        assert_opcode(&empty_info, game_opcode::MASTER_USER_INFO);
    }
}
