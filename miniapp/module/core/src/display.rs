//! Ready-to-show amount strings, computed in the module so QML only displays them.
//!
//! Amounts stay exact u128 integers on the wire (`"claimable": "94138000"`) and are also
//! returned formatted with the token's decimals (`"claimable_display": "94,138,000 LEZ"`).
//! Native LEZ is whole units (0 decimals) by default; the network profile's `native_decimals`
//! or the `decimals` setting overrides it.
//!
//! A token the network profile lists (`tokens: [{symbol, name, definitionId, decimals}]`, the
//! shape of Logos's AMM registry and Names Wallet 0.22) shows in whole tokens with its symbol:
//! "100 TKNA" for 10^20 base units of an 18-decimal token. Any other token shows its base units
//! as they are, "1,000 base units of Acme" (Vest 0.10.3).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::RwLock;

static DECIMALS: AtomicU8 = AtomicU8::new(0);
const SYMBOL: &str = "LEZ";

/// A token the network profile lists: its definition, symbol and decimals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub definition: [u8; 32],
    pub symbol: String,
    pub decimals: u8,
}

/// The open network's listed tokens (set with the native decimals, when the network opens).
static TOKENS: RwLock<Vec<Listed>> = RwLock::new(Vec::new());

pub fn set_tokens(list: &[Listed]) {
    if let Ok(mut tokens) = TOKENS.write() {
        *tokens = list.to_vec();
    }
}

/// The profile's entry for `token`, when it lists it.
pub fn listed(token: &[u8; 32]) -> Option<Listed> {
    TOKENS
        .read()
        .ok()?
        .iter()
        .find(|t| &t.definition == token)
        .cloned()
}

/// What to call a token: its listed symbol, else its cleaned on-chain name.
pub fn token_label(token: &[u8; 32], name: Option<&str>) -> Option<String> {
    match listed(token) {
        Some(t) => Some(t.symbol),
        None => name.and_then(clean_token_name),
    }
}

pub fn set_decimals(value: u8) {
    DECIMALS.store(value.min(18), Ordering::Relaxed)
}

pub fn decimals() -> u8 {
    DECIMALS.load(Ordering::Relaxed)
}

fn group(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Base units as whole tokens of `decimals` places, grouped, trailing zeros dropped:
/// (1_500, 3) -> "1.5"; (10^20, 18) -> "100"; (5, 18) -> "0.000000000000000005".
pub fn whole_tokens(value: u128, decimals: u8) -> String {
    let decimals = decimals as usize;
    let mut digits = value.to_string();
    if decimals == 0 {
        return group(&digits);
    }
    while digits.len() <= decimals {
        digits.insert(0, '0');
    }
    let (whole, fraction) = digits.split_at(digits.len() - decimals);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        group(whole)
    } else {
        format!("{}.{fraction}", group(whole))
    }
}

/// Format a native LEZ base-unit amount with `decimals` fractional places.
/// "1000" (0 decimals) -> "1,000 LEZ"; "94138000" (9 decimals) -> "0.094138 LEZ".
pub fn amount_with_decimals(value: u128, decimals: u8) -> String {
    format!("{} {SYMBOL}", whole_tokens(value, decimals.min(18)))
}

/// Format a native LEZ amount using the active display decimals (0 by default).
pub fn amount(value: u128) -> String {
    amount_with_decimals(value, decimals())
}

/// Clean an external token name for display: strip control/bidi characters, trim, cap at 64 chars.
pub fn clean_token_name(name: &str) -> Option<String> {
    let cleaned: String = name
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(64).collect())
    }
}

/// Decode a token's name from a `token_core::TokenState::Definition` borsh actor state:
/// variant tag `0u8`, `name: String`, `total_supply: u128`, `authority: Option<[u8; 32]>`.
/// Returns `None` for empty state, holdings (`1u8`), malformed bytes, or blank names.
pub fn decode_token_name(bytes: &[u8]) -> Option<String> {
    use borsh::BorshDeserialize;
    if bytes.is_empty() {
        return None;
    }
    let mut slice = bytes;
    let tag = u8::deserialize(&mut slice).ok()?;
    if tag != 0 {
        return None;
    }
    let name = String::deserialize(&mut slice).ok()?;
    let _total_supply = u128::deserialize(&mut slice).ok()?;
    let _authority = Option::<[u8; 32]>::deserialize(&mut slice).ok()?;
    if !slice.is_empty() {
        return None;
    }
    clean_token_name(&name)
}

