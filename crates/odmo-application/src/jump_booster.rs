//! Jump booster item allowlists and destination coordinates.

pub(crate) const VIP_JUMP_BOOSTER_ITEM_ID: i32 = 9801;

const ALL_WORLD_MAPS: &[i16] = &[
    2, 3, 105, 110, 111, 112, 113, 200, 201, 202, 203, 204, 206, 207, 208, 209, 250, 251, 254,
    255, 260, 261, 262, 265, 267, 400, 500, 501, 502, 503, 1100, 1101, 1102, 1103, 1104, 1105,
    1106, 1107, 1108, 1109, 1201, 1202, 1203, 1204, 1205, 1206, 1300, 1301, 1302, 1303, 1305,
    1306, 1400, 1401, 1402, 1700, 1800, 1801, 1802, 1803, 1804, 1805, 1806, 1807, 1808, 1901,
    1902, 1903, 1904, 1905, 1906, 2100, 2101, 2102, 2103, 2104,
];

const WESTERN_MAPS: &[i16] = &[3, 105, 110, 111, 112, 113];
const WESTERN_NO_YOKOHAMA_MAPS: &[i16] = &[3, 110, 111, 112, 113];
const FILE_ISLAND_FULL_MAPS: &[i16] = &[
    3, 1100, 1101, 1102, 1103, 1104, 1105, 1106, 1107, 1108, 1109, 1201, 1202, 1203, 1204, 1205,
    1206,
];
const FILE_ISLAND_CORE_MAPS: &[i16] = &[
    3, 1100, 1101, 1102, 1103, 1104, 1105, 1106, 1107, 1108, 1109,
];
const VERDANDI_SHIBUYA_MAPS: &[i16] = &[3, 2100, 2101, 2102, 2103, 2104];
const TOKYO_ODAIBA_MAPS: &[i16] = &[3, 1300, 1301, 1302, 1303, 1305, 1306];
const D_REAPER_MAPS: &[i16] = &[3, 1400, 1401, 1402];
const VIP_MAPS: &[i16] = &[
    3, 105, 110, 111, 112, 113, 1100, 1101, 1102, 1103, 1104, 1105, 1106, 1107, 1108, 1109, 1400,
    1401, 1402, 2100, 2101, 2102, 2103, 2104,
];
const DUNGEON_GATE_MAPS: &[i16] = &[200, 201, 202, 203, 204, 206, 207, 208, 209];

const JUMP_BOOSTER_ALLOWLISTS: &[(i32, &[i16])] = &[
    (4811, ALL_WORLD_MAPS),
    (5005, WESTERN_MAPS),
    (5006, FILE_ISLAND_FULL_MAPS),
    (5007, VERDANDI_SHIBUYA_MAPS),
    (5008, TOKYO_ODAIBA_MAPS),
    (5009, D_REAPER_MAPS),
    (5821, ALL_WORLD_MAPS),
    (6005, WESTERN_NO_YOKOHAMA_MAPS),
    (6006, FILE_ISLAND_CORE_MAPS),
    (6007, VERDANDI_SHIBUYA_MAPS),
    (6008, TOKYO_ODAIBA_MAPS),
    (9011, WESTERN_MAPS),
    (9012, FILE_ISLAND_FULL_MAPS),
    (9017, VERDANDI_SHIBUYA_MAPS),
    (9422, WESTERN_MAPS),
    (9423, FILE_ISLAND_FULL_MAPS),
    (9424, VERDANDI_SHIBUYA_MAPS),
    (9425, TOKYO_ODAIBA_MAPS),
    (9452, &[3]),
    (9496, ALL_WORLD_MAPS),
    (9603, ALL_WORLD_MAPS),
    (9692, D_REAPER_MAPS),
    (VIP_JUMP_BOOSTER_ITEM_ID, VIP_MAPS),
    (9811, WESTERN_MAPS),
    (9812, FILE_ISLAND_CORE_MAPS),
    (9827, TOKYO_ODAIBA_MAPS),
    (75588, DUNGEON_GATE_MAPS),
    (75589, DUNGEON_GATE_MAPS),
];

