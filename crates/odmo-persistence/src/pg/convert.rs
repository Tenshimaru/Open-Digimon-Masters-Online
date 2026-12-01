use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use odmo_types::AccessLevel;
use serde::de::DeserializeOwned;

pub(crate) fn u64_to_i64(value: u64, field: &str) -> anyhow::Result<i64> {
    i64::try_from(value).with_context(|| format!("{field} value {value} exceeds BIGINT range"))
}

pub(crate) fn i64_to_u64(value: i64, field: &str) -> anyhow::Result<u64> {
    u64::try_from(value).with_context(|| format!("{field} value {value} cannot be negative"))
}

pub(crate) fn u32_to_i32(value: u32, field: &str) -> anyhow::Result<i32> {
    i32::try_from(value).with_context(|| format!("{field} value {value} exceeds INT4 range"))
}

pub(crate) fn i32_to_u32(value: i32, field: &str) -> anyhow::Result<u32> {
    u32::try_from(value).with_context(|| format!("{field} value {value} cannot be negative"))
}

pub(crate) fn i64_to_u32(value: i64, field: &str) -> anyhow::Result<u32> {
    u32::try_from(value).with_context(|| format!("{field} value {value} outside u32 range"))
}

pub(crate) fn i32_to_u16(value: i32, field: &str) -> anyhow::Result<u16> {
    u16::try_from(value).with_context(|| format!("{field} value {value} outside u16 range"))
}

pub(crate) fn i16_to_u8(value: i16, field: &str) -> anyhow::Result<u8> {
    u8::try_from(value).with_context(|| format!("{field} value {value} outside u8 range"))
}

pub(crate) fn i16_to_access_level(value: i16, account_id: i64) -> anyhow::Result<AccessLevel> {
    match value {
        0 => Ok(AccessLevel::Player),
        1 => Ok(AccessLevel::GameMaster),
        2 => Ok(AccessLevel::Administrator),
        other => bail!("corrupt accounts.access_level={other} on account_id={account_id}"),
    }
}

pub(crate) fn access_level_to_i16(level: AccessLevel) -> i16 {
    match level {
        AccessLevel::Player => 0,
        AccessLevel::GameMaster => 1,
        AccessLevel::Administrator => 2,
    }
}

pub(crate) fn decode_jsonb<T: DeserializeOwned>(
    value: serde_json::Value,
    table: &str,
    column: &str,
    row_id: i64,
) -> anyhow::Result<T> {
    serde_json::from_value(value)
        .with_context(|| format!("failed to decode {table}.{column} JSONB for id={row_id}"))
}

pub(crate) fn decode_jsonb_opt<T: DeserializeOwned>(
    value: Option<serde_json::Value>,
    table: &str,
    column: &str,
    row_id: i64,
) -> anyhow::Result<Option<T>> {
    match value {
        Some(raw) if !raw.is_null() => decode_jsonb(raw, table, column, row_id).map(Some),
        _ => Ok(None),
    }
}

pub(crate) fn escape_ilike_pattern(fragment: &str) -> String {
    let mut escaped = String::with_capacity(fragment.len() + 2);
    escaped.push('%');
    for ch in fragment.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('%');
    escaped
}

pub(crate) fn current_unix_secs() -> anyhow::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock precedes UNIX_EPOCH")
        .map(|d| d.as_secs())
}