/// Single helper for formatting any token amount across the module:
/// - Native LEZ (`token == [0; 32]`): whole units with the active native decimals + `" LEZ"`.
/// - Non-native token with known `decimals: Some(d)` and a clean label (never `"LEZ"`):
///   apply `d` decimal places and show `"<amount> <label>"` (e.g. `"300 Names"`, `"1.5 TKNA"`).
/// - Non-native token with unknown `decimals: None`: keep `"base units"` (`"<grouped> base units of <name>"`
///   when named, else `"<grouped> base units"`).
pub fn format_token_amount(
    value: u128,
    token: &[u8; 32],
    label: Option<&str>,
    decimals: Option<u8>,
) -> String {
    if *token == [0u8; 32] {
        return amount(value);
    }
    let clean = label
        .and_then(clean_token_name)
        .filter(|name| !name.eq_ignore_ascii_case(SYMBOL));
    match (decimals, clean) {
        (Some(d), Some(name)) => format!("{} {name}", whole_tokens(value, d.min(38))),
        (_, Some(name)) => format!("{} base units of {name}", group(&value.to_string())),
        (_, None) => format!("{} base units", group(&value.to_string())),
    }
}

/// An amount of a schedule's token: native LEZ (the zero token) as `amount`; a token whose
/// decimals are known in whole tokens with its symbol/name ("300 Names", "100 TKNA"); any other
/// token's base units grouped, "base units of <name>" when its name is known (never "LEZ"),
/// else "base units".
pub fn amount_of_named(value: u128, token: &[u8; 32], token_name: Option<&str>) -> String {
    amount_of_token(value, token, token_name, listed(token).as_ref())
}

/// [`amount_of_named`] with the profile's entry given (`listed`, used only when it is `token`'s).
pub fn amount_of_token(
    value: u128,
    token: &[u8; 32],
    token_name: Option<&str>,
    listed: Option<&Listed>,
) -> String {
    if let Some(t) = listed.filter(|t| &t.definition == token) {
        return format_token_amount(value, token, Some(&t.symbol), Some(t.decimals));
    }
    format_token_amount(value, token, token_name, None)
}