const JUMP_DESTINATIONS: &[(i16, i32, i32)] = &[
    (2, 13_834, 16_985),
    (3, 19_981, 14_501),
    (105, 39_375, 30_935),
    (110, 8_802, 20_706),
    (111, 53_443, 40_965),
    (112, 29_653, 50_879),
    (113, 28_171, 51_562),
    (200, 7_641, 19_930),
    (201, 45_604, 20_045),
    (202, 41_782, 19_749),
    (203, 14_076, 9_583),
    (204, 29_118, 22_778),
    (206, 17_523, 16_459),
    (207, 44_440, 34_527),
    (208, 36_229, 38_061),
    (209, 13_534, 13_719),
    (250, 10_503, 52_336),
    (251, 20_125, 34_350),
    (254, 20_125, 34_350),
    (255, 16_407, 21_751),
    (260, 28_432, 8_193),
    (261, 23_452, 8_261),
    (262, 874, 3_701),
    (265, 15_661, 14_384),
    (267, 8_637, 4_160),
    (400, 55_275, 5_165),
    (500, 32_934, 34_439),
    (501, 32_763, 44_657),
    (502, 14_754, 36_313),
    (503, 4_634, 30_428),
    (1100, 21_289, 56_941),
    (1101, 38_150, 7_699),
    (1102, 9_282, 13_136),
    (1103, 13_444, 7_316),
    (1104, 41_556, 25_433),
    (1105, 10_277, 26_526),
    (1106, 48_741, 37_281),
    (1107, 49_879, 47_015),
    (1108, 15_111, 51_459),
    (1109, 60_099, 13_614),
    (1201, 25_002, 23_928),
    (1202, 43_094, 38_683),
    (1203, 24_049, 28_786),
    (1204, 23_831, 55_518),
    (1205, 46_252, 54_169),
    (1206, 13_121, 10_459),
    (1300, 4_958, 7_991),
    (1301, 4_327, 50_933),
    (1302, 10_750, 27_059),
    (1303, 68_321, 39_426),
    (1305, 54_063, 27_958),
    (1306, 7_967, 3_659),
    (1400, 23_782, 20_869),
    (1401, 34_927, 33_406),
    (1402, 16_742, 33_072),
    (1700, 35_445, 16_792),
    (1800, 19_195, 19_205),
    (1801, 35_405, 33_788),
    (1802, 22_007, 9_119),
    (1803, 3_873, 4_498),
    (1804, 1_331, 1_666),
    (1805, 8_698, 3_882),
    (1806, 14_915, 2_972),
    (1807, 14_398, 51_719),
    (1808, 9_370, 1_551),
    (1901, 55_221, 64_517),
    (1902, 6_636, 19_612),
    (1903, 61_432, 12_957),
    (1904, 34_829, 5_468),
    (1905, 62_751, 5_752),
    (1906, 11_870, 7_979),
    (2100, 9_245, 9_680),
    (2101, 10_029, 39_665),
    (2102, 9_314, 8_720),
    (2103, 7_792, 14_974),
    (2104, 71_314, 29_736),
];

/// Returns `Some(allowed)` for a known jump-booster item id, indicating whether
/// `dest_map_id` is in that item's destination allowlist. Returns `None` if
/// `item_id` is not a jump booster.
pub(crate) fn check_jump_booster_item(item_id: i32, dest_map_id: i16) -> Option<bool> {
    JUMP_BOOSTER_ALLOWLISTS
        .iter()
        .find(|(id, _)| *id == item_id)
        .map(|(_, maps)| maps.contains(&dest_map_id))
}

/// Resolves the canonical arrival `(x, y)` coordinates for a jump-booster destination map.
pub(crate) fn jump_destination_coords(dest_map_id: i16) -> Option<(i32, i32)> {
    JUMP_DESTINATIONS
        .iter()
        .find(|(map_id, _, _)| *map_id == dest_map_id)
        .map(|(_, x, y)| (*x, *y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_allowlisted_jump_booster_destination_has_canonical_coords() {
        for &(item_id, maps) in JUMP_BOOSTER_ALLOWLISTS {
            assert!(
                !maps.is_empty(),
                "jump booster {item_id} must allow at least one destination map"
            );
            for &map_id in maps {
                assert_eq!(
                    check_jump_booster_item(item_id, map_id),
                    Some(true),
                    "jump booster {item_id} should allow map {map_id}"
                );
                let coords = jump_destination_coords(map_id);
                assert!(
                    coords.is_some(),
                    "allowlisted destination map {map_id} for booster {item_id} must have canonical coordinates"
                );
            }
        }
    }

    #[test]
    fn unknown_jump_booster_item_and_unlisted_destination_are_rejected() {
        assert_eq!(check_jump_booster_item(999_999, 3), None);
        assert_eq!(check_jump_booster_item(0, 3), None);
        assert_eq!(check_jump_booster_item(9452, 3), Some(true));
        assert_eq!(check_jump_booster_item(9452, 105), Some(false));
        assert_eq!(check_jump_booster_item(VIP_JUMP_BOOSTER_ITEM_ID, 200), Some(false));
        assert_eq!(jump_destination_coords(-1), None);
        assert_eq!(jump_destination_coords(32_000), None);
    }
}