/// An amount of a schedule's token: native LEZ (the zero token) as `amount`; another token's
/// as [`amount_of_named`] with no name read ("1,000,000 base units" when the profile doesn't
/// list it).
pub fn amount_of(value: u128, token: &[u8; 32]) -> String {
    amount_of_named(value, token, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_definition(name: &str, total_supply: u128, authority: Option<[u8; 32]>) -> Vec<u8> {
        let mut bytes = vec![0u8];
        bytes.extend_from_slice(&borsh::to_vec(&name.to_string()).unwrap());
        bytes.extend_from_slice(&borsh::to_vec(&total_supply).unwrap());
        bytes.extend_from_slice(&borsh::to_vec(&authority).unwrap());
        bytes
    }

    #[test]
    fn formats_whole_lez_decimals_and_tokens() {
        assert_eq!(amount_with_decimals(0, 0), "0 LEZ");
        assert_eq!(amount_with_decimals(1_600_675, 0), "1,600,675 LEZ");
        assert_eq!(amount_with_decimals(1_000, 2), "10 LEZ");
        assert_eq!(amount_with_decimals(94_138_000, 9), "0.094138 LEZ");
        assert_eq!(amount_with_decimals(1_000_000_000, 9), "1 LEZ");
        assert_eq!(amount_of(1_000_000, &[7u8; 32]), "1,000,000 base units");
        assert_eq!(
            amount_of_named(50_000_000, &[7u8; 32], Some("VESTTEST")),
            "50,000,000 base units of VESTTEST"
        );
        assert_eq!(
            amount_of_named(50_000_000, &[7u8; 32], Some("   ")),
            "50,000,000 base units"
        );
        assert_eq!(
            amount_of_named(50_000_000, &[0u8; 32], Some("VESTTEST")),
            amount(50_000_000)
        );
        assert_eq!(
            amount_of_named(1_000_000, &[7u8; 32], Some("Acme")),
            "1,000,000 base units of Acme"
        );
        assert_eq!(
            amount_of_named(1_000_000, &[7u8; 32], Some("LEZ")),
            "1,000,000 base units"
        );
        assert_eq!(clean_token_name("  \u{202e}Acme\x07 "), Some("Acme".into()));
        assert_eq!(clean_token_name("   "), None);
    }

    /// Vest 0.10.3: a listed token in whole tokens with its symbol (the pure function, so no
    /// other test's network can race on the module-wide list).
    #[test]
    fn listed_tokens_show_whole_tokens_with_their_symbol() {
        let tkna = Listed {
            definition: [4u8; 32],
            symbol: "TKNA".into(),
            decimals: 18,
        };
        let e18: u128 = 1_000_000_000_000_000_000;
        let token = [4u8; 32];
        assert_eq!(
            amount_of_token(100 * e18, &token, Some("Token A"), Some(&tkna)),
            "100 TKNA"
        );
        assert_eq!(
            amount_of_token(e18 + e18 / 2, &token, None, Some(&tkna)),
            "1.5 TKNA"
        );
        assert_eq!(
            amount_of_token(1_234_567 * e18, &token, None, Some(&tkna)),
            "1,234,567 TKNA"
        );
        assert_eq!(
            amount_of_token(5, &token, None, Some(&tkna)),
            "0.000000000000000005 TKNA"
        );
        assert_eq!(amount_of_token(0, &token, None, Some(&tkna)), "0 TKNA");
        // The entry is another token's: base units, with the name.
        assert_eq!(
            amount_of_token(100, &[5u8; 32], Some("Token B"), Some(&tkna)),
            "100 base units of Token B"
        );
        // Native LEZ is never a listed token.
        assert_eq!(
            amount_of_token(1_000, &[0u8; 32], None, Some(&tkna)),
            amount(1_000)
        );
        let vesttest = Listed {
            definition: [6u8; 32],
            symbol: "VESTTEST".into(),
            decimals: 0,
        };
        assert_eq!(
            amount_of_token(50_000_000, &[6u8; 32], None, Some(&vesttest)),
            "50,000,000 VESTTEST"
        );
        assert_eq!(whole_tokens(1_500, 3), "1.5");
        assert_eq!(
            whole_tokens(u128::MAX, 38),
            "3.40282366920938463463374607431768211455"
        );
    }

    #[test]
    fn format_token_amount_applies_known_decimals_and_keeps_base_units_only_when_unknown() {
        let tok = [0x99u8; 32];
        // Known 0 decimals -> "300 Names" (not "300 base units of Names").
        assert_eq!(
            format_token_amount(300, &tok, Some("Names"), Some(0)),
            "300 Names"
        );
        // Known 2 decimals -> applies decimals ("15.5 Names").
        assert_eq!(
            format_token_amount(1_550, &tok, Some("Names"), Some(2)),
            "15.5 Names"
        );
        // Unknown decimals -> keeps "base units".
        assert_eq!(
            format_token_amount(300, &tok, Some("Names"), None),
            "300 base units of Names"
        );
        assert_eq!(format_token_amount(300, &tok, None, None), "300 base units");
        // Never masquerades as LEZ.
        assert_eq!(
            format_token_amount(300, &tok, Some("LEZ"), Some(0)),
            "300 base units"
        );
    }

    #[test]
    fn decodes_token_definition_name_and_rejects_non_definitions() {
        assert_eq!(
            decode_token_name(&encode_definition("VESTTEST", 1_000_000, None)),
            Some("VESTTEST".to_string())
        );
        assert_eq!(
            decode_token_name(&encode_definition(
                "  VEST\u{202e}TEST\x07 ",
                50_000_000,
                Some([3u8; 32])
            )),
            Some("VESTTEST".to_string())
        );
        assert_eq!(decode_token_name(&encode_definition("   ", 10, None)), None);
        assert_eq!(decode_token_name(&[]), None);
        // Holding variant (tag 1): not a definition.
        let mut holding = vec![1u8];
        holding.extend_from_slice(&[9u8; 32]);
        holding.extend_from_slice(&100u128.to_le_bytes());
        assert_eq!(decode_token_name(&holding), None);
        // Trailing junk bytes are refused.
        let mut trailing = encode_definition("VESTTEST", 10, None);
        trailing.push(0x42);
        assert_eq!(decode_token_name(&trailing), None);
    }
}
